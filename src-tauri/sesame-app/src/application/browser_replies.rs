use std::{
    collections::HashSet,
    sync::mpsc::Receiver,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use unicode_security::mixed_script::AugmentedScriptSet;

use crate::application::DesktopEffects;
use crate::browser_protocol::{
    capabilities_carries_locked, fill_carries_lookalike, fill_carries_match_kind,
    fill_carries_site_match, parse_card_fields, parse_identity_fields, BrowserRequest,
    BrowserResponse, IdentityFillFields, MAX_CREDENTIAL_FIELD_BYTES, MAX_LOOKALIKE_HOST_CHARS,
};
use crate::vault::release_record::{MatchKind, Outcome, ReleaseDraft};
use crate::vault::snapshot::{current_totp, totp_from_value};
use crate::vault::{Identity, TaggedItem, UnlockedVault, VaultEntry, VaultState};

use super::browser_fill::{
    bounded_display, card_candidate, card_supports_fields, login_match, never_saves,
    registrable_domain, selected_card_fields, ApprovalDecision, ApprovalKind,
    BrowserCardRequestEvent, BrowserFillCandidate, BrowserFillRequestEvent,
    BrowserIdentityRequestEvent, BrowserSaveRequestEvent, BrowserTotpRequestEvent,
    IdentityFillCandidate, NormalizedOrigin, OriginMatchKind, SaveKind, TotpFillCandidate,
};
use super::browser_fill_broker::{
    ApprovalEvent, ApprovalRequest, BrowserFillState, APPROVAL_TIMEOUT,
};
use super::release_record::{browser_draft, record, record_in};

pub(super) const MAX_MATCHING_CANDIDATES: usize = 32;

pub struct BrowserApproval {
    approval_id: String,
    origin: NormalizedOrigin,
    epoch: u64,
    kind: ApprovalKind,
    event: ApprovalEvent,
    requested_fields: Vec<String>,
}

pub(super) enum RegisterError {
    Begin(&'static str),
    Publish,
}

pub(super) fn register_approval(
    fill_state: &BrowserFillState,
    request_id: &str,
    origin: NormalizedOrigin,
    epoch: u64,
    kind: ApprovalKind,
    request: ApprovalRequest,
    event: impl FnOnce(&str) -> ApprovalEvent,
) -> Result<BrowserApprovalOffer, RegisterError> {
    let begun = fill_state.begin(request_id, origin.clone(), epoch, request);
    let (approval_id, deadline, receiver) = begun.map_err(RegisterError::Begin)?;
    let event = event(&approval_id);
    if fill_state.publish(&approval_id, event.clone()).is_err() {
        fill_state.revoke(&approval_id);
        return Err(RegisterError::Publish);
    }
    Ok(BrowserApprovalOffer {
        approval: BrowserApproval {
            approval_id,
            origin,
            epoch,
            kind,
            event,
            requested_fields: Vec::new(),
        },
        deadline,
        receiver,
    })
}

impl BrowserApproval {
    pub fn approval_id(&self) -> &str {
        &self.approval_id
    }

    pub fn origin(&self) -> &NormalizedOrigin {
        &self.origin
    }

    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    pub fn kind(&self) -> ApprovalKind {
        self.kind
    }

    pub fn event(&self) -> &ApprovalEvent {
        &self.event
    }

    pub fn draft(&self, outcome: Outcome) -> ReleaseDraft {
        browser_draft(self.kind, outcome, &self.origin.hostname)
    }
}

pub(super) fn refused(
    vault: &VaultState,
    kind: ApprovalKind,
    origin: &NormalizedOrigin,
    outcome: Outcome,
) {
    record(vault, browser_draft(kind, outcome, &origin.hostname));
}

pub(super) fn begin_refusal(reason: &str) -> Outcome {
    if reason == "staleRequest" {
        Outcome::Replayed
    } else {
        Outcome::Busy
    }
}

pub fn record_decision(
    vault: &VaultState,
    fill_state: &BrowserFillState,
    approval_id: &str,
    kind: ApprovalKind,
    origin: &NormalizedOrigin,
    decision: &ApprovalDecision,
) {
    let outcome = match decision {
        ApprovalDecision::Selected(_) => return,
        ApprovalDecision::Saved if kind == ApprovalKind::Save => return,
        ApprovalDecision::Create(_) if kind == ApprovalKind::Create => return,
        ApprovalDecision::Saved
        | ApprovalDecision::Create(_)
        | ApprovalDecision::InvalidSelection => Outcome::Mismatch,
        ApprovalDecision::Denied => fill_state
            .take_marked_outcome(approval_id)
            .unwrap_or(Outcome::Denied),
    };
    record(vault, browser_draft(kind, outcome, &origin.hostname));
}

pub(super) fn note(vault: &VaultState, session: Option<&UnlockedVault>, draft: ReleaseDraft) {
    record_in(vault, session, draft);
}

pub struct BrowserApprovalOffer {
    pub approval: BrowserApproval,
    pub deadline: Instant,
    pub receiver: Receiver<ApprovalDecision>,
}

pub enum BrowserReply {
    Response(Box<BrowserResponse>),
    Approval(Box<BrowserApprovalOffer>),
}

impl From<BrowserResponse> for BrowserReply {
    fn from(response: BrowserResponse) -> Self {
        Self::Response(Box::new(response))
    }
}

impl From<BrowserApprovalOffer> for BrowserReply {
    fn from(offer: BrowserApprovalOffer) -> Self {
        Self::Approval(Box::new(offer))
    }
}

pub struct ActivationReply {
    pub response: BrowserResponse,
    pub show_window: bool,
}

pub const UNLOCK_WAIT: Duration = Duration::from_secs(60);
const UNLOCK_POLL: Duration = Duration::from_millis(200);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnlockWait {
    Unlocked,
    TimedOut,
    Disconnected,
}

pub fn vault_is_unlocked(vault: &VaultState) -> bool {
    vault
        .session
        .lock()
        .map(|session| session.is_some())
        .unwrap_or(false)
}

pub fn request_needs_unlocked_vault(request: &BrowserRequest) -> bool {
    matches!(
        request.message_type.as_str(),
        "fill"
            | "save"
            | "identity"
            | "card"
            | "totp"
            | "change"
            | "create"
            | "passkey-create"
            | "passkey-use"
    ) || (request.message_type == "pending" && request.action.as_deref() == Some("accepted"))
}

pub fn unlock_wait_hostname(request: &BrowserRequest) -> Option<String> {
    request
        .origin
        .as_deref()
        .and_then(NormalizedOrigin::from_request)
        .map(|origin| origin.hostname)
}

pub fn wait_for_unlock(
    vault: &VaultState,
    deadline: Instant,
    now: &dyn Fn() -> Instant,
    peer_connected: &dyn Fn() -> bool,
    sleep: &dyn Fn(Duration),
) -> UnlockWait {
    loop {
        if vault_is_unlocked(vault) {
            return UnlockWait::Unlocked;
        }
        if !peer_connected() {
            return UnlockWait::Disconnected;
        }
        let current = now();
        if current >= deadline {
            return UnlockWait::TimedOut;
        }
        sleep(UNLOCK_POLL.min(deadline.saturating_duration_since(current)));
    }
}

pub(super) fn begin_lookup<'a>(
    vault: &VaultState,
    fill_state: &'a BrowserFillState,
    request: &BrowserRequest,
    kind: ApprovalKind,
    origin: &NormalizedOrigin,
) -> Option<std::sync::MutexGuard<'a, ()>> {
    fill_state
        .begin_lookup(&request.request_id)
        .inspect_err(|outcome| refused(vault, kind, origin, *outcome))
        .ok()
}

