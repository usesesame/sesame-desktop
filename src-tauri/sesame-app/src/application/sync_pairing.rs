use std::future::Future;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use serde::Serialize;
use zeroize::Zeroize;

use crate::application::browser_fill_broker::NativePrompt;
use crate::application::sync::{
    confirm_master_password, master_password_proof, present, present_proof, refresh_history,
    vault_id_of, SyncStore,
};
use crate::sync::client::{PairingRecord, SyncClient, SyncError};
use crate::sync::devicelist::DeviceListEntry;
use crate::sync::engine::{add_entry, seal_label, NewDevice};
use crate::sync::identity::DeviceIdentity;
use crate::sync::pairing::{ApproverIdentity, NewDeviceIdentity};
use crate::sync::pake;
use crate::sync::request::KeyPackageV3;
use crate::vault::VaultState;

pub const PAIRING_WINDOW: Duration = Duration::from_secs(10 * 60);
pub const PAIRING_POLL: Duration = Duration::from_secs(3);

pub fn poll_again_after(error: &SyncError) -> Option<u64> {
    match error {
        SyncError::Busy { retry_after_secs } | SyncError::RateLimited { retry_after_secs } => {
            Some(*retry_after_secs)
        }
        SyncError::Unreachable => Some(0),
        _ => None,
    }
}

pub async fn keep_polling<P, F>(error: SyncError, pause: &P) -> Result<(), String>
where
    P: Fn() -> F,
    F: Future<Output = ()>,
{
    let Some(wait) = poll_again_after(&error) else {
        return Err(present(error));
    };
    let rounds = wait.div_ceil(PAIRING_POLL.as_secs().max(1)).max(1);
    for _ in 0..rounds {
        cancelled()?;
        pause().await;
    }
    Ok(())
}

struct ShownCode {
    code: String,
    shown_at: Instant,
    session: u64,
    attempt: u64,
}

pub struct ShownPairing {
    pub code: zeroize::Zeroizing<String>,
    pub session: u64,
    pub attempt: u64,
}

const ADD_DEVICE_LOCKED: &str = "Unlock Sesame before adding a device.";
const RELOCKED_SINCE_CODE: &str = "Sesame was locked after this code was shown. Show a new code.";
pub const DEVICE_NOT_ADDED: &str = "The new device was not added.";

static SHOWN: Mutex<Option<ShownCode>> = Mutex::new(None);
static CANCELLED: AtomicBool = AtomicBool::new(false);
static ATTEMPT: AtomicU64 = AtomicU64::new(0);

const PAIRING_CANCELLED: &str = "Pairing was cancelled.";
pub const SEVERAL_OFFERS: &str =
    "More than one device is trying to join. Show a new code and try again on one device.";

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingCodeView {
    pub code: String,
    pub expires_in_seconds: u64,
}

pub fn take_shown_code() -> Result<ShownPairing, String> {
    let mut guard = SHOWN
        .lock()
        .map_err(|_| "Sesame could not read the pairing code.".to_string())?;
    let mut shown = guard
        .take()
        .ok_or("Show a pairing code on this device first.")?;
    let code = zeroize::Zeroizing::new(std::mem::take(&mut shown.code));
    if shown.shown_at.elapsed() >= PAIRING_WINDOW {
        return Err("That pairing code expired. Show a new one.".into());
    }
    Ok(ShownPairing {
        code,
        session: shown.session,
        attempt: shown.attempt,
    })
}

pub fn current_attempt() -> u64 {
    ATTEMPT.load(Ordering::SeqCst)
}

fn still_current(attempt: u64) -> Result<(), String> {
    cancelled()?;
    if ATTEMPT.load(Ordering::SeqCst) != attempt {
        return Err(PAIRING_CANCELLED.into());
    }
    Ok(())
}

pub fn approval_still_wanted(state: &VaultState, session: u64, attempt: u64) -> bool {
    still_current(attempt).is_ok() && unlocked_session_of(state).is_ok_and(|now| now == session)
}

fn unlocked_session_of(state: &VaultState) -> Result<u64, String> {
    let session = state
        .session
        .lock()
        .map_err(|_| "Sesame could not read the unlocked vault.".to_string())?;
    session
        .as_ref()
        .map(|unlocked| unlocked.opened_in_lock_generation())
        .ok_or_else(|| ADD_DEVICE_LOCKED.to_string())
}

