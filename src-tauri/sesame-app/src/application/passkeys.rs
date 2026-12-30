use std::collections::HashSet;

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};

use super::browser_fill::{
    bounded_display, is_control_or_format, login_match, never_saves, registrable_domain,
    ApprovalDecision, ApprovalKind, BrowserPasskeyRequestEvent, NormalizedOrigin, PasskeyCandidate,
};
use super::browser_fill_broker::{
    ApprovalEvent, ApprovalRequest, BrowserFillState, APPROVAL_TIMEOUT,
};
use super::browser_replies::{
    approval_expires_at_unix_ms, begin_lookup, begin_refusal, note, refused, register_approval,
    unavailable_for_request, BrowserApproval, BrowserReply, RegisterError, MAX_MATCHING_CANDIDATES,
};
use super::passkey_keys::{client_data, new_key, sign};
use super::pending_changes::{new_login, stale};
use super::release_record::{browser_draft, record};
use crate::application::DesktopEffects;
use crate::browser_protocol::{BrowserRequest, BrowserResponse, PasskeyAnswer, PasskeyRequest};
use crate::vault::imports::entry_from_input;
use crate::vault::release_record::Outcome;
use crate::vault::storage::{commit_payload_change, payload_with_saved_login};
use crate::vault::util::unix_timestamp;
use crate::vault::{MatchRule, Passkey, UnlockedVault, VaultEntry, VaultPayload, VaultState};

pub const NEW_LOGIN: &str = "new-login";

fn unavailable(request: &BrowserRequest, reason: &'static str) -> BrowserResponse {
    BrowserResponse::operation_unavailable(request, reason)
}

pub fn kind_of(request: &BrowserRequest) -> ApprovalKind {
    if request.message_type == "passkey-create" {
        ApprovalKind::PasskeyCreate
    } else {
        ApprovalKind::PasskeyUse
    }
}

pub fn site_may_use(origin: &NormalizedOrigin, rp_id: &str) -> bool {
    if origin.hostname == rp_id {
        return rp_id == "localhost" || registrable_domain(rp_id).is_some();
    }
    registrable_domain(rp_id).is_some()
        && origin
            .hostname
            .strip_suffix(rp_id)
            .is_some_and(|rest| rest.ends_with('.'))
}

fn usable_passkeys<'a>(
    payload: &'a VaultPayload,
    rp_id: &'a str,
) -> impl Iterator<Item = (&'a VaultEntry, &'a Passkey)> {
    payload
        .entries
        .iter()
        .filter(|entry| entry.match_rule != MatchRule::Never)
        .flat_map(|entry| entry.passkeys.iter().map(move |passkey| (entry, passkey)))
        .filter(move |(_, passkey)| passkey.rp_id == rp_id)
}

fn shown_name(value: &str, limit: usize) -> String {
    let visible: String = value
        .chars()
        .filter(|&character| !is_control_or_format(character))
        .collect();
    bounded_display(visible.trim(), limit)
}

fn newest_for_each_account<'a>(
    passkeys: impl Iterator<Item = (&'a VaultEntry, &'a Passkey)>,
) -> Vec<(&'a VaultEntry, &'a Passkey)> {
    let mut newest: Vec<(&VaultEntry, &Passkey)> = Vec::new();
    for (entry, passkey) in passkeys {
        match newest
            .iter_mut()
            .find(|(_, kept)| kept.user_handle == passkey.user_handle)
        {
            Some(kept) if passkey.created_at >= kept.1.created_at => *kept = (entry, passkey),
            Some(_) => {}
            None => newest.push((entry, passkey)),
        }
    }
    newest
}

fn candidates_for_use(payload: &VaultPayload, asked: &PasskeyRequest) -> Vec<PasskeyCandidate> {
    let stored = usable_passkeys(payload, &asked.rp_id);
    let accepted: Vec<_> = if asked.credentials.is_empty() {
        newest_for_each_account(stored)
    } else {
        stored
            .filter(|(_, passkey)| asked.credentials.contains(&passkey.credential_id))
            .collect()
    };
    accepted
        .into_iter()
        .map(|(entry, passkey)| PasskeyCandidate {
            id: passkey.credential_id.clone(),
            title: bounded_display(&entry.title, 128),
            username: shown_name(
                if passkey.username.is_empty() {
                    &entry.username
                } else {
                    &passkey.username
                },
                256,
            ),
        })
        .collect()
}

fn candidates_for_creation(
    payload: &VaultPayload,
    origin: &NormalizedOrigin,
    username: &str,
) -> Vec<PasskeyCandidate> {
    let mut logins: Vec<&VaultEntry> = payload
        .entries
        .iter()
        .filter(|entry| login_match(entry, origin, true).is_some())
        .collect();
    let same_account = |entry: &VaultEntry| {
        !username.is_empty()
            && (entry.username.eq_ignore_ascii_case(username)
                || entry.email.eq_ignore_ascii_case(username))
    };
    logins.sort_by_key(|entry| !same_account(entry));
    let new = PasskeyCandidate {
        id: NEW_LOGIN.into(),
        title: "New login".into(),
        username: username.to_string(),
    };
    let new_first = !logins.first().is_some_and(|entry| same_account(entry));
    let mut candidates: Vec<PasskeyCandidate> = logins
        .into_iter()
        .take(MAX_MATCHING_CANDIDATES)
        .map(|entry| PasskeyCandidate {
            id: entry.id.clone(),
            title: bounded_display(&entry.title, 128),
            username: shown_name(&entry.username, 256),
        })
        .collect();
    let place = if new_first { 0 } else { candidates.len() };
    candidates.insert(place, new);
    candidates
}