pub(super) fn unavailable_for_request(
    request: &BrowserRequest,
    reason: &'static str,
) -> BrowserResponse {
    match request.message_type.as_str() {
        "save" => BrowserResponse::save_unavailable(&request.request_id, reason),
        "identity" => BrowserResponse::identity_unavailable(&request.request_id, reason),
        "card" => BrowserResponse::card_unavailable(&request.request_id, reason),
        "totp" => BrowserResponse::totp_unavailable(&request.request_id, reason),
        "change" | "create" | "pending" | "passkey-create" | "passkey-use" => {
            BrowserResponse::operation_unavailable(request, reason)
        }
        _ => BrowserResponse::unavailable(request, reason),
    }
}

fn unlock_wait_kind(request: &BrowserRequest) -> Option<ApprovalKind> {
    match request.message_type.as_str() {
        "fill" => Some(ApprovalKind::Fill),
        "save" => Some(ApprovalKind::Save),
        "identity" => Some(ApprovalKind::Identity),
        "card" => Some(ApprovalKind::Card),
        "totp" => Some(ApprovalKind::Totp),
        "change" => Some(ApprovalKind::Change),
        "create" => Some(ApprovalKind::Create),
        "passkey-create" => Some(ApprovalKind::PasskeyCreate),
        "passkey-use" => Some(ApprovalKind::PasskeyUse),
        _ => None,
    }
}

pub fn unlock_wait_response(
    vault: &VaultState,
    request: &BrowserRequest,
    outcome: UnlockWait,
) -> Option<BrowserResponse> {
    match outcome {
        UnlockWait::Unlocked => None,
        UnlockWait::Disconnected => Some(unavailable_for_request(request, "staleRequest")),
        UnlockWait::TimedOut => {
            if let (Some(kind), Some(hostname)) =
                (unlock_wait_kind(request), unlock_wait_hostname(request))
            {
                vault
                    .release_record
                    .append_locked(browser_draft(kind, Outcome::Locked, &hostname));
            }
            Some(unavailable_for_request(request, "locked"))
        }
    }
}

pub fn unlock_wait_busy_response(request: &BrowserRequest) -> BrowserResponse {
    unavailable_for_request(request, "approvalUnavailable")
}

pub fn capabilities_response(vault: &VaultState, request: &BrowserRequest) -> BrowserResponse {
    if capabilities_carries_locked(request.version) {
        BrowserResponse::capabilities_for(request, true, Some(!vault_is_unlocked(vault)))
    } else {
        BrowserResponse::capabilities(&request.request_id, true)
    }
}

pub fn activation_response_in_state(
    fill_state: &BrowserFillState,
    request: &BrowserRequest,
    now: Instant,
) -> ActivationReply {
    if !fill_state.note_activation(now) {
        return ActivationReply {
            response: BrowserResponse::activated(&request.request_id, false),
            show_window: false,
        };
    }
    ActivationReply {
        response: BrowserResponse::activated(&request.request_id, true),
        show_window: true,
    }
}

pub fn fill_response_in_state(
    vault: &VaultState,
    fill_state: &BrowserFillState,
    effects: &dyn DesktopEffects,
    request: &BrowserRequest,
) -> BrowserReply {
    fill_response_at_epoch(vault, fill_state, effects, request, vault.session_epoch())
}

pub fn fill_response_at_epoch(
    vault: &VaultState,
    fill_state: &BrowserFillState,
    effects: &dyn DesktopEffects,
    request: &BrowserRequest,
    expected_epoch: u64,
) -> BrowserReply {
    effects.record_browser_host_registration("fill_requested");
    let Some(origin) = request
        .origin
        .as_deref()
        .and_then(NormalizedOrigin::from_request)
    else {
        return BrowserResponse::unavailable(request, "staleRequest").into();
    };
    let Some(_lookup) = begin_lookup(vault, fill_state, request, ApprovalKind::Fill, &origin)
    else {
        return unavailable_for_request(request, "approvalUnavailable").into();
    };
    let (epoch, candidates, lookalike) = {
        let session = match vault.session.lock() {
            Ok(session) => session,
            Err(_) => {
                return BrowserResponse::unavailable(request, "approvalUnavailable").into();
            }
        };
        if vault.session_epoch() != expected_epoch {
            return unavailable_for_request(request, "staleRequest").into();
        }
        let Some(session) = session.as_ref() else {
            effects.record_browser_host_registration("fill_locked");
            vault.release_record.append_locked(browser_draft(
                ApprovalKind::Fill,
                Outcome::Locked,
                &origin.hostname,
            ));
            return BrowserResponse::unavailable(request, "locked").into();
        };
        let payload = match session.open_payload() {
            Ok(payload) => payload,
            Err(_) => {
                return BrowserResponse::unavailable(request, "approvalUnavailable").into();
            }
        };
        let candidates = matching_entries(
            &payload.entries,
            &origin,
            fill_carries_site_match(request.version),
        );
        let only_site_candidates = candidates
            .iter()
            .all(|candidate| candidate.match_kind == OriginMatchKind::Site.as_str());
        let lookalike = if only_site_candidates && fill_carries_lookalike(request.version) {
            lookalike_host(&payload.entries, &origin)
        } else {
            None
        };
        (vault.session_epoch(), candidates, lookalike)
    };
    if let Some(lookalike) = lookalike {
        record(
            vault,
            browser_draft(ApprovalKind::Fill, Outcome::Lookalike, &origin.hostname)
                .similar_to(&lookalike),
        );
        return BrowserResponse::lookalike_unavailable(request, lookalike).into();
    }
    if candidates.is_empty() {
        effects.record_browser_host_registration("fill_no_match");
        refused(vault, ApprovalKind::Fill, &origin, Outcome::NoMatch);
        return BrowserResponse::unavailable(request, "noMatch").into();
    }
    if candidates.len() > MAX_MATCHING_CANDIDATES {
        refused(vault, ApprovalKind::Fill, &origin, Outcome::NoMatch);
        return BrowserResponse::unavailable(request, "noMatch").into();
    }

    let candidate_ids: HashSet<String> = candidates
        .iter()
        .map(|candidate| candidate.id.clone())
        .collect();
    let (approval_id, deadline, receiver) = match fill_state.begin(
        &request.request_id,
        origin.clone(),
        epoch,
        ApprovalRequest::Fill { candidate_ids },
    ) {
        Ok(value) => value,
        Err(reason) => {
            refused(vault, ApprovalKind::Fill, &origin, begin_refusal(reason));
            return BrowserResponse::unavailable(request, reason).into();
        }
    };

    let event = BrowserFillRequestEvent {
        approval_id: approval_id.clone(),
        origin: origin.canonical(),
        hostname: origin.hostname.clone(),
        candidates,
        expires_in_seconds: APPROVAL_TIMEOUT.as_secs(),
        expires_at_unix_ms: approval_expires_at_unix_ms(),
    };
    if fill_state
        .publish(&approval_id, ApprovalEvent::Fill(event.clone()))
        .is_err()
    {
        fill_state.revoke(&approval_id);
        return BrowserResponse::unavailable(request, "approvalUnavailable").into();
    }
    BrowserApprovalOffer {
        approval: BrowserApproval {
            approval_id,
            origin,
            epoch,
            kind: ApprovalKind::Fill,
            event: ApprovalEvent::Fill(event),
            requested_fields: Vec::new(),
        },
        deadline,
        receiver,
    }
    .into()
}