pub fn clear_shown_code() {
    if let Ok(mut guard) = SHOWN.lock() {
        if let Some(mut shown) = guard.take() {
            shown.code.zeroize();
        }
    }
}

pub fn cancelled() -> Result<(), String> {
    if CANCELLED.load(Ordering::SeqCst) {
        return Err(PAIRING_CANCELLED.into());
    }
    Ok(())
}

pub fn reset_cancellation() {
    CANCELLED.store(false, Ordering::SeqCst);
}

#[cfg(test)]
pub fn set_cancelled() {
    CANCELLED.store(true, Ordering::SeqCst);
}

pub fn pairing_code_in_state(
    state: &VaultState,
    master_password: &str,
) -> Result<PairingCodeView, String> {
    clear_shown_code();
    let before = ATTEMPT.load(Ordering::SeqCst);
    let proof = master_password_proof(state, master_password, ADD_DEVICE_LOCKED)?;
    let session = {
        let guard = state
            .session
            .lock()
            .map_err(|_| "Sesame could not read the unlocked vault.".to_string())?;
        let unlocked = guard.as_ref().ok_or(ADD_DEVICE_LOCKED)?;
        confirm_master_password(unlocked, &proof)?;
        unlocked.opened_in_lock_generation()
    };
    state.pause_for_test("pairing-code-checked");
    let code = crate::sync::pake::generate_code()?;
    let mut guard = SHOWN
        .lock()
        .map_err(|_| "Sesame could not prepare a pairing code.".to_string())?;
    let attempt = before + 1;
    if ATTEMPT
        .compare_exchange(before, attempt, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Err(PAIRING_CANCELLED.into());
    }
    reset_cancellation();
    *guard = Some(ShownCode {
        code: code.clone(),
        shown_at: Instant::now(),
        session,
        attempt,
    });
    Ok(PairingCodeView {
        code,
        expires_in_seconds: PAIRING_WINDOW.as_secs(),
    })
}

pub fn cancel_pairing() -> Result<(), String> {
    CANCELLED.store(true, Ordering::SeqCst);
    ATTEMPT.fetch_add(1, Ordering::SeqCst);
    clear_shown_code();
    Ok(())
}

pub const CLASSICAL_KEY_REFUSAL: &str = "This device only supports the older key exchange, and this vault already uses the newer one. Update Sesame on the new device, or allow the older key exchange and try again.";

pub fn refuse_classical_downgrade<'a>(
    offered_package_key: &str,
    member_package_keys: impl Iterator<Item = &'a str>,
    allow_classical: bool,
) -> Result<(), String> {
    let length = |encoded: &str| {
        URL_SAFE_NO_PAD
            .decode(encoded)
            .map_or(0, |bytes| bytes.len())
    };
    let offered_is_classical = length(offered_package_key) == crate::sync::keys::X25519_KEY_BYTES;
    let vault_has_hybrid = member_package_keys
        .into_iter()
        .any(|key| length(key) == crate::sync::xwing::PUBLIC_KEY_BYTES);
    if offered_is_classical && vault_has_hybrid && !allow_classical {
        return Err(CLASSICAL_KEY_REFUSAL.to_string());
    }
    Ok(())
}

pub fn newcomer_matches_offer(newcomer: &NewDeviceIdentity, offered: &PairingRecord) -> bool {
    newcomer.device_id == offered.device_id
        && newcomer.signing_key == offered.signing_key
        && newcomer.package_key
            == crate::sync::pairing::package_key_commitment(&offered.package_key)
}

pub fn clean_join_label(label: &str) -> Result<String, String> {
    let label = label.trim().to_string();
    if label.is_empty() || label.len() > crate::sync::pairing::MAX_FIELD_BYTES {
        return Err("Give this device a short name.".into());
    }
    Ok(label)
}

