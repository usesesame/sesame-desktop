use crate::{browser_pipe::PipePeer, host::HostCore, live::Request};
use sesame_app::application::{
    DesktopEffects,
    browser_fill::{self as fill, ApprovalAnswer, ApprovalKind},
    browser_fill_broker::ApprovalEvent,
    browser_pairing,
    browser_replies::{self as replies, BrowserApproval, BrowserApprovalOffer, BrowserReply},
    passkeys, pending_changes as pending, release_record,
};
use sesame_app::browser_protocol::{BrowserRequest, BrowserResponse};
use sesame_native_ui::approval::{Event, Reply};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

impl HostCore {
    pub(crate) fn browser_request(&self, payload: Vec<u8>, peer: &PipePeer) -> Zeroizing<Vec<u8>> {
        let epoch = self.state.session_epoch();
        let data = Zeroizing::new(payload);
        let pairing = self
            .pairings
            .manage(&self.state, "status")
            .ok()
            .filter(|s| !s.is_empty());
        let response = self.pairings.handle(
            &self.state,
            &data,
            |prompt, wanted| {
                let valid =
                    || peer.is_connected() && self.state.session_epoch() == epoch && wanted();
                self.confirm_natively(prompt, &valid) && valid()
            },
            |mut request| {
                if !peer.is_connected() || self.state.session_epoch() != epoch {
                    return Zeroizing::new(Vec::new());
                }
                let response = self.dispatch_browser(&mut request, &|| peer.is_connected(), epoch);
                if self.state.session_epoch() != epoch
                    || matches!(
                        request.message_type.as_str(),
                        "change" | "create" | "pending" | "save" | "passkey-create"
                    )
                {
                    self.bridge.send(Event::Refresh);
                }
                if !peer.is_connected() {
                    return Zeroizing::new(Vec::new());
                }
                browser_pairing::browser_reply(&request, response)
            },
        );
        if pairing.is_some() && self.pairings.manage(&self.state, "status").ok() != pairing {
            self.bridge.send(Event::Refresh);
        }
        response
    }

    pub(crate) fn dispatch_browser(
        &self,
        request: &mut BrowserRequest,
        connected: &(dyn Fn() -> bool + Sync),
        epoch: u64,
    ) -> BrowserResponse {
        let vault = &self.state;
        let broker = &self.approvals;
        if replies::request_needs_unlocked_vault(request)
            && !replies::vault_is_unlocked(vault)
            && let Some(hostname) = replies::unlock_wait_hostname(request)
        {
            let reason = format!("Unlock to continue for {hostname}.");
            let Some(waiter) = broker.begin_unlock_wait(hostname) else {
                return replies::unlock_wait_busy_response(request);
            };
            self.bridge.send(Event::Waiting(Some(reason)));
            if broker.note_activation(Instant::now()) {
                self.bridge.send(Event::Activate);
            }
            let outcome = replies::wait_for_unlock(
                vault,
                Instant::now() + replies::UNLOCK_WAIT,
                &Instant::now,
                connected,
                &std::thread::sleep,
            );
            broker.end_unlock_wait(waiter);
            self.bridge.send(Event::Waiting(None));
            if let Some(response) = replies::unlock_wait_response(vault, request, outcome) {
                return response;
            }
        }
        if vault.session_epoch() != epoch || !connected() {
            return BrowserResponse::error_for(request, "The vault changed.");
        }
        let reply = match request.message_type.as_str() {
            "capabilities" => return replies::capabilities_response(vault, request),
            "activate" => {
                let reply = replies::activation_response_in_state(broker, request, Instant::now());
                if reply.show_window {
                    self.bridge.send(Event::Activate);
                }
                return reply.response;
            }
            "fill" => replies::fill_response_at_epoch(vault, broker, self, request, epoch),
            "save" => replies::save_response_at_epoch(vault, broker, self, request, epoch),
            "totp" => replies::totp_response_at_epoch(vault, broker, self, request, epoch),
            "card" => replies::card_response_at_epoch(vault, broker, self, request, epoch),
            "identity" => replies::identity_response_at_epoch(vault, broker, self, request, epoch),
            "change" => pending::change_response_at_epoch(vault, broker, self, request, epoch),
            "create" => pending::create_response_at_epoch(vault, broker, self, request, epoch),
            "passkey-create" | "passkey-use" => {
                passkeys::passkey_response_at_epoch(vault, broker, self, request, epoch)
            }
            "pending" => return pending::pending_response_at_epoch(vault, request, epoch),
            _ => return BrowserResponse::error_for(request, "Unsupported browser request."),
        };
        match reply {
            BrowserReply::Response(response) => *response,
            BrowserReply::Approval(offer) => {
                let reply = self.browser_decision(request, connected, &offer);
                self.activity_changed();
                reply
            }
        }
    }