pub fn complete_fill_in_state(
    vault: &VaultState,
    effects: &dyn DesktopEffects,
    request: &BrowserRequest,
    approval: &BrowserApproval,
    decision: ApprovalDecision,
    peer_connected: &dyn Fn() -> bool,
) -> BrowserResponse {
    let login_id = match decision {
        ApprovalDecision::Selected(login_id) => login_id,
        ApprovalDecision::Denied => {
            return BrowserResponse::unavailable(request, "approvalDeclined")
        }
        ApprovalDecision::InvalidSelection
        | ApprovalDecision::Saved
        | ApprovalDecision::Create(_) => {
            return BrowserResponse::unavailable(request, "invalidSelection")
        }
    };
    if !peer_connected() {
        record(
            vault,
            approval
                .draft(Outcome::ConnectionClosed)
                .item(&login_id, "login"),
        );
        effects.emit_browser_approval_cancelled(
            ApprovalKind::Fill,
            &approval.approval_id,
            "connectionClosed",
        );
        return BrowserResponse::unavailable(request, "staleRequest");
    }

    // Bindings rechecked after approval under the vault lock; no credential is copied before this.
    let session = match vault.session.lock() {
        Ok(session) => session,
        Err(_) => return BrowserResponse::unavailable(request, "approvalUnavailable"),
    };
    if vault.session_epoch() != approval.epoch {
        note(
            vault,
            session.as_ref(),
            approval
                .draft(Outcome::VaultChanged)
                .item(&login_id, "login"),
        );
        effects.emit_browser_approval_cancelled(
            ApprovalKind::Fill,
            &approval.approval_id,
            "vaultChanged",
        );
        return BrowserResponse::unavailable(request, "staleRequest");
    }
    let Some(session) = session.as_ref() else {
        note(
            vault,
            None,
            approval
                .draft(Outcome::VaultChanged)
                .item(&login_id, "login"),
        );
        effects.emit_browser_approval_cancelled(
            ApprovalKind::Fill,
            &approval.approval_id,
            "vaultChanged",
        );
        return BrowserResponse::unavailable(request, "locked");
    };
    let Ok(item) = session.open_item(&login_id) else {
        note(
            vault,
            Some(session),
            approval
                .draft(Outcome::VaultChanged)
                .item(&login_id, "login"),
        );
        effects.emit_browser_approval_cancelled(
            ApprovalKind::Fill,
            &approval.approval_id,
            "vaultChanged",
        );
        return BrowserResponse::unavailable(request, "staleRequest");
    };
    let TaggedItem::Login(entry) = &*item else {
        note(
            vault,
            Some(session),
            approval
                .draft(Outcome::VaultChanged)
                .item(&login_id, "login"),
        );
        effects.emit_browser_approval_cancelled(
            ApprovalKind::Fill,
            &approval.approval_id,
            "vaultChanged",
        );
        return BrowserResponse::unavailable(request, "staleRequest");
    };
    let Some((match_kind, _)) = login_match(
        entry,
        &approval.origin,
        fill_carries_site_match(request.version),
    ) else {
        note(
            vault,
            Some(session),
            approval
                .draft(Outcome::VaultChanged)
                .item(&login_id, "login"),
        );
        effects.emit_browser_approval_cancelled(
            ApprovalKind::Fill,
            &approval.approval_id,
            "vaultChanged",
        );
        return BrowserResponse::unavailable(request, "staleRequest");
    };
    if !credential_fields_valid(entry) {
        note(
            vault,
            Some(session),
            approval
                .draft(Outcome::VaultChanged)
                .item(&login_id, "login"),
        );
        effects.emit_browser_approval_cancelled(
            ApprovalKind::Fill,
            &approval.approval_id,
            "vaultChanged",
        );
        return BrowserResponse::unavailable(request, "staleRequest");
    }
    note(
        vault,
        Some(session),
        approval
            .draft(Outcome::Released)
            .item(&login_id, "login")
            .fields(["username", "password"])
            .match_kind(MatchKind::parse(match_kind.as_str())),
    );
    if fill_carries_match_kind(request.version) {
        BrowserResponse::fill_with_match_kind(
            request,
            identity_value(entry),
            entry.password.clone(),
            match_kind.as_str(),
        )
    } else {
        BrowserResponse::fill_for(request, identity_value(entry), entry.password.clone())
    }
}

fn identity_value(entry: &VaultEntry) -> String {
    if entry.username.is_empty() {
        entry.email.clone()
    } else {
        entry.username.clone()
    }
}

pub fn save_response_in_state(
    vault: &VaultState,
    fill_state: &BrowserFillState,
    effects: &dyn DesktopEffects,
    request: &mut BrowserRequest,
) -> BrowserReply {
    save_response_at_epoch(vault, fill_state, effects, request, vault.session_epoch())
}