pub fn passkey_response_in_state(
    vault: &VaultState,
    fill_state: &BrowserFillState,
    effects: &dyn DesktopEffects,
    request: &BrowserRequest,
) -> BrowserReply {
    passkey_response_at_epoch(vault, fill_state, effects, request, vault.session_epoch())
}

pub fn passkey_response_at_epoch(
    vault: &VaultState,
    fill_state: &BrowserFillState,
    effects: &dyn DesktopEffects,
    request: &BrowserRequest,
    expected_epoch: u64,
) -> BrowserReply {
    effects.record_browser_host_registration("passkey_requested");
    let kind = kind_of(request);
    let creating = kind == ApprovalKind::PasskeyCreate;
    let (Some(origin), Some(asked)) = (
        request
            .origin
            .as_deref()
            .and_then(NormalizedOrigin::from_request),
        request.passkey.as_ref(),
    ) else {
        return unavailable(request, "staleRequest").into();
    };
    if !site_may_use(&origin, &asked.rp_id) {
        refused(vault, kind, &origin, Outcome::Mismatch);
        return unavailable(request, "noMatch").into();
    }
    let Some(_lookup) = begin_lookup(vault, fill_state, request, kind, &origin) else {
        return unavailable_for_request(request, "approvalUnavailable").into();
    };
    let username = shown_name(asked.username.as_deref().unwrap_or_default(), 256);
    let (epoch, candidates) = {
        let Ok(session) = vault.session.lock() else {
            return unavailable(request, "approvalUnavailable").into();
        };
        if vault.session_epoch() != expected_epoch {
            return unavailable(request, "staleRequest").into();
        }
        let Some(session) = session.as_ref() else {
            vault.release_record.append_locked(browser_draft(
                kind,
                Outcome::Locked,
                &origin.hostname,
            ));
            return unavailable(request, "locked").into();
        };
        let Ok(payload) = session.open_payload() else {
            return unavailable(request, "approvalUnavailable").into();
        };
        let candidates = if creating {
            if never_saves(&payload.never_save_sites, &origin) {
                note(
                    vault,
                    Some(session),
                    browser_draft(kind, Outcome::NeverSave, &origin.hostname),
                );
                return unavailable(request, "approvalDeclined").into();
            }
            if payload
                .entries
                .iter()
                .flat_map(|entry| &entry.passkeys)
                .any(|passkey| {
                    passkey.rp_id == asked.rp_id
                        && asked.credentials.contains(&passkey.credential_id)
                })
            {
                return unavailable(request, "noMatch").into();
            }
            candidates_for_creation(&payload, &origin, &username)
        } else {
            candidates_for_use(&payload, asked)
        };
        (vault.session_epoch(), candidates)
    };
    if candidates.is_empty() || candidates.len() > MAX_MATCHING_CANDIDATES + 1 {
        return unavailable(request, "noMatch").into();
    }
    let candidate_ids: HashSet<String> = candidates
        .iter()
        .map(|candidate| candidate.id.clone())
        .collect();
    let hostname = origin.hostname.clone();
    let canonical = origin.canonical();
    let verify = asked.verify;
    match register_approval(
        fill_state,
        &request.request_id,
        origin.clone(),
        epoch,
        kind,
        ApprovalRequest::Passkey {
            creating,
            candidate_ids,
        },
        |approval_id| {
            ApprovalEvent::Passkey(BrowserPasskeyRequestEvent {
                approval_id: approval_id.to_string(),
                origin: canonical,
                hostname,
                creating,
                verify,
                candidates,
                expires_in_seconds: APPROVAL_TIMEOUT.as_secs(),
                expires_at_unix_ms: approval_expires_at_unix_ms(),
            })
        },
    ) {
        Ok(offer) => offer.into(),
        Err(RegisterError::Begin(reason)) => {
            refused(vault, kind, &origin, begin_refusal(reason));
            unavailable(request, reason).into()
        }
        Err(RegisterError::Publish) => unavailable(request, "approvalUnavailable").into(),
    }
}