pub fn verify_master_password_now_in_state(
    state: &VaultState,
    master_password: &str,
) -> Result<(), String> {
    const LOCKED: &str = "Unlock Sesame before joining a synced vault.";
    let proof = master_password_proof(state, master_password, LOCKED)?;
    let session = state
        .session
        .lock()
        .map_err(|_| "Sesame could not read the unlocked vault.".to_string())?;
    let unlocked = session.as_ref().ok_or(LOCKED)?;
    confirm_master_password(unlocked, &proof)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApprovedDeviceView {
    pub label: String,
}

pub struct ApproveRequest<'a> {
    pub code: &'a str,
    pub session: u64,
    pub attempt: u64,
    pub started: Instant,
    pub allow_classical: bool,
}

pub(super) async fn deliver_key_package(
    vault: &VaultState,
    client: &SyncClient,
    identity: &DeviceIdentity,
    entry: &DeviceListEntry,
    package: &KeyPackageV3,
) -> Result<(), String> {
    client
        .approve(identity, entry, package)
        .await
        .map_err(|error| match error {
            SyncError::Conflict => {
                "Another device changed the device list. Show a new code and try again.".to_string()
            }
            other => present(other),
        })?;
    crate::application::release_record::record(
        vault,
        crate::vault::release_record::ReleaseDraft::new(
            crate::vault::release_record::EntryKind::DevicePaired,
            crate::vault::release_record::Outcome::Released,
        ),
    );
    Ok(())
}