pub fn save_response_at_epoch(
    vault: &VaultState,
    fill_state: &BrowserFillState,
    effects: &dyn DesktopEffects,
    request: &mut BrowserRequest,
    expected_epoch: u64,
) -> BrowserReply {
    effects.record_browser_host_registration("save_requested");
    let Some(origin) = request
        .origin
        .as_deref()
        .and_then(NormalizedOrigin::from_request)
    else {
        return BrowserResponse::save_unavailable(&request.request_id, "staleRequest").into();
    };
    if !request
        .title
        .as_deref()
        .is_none_or(crate::browser_protocol::valid_save_title)
    {
        return BrowserResponse::save_unavailable(&request.request_id, "staleRequest").into();
    }
    let Some(kind) = request.kind.as_deref().and_then(SaveKind::parse) else {
        return BrowserResponse::save_unavailable(&request.request_id, "staleRequest").into();
    };

    let Some(_lookup) = begin_lookup(vault, fill_state, request, ApprovalKind::Save, &origin)
    else {
        return unavailable_for_request(request, "approvalUnavailable").into();
    };
    let (epoch, candidates) = {
        let session = match vault.session.lock() {
            Ok(session) => session,
            Err(_) => {
                return BrowserResponse::save_unavailable(
                    &request.request_id,
                    "approvalUnavailable",
                )
                .into()
            }
        };
        if vault.session_epoch() != expected_epoch {
            return BrowserResponse::save_unavailable(&request.request_id, "staleRequest").into();
        }
        let Some(session) = session.as_ref() else {
            effects.record_browser_host_registration("save_locked");
            vault.release_record.append_locked(browser_draft(
                ApprovalKind::Save,
                Outcome::Locked,
                &origin.hostname,
            ));
            return BrowserResponse::save_unavailable(&request.request_id, "locked").into();
        };
        // `update` candidates come from the vault, never from the extension.
        let payload = match session.open_payload() {
            Ok(payload) => payload,
            Err(_) => {
                return BrowserResponse::save_unavailable(
                    &request.request_id,
                    "approvalUnavailable",
                )
                .into()
            }
        };
        if never_saves(&payload.never_save_sites, &origin) {
            effects.record_browser_host_registration("save_never_site");
            record_in(
                vault,
                Some(session),
                browser_draft(ApprovalKind::Save, Outcome::NeverSave, &origin.hostname),
            );
            return BrowserResponse::save_unavailable(&request.request_id, "approvalDeclined")
                .into();
        }
        let candidates = match kind {
            SaveKind::New => Vec::new(),
            SaveKind::Update => matching_entries(&payload.entries, &origin, true),
        };
        (vault.session_epoch(), candidates)
    };
    if kind == SaveKind::Update && candidates.is_empty() {
        effects.record_browser_host_registration("save_update_no_match");
        refused(vault, ApprovalKind::Save, &origin, Outcome::NoMatch);
        return BrowserResponse::save_unavailable(&request.request_id, "noMatch").into();
    }
    if candidates.len() > MAX_MATCHING_CANDIDATES {
        refused(vault, ApprovalKind::Save, &origin, Outcome::NoMatch);
        return BrowserResponse::save_unavailable(&request.request_id, "noMatch").into();
    }

    // Bound to the vault's own input limits so an approved save cannot fail validation later.
    let title = bounded_display(
        request
            .title
            .take()
            .unwrap_or_else(|| origin.hostname.clone())
            .trim(),
        160,
    );
    let username = bounded_display(request.username.take().unwrap_or_default().trim(), 2048);
    let password = zeroize::Zeroizing::new(request.password.take().unwrap_or_default());

    let (approval_id, deadline, receiver) = match fill_state.begin(
        &request.request_id,
        origin.clone(),
        epoch,
        ApprovalRequest::Save {
            kind,
            title: title.clone(),
            username: username.clone(),
            password,
            candidates: candidates.clone(),
        },
    ) {
        Ok(value) => value,
        Err(reason) => {
            refused(vault, ApprovalKind::Save, &origin, begin_refusal(reason));
            return BrowserResponse::save_unavailable(&request.request_id, reason).into();
        }
    };

    let event = BrowserSaveRequestEvent {
        approval_id: approval_id.clone(),
        origin: origin.canonical(),
        hostname: origin.hostname.clone(),
        kind: kind.as_str(),
        title,
        username,
        candidates,
        expires_in_seconds: APPROVAL_TIMEOUT.as_secs(),
        expires_at_unix_ms: approval_expires_at_unix_ms(),
    };
    if fill_state
        .publish(&approval_id, ApprovalEvent::Save(event.clone()))
        .is_err()
    {
        fill_state.revoke(&approval_id);
        return BrowserResponse::save_unavailable(&request.request_id, "approvalUnavailable")
            .into();
    }
    BrowserApprovalOffer {
        approval: BrowserApproval {
            approval_id,
            origin,
            epoch,
            kind: ApprovalKind::Save,
            event: ApprovalEvent::Save(event),
            requested_fields: Vec::new(),
        },
        deadline,
        receiver,
    }
    .into()
}

pub fn complete_save_in_state(
    request: &BrowserRequest,
    decision: ApprovalDecision,
) -> BrowserResponse {
    match decision {
        ApprovalDecision::Saved => BrowserResponse::saved(&request.request_id),
        ApprovalDecision::Denied => {
            BrowserResponse::save_unavailable(&request.request_id, "approvalDeclined")
        }
        _ => BrowserResponse::save_unavailable(&request.request_id, "invalidSelection"),
    }
}

pub fn card_response_in_state(
    vault: &VaultState,
    fill_state: &BrowserFillState,
    effects: &dyn DesktopEffects,
    request: &BrowserRequest,
) -> BrowserReply {
    card_response_at_epoch(vault, fill_state, effects, request, vault.session_epoch())
}

pub fn card_response_at_epoch(
    vault: &VaultState,
    fill_state: &BrowserFillState,
    effects: &dyn DesktopEffects,
    request: &BrowserRequest,
    expected_epoch: u64,
) -> BrowserReply {
    effects.record_browser_host_registration("card_requested");
    let Some(origin) = request
        .origin
        .as_deref()
        .and_then(NormalizedOrigin::from_request)
    else {
        return BrowserResponse::card_unavailable(&request.request_id, "staleRequest").into();
    };
    let Some(requested_fields) = request.fields.as_deref().and_then(parse_card_fields) else {
        return BrowserResponse::card_unavailable(&request.request_id, "staleRequest").into();
    };
    let Some(_lookup) = begin_lookup(vault, fill_state, request, ApprovalKind::Card, &origin)
    else {
        return unavailable_for_request(request, "approvalUnavailable").into();
    };
    let (epoch, candidates) = {
        let session = match vault.session.lock() {
            Ok(session) => session,
            Err(_) => {
                return BrowserResponse::card_unavailable(
                    &request.request_id,
                    "approvalUnavailable",
                )
                .into()
            }
        };
        if vault.session_epoch() != expected_epoch {
            return unavailable_for_request(request, "staleRequest").into();
        }
        let Some(session) = session.as_ref() else {
            effects.record_browser_host_registration("card_locked");
            vault.release_record.append_locked(browser_draft(
                ApprovalKind::Card,
                Outcome::Locked,
                &origin.hostname,
            ));
            return BrowserResponse::card_unavailable(&request.request_id, "locked").into();
        };
        let payload = match session.open_payload() {
            Ok(payload) => payload,
            Err(_) => {
                return BrowserResponse::card_unavailable(
                    &request.request_id,
                    "approvalUnavailable",
                )
                .into()
            }
        };
        let candidates = payload
            .cards
            .iter()
            .filter(|card| card_supports_fields(card, &requested_fields))
            .take(MAX_MATCHING_CANDIDATES)
            .map(card_candidate)
            .collect::<Vec<_>>();
        (vault.session_epoch(), candidates)
    };
    if candidates.is_empty() {
        effects.record_browser_host_registration("card_no_match");
        refused(vault, ApprovalKind::Card, &origin, Outcome::NoMatch);
        return BrowserResponse::card_unavailable(&request.request_id, "noMatch").into();
    }
    let candidate_ids = candidates
        .iter()
        .map(|candidate| candidate.id.clone())
        .collect();
    let (approval_id, deadline, receiver) = match fill_state.begin(
        &request.request_id,
        origin.clone(),
        epoch,
        ApprovalRequest::Card { candidate_ids },
    ) {
        Ok(value) => value,
        Err(reason) => {
            refused(vault, ApprovalKind::Card, &origin, begin_refusal(reason));
            return BrowserResponse::card_unavailable(&request.request_id, reason).into();
        }
    };
    let event = BrowserCardRequestEvent {
        approval_id: approval_id.clone(),
        origin: origin.canonical(),
        hostname: origin.hostname.clone(),
        requested_fields: requested_fields.clone(),
        candidates,
        expires_in_seconds: APPROVAL_TIMEOUT.as_secs(),
        expires_at_unix_ms: approval_expires_at_unix_ms(),
    };
    if fill_state
        .publish(&approval_id, ApprovalEvent::Card(event.clone()))
        .is_err()
    {
        fill_state.revoke(&approval_id);
        return BrowserResponse::card_unavailable(&request.request_id, "approvalUnavailable")
            .into();
    }
    BrowserApprovalOffer {
        approval: BrowserApproval {
            approval_id,
            origin,
            epoch,
            kind: ApprovalKind::Card,
            event: ApprovalEvent::Card(event),
            requested_fields,
        },
        deadline,
        receiver,
    }
    .into()
}

