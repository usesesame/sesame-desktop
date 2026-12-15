use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::application::lifecycle::key_settings_in_state;
use crate::application::release::require_release_presence;
use crate::application::unlock::retire_unlock_methods_after_key_rotation;
use crate::application::DesktopEffects;
use crate::release::ReleasePresence;
use crate::vault::backup::RECOVERY_REPLACEMENT_FILE;
use crate::vault::key_proof::{NewKeyWraps, SecretProof};
use crate::vault::storage::{
    atomic_replace, open_recovery_replacement_request, recovery_replacement_ready,
    replace_recovery_kit_with, seal_recovery_replacement_request, VaultKeyRotation,
    RECOVERY_REPLACEMENT_DELAY_SECS,
};
use crate::vault::types::CipherBlob;
use crate::vault::util::read_file_with_limit;
use crate::vault::{UnlockedVault, VaultResult, VaultState};

const MAX_REQUEST_BYTES: u64 = 4 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StoredRequest {
    vault_id: String,
    sealed: CipherBlob,
}

#[derive(Serialize, Clone, Debug, Default, PartialEq, Eq, ts_rs::TS)]
#[ts(export, optional_fields)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryReplacementStatus {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub requested_at: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub available_at: Option<u64>,
    pub ready: bool,
    pub time_confirmed: bool,
}

#[derive(Serialize, ts_rs::TS)]
#[ts(export, optional_fields)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryReplacementResult {
    pub recovery_kit: String,
    pub backups_remaining: Option<usize>,
    pub key_changed: bool,
}

impl std::fmt::Debug for RecoveryReplacementResult {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("RecoveryReplacementResult")
            .field("recovery_kit", &"<withheld>")
            .field("backups_remaining", &self.backups_remaining)
            .finish()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrustedTime {
    pub earliest: u64,
    pub latest: u64,
}

pub fn request_path(vault: &Path) -> VaultResult<PathBuf> {
    let parent = vault
        .parent()
        .ok_or("Sesame could not locate the vault folder.")?;
    Ok(parent.join(RECOVERY_REPLACEMENT_FILE))
}

pub fn remove_request(path: &Path) -> VaultResult<()> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err("Sesame could not cancel the recovery kit request.".into()),
    }
}

fn read_request(path: &Path, session: &UnlockedVault) -> VaultResult<Option<(Vec<u8>, u64)>> {
    let bytes = match read_file_with_limit(path, MAX_REQUEST_BYTES) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err("Sesame could not read the recovery kit request.".into()),
    };
    let current_id = session.snapshot().vault_id;
    let opened = serde_json::from_slice::<StoredRequest>(&bytes)
        .ok()
        .filter(|stored| current_id.as_deref() == Some(stored.vault_id.as_str()))
        .and_then(|stored| open_recovery_replacement_request(session, &stored.sealed).ok());
    match opened {
        Some(requested_at) => Ok(Some((bytes, requested_at))),
        None => {
            remove_request(path)?;
            Ok(None)
        }
    }
}

pub(super) fn pending_request(path: &Path, session: &UnlockedVault) -> VaultResult<Option<u64>> {
    Ok(read_request(path, session)?.map(|(_, requested_at)| requested_at))
}

pub(super) fn write_request(
    path: &Path,
    session: &UnlockedVault,
    requested_at: u64,
) -> VaultResult<()> {
    if !session.setup_complete {
        return Err("Finish recovery setup before requesting a new recovery kit.".into());
    }
    let stored = StoredRequest {
        vault_id: session
            .snapshot()
            .vault_id
            .ok_or("This vault has no identifier, so a new recovery kit cannot be requested.")?,
        sealed: seal_recovery_replacement_request(session, requested_at)?,
    };
    let bytes = serde_json::to_vec(&stored)
        .map_err(|_| "Sesame could not save the recovery kit request.".to_string())?;
    atomic_replace(path, &bytes)
}

#[cfg(test)]
pub(super) fn complete_request(
    path: &Path,
    session: &mut UnlockedVault,
    master_password: &str,
    now: u64,
    prune_backups: bool,
) -> VaultResult<VaultKeyRotation> {
    let proof = SecretProof::master_password(
        &crate::vault::key_proof::KeySettings::of(session),
        master_password,
    )?;
    let wraps = NewKeyWraps::derive(master_password)?;
    complete_request_with(
        path,
        session,
        &proof,
        &wraps,
        now,
        prune_backups,
        crate::vault::storage::VaultKeyChoice::Replace,
    )
}

pub(super) fn complete_request_with(
    path: &Path,
    session: &mut UnlockedVault,
    proof: &SecretProof,
    wraps: &NewKeyWraps,
    now: u64,
    prune_backups: bool,
    choice: crate::vault::storage::VaultKeyChoice,
) -> VaultResult<VaultKeyRotation> {
    let (stored, requested_at) =
        read_request(path, session)?.ok_or("There is no recovery kit request to complete.")?;
    if !session.setup_complete || !recovery_replacement_ready(requested_at, now) {
        return Err("The new recovery kit is not ready yet.".into());
    }
    proof.require(session, crate::vault::storage::WRONG_CURRENT_PASSWORD)?;
    remove_request(path)?;
    replace_recovery_kit_with(
        session,
        proof,
        wraps,
        requested_at,
        now,
        prune_backups,
        choice,
    )
    .inspect_err(|_| {
        let _ = atomic_replace(path, &stored);
    })
}

