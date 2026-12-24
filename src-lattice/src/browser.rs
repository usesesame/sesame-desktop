use crate::{browser_pipe::PipePeer, host::HostCore};
use sesame_app::application::{
    DesktopEffects,
    browser_fill::{self as fill, ApprovalKind},
    browser_fill_broker::ApprovalEvent,
    browser_pairing,
    browser_replies::{self as replies, BrowserApprovalOffer, BrowserReply},
    pending_changes as pending, release_record,
};
use sesame_app::browser_protocol::{BrowserRequest, BrowserResponse};
use sesame_native_ui::approval::Event;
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
                let response = self.dispatch_browser(&mut request, peer, epoch);
                if self.state.session_epoch() != epoch
                    || matches!(
                        request.message_type.as_str(),
                        "change" | "create" | "pending" | "save"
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

    fn dispatch_browser(
        &self,
        request: &mut BrowserRequest,
        peer: &PipePeer,
        epoch: u64,
    ) -> BrowserResponse {
        let vault = &self.state;
        let broker = &self.approvals;
        if replies::request_needs_unlocked_vault(request)
            && !replies::vault_is_unlocked(vault)
            && let Some(hostname) = replies::unlock_wait_hostname(request)
        {
            let Some(waiter) = broker.begin_unlock_wait(hostname) else {
                return replies::unlock_wait_busy_response(request);
            };
            if broker.note_activation(Instant::now()) {
                self.bridge.send(Event::Activate);
            }
            let outcome = replies::wait_for_unlock(
                vault,
                Instant::now() + replies::UNLOCK_WAIT,
                &Instant::now,
                &|| peer.is_connected(),
                &std::thread::sleep,
            );
            broker.end_unlock_wait(waiter);
            if let Some(response) = replies::unlock_wait_response(vault, request, outcome) {
                return response;
            }
        }
        if vault.session_epoch() != epoch || !peer.is_connected() {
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
            "pending" => return pending::pending_response_at_epoch(vault, request, epoch),
            _ => return BrowserResponse::error_for(request, "Unsupported browser request."),
        };
        match reply {
            BrowserReply::Response(response) => *response,
            BrowserReply::Approval(offer) => {
                let reply = self.browser_decision(request, peer, &offer);
                self.activity_changed();
                reply
            }
        }
    }

    fn browser_decision(
        &self,
        request: &BrowserRequest,
        peer: &PipePeer,
        offer: &BrowserApprovalOffer,
    ) -> BrowserResponse {
        let broker = &self.approvals;
        let vault = &self.state;
        let approval = &offer.approval;
        let id = approval.approval_id();
        let kind = approval.kind();
        let epoch = approval.epoch();
        let current = || {
            peer.is_connected()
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
        let logins = |rows: &[fill::BrowserFillCandidate]| {
            rows.iter()
                .map(|r| {
                    (
                        format!("{} · {} · {}", r.title, r.username, r.saved_origin),
                        Some(r.id.clone()),
                    )
                })
                .collect::<Vec<_>>()
        };
        let (heading, detail, choices) = match approval.event() {
            ApprovalEvent::Fill(e) => ("Fill a login", e.origin.clone(), logins(&e.candidates)),
            ApprovalEvent::Change(e) => {
                ("Change a password", e.origin.clone(), logins(&e.candidates))
            }
            ApprovalEvent::Create(e) => {
                let mut options = vec![("Create without a username".to_string(), None)];
                if e.allow_username {
                    options.extend(
                        e.suggestions
                            .iter()
                            .map(|name| (format!("Use {name}"), Some(name.clone()))),
                    );
                }
                ("Create a login", e.origin.clone(), options)
            }
            ApprovalEvent::Save(e) => (
                "Save a login",
                format!("{} · {}", e.origin, e.username),
                if e.kind == "new" {
                    vec![("Save new login".to_string(), None)]
                } else {
                    logins(&e.candidates)
                },
            ),
            ApprovalEvent::Card(e) => (
                "Fill card details",
                format!("{} · {}", e.origin, e.requested_fields.join(", ")),
                e.candidates
                    .iter()
                    .map(|c| {
                        (
                            format!("{} · {}", c.title(), c.last_four),
                            Some(c.id.clone()),
                        )
                    })
                    .collect(),
            ),
            ApprovalEvent::Identity(e) => (
                "Fill identity details",
                format!("{} · {}", e.origin, e.requested_fields.join(", ")),
                e.candidates
                    .iter()
                    .map(|c| (c.label.clone(), Some(c.id.clone())))
                    .collect(),
            ),
            ApprovalEvent::Totp(e) => (
                "Fill a one-time code",
                e.origin.clone(),
                e.candidates
                    .iter()
                    .map(|c| {
                        (
                            format!("{} · {} · {}", c.title, c.username, c.saved_origin),
                            Some(c.id.clone()),
                        )
                    })
                    .collect(),
            ),
        };
        let answer = self.bridge.ask(
            heading,
            detail,
            choices.iter().map(|r| r.0.clone()).collect(),
            false,
            &wanted,
        );
        let row = answer.and_then(|a| choices.get(a.index));
        let selected = row.and_then(|v| v.1.clone());
        let approved = row.is_some();
        if wanted() {
            std::thread::scope(|scope| {
                let job = scope.spawn(|| match approval.event() {
                    ApprovalEvent::Fill(_) => {
                        fill::resolve_browser_fill_in_state(broker, self, id, selected).map(|_| ())
                    }
                    ApprovalEvent::Change(_) => {
                        fill::resolve_browser_change_in_state(broker, self, id, selected)
                            .map(|_| ())
                    }
                    ApprovalEvent::Create(_) => {
                        fill::resolve_browser_create_in_state(broker, self, id, approved, selected)
                            .map(|_| ())
                    }
                    ApprovalEvent::Save(_) => fill::resolve_browser_save_in_state(
                        broker, vault, self, id, approved, selected,
                    )
                    .map(|_| ()),
                    ApprovalEvent::Card(_) => {
                        fill::resolve_browser_card_fill_in_state(broker, self, id, selected)
                            .map(|_| ())
                    }
                    ApprovalEvent::Identity(_) => {
                        fill::resolve_browser_identity_fill_in_state(broker, self, id, selected)
                            .map(|_| ())
                    }
                    ApprovalEvent::Totp(_) => {
                        fill::resolve_browser_totp_fill_in_state(broker, self, id, selected)
                            .map(|_| ())
                    }
                });
                while !job.is_finished() {
                    if !current() {
                        broker.revoke(id);
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(40));
                }
                let _ = job.join();
            });
        }
        let Ok(decision) = offer.receiver.try_recv() else {
            broker.revoke(id);
            use sesame_core::release_record::Outcome;
            let outcome = if !peer.is_connected() {
                Outcome::ConnectionClosed
            } else if Instant::now() >= offer.deadline {
                Outcome::TimedOut
            } else if vault.session_epoch() != epoch {
                Outcome::VaultChanged
            } else {
                Outcome::Withdrawn
            };
            release_record::record(vault, approval.draft(outcome));
            let reason = "approvalUnavailable";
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
                ApprovalKind::Change | ApprovalKind::Create => {
                    BrowserResponse::operation_unavailable(request, reason)
                }
            };
        };
        replies::record_decision(vault, broker, id, kind, approval.origin(), &decision);
        let connected = || peer.is_connected();
        match kind {
            ApprovalKind::Save => replies::complete_save_in_state(request, decision),
            ApprovalKind::Fill => replies::complete_fill_in_state(
                vault, self, request, approval, decision, &connected,
            ),
            ApprovalKind::Card => replies::complete_card_in_state(
                vault, self, request, approval, decision, &connected,
            ),
            ApprovalKind::Identity => replies::complete_identity_in_state(
                vault, self, request, approval, decision, &connected,
            ),
            ApprovalKind::Totp => replies::complete_totp_in_state(
                vault, self, request, approval, decision, &connected,
            ),
            ApprovalKind::Change => pending::complete_change_in_state(
                vault, self, request, approval, decision, &connected,
            ),
            ApprovalKind::Create => pending::complete_create_in_state(
                vault, self, request, approval, decision, &connected,
            ),
        }
    }
}