pub fn complete_card_in_state(
    vault: &VaultState,
    effects: &dyn DesktopEffects,
    request: &BrowserRequest,
    approval: &BrowserApproval,
    decision: ApprovalDecision,
    peer_connected: &dyn Fn() -> bool,
) -> BrowserResponse {
    let requested_fields = &approval.requested_fields;
    let card_id = match decision {
        ApprovalDecision::Selected(card_id) => card_id,
        ApprovalDecision::Denied => {
            return BrowserResponse::card_unavailable(&request.request_id, "approvalDeclined")
        }
        ApprovalDecision::InvalidSelection
        | ApprovalDecision::Saved
        | ApprovalDecision::Create(_) => {
            return BrowserResponse::card_unavailable(&request.request_id, "invalidSelection")
        }
    };
    if !peer_connected() {
        record(
            vault,
            approval
                .draft(Outcome::ConnectionClosed)
                .item(&card_id, "card"),
        );
        effects.emit_browser_approval_cancelled(
            ApprovalKind::Card,
            &approval.approval_id,
            "connectionClosed",
        );
        return BrowserResponse::card_unavailable(&request.request_id, "staleRequest");
    }
    let session = match vault.session.lock() {
        Ok(session) => session,
        Err(_) => {
            return BrowserResponse::card_unavailable(&request.request_id, "approvalUnavailable")
        }
    };
    if vault.session_epoch() != approval.epoch {
        note(
            vault,
            session.as_ref(),
            approval.draft(Outcome::VaultChanged).item(&card_id, "card"),
        );
        effects.emit_browser_approval_cancelled(
            ApprovalKind::Card,
            &approval.approval_id,
            "vaultChanged",
        );
        return BrowserResponse::card_unavailable(&request.request_id, "staleRequest");
    }
    let Some(session) = session.as_ref() else {
        note(
            vault,
            None,
            approval.draft(Outcome::VaultChanged).item(&card_id, "card"),
        );
        effects.emit_browser_approval_cancelled(
            ApprovalKind::Card,
            &approval.approval_id,
            "vaultChanged",
        );
        return BrowserResponse::card_unavailable(&request.request_id, "locked");
    };
    let Ok(item) = session.open_item(&card_id) else {
        note(
            vault,
            Some(session),
            approval.draft(Outcome::VaultChanged).item(&card_id, "card"),
        );
        effects.emit_browser_approval_cancelled(
            ApprovalKind::Card,
            &approval.approval_id,
            "vaultChanged",
        );
        return BrowserResponse::card_unavailable(&request.request_id, "staleRequest");
    };
    let TaggedItem::Card(card) = &*item else {
        note(
            vault,
            Some(session),
            approval.draft(Outcome::VaultChanged).item(&card_id, "card"),
        );
        effects.emit_browser_approval_cancelled(
            ApprovalKind::Card,
            &approval.approval_id,
            "vaultChanged",
        );
        return BrowserResponse::card_unavailable(&request.request_id, "staleRequest");
    };
    if !card_supports_fields(card, requested_fields) {
        note(
            vault,
            Some(session),
            approval.draft(Outcome::VaultChanged).item(&card_id, "card"),
        );
        effects.emit_browser_approval_cancelled(
            ApprovalKind::Card,
            &approval.approval_id,
            "vaultChanged",
        );
        return BrowserResponse::card_unavailable(&request.request_id, "staleRequest");
    }
    note(
        vault,
        Some(session),
        approval
            .draft(Outcome::Released)
            .item(&card_id, "card")
            .fields(requested_fields.iter().map(String::as_str)),
    );
    BrowserResponse::card_for(request, selected_card_fields(card, requested_fields))
}

pub fn identity_response_in_state(
    vault: &VaultState,
    fill_state: &BrowserFillState,
    effects: &dyn DesktopEffects,
    request: &BrowserRequest,
) -> BrowserReply {
    identity_response_at_epoch(vault, fill_state, effects, request, vault.session_epoch())
}

pub fn identity_response_at_epoch(
    vault: &VaultState,
    fill_state: &BrowserFillState,
    effects: &dyn DesktopEffects,
    request: &BrowserRequest,
    expected_epoch: u64,
) -> BrowserReply {
    effects.record_browser_host_registration("identity_requested");
    let Some(origin) = request
        .origin
        .as_deref()
        .and_then(NormalizedOrigin::from_request)
    else {
        return BrowserResponse::identity_unavailable(&request.request_id, "staleRequest").into();
    };
    let Some(requested_fields) = request.fields.as_deref().and_then(parse_identity_fields) else {
        return BrowserResponse::identity_unavailable(&request.request_id, "staleRequest").into();
    };

    let Some(_lookup) = begin_lookup(vault, fill_state, request, ApprovalKind::Identity, &origin)
    else {
        return unavailable_for_request(request, "approvalUnavailable").into();
    };
    let (epoch, candidates) = {
        let session = match vault.session.lock() {
            Ok(session) => session,
            Err(_) => {
                return BrowserResponse::identity_unavailable(
                    &request.request_id,
                    "approvalUnavailable",
                )
                .into()
            }
        };
        if vault.session_epoch() != expected_epoch {
            return unavailable_for_request(request, "staleRequest").into();
        }
        let Some(session) = session.as_ref() else {
            effects.record_browser_host_registration("identity_locked");
            vault.release_record.append_locked(browser_draft(
                ApprovalKind::Identity,
                Outcome::Locked,
                &origin.hostname,
            ));
            return BrowserResponse::identity_unavailable(&request.request_id, "locked").into();
        };
        let payload = match session.open_payload() {
            Ok(payload) => payload,
            Err(_) => {
                return BrowserResponse::identity_unavailable(
                    &request.request_id,
                    "approvalUnavailable",
                )
                .into()
            }
        };
        let candidates: Vec<IdentityFillCandidate> = payload
            .identities
            .iter()
            .take(MAX_MATCHING_CANDIDATES)
            .map(|identity| IdentityFillCandidate {
                id: identity.id.clone(),
                label: bounded_display(&identity.label, 128),
            })
            .collect();
        (vault.session_epoch(), candidates)
    };
    if candidates.is_empty() {
        effects.record_browser_host_registration("identity_no_match");
        refused(vault, ApprovalKind::Identity, &origin, Outcome::NoMatch);
        return BrowserResponse::identity_unavailable(&request.request_id, "noMatch").into();
    }

    let candidate_ids = candidates
        .iter()
        .map(|candidate| candidate.id.clone())
        .collect();
    let (approval_id, deadline, receiver) = match fill_state.begin(
        &request.request_id,
        origin.clone(),
        epoch,
        ApprovalRequest::Identity { candidate_ids },
    ) {
        Ok(value) => value,
        Err(reason) => {
            refused(
                vault,
                ApprovalKind::Identity,
                &origin,
                begin_refusal(reason),
            );
            return BrowserResponse::identity_unavailable(&request.request_id, reason).into();
        }
    };

    let event = BrowserIdentityRequestEvent {
        approval_id: approval_id.clone(),
        origin: origin.canonical(),
        hostname: origin.hostname.clone(),
        requested_fields: requested_fields.clone(),
        candidates,
        expires_in_seconds: APPROVAL_TIMEOUT.as_secs(),
        expires_at_unix_ms: approval_expires_at_unix_ms(),
    };
    if fill_state
        .publish(&approval_id, ApprovalEvent::Identity(event.clone()))
        .is_err()
    {
        fill_state.revoke(&approval_id);
        return BrowserResponse::identity_unavailable(&request.request_id, "approvalUnavailable")
            .into();
    }
    BrowserApprovalOffer {
        approval: BrowserApproval {
            approval_id,
            origin,
            epoch,
            kind: ApprovalKind::Identity,
            event: ApprovalEvent::Identity(event),
            requested_fields,
        },
        deadline,
        receiver,
    }
    .into()
}