pub fn pending_recovery_replacement_in_state(
    state: &VaultState,
    effects: &dyn DesktopEffects,
) -> VaultResult<Option<u64>> {
    let session = state
        .session
        .lock()
        .map_err(|_| "Sesame could not read the vault session.".to_string())?;
    let session = session.as_ref().ok_or("Unlock your vault first.")?;
    pending_request(&effects.recovery_replacement_path()?, session)
}

pub fn begin_recovery_replacement_request_in_state(
    state: &VaultState,
    presence: &ReleasePresence,
    effects: &dyn DesktopEffects,
) -> VaultResult<(Option<u64>, u64)> {
    let epoch = state.session_epoch();
    presence.require(epoch)?;
    Ok((
        pending_recovery_replacement_in_state(state, effects)?,
        epoch,
    ))
}

pub fn begin_recovery_replacement_completion_in_state(
    state: &VaultState,
    presence: &ReleasePresence,
    effects: &dyn DesktopEffects,
) -> VaultResult<()> {
    require_release_presence(state, presence)?;
    pending_recovery_replacement_in_state(state, effects)?
        .ok_or_else(|| "There is no recovery kit request to complete.".to_string())?;
    Ok(())
}

pub fn write_recovery_replacement_request_in_state(
    state: &VaultState,
    effects: &dyn DesktopEffects,
    requested_at: u64,
    expected_epoch: u64,
) -> VaultResult<()> {
    let session = state
        .session
        .lock()
        .map_err(|_| "Sesame could not read the vault session.".to_string())?;
    let session = session.as_ref().ok_or("Unlock your vault first.")?;
    if state.session_epoch() != expected_epoch {
        return Err(
            "Sesame changed while preparing the recovery kit request. Request it again."
                .to_string(),
        );
    }
    write_request(&effects.recovery_replacement_path()?, session, requested_at)
}

pub fn cancel_recovery_replacement_in_state(
    state: &VaultState,
    effects: &dyn DesktopEffects,
) -> VaultResult<()> {
    let session = state
        .session
        .lock()
        .map_err(|_| "Sesame could not read the vault session.".to_string())?;
    session.as_ref().ok_or("Unlock your vault first.")?;
    remove_request(&effects.recovery_replacement_path()?)
}

pub fn complete_recovery_replacement_in_state(
    state: &VaultState,
    presence: &ReleasePresence,
    effects: &dyn DesktopEffects,
    master_password: Zeroizing<String>,
    now: u64,
    prune_backups: bool,
) -> VaultResult<RecoveryReplacementResult> {
    const LOCKED: &str = "Unlock your vault first.";
    let choice = crate::application::unlock::vault_key_choice(effects);
    drop(state.password_attempts.begin()?);
    let settings = key_settings_in_state(state, LOCKED)?;
    let proof = SecretProof::master_password(&settings, &master_password)?;
    state.pause_for_test("replacementProofDerived");
    presence.grant_with_proof(state, &proof, LOCKED)?;
    let wraps = NewKeyWraps::derive(&master_password)?;
    drop(master_password);
    state.pause_for_test("replacementDerived");
    let rotation = {
        let mut session = state
            .session
            .lock()
            .map_err(|_| "Sesame could not read the vault session.".to_string())?;
        let session = session.as_mut().ok_or(LOCKED)?;
        if choice != crate::application::unlock::vault_key_choice(effects) {
            return Err(crate::vault::key_proof::VAULT_CHANGED_DURING_CHECK.into());
        }
        let rotation = complete_request_with(
            &effects.recovery_replacement_path()?,
            session,
            &proof,
            &wraps,
            now,
            prune_backups,
            choice,
        )?;
        crate::application::release_record::open_release_record(state, session);
        rotation
    };
    retire_unlock_methods_after_key_rotation(state, effects);
    Ok(RecoveryReplacementResult {
        recovery_kit: rotation.recovery_kit,
        backups_remaining: rotation.backups_remaining,
        key_changed: rotation.key_changed,
    })
}

pub fn recovery_replacement_status(
    requested_at: Option<u64>,
    confirmed: Option<TrustedTime>,
) -> RecoveryReplacementStatus {
    let Some(requested_at) = requested_at else {
        return RecoveryReplacementStatus::default();
    };
    RecoveryReplacementStatus {
        requested_at: Some(requested_at),
        available_at: Some(requested_at.saturating_add(RECOVERY_REPLACEMENT_DELAY_SECS)),
        ready: confirmed
            .is_some_and(|time| recovery_replacement_ready(requested_at, time.earliest)),
        time_confirmed: confirmed.is_some(),
    }
}

#[cfg(test)]
mod debug_tests {
    use super::RecoveryReplacementResult;

    #[test]
    fn a_printed_replacement_result_withholds_the_recovery_kit() {
        let result = RecoveryReplacementResult {
            recovery_kit: "K7Q2M-X9P4T-H3R5W-J8L2N-F6V8C".into(),
            backups_remaining: Some(2),
            key_changed: true,
        };
        let printed = format!("{result:?}");
        assert!(!printed.contains("K7Q2M"));
        assert!(printed.contains("Some(2)"));
    }
}