pub fn complete_passkey_in_state(
    vault: &VaultState,
    effects: &dyn DesktopEffects,
    request: &BrowserRequest,
    approval: &BrowserApproval,
    decision: ApprovalDecision,
    verified: bool,
    peer_connected: &dyn Fn() -> bool,
) -> BrowserResponse {
    let chosen = match decision {
        ApprovalDecision::Selected(chosen) => chosen,
        ApprovalDecision::Denied => return unavailable(request, "approvalDeclined"),
        _ => return unavailable(request, "invalidSelection"),
    };
    let Some(asked) = request.passkey.as_ref() else {
        return unavailable(request, "staleRequest");
    };
    if asked.verify && !verified {
        record(vault, approval.draft(Outcome::Denied));
        return unavailable(request, "approvalDeclined");
    }
    if !peer_connected() {
        record(vault, approval.draft(Outcome::ConnectionClosed));
        effects.emit_browser_approval_cancelled(
            approval.kind(),
            approval.approval_id(),
            "connectionClosed",
        );
        return unavailable(request, "staleRequest");
    }
    let Ok(mut guard) = vault.session.lock() else {
        return unavailable(request, "approvalUnavailable");
    };
    if vault.session_epoch() != approval.epoch() {
        stale(vault, effects, approval, guard.as_ref(), None);
        return unavailable(request, "staleRequest");
    }
    let Some(session) = guard.as_mut() else {
        stale(vault, effects, approval, None, None);
        return unavailable(request, "locked");
    };
    let creating = approval.kind() == ApprovalKind::PasskeyCreate;
    let Some(client_data) = client_data(creating, &asked.challenge, &approval.origin().canonical())
    else {
        return unavailable(request, "approvalUnavailable");
    };
    let answered = if creating {
        create(vault, session, request, approval, asked, &chosen, verified)
    } else {
        answer(
            vault,
            session,
            approval,
            asked,
            &chosen,
            &client_data,
            verified,
        )
    };
    match answered {
        Some(mut answer) => {
            answer.client_data = URL_SAFE_NO_PAD.encode(client_data);
            BrowserResponse::passkey_answer(request, answer)
        }
        None => {
            stale(vault, effects, approval, Some(session), None);
            unavailable(request, "approvalUnavailable")
        }
    }
}

fn create(
    vault: &VaultState,
    session: &mut UnlockedVault,
    request: &BrowserRequest,
    approval: &BrowserApproval,
    asked: &PasskeyRequest,
    chosen: &str,
    verified: bool,
) -> Option<PasskeyAnswer> {
    let payload = session.open_payload().ok()?.clone();
    if never_saves(&payload.never_save_sites, approval.origin()) {
        return None;
    }
    let now = unix_timestamp();
    let key = new_key(&asked.rp_id, verified)?;
    let username = shown_name(asked.username.as_deref().unwrap_or_default(), 2_048);
    let mut passkey = Passkey::default();
    passkey.credential_id = key.credential_id.clone();
    passkey.rp_id = asked.rp_id.clone();
    passkey.user_handle = asked.user_handle.clone()?;
    passkey.username = username.clone();
    passkey.user_display_name =
        shown_name(asked.display_name.as_deref().unwrap_or_default(), 2_048);
    passkey.private_key = key.private_key.to_string();
    passkey.created_at = now;
    let (login_id, next) = if chosen == NEW_LOGIN {
        let mut entry =
            entry_from_input(new_login(approval.origin(), String::new(), Some(&username))).ok()?;
        entry.passkeys.push(passkey);
        let id = entry.id.clone();
        let mut next = payload;
        next.entries.push(entry);
        (id, next)
    } else {
        let mut entry = payload
            .entries
            .iter()
            .find(|entry| {
                entry.id == chosen && login_match(entry, approval.origin(), true).is_some()
            })?
            .clone();
        entry.passkeys.push(passkey);
        (
            entry.id.clone(),
            payload_with_saved_login(&payload, entry, None, now).ok()?,
        )
    };
    commit_payload_change(session, next).ok()?;
    session.record_browser_write(vault, &request.request_id);
    note(
        vault,
        Some(session),
        approval
            .draft(Outcome::Saved)
            .item(&login_id, "login")
            .field("passkey"),
    );
    Some(PasskeyAnswer {
        credential_id: key.credential_id,
        client_data: String::new(),
        authenticator_data: key.authenticator_data,
        attestation: Some(key.attestation),
        public_key: Some(key.public_key),
        signature: None,
        user_handle: None,
    })
}

fn answer(
    vault: &VaultState,
    session: &UnlockedVault,
    approval: &BrowserApproval,
    asked: &PasskeyRequest,
    chosen: &str,
    client_data: &[u8],
    verified: bool,
) -> Option<PasskeyAnswer> {
    let payload = session.open_payload().ok()?;
    let (entry, passkey) = usable_passkeys(&payload, &asked.rp_id)
        .find(|(_, passkey)| passkey.credential_id == chosen)?;
    let signed = sign(passkey, client_data, verified)?;
    note(
        vault,
        Some(session),
        approval
            .draft(Outcome::Released)
            .item(&entry.id, "login")
            .field("passkey"),
    );
    Some(PasskeyAnswer {
        credential_id: passkey.credential_id.clone(),
        client_data: String::new(),
        authenticator_data: signed.authenticator_data,
        attestation: None,
        public_key: None,
        signature: Some(signed.signature),
        user_handle: Some(passkey.user_handle.clone()),
    })
}