pub fn complete_identity_in_state(
    vault: &VaultState,
    effects: &dyn DesktopEffects,
    request: &BrowserRequest,
    approval: &BrowserApproval,
    decision: ApprovalDecision,
    peer_connected: &dyn Fn() -> bool,
) -> BrowserResponse {
    let requested_fields = &approval.requested_fields;
    let identity_id = match decision {
        ApprovalDecision::Selected(identity_id) => identity_id,
        ApprovalDecision::Denied => {
            return BrowserResponse::identity_unavailable(&request.request_id, "approvalDeclined")
        }
        ApprovalDecision::InvalidSelection
        | ApprovalDecision::Saved
        | ApprovalDecision::Create(_) => {
            return BrowserResponse::identity_unavailable(&request.request_id, "invalidSelection")
        }
    };
    if !peer_connected() {
        record(
            vault,
            approval
                .draft(Outcome::ConnectionClosed)
                .item(&identity_id, "identity"),
        );
        effects.emit_browser_approval_cancelled(
            ApprovalKind::Identity,
            &approval.approval_id,
            "connectionClosed",
        );
        return BrowserResponse::identity_unavailable(&request.request_id, "staleRequest");
    }

    // Recheck under the current vault lock. No identity value is read before this point.
    let session = match vault.session.lock() {
        Ok(session) => session,
        Err(_) => {
            return BrowserResponse::identity_unavailable(
                &request.request_id,
                "approvalUnavailable",
            )
        }
    };
    if vault.session_epoch() != approval.epoch {
        note(
            vault,
            session.as_ref(),
            approval
                .draft(Outcome::VaultChanged)
                .item(&identity_id, "identity"),
        );
        effects.emit_browser_approval_cancelled(
            ApprovalKind::Identity,
            &approval.approval_id,
            "vaultChanged",
        );
        return BrowserResponse::identity_unavailable(&request.request_id, "staleRequest");
    }
    let Some(session) = session.as_ref() else {
        note(
            vault,
            None,
            approval
                .draft(Outcome::VaultChanged)
                .item(&identity_id, "identity"),
        );
        effects.emit_browser_approval_cancelled(
            ApprovalKind::Identity,
            &approval.approval_id,
            "vaultChanged",
        );
        return BrowserResponse::identity_unavailable(&request.request_id, "locked");
    };
    let Ok(item) = session.open_item(&identity_id) else {
        note(
            vault,
            Some(session),
            approval
                .draft(Outcome::VaultChanged)
                .item(&identity_id, "identity"),
        );
        effects.emit_browser_approval_cancelled(
            ApprovalKind::Identity,
            &approval.approval_id,
            "vaultChanged",
        );
        return BrowserResponse::identity_unavailable(&request.request_id, "staleRequest");
    };
    let TaggedItem::Identity(identity) = &*item else {
        note(
            vault,
            Some(session),
            approval
                .draft(Outcome::VaultChanged)
                .item(&identity_id, "identity"),
        );
        effects.emit_browser_approval_cancelled(
            ApprovalKind::Identity,
            &approval.approval_id,
            "vaultChanged",
        );
        return BrowserResponse::identity_unavailable(&request.request_id, "staleRequest");
    };
    note(
        vault,
        Some(session),
        approval
            .draft(Outcome::Released)
            .item(&identity_id, "identity")
            .fields(requested_fields.iter().map(String::as_str)),
    );
    BrowserResponse::identity_for(
        request,
        selected_identity_fields(identity, requested_fields),
    )
}

fn selected_identity_fields(identity: &Identity, requested: &[String]) -> IdentityFillFields {
    let mut fields = IdentityFillFields::default();
    for key in requested {
        match key.as_str() {
            "fullName" => fields.full_name = Some(bounded_display(&identity.full_name, 256)),
            "email" => fields.email = Some(bounded_display(&identity.email, 320)),
            "phone" => fields.phone = Some(bounded_display(&identity.phone, 64)),
            "addressLine1" => {
                fields.address_line1 = Some(bounded_display(&identity.address_line1, 256))
            }
            "addressLine2" => {
                fields.address_line2 = Some(bounded_display(&identity.address_line2, 256))
            }
            "city" => fields.city = Some(bounded_display(&identity.city, 128)),
            "region" => fields.region = Some(bounded_display(&identity.region, 128)),
            "postalCode" => fields.postal_code = Some(bounded_display(&identity.postal_code, 32)),
            "country" => fields.country = Some(bounded_display(&identity.country, 128)),
            _ => {}
        }
    }
    fields
}

pub fn totp_response_in_state(
    vault: &VaultState,
    fill_state: &BrowserFillState,
    effects: &dyn DesktopEffects,
    request: &BrowserRequest,
) -> BrowserReply {
    totp_response_at_epoch(vault, fill_state, effects, request, vault.session_epoch())
}