pub async fn approve_in_state<P, F, C, CF>(
    vault: &VaultState,
    store: &SyncStore,
    client: &SyncClient,
    identity: &DeviceIdentity,
    request: ApproveRequest<'_>,
    pause: P,
    confirm: C,
) -> Result<ApprovedDeviceView, String>
where
    P: Fn() -> F,
    F: Future<Output = ()>,
    C: FnOnce(NativePrompt) -> CF,
    CF: Future<Output = bool>,
{
    let ApproveRequest {
        code,
        session,
        attempt,
        started,
        allow_classical,
    } = request;
    still_current(attempt)?;
    if unlocked_session_of(vault)? != session {
        return Err(RELOCKED_SINCE_CODE.into());
    }
    store.require_no_fork_alarm()?;
    store.require_no_pending_key_change()?;
    let local = store
        .load_state()?
        .ok_or("Set up Sesame Sync on this device first.")?;

    let refreshed = refresh_history(client, &local)
        .await
        .inspect_err(|failure| store.note_fork(failure))?;
    if refreshed.server.device_state != "approved" || !local.holds_key_for(&refreshed.update.list) {
        return Err(
            "This device must take the current vault key before it can add another device.".into(),
        );
    }
    let state = store.change_state(|current| {
        current.extend_entries(refreshed.update.entries.clone());
        Ok(())
    })?;
    let list = refreshed.update.list;
    if refreshed.server.current_revision == 0 {
        return Err("Sync this vault once before adding a device.".into());
    }

    let offered = loop {
        still_current(attempt)?;
        if started.elapsed() >= PAIRING_WINDOW {
            return Err("No device entered the code in time.".into());
        }
        let view = match client.devices().await {
            Ok(view) => view,
            Err(error) => {
                keep_polling(error, &pause).await?;
                continue;
            }
        };
        let mut offers: Vec<PairingRecord> = view
            .pairings
            .into_iter()
            .filter(|pairing| pairing.state == "offered")
            .collect();
        if offers.len() > 1 {
            for extra in &offers {
                let _ = client.cancel_pairing(identity, &extra.device_id).await;
            }
            return Err(SEVERAL_OFFERS.into());
        }
        if let Some(found) = offers.pop() {
            break found;
        }
        pause().await;
    };
    if let Err(refusal) = refuse_classical_downgrade(
        &offered.package_key,
        list.current()
            .iter()
            .map(|member| member.package_key.as_str()),
        allow_classical,
    ) {
        let _ = client.cancel_pairing(identity, &offered.device_id).await;
        return Err(refusal);
    }
    let offer = URL_SAFE_NO_PAD
        .decode(&offered.offer)
        .map_err(|_| "The pairing message could not be read.".to_string())?;

    let ad = ApproverIdentity {
        device_id: identity.device_id.clone(),
        signing_key: URL_SAFE_NO_PAD.encode(identity.signing_public_key()),
        vault_id: state.vault_id.clone(),
        head_digest: list.head_digest().to_string(),
    }
    .encode()
    .ok_or("Sesame could not prepare the pairing message.")?;
    let (answered, new_ad) = pake::answer(code, &offer, &ad)?;
    let newcomer =
        NewDeviceIdentity::decode(&new_ad).ok_or("The pairing message could not be read.")?;
    if !newcomer_matches_offer(&newcomer, &offered) {
        let _ = client.cancel_pairing(identity, &offered.device_id).await;
        return Err(
            "The device and the service disagree about the new device's keys. Pairing stopped."
                .into(),
        );
    }
    client
        .answer_pairing(identity, &offered.device_id, &answered.message)
        .await
        .map_err(present)?;

    let confirmation = loop {
        still_current(attempt)?;
        if started.elapsed() >= PAIRING_WINDOW {
            return Err("The new device did not finish in time.".into());
        }
        let view = match client.devices().await {
            Ok(view) => view,
            Err(error) => {
                keep_polling(error, &pause).await?;
                continue;
            }
        };
        if let Some(found) = view
            .pairings
            .into_iter()
            .find(|pairing| pairing.device_id == offered.device_id)
        {
            if let Some(message) = found.confirm {
                break message;
            }
        } else {
            return Err("The new device left before finishing.".into());
        }
        pause().await;
    };
    let confirmation = URL_SAFE_NO_PAD
        .decode(confirmation)
        .map_err(|_| "The pairing message could not be read.".to_string())?;
    if answered.verify_confirmation(&confirmation).is_err() {
        let _ = client.cancel_pairing(identity, &offered.device_id).await;
        return Err(
            "The code on the new device did not match. Show a new code and try again.".into(),
        );
    }

    let recipient = URL_SAFE_NO_PAD
        .decode(&offered.package_key)
        .map_err(|_| "The new device offered a key Sesame cannot use.".to_string())?;
    if !confirm(NativePrompt::for_device_pairing(&newcomer.label)).await {
        let _ = client.cancel_pairing(identity, &offered.device_id).await;
        return Err(DEVICE_NOT_ADDED.into());
    }
    still_current(attempt)?;
    let (sealed_label, package_bytes) = {
        let guard = vault
            .session
            .lock()
            .map_err(|_| "Sesame could not read the unlocked vault.".to_string())?;
        let unlocked = guard.as_ref().ok_or(ADD_DEVICE_LOCKED)?;
        if unlocked.opened_in_lock_generation() != session {
            return Err(RELOCKED_SINCE_CODE.into());
        }
        if vault_id_of(unlocked)? != state.vault_id {
            return Err("The unlocked vault is not the Sync vault.".into());
        }
        unlocked.expose_vault_key(|key| {
            let label = seal_label(key, &state.vault_id, &newcomer.device_id, &newcomer.label)
                .map_err(present_proof)?;
            let package = crate::sync::keys::seal_for_recipient(
                key,
                &recipient,
                &state.vault_id,
                list.epoch(),
            )?;
            Ok((label, package))
        })?
    };
    let entry = add_entry(
        identity,
        &list,
        &NewDevice {
            device_id: &newcomer.device_id,
            signing_key: &newcomer.signing_key,
            package_key: &offered.package_key,
        },
        &sealed_label,
        refreshed.server.current_revision,
    )
    .map_err(present_proof)?;
    let package = identity.sign_key_package(KeyPackageV3 {
        vault_id: state.vault_id.clone(),
        sender_device_id: identity.device_id.clone(),
        recipient_device_id: newcomer.device_id.clone(),
        vault_epoch: list.epoch(),
        entry_digest: entry.digest(),
        ciphertext: URL_SAFE_NO_PAD.encode(&package_bytes),
        signature: String::new(),
    });
    if let Err(fork) = store.require_no_fork_alarm() {
        let _ = client.cancel_pairing(identity, &newcomer.device_id).await;
        return Err(fork.into());
    }
    deliver_key_package(vault, client, identity, &entry, &package).await?;
    let mut entries = state.entries;
    entries.push(entry);
    store.change_state(|current| {
        current.extend_entries(entries);
        Ok(())
    })?;
    Ok(ApprovedDeviceView {
        label: newcomer.label,
    })
}