    fn browser_decision(
        &self,
        request: &BrowserRequest,
        connected: &(dyn Fn() -> bool + Sync),
        offer: &BrowserApprovalOffer,
    ) -> BrowserResponse {
        let broker = &self.approvals;
        let vault = &self.state;
        let approval = &offer.approval;
        let id = approval.approval_id();
        let kind = approval.kind();
        let epoch = approval.epoch();
        let current = || {
            connected()
                && Instant::now() < offer.deadline
                && browser_pairing::decision_session_is_current(
                    vault,
                    epoch,
                    &request.request_id,
                    kind,
                )
        };
        let wanted =
            || current() && broker.is_bound(id, &request.request_id, approval.origin(), epoch);
        let mut prompt = self.browser_prompt(id, approval.event());
        let mut verified = false;
        loop {
            let needs_password = prompt.verify && self.presence.require(epoch).is_err();
            let reply = self.bridge.show(
                Request {
                    title: &prompt.title,
                    detail: prompt.detail.clone(),
                    origin: prompt.origin.clone(),
                    caution: prompt.caution.clone(),
                    choices: prompt.choices.clone(),
                    entry: prompt.entry.clone(),
                    extra: prompt.extra,
                    proof: needs_password,
                    ends: Some(offer.deadline),
                    decline: Some(if kind == ApprovalKind::Save {
                        "Discard"
                    } else {
                        "Not now"
                    }),
                    ..Default::default()
                },
                &wanted,
            );
            if !wanted() {
                break;
            }
            if let Reply::Answer(answer) = &reply {
                if needs_password
                    && let Err(reason) = self
                        .presence
                        .grant_with_password_in(vault, answer.proof.expose())
                {
                    prompt.caution = reason;
                    continue;
                }
                verified = self.presence.require(epoch).is_ok();
                if prompt.verify && !verified {
                    continue;
                }
            }
            let (approved, selected, never) = match reply {
                Reply::Unavailable => break,
                Reply::Declined => (false, None, false),
                Reply::Answer(answer) if answer.extra => (false, None, true),
                Reply::Answer(answer) => (
                    true,
                    if prompt.entry.is_some() {
                        Some(answer.text)
                    } else {
                        prompt.ids.get(answer.index).cloned().flatten()
                    },
                    false,
                ),
            };
            let typed = selected.clone().filter(|_| approved);
            let result = self.resolve_browser(approval, &current, approved, selected, never);
            match (result, prompt.entry.as_mut()) {
                (Ok(ApprovalAnswer::Waiting), entry) => {
                    prompt.caution.clear();
                    if let Some(entry) = entry {
                        entry.value = typed.unwrap_or_default();
                    }
                }
                (Err(reason), Some(entry)) if approved => {
                    prompt.caution = reason;
                    entry.value = typed.unwrap_or_default();
                }
                _ => break,
            }
        }
        let Ok(decision) = offer.receiver.try_recv() else {
            broker.revoke(id);
            use sesame_core::release_record::Outcome;
            let (outcome, reason) = if !connected() {
                (Outcome::ConnectionClosed, "staleRequest")
            } else if Instant::now() >= offer.deadline {
                (Outcome::TimedOut, "approvalTimeout")
            } else if vault.session_epoch() != epoch {
                (Outcome::VaultChanged, "staleRequest")
            } else {
                (Outcome::Withdrawn, "approvalUnavailable")
            };
            release_record::record(vault, approval.draft(outcome));
            return match kind {
                ApprovalKind::Save => {
                    BrowserResponse::save_unavailable(&request.request_id, reason)
                }
                ApprovalKind::Fill => BrowserResponse::unavailable(request, reason),
                ApprovalKind::Card => {
                    BrowserResponse::card_unavailable(&request.request_id, reason)
                }
                ApprovalKind::Identity => {
                    BrowserResponse::identity_unavailable(&request.request_id, reason)
                }
                ApprovalKind::Totp => {
                    BrowserResponse::totp_unavailable(&request.request_id, reason)
                }
                ApprovalKind::Change
                | ApprovalKind::Create
                | ApprovalKind::PasskeyCreate
                | ApprovalKind::PasskeyUse => {
                    BrowserResponse::operation_unavailable(request, reason)
                }
            };
        };
        replies::record_decision(vault, broker, id, kind, approval.origin(), &decision);
        match kind {
            ApprovalKind::Save => replies::complete_save_in_state(request, decision),
            ApprovalKind::Fill => {
                replies::complete_fill_in_state(vault, self, request, approval, decision, connected)
            }
            ApprovalKind::Card => {
                replies::complete_card_in_state(vault, self, request, approval, decision, connected)
            }
            ApprovalKind::Identity => replies::complete_identity_in_state(
                vault, self, request, approval, decision, connected,
            ),
            ApprovalKind::Totp => {
                replies::complete_totp_in_state(vault, self, request, approval, decision, connected)
            }
            ApprovalKind::Change => pending::complete_change_in_state(
                vault, self, request, approval, decision, connected,
            ),
            ApprovalKind::Create => pending::complete_create_in_state(
                vault, self, request, approval, decision, connected,
            ),
            ApprovalKind::PasskeyCreate | ApprovalKind::PasskeyUse => {
                passkeys::complete_passkey_in_state(
                    vault, self, request, approval, decision, verified, connected,
                )
            }
        }
    }
    fn resolve_browser(
        &self,
        approval: &BrowserApproval,
        current: &dyn Fn() -> bool,
        approved: bool,
        selected: Option<String>,
        never: bool,
    ) -> Result<ApprovalAnswer, String> {
        let broker = &self.approvals;
        let id = approval.approval_id();
        std::thread::scope(|scope| {
            let job = scope.spawn(|| match approval.event() {
                _ if never => fill::never_save_browser_site_in_state(broker, &self.state, self, id)
                    .map(|_| ApprovalAnswer::Declined),
                ApprovalEvent::Fill(_) => {
                    fill::resolve_browser_fill_in_state(broker, self, id, selected)
                }
                ApprovalEvent::Change(_) => {
                    fill::resolve_browser_change_in_state(broker, self, id, selected)
                }
                ApprovalEvent::Create(_) => {
                    fill::resolve_browser_create_in_state(broker, self, id, approved, selected)
                }
                ApprovalEvent::Passkey(_) => fill::resolve_browser_passkey_in_state(
                    broker,
                    self,
                    approval.kind(),
                    id,
                    selected,
                ),
                ApprovalEvent::Save(_) => fill::resolve_browser_save_in_state(
                    broker,
                    &self.state,
                    self,
                    id,
                    approved,
                    selected,
                )
                .map(|saved| saved.answer),
                ApprovalEvent::Card(_) => {
                    fill::resolve_browser_card_fill_in_state(broker, self, id, selected)
                }
                ApprovalEvent::Identity(_) => {
                    fill::resolve_browser_identity_fill_in_state(broker, self, id, selected)
                }
                ApprovalEvent::Totp(_) => {
                    fill::resolve_browser_totp_fill_in_state(broker, self, id, selected)
                }
            });
            while !job.is_finished() {
                if !current() {
                    broker.revoke(id);
                    break;
                }
                std::thread::sleep(Duration::from_millis(40));
            }
            job.join()
                .unwrap_or_else(|_| Err("Sesame could not finish this request.".into()))
        })
    }
}