pub fn totp_response_at_epoch(
    vault: &VaultState,
    fill_state: &BrowserFillState,
    effects: &dyn DesktopEffects,
    request: &BrowserRequest,
    expected_epoch: u64,
) -> BrowserReply {
    effects.record_browser_host_registration("totp_requested");
    let Some(origin) = request
        .origin
        .as_deref()
        .and_then(NormalizedOrigin::from_request)
    else {
        return BrowserResponse::totp_unavailable(&request.request_id, "staleRequest").into();
    };
    let Some(_lookup) = begin_lookup(vault, fill_state, request, ApprovalKind::Totp, &origin)
    else {
        return unavailable_for_request(request, "approvalUnavailable").into();
    };
    let (epoch, candidates) = {
        let session = match vault.session.lock() {
            Ok(session) => session,
            Err(_) => {
                return BrowserResponse::totp_unavailable(
                    &request.request_id,
                    "approvalUnavailable",
                )
                .into()
            }
        };
        if vault.session_epoch() != expected_epoch {
            return unavailable_for_request(request, "staleRequest").into();
        }
        let Some(session) = session.as_ref() else {
            effects.record_browser_host_registration("totp_locked");
            vault.release_record.append_locked(browser_draft(
                ApprovalKind::Totp,
                Outcome::Locked,
                &origin.hostname,
            ));
            return BrowserResponse::totp_unavailable(&request.request_id, "locked").into();
        };
        let payload = match session.open_payload() {
            Ok(payload) => payload,
            Err(_) => {
                return BrowserResponse::totp_unavailable(
                    &request.request_id,
                    "approvalUnavailable",
                )
                .into()
            }
        };
        (
            vault.session_epoch(),
            matching_totp_entries(&payload.entries, &origin),
        )
    };
    if candidates.is_empty() {
        effects.record_browser_host_registration("totp_no_match");
        refused(vault, ApprovalKind::Totp, &origin, Outcome::NoMatch);
        return BrowserResponse::totp_unavailable(&request.request_id, "noMatch").into();
    }

    let candidate_ids = candidates
        .iter()
        .map(|candidate| candidate.id.clone())
        .collect();
    let (approval_id, deadline, receiver) = match fill_state.begin(
        &request.request_id,
        origin.clone(),
        epoch,
        ApprovalRequest::Totp { candidate_ids },
    ) {
        Ok(value) => value,
        Err(reason) => {
            refused(vault, ApprovalKind::Totp, &origin, begin_refusal(reason));
            return BrowserResponse::totp_unavailable(&request.request_id, reason).into();
        }
    };
    let event = BrowserTotpRequestEvent {
        approval_id: approval_id.clone(),
        origin: origin.canonical(),
        hostname: origin.hostname.clone(),
        candidates,
        expires_in_seconds: APPROVAL_TIMEOUT.as_secs(),
        expires_at_unix_ms: approval_expires_at_unix_ms(),
    };
    if fill_state
        .publish(&approval_id, ApprovalEvent::Totp(event.clone()))
        .is_err()
    {
        fill_state.revoke(&approval_id);
        return BrowserResponse::totp_unavailable(&request.request_id, "approvalUnavailable")
            .into();
    }
    BrowserApprovalOffer {
        approval: BrowserApproval {
            approval_id,
            origin,
            epoch,
            kind: ApprovalKind::Totp,
            event: ApprovalEvent::Totp(event),
            requested_fields: Vec::new(),
        },
        deadline,
        receiver,
    }
    .into()
}

pub fn complete_totp_in_state(
    vault: &VaultState,
    effects: &dyn DesktopEffects,
    request: &BrowserRequest,
    approval: &BrowserApproval,
    decision: ApprovalDecision,
    peer_connected: &dyn Fn() -> bool,
) -> BrowserResponse {
    let login_id = match decision {
        ApprovalDecision::Selected(login_id) => login_id,
        ApprovalDecision::Denied => {
            return BrowserResponse::totp_unavailable(&request.request_id, "approvalDeclined")
        }
        ApprovalDecision::InvalidSelection
        | ApprovalDecision::Saved
        | ApprovalDecision::Create(_) => {
            return BrowserResponse::totp_unavailable(&request.request_id, "invalidSelection")
        }
    };
    if !peer_connected() {
        record(
            vault,
            approval
                .draft(Outcome::ConnectionClosed)
                .item(&login_id, "login"),
        );
        effects.emit_browser_approval_cancelled(
            ApprovalKind::Totp,
            &approval.approval_id,
            "connectionClosed",
        );
        return BrowserResponse::totp_unavailable(&request.request_id, "staleRequest");
    }

    let session = match vault.session.lock() {
        Ok(session) => session,
        Err(_) => {
            return BrowserResponse::totp_unavailable(&request.request_id, "approvalUnavailable")
        }
    };
    if vault.session_epoch() != approval.epoch {
        note(
            vault,
            session.as_ref(),
            approval
                .draft(Outcome::VaultChanged)
                .item(&login_id, "login"),
        );
        effects.emit_browser_approval_cancelled(
            ApprovalKind::Totp,
            &approval.approval_id,
            "vaultChanged",
        );
        return BrowserResponse::totp_unavailable(&request.request_id, "staleRequest");
    }
    let Some(session) = session.as_ref() else {
        note(
            vault,
            None,
            approval
                .draft(Outcome::VaultChanged)
                .item(&login_id, "login"),
        );
        effects.emit_browser_approval_cancelled(
            ApprovalKind::Totp,
            &approval.approval_id,
            "vaultChanged",
        );
        return BrowserResponse::totp_unavailable(&request.request_id, "locked");
    };
    let Ok(item) = session.open_item(&login_id) else {
        note(
            vault,
            Some(session),
            approval
                .draft(Outcome::VaultChanged)
                .item(&login_id, "login"),
        );
        effects.emit_browser_approval_cancelled(
            ApprovalKind::Totp,
            &approval.approval_id,
            "vaultChanged",
        );
        return BrowserResponse::totp_unavailable(&request.request_id, "staleRequest");
    };
    let TaggedItem::Login(entry) = &*item else {
        note(
            vault,
            Some(session),
            approval
                .draft(Outcome::VaultChanged)
                .item(&login_id, "login"),
        );
        effects.emit_browser_approval_cancelled(
            ApprovalKind::Totp,
            &approval.approval_id,
            "vaultChanged",
        );
        return BrowserResponse::totp_unavailable(&request.request_id, "staleRequest");
    };
    if login_match(entry, &approval.origin, true).is_none() {
        note(
            vault,
            Some(session),
            approval
                .draft(Outcome::VaultChanged)
                .item(&login_id, "login"),
        );
        effects.emit_browser_approval_cancelled(
            ApprovalKind::Totp,
            &approval.approval_id,
            "vaultChanged",
        );
        return BrowserResponse::totp_unavailable(&request.request_id, "staleRequest");
    }
    let Some(response) = entry
        .totp
        .as_deref()
        .and_then(|secret| totp_response_for_secret(request, secret))
    else {
        note(
            vault,
            Some(session),
            approval
                .draft(Outcome::VaultChanged)
                .item(&login_id, "login"),
        );
        effects.emit_browser_approval_cancelled(
            ApprovalKind::Totp,
            &approval.approval_id,
            "vaultChanged",
        );
        return BrowserResponse::totp_unavailable(&request.request_id, "staleRequest");
    };
    note(
        vault,
        Some(session),
        approval
            .draft(Outcome::Released)
            .item(&login_id, "login")
            .field("totp")
            .match_kind(
                login_match(entry, &approval.origin, true)
                    .and_then(|(kind, _)| MatchKind::parse(kind.as_str())),
            ),
    );
    response
}

pub(super) fn totp_response_for_secret(
    request: &BrowserRequest,
    secret: &str,
) -> Option<BrowserResponse> {
    let (code, remaining, _period) = current_totp(secret)?;
    let response = BrowserResponse::totp_for(request, code, remaining);
    response.validate_for(request).then_some(response)
}

const MATCH_KIND_ORDER: [OriginMatchKind; 3] = [
    OriginMatchKind::Exact,
    OriginMatchKind::WwwAlias,
    OriginMatchKind::Site,
];

pub(super) fn matching_entries(
    entries: &[VaultEntry],
    origin: &NormalizedOrigin,
    allow_site: bool,
) -> Vec<BrowserFillCandidate> {
    let mut candidates = Vec::new();
    for requested_kind in MATCH_KIND_ORDER {
        for entry in entries {
            if !credential_fields_valid(entry) {
                continue;
            }
            let Some((kind, saved_origin)) = login_match(entry, origin, allow_site) else {
                continue;
            };
            if kind != requested_kind {
                continue;
            }
            candidates.push(BrowserFillCandidate {
                id: entry.id.clone(),
                title: bounded_display(&entry.title, 128),
                username: bounded_display(&entry.username, 256),
                email: bounded_display(&entry.email, 256),
                saved_origin: saved_origin.canonical(),
                match_kind: requested_kind.as_str(),
            });
            if candidates.len() >= MAX_MATCHING_CANDIDATES {
                return candidates;
            }
        }
    }
    candidates
}

pub(super) fn credential_fields_valid(entry: &VaultEntry) -> bool {
    entry.username.len() <= MAX_CREDENTIAL_FIELD_BYTES
        && !entry.password.is_empty()
        && entry.password.len() <= MAX_CREDENTIAL_FIELD_BYTES
}

fn totp_fields_valid(entry: &VaultEntry) -> bool {
    entry
        .totp
        .as_deref()
        .is_some_and(|seed| totp_from_value(seed).is_some())
}

pub(super) fn matching_totp_entries(
    entries: &[VaultEntry],
    origin: &NormalizedOrigin,
) -> Vec<TotpFillCandidate> {
    let mut candidates = Vec::new();
    for requested_kind in MATCH_KIND_ORDER {
        for entry in entries {
            if !totp_fields_valid(entry) {
                continue;
            }
            let Some((kind, saved_origin)) = login_match(entry, origin, true) else {
                continue;
            };
            if kind != requested_kind {
                continue;
            }
            candidates.push(TotpFillCandidate {
                id: entry.id.clone(),
                title: bounded_display(&entry.title, 128),
                username: bounded_display(&entry.username, 256),
                saved_origin: saved_origin.canonical(),
                match_kind: kind.as_str(),
            });
            if candidates.len() >= MAX_MATCHING_CANDIDATES {
                return candidates;
            }
        }
    }
    candidates
}

pub(super) fn lookalike_host(
    entries: &[VaultEntry],
    requested: &NormalizedOrigin,
) -> Option<String> {
    let requested_registrable = registrable_domain(&requested.hostname)?;
    let requested_unicode = decode_domain(requested_registrable)?;
    let requested_skeleton = confusable_skeleton(&requested_unicode);
    let requested_mixed_script = has_confusable_mixed_script_label(&requested_unicode);
    for entry in entries {
        let Some(saved_origin) = NormalizedOrigin::from_saved_url(&entry.url) else {
            continue;
        };
        if saved_origin.hostname == requested.hostname {
            continue;
        }
        let Some(saved_registrable) = registrable_domain(&saved_origin.hostname) else {
            continue;
        };
        if saved_registrable == requested_registrable {
            continue;
        }
        let Some(saved_unicode) = decode_domain(saved_registrable) else {
            continue;
        };
        if saved_unicode == requested_unicode {
            continue;
        }
        let saved_skeleton = confusable_skeleton(&saved_unicode);
        if requested_skeleton == saved_skeleton {
            return Some(bounded_lookalike_host(&saved_origin.hostname));
        }
        let budget = edit_budget(
            requested_skeleton
                .chars()
                .count()
                .max(saved_skeleton.chars().count()),
        );
        if budget == 0 {
            continue;
        }
        let within_budget = within_edit_distance(&requested_skeleton, &saved_skeleton, budget);
        if within_budget
            && (requested_mixed_script
                || first_and_last_match(&requested_skeleton, &saved_skeleton))
        {
            return Some(bounded_lookalike_host(&saved_origin.hostname));
        }
    }
    None
}

fn decode_domain(domain: &str) -> Option<String> {
    let (decoded, result) = idna::domain_to_unicode(domain);
    result.ok()?;
    (!decoded.is_empty()).then_some(decoded)
}

pub(super) fn confusable_skeleton(domain: &str) -> String {
    unicode_security::skeleton(domain).collect()
}

fn has_confusable_mixed_script_label(domain: &str) -> bool {
    const CONFUSABLE_PROBES: [char; 4] = ['\u{0430}', '\u{03b1}', '\u{0561}', '\u{13a0}'];
    domain.split('.').any(|label| {
        let mut has_latin = false;
        let mut has_confusable_pair = false;
        for value in label.chars() {
            let script_set = AugmentedScriptSet::for_char(value);
            if script_set.is_all() {
                continue;
            }
            if shares_script(script_set, 'a') {
                has_latin = true;
            }
            if CONFUSABLE_PROBES
                .iter()
                .any(|probe| shares_script(script_set, *probe))
            {
                has_confusable_pair = true;
            }
        }
        has_latin && has_confusable_pair
    })
}

fn shares_script(script_set: AugmentedScriptSet, probe: char) -> bool {
    let mut combined = script_set;
    combined.intersect_with(AugmentedScriptSet::for_char(probe));
    !combined.is_empty()
}

fn bounded_lookalike_host(hostname: &str) -> String {
    bounded_display(hostname, MAX_LOOKALIKE_HOST_CHARS)
        .trim_end_matches('.')
        .to_string()
}

fn edit_budget(length: usize) -> usize {
    if length >= 16 {
        2
    } else if length >= 8 {
        1
    } else {
        0
    }
}

fn first_and_last_match(left: &str, right: &str) -> bool {
    left.chars().next().is_some()
        && left.chars().next() == right.chars().next()
        && left.chars().last() == right.chars().last()
}

fn within_edit_distance(left: &str, right: &str, max: usize) -> bool {
    let left: Vec<char> = left.chars().collect();
    let right: Vec<char> = right.chars().collect();
    let (rows, columns) = (left.len(), right.len());
    if rows.abs_diff(columns) > max {
        return false;
    }
    let unreachable = max + 1;
    let mut previous = vec![unreachable; columns + 1];
    for (column, value) in previous.iter_mut().enumerate() {
        if column <= max {
            *value = column;
        }
    }
    let mut current = vec![unreachable; columns + 1];
    for row in 1..=rows {
        current.fill(unreachable);
        let low = row.saturating_sub(max);
        let high = (row + max).min(columns);
        let mut row_min = unreachable;
        for column in low..=high {
            let distance = if column == 0 {
                previous[0].saturating_add(1)
            } else {
                let substitution =
                    previous[column - 1] + usize::from(left[row - 1] != right[column - 1]);
                let deletion = previous[column].saturating_add(1);
                let insertion = current[column - 1].saturating_add(1);
                substitution.min(deletion).min(insertion)
            }
            .min(unreachable);
            current[column] = distance;
            row_min = row_min.min(distance);
        }
        if row_min > max {
            return false;
        }
        std::mem::swap(&mut previous, &mut current);
    }
    previous[columns] <= max
}

pub(super) fn approval_expires_at_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .saturating_add(APPROVAL_TIMEOUT)
        .as_millis()
        .try_into()
        .unwrap_or(u64::MAX)
}
