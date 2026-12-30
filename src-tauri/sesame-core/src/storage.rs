use std::collections::HashSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use sha2::{Digest, Sha256};
use zeroize::{Zeroize, Zeroizing};

use crate::crypto::{decrypt_bytes, derive_key, encrypt_bytes, serialize_payload};
use crate::key_bytes::KeyBytes;
use crate::key_proof::{KeySettings, NewKeyWraps, NewPinWrap, NewRecoveryKit, SecretProof};
use crate::last_vault::replace_vault;
use crate::loader::VaultLoader;
use crate::platform::{
    copy_private_file, create_private_dir, open_private_file, protect_for_device, replace_file,
    unprotect_for_device,
};
use crate::snapshot::duplicate_key;
use crate::{
    payload_aad_for_file,
    record_store::VaultRecordStore,
    throttle::{PersistedPinThrottle, PinAttemptGuard},
    UnlockedVault, VaultResult, MAX_VAULT_FILE_BYTES, VAULT_FORMAT_VERSION,
    VAULT_SIZE_LIMIT_MESSAGE,
};
use crate::{
    types::*,
    util::{random_id, unix_timestamp},
};

/// A PIN-enabled vault always has one; absence reads as tampering.
pub const PIN_THROTTLE_FILE: &str = "pin-throttle.sesame";

/// Absent reads as tampering, not a fresh count: setting a PIN always writes it.
pub fn read_pin_throttle_state_at(path: &Path) -> VaultResult<Option<PersistedPinThrottle>> {
    let bytes = match crate::util::read_file_with_limit(path, 16 * 1024) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) if error.kind() == std::io::ErrorKind::InvalidData => {
            return Err(
                "The PIN protection state is not valid. Use your master password instead.".into(),
            )
        }
        Err(_) => return Err("Sesame could not read the PIN protection state.".into()),
    };
    let mut plain = unprotect_for_device(&bytes).map_err(|_| {
        "This device could not open the PIN protection state. Use your master password instead."
            .to_string()
    })?;
    let state = serde_json::from_slice::<PersistedPinThrottle>(&plain).map_err(|_| {
        "The PIN protection state is not valid. Use your master password instead.".to_string()
    });
    plain.zeroize();
    state.map(Some)
}

pub fn write_pin_throttle_state_at(path: &Path, guard: &PinAttemptGuard) -> VaultResult<()> {
    let state = guard.persisted();
    let mut plain = serde_json::to_vec(&state)
        .map_err(|_| "Sesame could not save the PIN protection state.".to_string())?;
    let protected = protect_for_device(&plain)?;
    plain.zeroize();
    write_export_file(path, &protected)
}

pub fn clear_pin_throttle_state_at(path: &Path) -> VaultResult<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err("Sesame could not clear the PIN protection state.".into()),
    }
}

pub fn write_vault_file(path: &Path, file: &VaultFile) -> VaultResult<()> {
    write_vault_file_inner(path, file, true).map(|_| ())
}

/// No `.prev` copy: one would sit decryptable under the old password.
pub fn write_vault_file_without_previous(path: &Path, file: &VaultFile) -> VaultResult<()> {
    write_vault_file_inner(path, file, false).map(|_| ())
}

pub const VAULT_CHANGED_ON_DISK: &str =
    "Another program changed this vault, so Sesame did not save. Lock Sesame, unlock it again and repeat your change.";

pub(crate) type FileDigest = [u8; 32];

fn vault_file_bytes(file: &VaultFile) -> VaultResult<Vec<u8>> {
    serde_json::to_vec(file).map_err(|_| "Sesame could not save the local vault.".to_string())
}

pub(crate) fn vault_file_digest(file: &VaultFile) -> VaultResult<FileDigest> {
    Ok(Sha256::digest(vault_file_bytes(file)?).into())
}

fn require_unchanged_on_disk(session: &UnlockedVault) -> VaultResult<()> {
    let bytes = match crate::util::read_file_with_limit(&session.path, MAX_VAULT_FILE_BYTES) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::InvalidData => {
            return match fs::metadata(&session.path) {
                Ok(metadata) if metadata.len() == 0 => Ok(()),
                _ => Err(VAULT_CHANGED_ON_DISK.into()),
            }
        }
        Err(_) => return Err("Sesame could not read the local vault before saving.".into()),
    };
    if session.known_files.contains(&Sha256::digest(&bytes).into()) {
        return Ok(());
    }
    match VaultLoader::parse(&bytes) {
        Ok(file) if session.known_files.contains(&vault_file_digest(&file)?) => Ok(()),
        Ok(_) => Err(VAULT_CHANGED_ON_DISK.into()),
        Err(_) if names_a_vault_format(&bytes) => Err(VAULT_CHANGED_ON_DISK.into()),
        Err(_) => Ok(()),
    }
}

fn names_a_vault_format(bytes: &[u8]) -> bool {
    serde_json::from_slice::<serde_json::Value>(bytes)
        .is_ok_and(|value| value.get("formatVersion").is_some())
}

fn write_vault_file_inner(
    path: &Path,
    file: &VaultFile,
    retain_previous: bool,
) -> VaultResult<FileDigest> {
    let bytes = vault_file_bytes(file)?;
    if bytes.len() as u64 > MAX_VAULT_FILE_BYTES {
        return Err(VAULT_SIZE_LIMIT_MESSAGE.into());
    }
    let parent = path
        .parent()
        .ok_or("Sesame could not find the local vault folder.")?;
    create_private_dir(parent)?;
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("Sesame could not read the local vault file name.")?;
    let tmp_path = parent.join(format!(".{name}.{}.tmp", random_id()));
    let mut tmp = open_private_file(&tmp_path)?;
    let written = tmp.write_all(&bytes).and_then(|_| tmp.sync_all());
    drop(tmp);

    let outcome: VaultResult<()> = if written.is_err() {
        Err("Sesame could not write the local vault.".into())
    } else {
        (|| {
            if retain_previous && path.exists() {
                let previous = path.with_extension("sesame.prev");
                copy_private_file(path, &previous)
                    .map_err(|_| "Sesame could not protect the previous vault copy.".to_string())?;
            } else if !retain_previous {
                match fs::remove_file(path.with_extension("sesame.prev")) {
                    Ok(()) => {}
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                    Err(_) => {
                        return Err("Sesame could not remove the previous vault wrapper.".into())
                    }
                }
            }
            replace_vault(path, &bytes, || replace_file(&tmp_path, path))
        })()
    };
    if outcome.is_err() {
        let _ = fs::remove_file(&tmp_path);
    }
    outcome.map(|()| Sha256::digest(&bytes).into())
}

pub fn persist_session(session: &mut UnlockedVault) -> VaultResult<()> {
    if !session.setup_complete {
        return Err("Verify your recovery kit before using this vault.".into());
    }
    let payload = session.open_payload()?;
    persist_payload(session, payload.clone(), true)
}

pub fn persist_session_without_previous(session: &mut UnlockedVault) -> VaultResult<()> {
    if !session.setup_complete {
        return Err("Verify your recovery kit before using this vault.".into());
    }
    let payload = session.open_payload()?;
    persist_payload(session, payload.clone(), false)
}

pub const UPGRADE_NOT_SAVED: &str =
    "Sesame has not finished upgrading this vault. Lock Sesame, unlock it again, and try once more.";

fn persist_payload(
    session: &mut UnlockedVault,
    mut next_payload: VaultPayload,
    keep_previous: bool,
) -> VaultResult<()> {
    if session.format_upgrade_pending
        && !keep_previous
        && (session.setup_complete || !pending_setup_is_empty(session)?)
    {
        next_payload.zeroize();
        return Err(UPGRADE_NOT_SAVED.into());
    }
    let result = (|| {
        require_unchanged_on_disk(session)?;
        next_payload.revision += 1;
        let next_records = VaultRecordStore::from_payload(&next_payload)?;
        let payload_aad = payload_aad_for_file(VAULT_FORMAT_VERSION, session.setup_complete)?;
        let serialized_payload = serialize_payload(&next_payload)?;
        let encrypted_payload =
            session.expose_vault_key(|key| encrypt_bytes(key, &serialized_payload, payload_aad))?;
        let file = VaultFile {
            format_version: VAULT_FORMAT_VERSION,
            kdf: session.kdf.clone(),
            key_wrap: session.key_wrap.clone(),
            legacy_device_wrap: session.legacy_device_wrap.clone(),
            recovery_kdf: session.recovery_kdf.clone(),
            recovery_wrap: session.recovery_wrap.clone(),
            pin_wrap: session.pin_wrap.clone(),
            hello_wrap: session.hello_wrap.clone(),
            setup_complete: session.setup_complete,
            payload: encrypted_payload,
        };
        if keep_previous && session.format_upgrade_pending {
            crate::backup::preserve_vault_before_upgrade(&session.path)?;
        }
        let saved = write_vault_file_inner(&session.path, &file, keep_previous)?;
        session.known_files = [saved; 2];
        session.format_upgrade_pending = false;
        session.records = next_records;
        Ok(())
    })();
    next_payload.zeroize();
    result
}

fn pending_setup_is_empty(session: &UnlockedVault) -> VaultResult<bool> {
    let payload = session.open_payload()?;
    Ok(payload.folders.is_empty()
        && payload.entries.is_empty()
        && payload.identities.is_empty()
        && payload.secure_notes.is_empty()
        && payload.cards.is_empty()
        && payload.wifi_networks.is_empty()
        && payload.ssh_keys.is_empty()
        && payload.software_licenses.is_empty()
        && payload.documents.is_empty()
        && payload.custom_records.is_empty()
        && payload.trash.is_empty()
        && payload.history.is_empty())
}

/// Replaces the abandoned kit; only the new one can finish or recover the pending vault.
pub fn resume_recovery_setup_for_session(session: &mut UnlockedVault) -> VaultResult<String> {
    let recovery = NewRecoveryKit::generate()?;
    resume_recovery_setup_with(session, &recovery)
}

pub fn resume_recovery_setup_with(
    session: &mut UnlockedVault,
    recovery: &NewRecoveryKit,
) -> VaultResult<String> {
    if session.setup_complete {
        return Err("This vault has already finished recovery setup.".into());
    }
    if !pending_setup_is_empty(session)? {
        return Err("This unfinished vault contains data and cannot restart setup safely.".into());
    }

    let (recovery_kdf, recovery_wrap) = session.expose_vault_key(|key| recovery.seal(key))?;

    let previous_kdf = session.recovery_kdf.replace(recovery_kdf);
    let previous_wrap = session.recovery_wrap.replace(recovery_wrap);
    let payload = session.open_payload()?;
    if let Err(error) = persist_payload(session, payload.clone(), false) {
        session.recovery_kdf = previous_kdf;
        session.recovery_wrap = previous_wrap;
        return Err(error);
    }
    Ok(recovery.kit_for_display())
}

pub const WRONG_RECOVERY_KIT: &str = "That recovery kit is not correct.";
pub const WRONG_CURRENT_PASSWORD: &str = "Your current master password is not correct.";

pub struct RotationCredentials<'a> {
    pub current_password: Option<&'a str>,
    pub recovery_kit: Option<&'a str>,
}

/// The kit must authenticate before the completion bit, which selects the payload AEAD, changes.
pub fn complete_recovery_setup_for_session(
    session: &mut UnlockedVault,
    recovery_kit: &str,
) -> VaultResult<()> {
    let proof = SecretProof::recovery_kit(&KeySettings::of(session), recovery_kit)?;
    complete_recovery_setup_with(session, &proof)
}

pub fn complete_recovery_setup_with(
    session: &mut UnlockedVault,
    proof: &SecretProof,
) -> VaultResult<()> {
    if session.setup_complete {
        return Err("This vault has already finished recovery setup.".into());
    }
    proof.require(session, WRONG_RECOVERY_KIT)?;

    session.setup_complete = true;
    if let Err(error) = persist_session(session) {
        session.setup_complete = false;
        return Err(error);
    }
    Ok(())
}

pub const RECOVERY_REPLACEMENT_DELAY_SECS: u64 = 72 * 60 * 60;
const RECOVERY_REPLACEMENT_AAD: &[u8] = b"sesame:recovery-replacement:v1:";

fn recovery_replacement_aad(session: &UnlockedVault) -> VaultResult<Vec<u8>> {
    let vault_id = session
        .snapshot()
        .vault_id
        .ok_or("This vault has no identifier, so a new recovery kit cannot be requested.")?;
    Ok([RECOVERY_REPLACEMENT_AAD, vault_id.as_bytes()].concat())
}

pub fn seal_recovery_replacement_request(
    session: &UnlockedVault,
    requested_at: u64,
) -> VaultResult<CipherBlob> {
    let aad = recovery_replacement_aad(session)?;
    session.expose_vault_key(|key| encrypt_bytes(key, &requested_at.to_be_bytes(), &aad))
}

pub fn open_recovery_replacement_request(
    session: &UnlockedVault,
    sealed: &CipherBlob,
) -> VaultResult<u64> {
    let aad = recovery_replacement_aad(session)?;
    let opened = session
        .expose_vault_key(|key| decrypt_bytes(key, sealed, &aad))
        .map_err(|_| "The recovery kit request does not belong to this vault.".to_string())?;
    let bytes: [u8; 8] = opened
        .as_slice()
        .try_into()
        .map_err(|_| "The recovery kit request is not valid.".to_string())?;
    Ok(u64::from_be_bytes(bytes))
}

pub fn recovery_replacement_ready(requested_at: u64, now: u64) -> bool {
    now >= requested_at && now - requested_at >= RECOVERY_REPLACEMENT_DELAY_SECS
}

pub struct VaultKeyRotation {
    pub recovery_kit: String,
    pub backups_remaining: Option<usize>,
    pub key_changed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VaultKeyChoice {
    Replace,
    Keep,
}

fn prune_local_backups(session: &UnlockedVault) -> Option<usize> {
    crate::backup::prune_vault_backups(&session.path)
        .ok()
        .map(|outcome| outcome.remaining)
}

pub fn replace_recovery_kit_for_session(
    session: &mut UnlockedVault,
    master_password: &str,
    requested_at: u64,
    now: u64,
    prune_backups: bool,
) -> VaultResult<VaultKeyRotation> {
    let proof = SecretProof::master_password(&KeySettings::of(session), master_password)?;
    proof.require(session, WRONG_CURRENT_PASSWORD)?;
    let wraps = NewKeyWraps::derive(master_password)?;
    replace_recovery_kit_with(
        session,
        &proof,
        &wraps,
        requested_at,
        now,
        prune_backups,
        VaultKeyChoice::Replace,
    )
}

pub fn replace_recovery_kit_with(
    session: &mut UnlockedVault,
    proof: &SecretProof,
    wraps: &NewKeyWraps,
    requested_at: u64,
    now: u64,
    prune_backups: bool,
    choice: VaultKeyChoice,
) -> VaultResult<VaultKeyRotation> {
    if !session.setup_complete {
        return Err("Finish recovery setup before replacing the recovery kit.".into());
    }
    if !recovery_replacement_ready(requested_at, now) {
        return Err("The new recovery kit is not ready yet.".into());
    }
    proof.require(session, WRONG_CURRENT_PASSWORD)?;

    let recovery_kit = change_vault_wraps_with(session, wraps, choice)?;
    let backups_remaining = prune_backups
        .then(|| prune_local_backups(session))
        .flatten();
    Ok(VaultKeyRotation {
        recovery_kit,
        backups_remaining,
        key_changed: choice == VaultKeyChoice::Replace,
    })
}

pub struct RotationProofs {
    current: Option<SecretProof>,
    recovery_kit: Option<SecretProof>,
}

impl RotationProofs {
    pub fn confirm(&self, session: &UnlockedVault) -> VaultResult<()> {
        if let Some(current) = self.current.as_ref() {
            current.require(session, WRONG_CURRENT_PASSWORD)?;
        }
        if let Some(recovery_kit) = self.recovery_kit.as_ref() {
            recovery_kit.require(session, WRONG_RECOVERY_KIT)?;
        }
        Ok(())
    }
}

pub fn prove_rotation_credentials(
    settings: &KeySettings,
    credentials: RotationCredentials<'_>,
    new_password: &str,
) -> VaultResult<RotationProofs> {
    crate::password_analysis::check_new_master_password(new_password)?;

    let current_password = credentials
        .current_password
        .filter(|password| !password.is_empty());
    let recovery_kit = credentials
        .recovery_kit
        .filter(|kit| !kit.trim().is_empty());
    if settings.has_recovery() {
        let recovery_kit =
            recovery_kit.ok_or("Enter your recovery kit to change the master password.")?;
        let current = current_password
            .map(|password| SecretProof::master_password(settings, password))
            .transpose()?;
        Ok(RotationProofs {
            current,
            recovery_kit: Some(SecretProof::recovery_kit(settings, recovery_kit)?),
        })
    } else {
        let current_password =
            current_password.ok_or("Enter your current master password to change it.")?;
        Ok(RotationProofs {
            current: Some(SecretProof::master_password(settings, current_password)?),
            recovery_kit: None,
        })
    }
}

/// Atomic rotation of password, kit, and data key; PIN and Hello wraps are dropped because they protect the retired key.
pub fn rotate_master_password_for_session(
    session: &mut UnlockedVault,
    credentials: RotationCredentials<'_>,
    new_password: &str,
) -> VaultResult<VaultKeyRotation> {
    let proofs = prove_rotation_credentials(&KeySettings::of(session), credentials, new_password)?;
    proofs.confirm(session)?;
    let wraps = NewKeyWraps::derive(new_password)?;
    commit_master_password_rotation(session, &proofs, &wraps, VaultKeyChoice::Replace)
}

pub fn commit_master_password_rotation(
    session: &mut UnlockedVault,
    proofs: &RotationProofs,
    wraps: &NewKeyWraps,
    choice: VaultKeyChoice,
) -> VaultResult<VaultKeyRotation> {
    proofs.confirm(session)?;
    let recovery_kit = change_vault_wraps_with(session, wraps, choice)?;
    Ok(VaultKeyRotation {
        recovery_kit,
        backups_remaining: prune_local_backups(session),
        key_changed: choice == VaultKeyChoice::Replace,
    })
}

fn change_vault_wraps_with(
    session: &mut UnlockedVault,
    wraps: &NewKeyWraps,
    choice: VaultKeyChoice,
) -> VaultResult<String> {
    match choice {
        VaultKeyChoice::Replace => rotate_vault_key_with(session, wraps),
        VaultKeyChoice::Keep => rewrap_vault_key_with(session, wraps),
    }
}

fn rewrap_vault_key_with(session: &mut UnlockedVault, wraps: &NewKeyWraps) -> VaultResult<String> {
    let (new_kdf, new_key_wrap) = session.expose_vault_key(|key| wraps.master().seal(key))?;
    let (new_recovery_kdf, new_recovery_wrap) =
        session.expose_vault_key(|key| wraps.recovery().seal(key))?;
    let recovery_kit_for_display = wraps.recovery().kit_for_display();

    let previous_kdf = std::mem::replace(&mut session.kdf, new_kdf);
    let previous_key_wrap = std::mem::replace(&mut session.key_wrap, new_key_wrap);
    let previous_recovery_kdf = session.recovery_kdf.replace(new_recovery_kdf);
    let previous_recovery_wrap = session.recovery_wrap.replace(new_recovery_wrap);
    let previous_pin_wrap = session.pin_wrap.take();
    let previous_hello_wrap = session.hello_wrap.take();

    if let Err(error) = persist_session_without_previous(session) {
        session.kdf = previous_kdf;
        session.key_wrap = previous_key_wrap;
        session.recovery_kdf = previous_recovery_kdf;
        session.recovery_wrap = previous_recovery_wrap;
        session.pin_wrap = previous_pin_wrap;
        session.hello_wrap = previous_hello_wrap;
        return Err(error);
    }
    if let Some(old) = previous_hello_wrap {
        crate::windows_hello::delete_key(&old.key_name);
    }
    Ok(recovery_kit_for_display)
}

pub const NO_PIN_TO_REMOVE: &str = "This vault has no PIN to remove.";
pub const PIN_REMOVAL_NEEDS_KIT: &str =
    "Finish recovery setup before removing the PIN, because removing it needs your recovery kit.";

pub struct PinRevocationProofs {
    master_password: SecretProof,
    recovery_kit: SecretProof,
}

impl PinRevocationProofs {
    pub fn master_password(&self) -> &SecretProof {
        &self.master_password
    }

    pub fn recovery_kit(&self) -> &SecretProof {
        &self.recovery_kit
    }

    pub fn confirm(&self, session: &UnlockedVault) -> VaultResult<()> {
        self.master_password
            .require(session, WRONG_CURRENT_PASSWORD)?;
        self.recovery_kit.require(session, WRONG_RECOVERY_KIT)
    }
}

pub fn require_removable_pin(session: &UnlockedVault) -> VaultResult<()> {
    if session.pin_wrap.is_none() {
        return Err(NO_PIN_TO_REMOVE.into());
    }
    if !session.setup_complete || session.recovery_wrap.is_none() {
        return Err(PIN_REMOVAL_NEEDS_KIT.into());
    }
    Ok(())
}

pub fn prove_pin_revocation(
    settings: &KeySettings,
    master_password: &str,
    recovery_kit: &str,
) -> VaultResult<PinRevocationProofs> {
    if !settings.has_recovery() {
        return Err(PIN_REMOVAL_NEEDS_KIT.into());
    }
    Ok(PinRevocationProofs {
        master_password: SecretProof::master_password(settings, master_password)?,
        recovery_kit: SecretProof::recovery_kit(settings, recovery_kit)?,
    })
}

pub fn revoke_unlock_pin_with(
    session: &mut UnlockedVault,
    proofs: &PinRevocationProofs,
    wraps: &NewKeyWraps,
) -> VaultResult<Option<usize>> {
    require_removable_pin(session)?;
    proofs.confirm(session)?;
    let unchanged_kit = Zeroizing::new(rotate_vault_key_with(session, wraps)?);
    drop(unchanged_kit);
    Ok(prune_local_backups(session))
}

pub fn drop_unlock_pin_with(
    session: &mut UnlockedVault,
    proofs: &PinRevocationProofs,
) -> VaultResult<()> {
    require_removable_pin(session)?;
    proofs.confirm(session)?;
    remove_pin_for_session(session)
}

fn rotate_vault_key_with(session: &mut UnlockedVault, wraps: &NewKeyWraps) -> VaultResult<String> {
    let new_vault_key = KeyBytes::random()?;

    let (new_kdf, new_key_wrap) = wraps.master().seal(&new_vault_key)?;
    let (new_recovery_kdf, new_recovery_wrap) = wraps.recovery().seal(&new_vault_key)?;
    let recovery_kit_for_display = wraps.recovery().kit_for_display();

    let vault_id = session.vault_id().unwrap_or_default().to_string();
    let next_pending =
        crate::pending_change::stage_for_new_key(session, &new_vault_key, &vault_id)?;
    let protected_new_key = crate::vault_key::VaultKey::new(&new_vault_key)?;
    let previous_key = session.replace_vault_key(protected_new_key);
    let previous_kdf = std::mem::replace(&mut session.kdf, new_kdf);
    let previous_key_wrap = std::mem::replace(&mut session.key_wrap, new_key_wrap);
    let previous_recovery_kdf = session.recovery_kdf.replace(new_recovery_kdf);
    let previous_recovery_wrap = session.recovery_wrap.replace(new_recovery_wrap);
    let previous_pin_wrap = session.pin_wrap.take();
    let previous_hello_wrap = session.hello_wrap.take();

    if let Err(error) = persist_session_without_previous(session) {
        crate::pending_change::abandon_new_key(session, next_pending);
        session.replace_vault_key(previous_key);
        session.kdf = previous_kdf;
        session.key_wrap = previous_key_wrap;
        session.recovery_kdf = previous_recovery_kdf;
        session.recovery_wrap = previous_recovery_wrap;
        session.pin_wrap = previous_pin_wrap;
        session.hello_wrap = previous_hello_wrap;
        return Err(error);
    }
    crate::pending_change::finish_new_key(session, next_pending);
    if let Some(old) = previous_hello_wrap {
        crate::windows_hello::delete_key(&old.key_name);
    }
    Ok(recovery_kit_for_display)
}

pub fn set_pin_for_session(session: &mut UnlockedVault, pin: &str) -> VaultResult<()> {
    let wrap = NewPinWrap::prepare(pin)?;
    set_pin_with(session, &wrap)
}

pub fn set_pin_with(session: &mut UnlockedVault, wrap: &NewPinWrap) -> VaultResult<()> {
    let pin_wrap = session.expose_vault_key(|key| wrap.seal(key))?;
    let previous = session.pin_wrap.replace(pin_wrap);
    if let Err(error) = persist_session_without_previous(session) {
        session.pin_wrap = previous;
        return Err(error);
    }
    Ok(())
}

pub fn remove_pin_for_session(session: &mut UnlockedVault) -> VaultResult<()> {
    let previous = session.pin_wrap.take();
    if let Err(error) = persist_session_without_previous(session) {
        session.pin_wrap = previous;
        return Err(error);
    }
    Ok(())
}

/// The old KSP key is deleted only after the file no longer references it.
pub fn set_hello_for_session(session: &mut UnlockedVault, wrap: HelloWrap) -> VaultResult<()> {
    set_hello_with(session, wrap, crate::windows_hello::delete_key)
}

fn set_hello_with(
    session: &mut UnlockedVault,
    wrap: HelloWrap,
    delete_key: impl Fn(&str),
) -> VaultResult<()> {
    let new_key = wrap.key_name.clone();
    let previous = session.hello_wrap.replace(wrap);
    let reused = previous.as_ref().is_some_and(|old| old.key_name == new_key);
    if let Err(error) = persist_session_without_previous(session) {
        session.hello_wrap = previous;
        if !reused && saved_vault_leaves_out_hello_key(&session.path, &new_key) {
            delete_key(&new_key);
        }
        return Err(error);
    }
    if let Some(old) = previous.filter(|_| !reused) {
        delete_key(&old.key_name);
    }
    Ok(())
}

fn saved_vault_leaves_out_hello_key(path: &Path, key_name: &str) -> bool {
    match VaultLoader::read(path) {
        Ok(file) => file.hello_wrap.is_none_or(|wrap| wrap.key_name != key_name),
        Err(_) => false,
    }
}

/// KSP key deleted only after the vault remains usable by password or kit.
pub fn remove_hello_for_session(session: &mut UnlockedVault) -> VaultResult<()> {
    let previous = session.hello_wrap.take();
    if let Err(error) = persist_session_without_previous(session) {
        session.hello_wrap = previous;
        return Err(error);
    }
    if let Some(old) = previous {
        crate::windows_hello::delete_key(&old.key_name);
    }
    Ok(())
}

pub const MIN_PIN_DIGITS: usize = 6;
pub const MAX_PIN_DIGITS: usize = 12;

pub fn validate_unlock_pin(pin: &str) -> VaultResult<()> {
    if !(MIN_PIN_DIGITS..=MAX_PIN_DIGITS).contains(&pin.len())
        || !pin.bytes().all(|value| value.is_ascii_digit())
    {
        return Err(format!(
            "Use a PIN of {MIN_PIN_DIGITS} to {MAX_PIN_DIGITS} digits."
        ));
    }
    Ok(())
}

/// Only for choosing a PIN. Unlocking still accepts whatever was already set,
/// so tightening this never locks anyone out of a vault they already have.
pub fn validate_new_unlock_pin(pin: &str) -> VaultResult<()> {
    validate_unlock_pin(pin)?;
    let digits: Vec<u8> = pin.bytes().map(|value| value - b'0').collect();
    if digits.windows(2).all(|pair| pair[0] == pair[1]) {
        return Err("Choose a PIN that is not one digit repeated.".into());
    }
    let ascending = digits.windows(2).all(|pair| pair[1] == (pair[0] + 1) % 10);
    let descending = digits.windows(2).all(|pair| pair[0] == (pair[1] + 1) % 10);
    if ascending || descending {
        return Err("Choose a PIN that is not a run of digits in order.".into());
    }
    Ok(())
}

pub(crate) fn pin_secret(pin: &str, pepper: &[u8]) -> Zeroizing<String> {
    let encoded = Zeroizing::new(URL_SAFE_NO_PAD.encode(pepper));
    let mut secret = Zeroizing::new(String::with_capacity(pin.len() + 1 + encoded.len()));
    secret.push_str(pin);
    secret.push(':');
    secret.push_str(&encoded);
    secret
}

pub fn derive_pin_wrapping_key(pin: &str, pin_wrap: &PinWrap) -> VaultResult<KeyBytes> {
    validate_unlock_pin(pin)?;
    let protected_pepper = URL_SAFE_NO_PAD
        .decode(&pin_wrap.protected_pepper)
        .map_err(|_| "The PIN unlock data is invalid. Use another unlock method.".to_string())?;
    let pepper = Zeroizing::new(
        unprotect_for_device(&protected_pepper)
            .map_err(|error| format!("PIN unlock is unavailable. {error}"))?,
    );
    let secret = pin_secret(pin, &pepper);
    derive_key(secret.as_str(), &pin_wrap.kdf)
}

pub fn commit_payload_change(
    session: &mut UnlockedVault,
    next_payload: VaultPayload,
) -> VaultResult<()> {
    persist_payload(session, next_payload, true)
}

pub fn commit_payload_change_without_previous(
    session: &mut UnlockedVault,
    next_payload: VaultPayload,
) -> VaultResult<()> {
    persist_payload(session, next_payload, false)
}

pub fn payload_without_login(payload: &VaultPayload, id: &str) -> VaultResult<VaultPayload> {
    if !payload.entries.iter().any(|entry| entry.id == id) {
        return Err("That saved login no longer exists.".into());
    }
    let mut next_payload = payload.clone();
    next_payload.entries.retain(|entry| entry.id != id);
    Ok(next_payload)
}

pub fn payload_with_saved_login(
    payload: &VaultPayload,
    mut updated: VaultEntry,
    password: Option<String>,
    now: u64,
) -> VaultResult<VaultPayload> {
    let mut next_payload = payload.clone();
    let existing = next_payload
        .entries
        .iter_mut()
        .find(|entry| entry.id == updated.id)
        .ok_or("That saved login no longer exists.")?;
    let previous = existing.clone();
    match password {
        None => {
            updated.password = previous.password.clone();
            updated.password_updated_at = previous.password_updated_at;
        }
        Some(password) => {
            updated.password_updated_at =
                if password == previous.password && previous.password_updated_at > 0 {
                    previous.password_updated_at
                } else {
                    now
                };
            updated.password = password;
        }
    }
    updated.updated_at = now;
    updated.revision = previous.revision.saturating_add(1);
    *existing = updated;
    crate::history::capture_history(&mut next_payload, TaggedItem::Login(previous));
    Ok(next_payload)
}

pub fn payload_with_login_folders(
    payload: &VaultPayload,
    ids: &HashSet<String>,
    folder: &str,
) -> VaultResult<VaultPayload> {
    let mut next_payload = payload.clone();
    let folder_id = ensure_folder_named(&mut next_payload, folder)?;
    let now = unix_timestamp();
    for id in ids {
        let item = next_payload
            .item_metadata_mut(id)
            .ok_or("One of the selected items no longer exists.")?;
        item.set_item_folder_id(folder_id.clone());
        item.mark_item_changed(now);
    }
    Ok(next_payload)
}

pub fn payload_with_item_folder_id(
    payload: &VaultPayload,
    ids: &HashSet<String>,
    folder_id: Option<&str>,
) -> VaultResult<VaultPayload> {
    let mut next_payload = payload.clone();
    let folder_id = folder_id.map(str::trim).filter(|id| !id.is_empty());
    if folder_id.is_some_and(|id| !next_payload.folders.iter().any(|folder| folder.id == id)) {
        return Err("That folder no longer exists.".into());
    }
    let now = unix_timestamp();
    for id in ids {
        let item = next_payload
            .item_metadata_mut(id)
            .ok_or("One of the selected items no longer exists.")?;
        item.set_item_folder_id(folder_id.map(str::to_string));
        item.mark_item_changed(now);
    }
    Ok(next_payload)
}

/// A supplied ID must already exist; callers never create arbitrary IDs.
pub fn materialize_entry_folder(
    payload: &mut VaultPayload,
    entry: &mut VaultEntry,
) -> VaultResult<()> {
    if let Some(folder_id) = entry
        .folder_id
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty())
    {
        if !payload.folders.iter().any(|folder| folder.id == folder_id) {
            return Err("That folder no longer exists.".into());
        }
        entry.folder_id = Some(folder_id.to_string());
        entry.folder.clear();
        return Ok(());
    }

    entry.folder_id = ensure_folder_named(payload, &entry.folder)?;
    entry.folder.clear();
    Ok(())
}

pub fn ensure_folder_named(payload: &mut VaultPayload, name: &str) -> VaultResult<Option<String>> {
    let name = name.trim();
    if name.is_empty() {
        return Ok(None);
    }
    if name.chars().count() > 100 {
        return Err("Keep folder names under 100 characters.".into());
    }
    if let Some(folder) = payload
        .folders
        .iter()
        .find(|folder| folder.name.eq_ignore_ascii_case(name))
    {
        return Ok(Some(folder.id.clone()));
    }
    let id = random_id();
    payload.folders.push(Folder {
        id: id.clone(),
        name: name.to_string(),
    });
    Ok(Some(id))
}

pub fn create_folder_in_payload(payload: &VaultPayload, name: &str) -> VaultResult<VaultPayload> {
    let mut next_payload = payload.clone();
    let before = next_payload.folders.len();
    ensure_folder_named(&mut next_payload, name)?;
    if next_payload.folders.len() == before {
        return Err("A folder with that name already exists.".into());
    }
    Ok(next_payload)
}

pub fn rename_folder_in_payload(
    payload: &VaultPayload,
    folder_id: &str,
    name: &str,
) -> VaultResult<VaultPayload> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Give this folder a name.".into());
    }
    if name.chars().count() > 100 {
        return Err("Keep folder names under 100 characters.".into());
    }
    if payload
        .folders
        .iter()
        .any(|folder| folder.id != folder_id && folder.name.eq_ignore_ascii_case(name))
    {
        return Err("A folder with that name already exists.".into());
    }
    let mut next_payload = payload.clone();
    let folder = next_payload
        .folders
        .iter_mut()
        .find(|folder| folder.id == folder_id)
        .ok_or("That folder no longer exists.")?;
    folder.name = name.to_string();
    Ok(next_payload)
}

pub fn delete_folder_from_payload(
    payload: &VaultPayload,
    folder_id: &str,
) -> VaultResult<VaultPayload> {
    if !payload.folders.iter().any(|folder| folder.id == folder_id) {
        return Err("That folder no longer exists.".into());
    }
    let mut next_payload = payload.clone();
    next_payload.folders.retain(|folder| folder.id != folder_id);
    let now = unix_timestamp();
    let mut filed = Vec::new();
    for id in next_payload.active_item_ids() {
        if next_payload
            .item_metadata_mut(&id)
            .and_then(|item| item.item_folder_id())
            .is_some_and(|item_folder| item_folder == folder_id)
        {
            filed.push(id);
        }
    }
    for id in filed {
        if let Some(item) = next_payload.item_metadata_mut(&id) {
            item.set_item_folder_id(None);
            item.mark_item_changed(now);
        }
    }
    for trashed in &mut next_payload.trash {
        if trashed.item.metadata().item_folder_id() == Some(folder_id) {
            trashed.item.metadata_mut().set_item_folder_id(None);
        }
    }
    for entry in &mut next_payload.history {
        if entry.item.metadata().item_folder_id() == Some(folder_id) {
            entry.item.metadata_mut().set_item_folder_id(None);
        }
    }
    Ok(next_payload)
}

pub fn payload_with_item_favourite(
    payload: &VaultPayload,
    id: &str,
    favourite: bool,
) -> VaultResult<VaultPayload> {
    let mut next_payload = payload.clone();
    let item = next_payload
        .item_metadata_mut(id)
        .ok_or("That saved item no longer exists.")?;
    item.set_item_favourite(favourite);
    item.mark_item_changed(unix_timestamp());
    Ok(next_payload)
}

pub const MAX_ITEM_TAG_LENGTH: usize = 50;

pub fn payload_with_added_item_tag(
    payload: &VaultPayload,
    ids: &HashSet<String>,
    tag: &str,
) -> VaultResult<VaultPayload> {
    let tag = tag.trim();
    if tag.is_empty() {
        return Err("Enter a tag to add.".into());
    }
    if tag.chars().count() > MAX_ITEM_TAG_LENGTH {
        return Err(format!("Keep tags under {MAX_ITEM_TAG_LENGTH} characters."));
    }
    let mut next_payload = payload.clone();
    let now = unix_timestamp();
    for id in ids {
        let item = next_payload
            .item_metadata_mut(id)
            .ok_or("One of the selected items no longer exists.")?;
        if !item
            .item_tags()
            .iter()
            .any(|existing| existing.eq_ignore_ascii_case(tag))
        {
            item.item_tags_mut().push(tag.to_string());
        }
        item.mark_item_changed(now);
    }
    Ok(next_payload)
}

pub fn payload_with_recorded_item_use(
    payload: &VaultPayload,
    id: &str,
) -> VaultResult<VaultPayload> {
    let mut next_payload = payload.clone();
    let now = unix_timestamp();
    let item = next_payload
        .item_metadata_mut(id)
        .ok_or("That saved item no longer exists.")?;
    item.set_item_last_used_at(Some(now));
    item.mark_item_changed(now);
    Ok(next_payload)
}

pub fn merged_duplicate_payload(
    payload: &VaultPayload,
    keep_id: &str,
    remove_ids: &[String],
    choices: &MergeChoices,
) -> VaultResult<VaultPayload> {
    if remove_ids.is_empty() {
        return Err("Choose at least one duplicate to merge.".into());
    }
    if remove_ids.len() > payload.entries.len() {
        return Err("Too many duplicate logins were selected.".into());
    }

    let mut selected_ids = HashSet::new();
    for id in remove_ids {
        if id.is_empty() {
            return Err("One of the selected duplicate logins is invalid.".into());
        }
        if id == keep_id {
            return Err("The login being kept cannot also be removed.".into());
        }
        if !selected_ids.insert(id.as_str()) {
            return Err("The same duplicate login was selected more than once.".into());
        }
    }

    let kept = payload
        .entries
        .iter()
        .find(|entry| entry.id == keep_id)
        .ok_or("The login you chose to keep no longer exists.")?;
    let kept_key = duplicate_key(kept);
    if kept_key == ":" {
        return Err(
            "These logins need a website or username before they can be merged safely.".into(),
        );
    }

    let origin = |url: &str| crate::util::saved_web_url(url).map(|url| url.origin());
    let kept_origin = origin(&kept.url);
    let mut removed_entries = Vec::with_capacity(remove_ids.len());
    for id in remove_ids {
        let entry = payload
            .entries
            .iter()
            .find(|entry| entry.id == *id)
            .ok_or("One of the duplicate logins no longer exists.")?;
        if duplicate_key(entry) != kept_key
            || origin(&entry.url) != kept_origin
            || kept
                .urls
                .iter()
                .chain(&entry.urls)
                .any(|url| origin(url).is_none_or(|value| Some(&value) != kept_origin.as_ref()))
        {
            return Err("Only logins for the same website and username can be merged.".into());
        }
        removed_entries.push(entry);
    }

    let group: Vec<&VaultEntry> = std::iter::once(kept)
        .chain(removed_entries.iter().copied())
        .collect();
    // A choice must name an entry inside this group: the merge never pulls from an unrelated login.
    let chosen = |choice: &Option<String>| -> VaultResult<Option<&VaultEntry>> {
        match choice.as_deref().map(str::trim).filter(|id| !id.is_empty()) {
            None => Ok(None),
            Some(id) => group
                .iter()
                .copied()
                .find(|entry| entry.id == id)
                .map(Some)
                .ok_or_else(|| {
                    "A field was taken from a login that is not part of this merge.".to_string()
                }),
        }
    };

    let mut merged = kept.clone();
    if let Some(source) = chosen(&choices.title)? {
        merged.title = source.title.clone();
    }
    if let Some(source) = chosen(&choices.url)? {
        merged.url = source.url.clone();
    }
    if let Some(source) = chosen(&choices.username)? {
        merged.username = source.username.clone();
    }
    if let Some(source) = chosen(&choices.email)? {
        merged.email = source.email.clone();
    }
    if let Some(source) = chosen(&choices.password)? {
        merged.password = source.password.clone();
    }
    if let Some(source) = chosen(&choices.totp)? {
        merged.totp = source.totp.clone();
    }
    if let Some(source) = chosen(&choices.notes)? {
        merged.notes = source.notes.clone();
    }
    if let Some(source) = chosen(&choices.recovery_email)? {
        merged.recovery_email = source.recovery_email.clone();
    }
    if let Some(source) = chosen(&choices.recovery_phone)? {
        merged.recovery_phone = source.recovery_phone.clone();
    }
    if let Some(source) = chosen(&choices.match_rule)? {
        merged.match_rule = source.match_rule;
    }
    let chosen_backup_codes = chosen(&choices.backup_codes)?;
    if let Some(source) = chosen_backup_codes {
        merged.backup_codes = source.backup_codes.clone();
    }
    let chosen_custom_fields = chosen(&choices.custom_fields)?;
    if let Some(source) = chosen_custom_fields {
        merged.custom_fields = source.custom_fields.clone();
    }

    // Undecided fields keep the survivor's value, blanks filled from the first duplicate.
    for source in &removed_entries {
        if choices.title.is_none() {
            fill_string_if_blank(&mut merged.title, &source.title);
        }
        if choices.url.is_none() {
            fill_string_if_blank(&mut merged.url, &source.url);
        }
        if choices.username.is_none() {
            fill_string_if_blank(&mut merged.username, &source.username);
        }
        if choices.email.is_none() {
            fill_string_if_blank(&mut merged.email, &source.email);
        }
        if choices.password.is_none() {
            fill_string_if_blank(&mut merged.password, &source.password);
        }
        if merged.folder_id.is_none() {
            merged.folder_id = source.folder_id.clone();
        }
        if choices.totp.is_none() {
            fill_option_if_blank(&mut merged.totp, &source.totp);
        }
        if !merged.recovery_not_applicable {
            if choices.recovery_email.is_none() {
                fill_option_if_blank(&mut merged.recovery_email, &source.recovery_email);
            }
            if choices.recovery_phone.is_none() {
                fill_option_if_blank(&mut merged.recovery_phone, &source.recovery_phone);
            }
            if chosen_backup_codes.is_none() {
                merged
                    .backup_codes
                    .extend(source.backup_codes.iter().cloned());
            }
        }
        if choices.notes.is_none() {
            fill_option_if_blank(&mut merged.notes, &source.notes);
        }
        if chosen_custom_fields.is_none() {
            add_missing_custom_fields(&mut merged.custom_fields, &source.custom_fields);
        }
        merged.add_missing_passkeys(&source.passkeys);
    }
    if merged.recovery_not_applicable {
        merged.backup_codes.clear();
    }
    merged.backup_codes = unique_backup_codes(std::mem::take(&mut merged.backup_codes));
    merged.updated_at = unix_timestamp();
    merged.revision = merged.revision.saturating_add(1);

    let mut next_payload = payload.clone();
    next_payload
        .entries
        .retain(|entry| !selected_ids.contains(entry.id.as_str()));
    let kept_entry = next_payload
        .entries
        .iter_mut()
        .find(|entry| entry.id == keep_id)
        .ok_or("The login you chose to keep no longer exists.")?;
    *kept_entry = merged;
    Ok(next_payload)
}

fn add_missing_custom_fields(target: &mut Vec<CustomFieldEntry>, source: &[CustomFieldEntry]) {
    for field in source {
        let present = target.iter().any(|existing| {
            existing.label == field.label
                && existing.kind == field.kind
                && existing.value == field.value
        });
        if !present {
            target.push(field.clone());
        }
    }
}

fn fill_string_if_blank(target: &mut String, source: &str) {
    if target.trim().is_empty() && !source.trim().is_empty() {
        *target = source.to_string();
    }
}

fn fill_option_if_blank(target: &mut Option<String>, source: &Option<String>) {
    let target_is_blank = target
        .as_deref()
        .map(str::trim)
        .unwrap_or_default()
        .is_empty();
    if target_is_blank {
        if let Some(source) = source.as_deref().filter(|value| !value.trim().is_empty()) {
            *target = Some(source.to_string());
        }
    }
}

fn unique_backup_codes(codes: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::new();
    codes
        .into_iter()
        .map(|code| code.trim().to_string())
        .filter(|code| !code.is_empty() && seen.insert(code.clone()))
        .collect()
}

pub fn write_export_file(destination: &Path, bytes: &[u8]) -> VaultResult<()> {
    atomic_replace(destination, bytes)
}

pub fn atomic_replace(destination: &Path, bytes: &[u8]) -> VaultResult<()> {
    let parent = destination
        .parent()
        .ok_or("Sesame could not find the destination folder.")?;
    let name = destination
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("Sesame could not read the destination file name.")?;
    let temporary = parent.join(format!(".{name}.{}.tmp", random_id()));
    let mut file = open_private_file(&temporary)?;
    if file.write_all(bytes).and_then(|_| file.sync_all()).is_err() {
        drop(file);
        let _ = fs::remove_file(&temporary);
        return Err("Sesame could not write the file.".into());
    }
    drop(file);
    if let Err(error) = replace_file(&temporary, destination) {
        let _ = fs::remove_file(&temporary);
        return Err(error);
    }
    Ok(())
}

pub fn damaged_copy_paths(directory: &Path, stem: &str, copies: usize) -> Vec<PathBuf> {
    (1..=copies)
        .map(|index| match index {
            1 => directory.join(format!("{stem}.damaged.sesame")),
            _ => directory.join(format!("{stem}.damaged-{index}.sesame")),
        })
        .collect()
}

pub fn set_aside_damaged(path: &Path, copies: &[PathBuf]) -> bool {
    let free = copies.iter().find(|copy| {
        matches!(fs::symlink_metadata(copy), Err(error) if error.kind() == std::io::ErrorKind::NotFound)
    });
    match free {
        Some(free) => fs::rename(path, free).is_ok(),
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::api::{create_vault, open_vault_with_password, open_vault_with_recovery_kit};

    fn test_path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("sesame-{name}-{}", random_id()))
    }

    fn unlocked_at(path: PathBuf, password: &str) -> UnlockedVault {
        unlocked_with_kit_at(path, password).0
    }

    fn unlocked_with_kit_at(path: PathBuf, password: &str) -> (UnlockedVault, String) {
        let (opened, kit) = create_vault(password, "Fictional vault").expect("created test vault");
        let mut unlocked = UnlockedVault::from_opened(path, &opened).expect("unlocked vault");
        unlocked.setup_complete = true;
        (unlocked, kit)
    }

    fn password_and_kit<'a>(password: &'a str, kit: &'a str) -> RotationCredentials<'a> {
        RotationCredentials {
            current_password: Some(password),
            recovery_kit: Some(kit),
        }
    }

    #[test]
    fn a_new_pin_refused_over_a_changed_file_leaves_the_old_choice() {
        let directory = test_path("refused-pin");
        fs::create_dir_all(&directory).expect("test directory");
        let path = directory.join("vault.sesame");
        let mut session = unlocked_at(path.clone(), "fictional master password");
        persist_session(&mut session).expect("first save");
        let (other, _) =
            create_vault("fictional other password", "Other vault").expect("other vault");
        write_vault_file(&path, &other.file).expect("another program's vault");
        let saved = fs::read(&path).expect("vault bytes");

        let refused = set_pin_with(&mut session, &NewPinWrap::for_tests(&[7; 32]));

        assert_eq!(refused.err().as_deref(), Some(VAULT_CHANGED_ON_DISK));
        assert!(session.pin_wrap.is_none());
        assert_eq!(fs::read(&path).expect("vault bytes"), saved);
        let _ = fs::remove_dir_all(directory);
    }

    #[test]
    fn a_hello_key_is_deleted_only_when_no_saved_vault_uses_it() {
        let directory = test_path("refused-hello");
        fs::create_dir_all(&directory).expect("test directory");
        let path = directory.join("vault.sesame");
        let mut session = unlocked_at(path.clone(), "fictional master password");
        persist_session(&mut session).expect("first save");
        let wrap = |name: &str| HelloWrap {
            key_name: format!("{}{name}", crate::HELLO_KEY_NAME_PREFIX),
            ciphertext: "ZmljdGlvbmFsIGhlbGxvIGNpcGhlcnRleHQ".into(),
        };
        let (first, second) = (wrap("fictional-key_01"), wrap("fictional-key_02"));
        let deleted = std::cell::RefCell::new(Vec::new());
        let delete = |name: &str| deleted.borrow_mut().push(name.to_string());

        set_hello_with(&mut session, first.clone(), delete).expect("first key");
        assert!(deleted.borrow().is_empty());

        let ours = fs::read(&path).expect("vault bytes");
        let (mut other, _) =
            create_vault("fictional other password", "Other vault").expect("other vault");
        write_vault_file(&path, &other.file).expect("another program's vault");
        let refused = set_hello_with(&mut session, second.clone(), delete);
        assert_eq!(refused.err().as_deref(), Some(VAULT_CHANGED_ON_DISK));
        assert_eq!(*deleted.borrow(), [second.key_name.clone()]);
        assert_eq!(
            session.hello_wrap.as_ref().map(|wrap| &wrap.key_name),
            Some(&first.key_name)
        );

        deleted.borrow_mut().clear();
        other.file.hello_wrap = Some(second.clone());
        write_vault_file(&path, &other.file).expect("a vault that uses the key");
        assert!(set_hello_with(&mut session, second.clone(), delete).is_err());
        assert!(deleted.borrow().is_empty());

        other.file.format_version = VAULT_FORMAT_VERSION + 1;
        other.file.hello_wrap = None;
        let newer = serde_json::to_vec(&other.file).expect("newer vault");
        fs::write(&path, newer).expect("a vault from a newer Sesame");
        assert!(set_hello_with(&mut session, second.clone(), delete).is_err());
        assert!(deleted.borrow().is_empty());

        write_vault_file(
            &path,
            &create_vault("fictional other password", "Other vault")
                .expect("other vault")
                .0
                .file,
        )
        .expect("another program's vault");
        assert!(set_hello_with(&mut session, first.clone(), delete).is_err());
        assert!(deleted.borrow().is_empty());

        fs::write(&path, &ours).expect("our vault again");
        set_hello_with(&mut session, first.clone(), delete).expect("the same key");
        assert!(deleted.borrow().is_empty());
        set_hello_with(&mut session, second, delete).expect("second key");
        assert_eq!(*deleted.borrow(), [first.key_name]);
        let _ = fs::remove_dir_all(directory);
    }

    #[test]
    fn recovery_setup_restarts_only_while_the_vault_is_unfinished_and_empty() {
        let directory = test_path("resume-setup");
        fs::create_dir_all(&directory).expect("test directory");
        let path = directory.join("vault.sesame");
        let (opened, _) =
            create_vault("fictional master password", "Fictional vault").expect("created vault");

        let mut finished = UnlockedVault::from_opened(path.clone(), &opened).expect("session");
        finished.setup_complete = true;
        assert_eq!(
            resume_recovery_setup_for_session(&mut finished)
                .err()
                .as_deref(),
            Some("This vault has already finished recovery setup.")
        );

        let mut holding = UnlockedVault::from_opened(path, &opened).expect("session");
        let mut payload = holding.open_payload().expect("payload").clone();
        let mut entry = VaultEntry::default();
        entry.id = "fictional-login".to_string();
        payload.entries.push(entry);
        commit_payload_change(&mut holding, payload).expect("saved an item");
        assert_eq!(
            resume_recovery_setup_for_session(&mut holding)
                .err()
                .as_deref(),
            Some("This unfinished vault contains data and cannot restart setup safely.")
        );

        let mut empty =
            UnlockedVault::from_opened(directory.join("empty.sesame"), &opened).expect("session");
        assert!(resume_recovery_setup_for_session(&mut empty).is_ok());
        fs::remove_dir_all(directory).expect("removed test directory");
    }

    #[test]
    fn persisted_session_stays_compatible_with_the_current_vault_format() {
        let directory = test_path("record-format");
        let path = directory.join("vault.sesame");
        let password = "fictional master password";
        let mut session = unlocked_at(path.clone(), password);
        let mut payload = session.open_payload().expect("opened payload").clone();
        let mut entry = VaultEntry::default();
        entry.id = "fictional-login".to_string();
        entry.title = "Northwind".to_string();
        entry.password = "fictional-secret".to_string();
        payload.entries.push(entry);

        commit_payload_change(&mut session, payload).expect("persisted session");

        let index = session.snapshot();
        assert_eq!(index.revision, 2);
        assert_eq!(index.entries.len(), 1);
        assert_eq!(index.entries[0].id, "fictional-login");
        let bytes = fs::read(&path).expect("vault bytes");
        let file: VaultFile = serde_json::from_slice(&bytes).expect("vault file");
        let opened = open_vault_with_password(&file, password).expect("opened vault");
        assert_eq!(file.format_version, VAULT_FORMAT_VERSION);
        assert_eq!(opened.payload.entries.len(), 1);
        assert_eq!(opened.payload.entries[0].password, "fictional-secret");
        fs::remove_dir_all(directory).expect("removed test directory");
    }

    #[test]
    fn deleting_a_folder_clears_references_in_trash_and_history() {
        use crate::types::{HistoryEntry, HistoryOperation, TrashedItem};

        let mut payload = VaultPayload::default();
        payload.folders.push(Folder {
            id: "f1".to_string(),
            name: "Work".to_string(),
        });
        let mut item = VaultEntry::default();
        item.id = "one".to_string();
        item.title = "Example".to_string();
        item.folder_id = Some("f1".to_string());
        payload.trash.push(TrashedItem {
            item: TaggedItem::Login(item.clone()),
            deleted_at: 1,
        });
        payload.history.push(HistoryEntry {
            id: "h1".to_string(),
            item: TaggedItem::Login(item),
            captured_at: 1,
            operation: HistoryOperation::Edit,
        });

        let next = delete_folder_from_payload(&payload, "f1").expect("folder deleted");

        assert!(next.folders.is_empty());
        assert_eq!(next.trash[0].item.metadata().item_folder_id(), None);
        assert_eq!(next.history[0].item.metadata().item_folder_id(), None);
    }

    #[test]
    fn failed_write_keeps_the_previous_session_records() {
        let directory = test_path("record-rollback");
        fs::create_dir_all(&directory).expect("test directory");
        let blocked_parent = directory.join("blocked");
        fs::write(&blocked_parent, b"not a directory").expect("blocking file");
        let mut session = unlocked_at(
            blocked_parent.join("vault.sesame"),
            "fictional master password",
        );
        let mut changed = session.open_payload().expect("opened payload").clone();
        changed.vault_name = "Changed vault".to_string();

        let result = commit_payload_change(&mut session, changed);

        assert!(result.is_err());
        let index = session.snapshot();
        assert_eq!(index.vault_name, "Fictional vault");
        assert_eq!(index.revision, 1);
        let current = session.open_payload().expect("previous payload");
        assert_eq!(current.vault_name, "Fictional vault");
        assert_eq!(current.revision, 1);
        fs::remove_dir_all(directory).expect("removed test directory");
    }

    #[test]
    fn adding_a_tag_covers_logins_and_other_records_and_dedupes() {
        use crate::types::Card;

        let mut payload = VaultPayload::default();
        let mut entry = VaultEntry::default();
        entry.id = "login-a".to_string();
        entry.title = "Northwind".to_string();
        entry.tags = vec!["Work".to_string()];
        payload.entries.push(entry);
        let mut card = Card::default();
        card.id = "card-a".to_string();
        card.title = "Travel card".to_string();
        payload.cards.push(card);
        let ids: HashSet<String> = ["login-a".to_string(), "card-a".to_string()]
            .into_iter()
            .collect();

        let next = payload_with_added_item_tag(&payload, &ids, "  Travel  ").expect("tag added");
        assert_eq!(next.entries[0].tags, vec!["Work", "Travel"]);
        assert_eq!(next.cards[0].tags, vec!["Travel"]);
        assert_eq!(next.entries[0].revision, 1);

        let again = payload_with_added_item_tag(&next, &ids, "travel").expect("tag exists");
        assert_eq!(again.entries[0].tags, vec!["Work", "Travel"]);
        assert_eq!(again.cards[0].tags, vec!["Travel"]);
    }

    #[test]
    fn added_tags_are_rejected_when_empty_overlong_or_for_missing_items() {
        let mut payload = VaultPayload::default();
        let mut entry = VaultEntry::default();
        entry.id = "login-a".to_string();
        payload.entries.push(entry);
        let ids: HashSet<String> = ["login-a".to_string()].into_iter().collect();

        assert!(payload_with_added_item_tag(&payload, &ids, "   ").is_err());
        let overlong = "x".repeat(MAX_ITEM_TAG_LENGTH + 1);
        assert!(payload_with_added_item_tag(&payload, &ids, &overlong).is_err());
        let missing: HashSet<String> = ["login-missing".to_string()].into_iter().collect();
        assert!(payload_with_added_item_tag(&payload, &missing, "travel").is_err());
        assert!(payload.entries[0].tags.is_empty());
    }

    #[test]
    fn password_rotation_rewraps_the_same_records_for_password_and_recovery() {
        let directory = test_path("record-rotation");
        let path = directory.join("vault.sesame");
        let old_password = "fictional old password";
        let new_password = "fictional new password";
        let (mut session, old_kit) = unlocked_with_kit_at(path.clone(), old_password);
        persist_session(&mut session).expect("initial persisted session");

        let rotation = rotate_master_password_for_session(
            &mut session,
            password_and_kit(old_password, &old_kit),
            new_password,
        )
        .expect("rotated password");
        let recovery_kit = rotation.recovery_kit;
        assert_eq!(rotation.backups_remaining, Some(0));

        let bytes = fs::read(&path).expect("vault bytes");
        let file: VaultFile = serde_json::from_slice(&bytes).expect("vault file");
        assert!(open_vault_with_password(&file, old_password).is_err());
        assert!(open_vault_with_password(&file, new_password).is_ok());
        assert!(open_vault_with_recovery_kit(&file, &recovery_kit).is_ok());
        assert!(open_vault_with_recovery_kit(&file, &old_kit).is_err());
        assert!(!path.with_extension("sesame.prev").exists());
        fs::remove_dir_all(directory).expect("removed test directory");
    }

    #[test]
    fn password_rotation_removes_backups_that_open_with_the_old_password() {
        let directory = test_path("record-rotation-backups");
        let path = directory.join("vault.sesame");
        let old_password = "fictional old password";
        let new_password = "fictional new password";
        let (mut session, old_kit) = unlocked_with_kit_at(path.clone(), old_password);
        persist_session(&mut session).expect("initial persisted session");

        let old_copy = fs::read(&path).expect("vault bytes");
        let old_file: VaultFile = serde_json::from_slice(&old_copy).expect("vault file");
        assert!(open_vault_with_password(&old_file, old_password).is_ok());

        let backup_dir = directory.join("backups");
        fs::create_dir_all(&backup_dir).expect("backup folder");
        fs::write(backup_dir.join("sesame-backup-fictional.sesame"), &old_copy)
            .expect("backup copy");
        fs::write(
            backup_dir.join("sesame-before-import-fictional.sesame"),
            &old_copy,
        )
        .expect("revision copy");

        let rotation = rotate_master_password_for_session(
            &mut session,
            password_and_kit(old_password, &old_kit),
            new_password,
        )
        .expect("rotated password");

        assert_eq!(rotation.backups_remaining, Some(0));
        assert_eq!(fs::read_dir(&backup_dir).expect("backup folder").count(), 0);
        fs::remove_dir_all(directory).expect("removed test directory");
    }

    #[test]
    fn password_rotation_succeeds_without_a_backup_folder() {
        let directory = test_path("record-rotation-no-backups");
        let path = directory.join("vault.sesame");
        let (mut session, kit) = unlocked_with_kit_at(path.clone(), "fictional old password");
        persist_session(&mut session).expect("initial persisted session");
        assert!(!directory.join("backups").exists());

        let rotation = rotate_master_password_for_session(
            &mut session,
            password_and_kit("fictional old password", &kit),
            "fictional new password",
        )
        .expect("rotated password");
        assert_eq!(rotation.backups_remaining, Some(0));

        fs::remove_dir_all(directory).expect("removed test directory");
    }

    enum TestKit<'a> {
        Missing,
        Own,
        Given(&'a str),
    }

    fn rotation_is_refused(
        name: &str,
        current_password: Option<&str>,
        kit: TestKit<'_>,
        expected: &str,
    ) {
        let directory = test_path(name);
        let path = directory.join("vault.sesame");
        let old_password = "fictional old password";
        let (mut session, own_kit) = unlocked_with_kit_at(path.clone(), old_password);
        persist_session(&mut session).expect("initial persisted session");
        let before = fs::read(&path).expect("vault bytes");
        let recovery_kit = match kit {
            TestKit::Missing => None,
            TestKit::Own => Some(own_kit.as_str()),
            TestKit::Given(kit) => Some(kit),
        };

        let error = rotate_master_password_for_session(
            &mut session,
            RotationCredentials {
                current_password,
                recovery_kit,
            },
            "fictional new password",
        )
        .err()
        .expect("rotation refused");

        assert!(error.contains(expected), "{error}");
        assert_eq!(fs::read(&path).expect("vault bytes"), before);
        let file: VaultFile = serde_json::from_slice(&before).expect("vault file");
        assert!(open_vault_with_password(&file, old_password).is_ok());
        assert!(open_vault_with_recovery_kit(&file, &own_kit).is_ok());
        fs::remove_dir_all(directory).expect("removed test directory");
    }

    #[test]
    fn rotation_needs_the_recovery_kit_besides_the_current_password() {
        rotation_is_refused(
            "rotation-no-kit",
            Some("fictional old password"),
            TestKit::Missing,
            "Enter your recovery kit",
        );
    }

    #[test]
    fn rotation_refuses_a_recovery_kit_from_another_vault() {
        let (_, other_kit) =
            create_vault("fictional other password", "Other vault").expect("other vault");
        rotation_is_refused(
            "rotation-wrong-kit",
            Some("fictional old password"),
            TestKit::Given(&other_kit),
            "recovery kit is not correct",
        );
    }

    #[test]
    fn rotation_refuses_a_wrong_current_password_even_with_the_kit() {
        rotation_is_refused(
            "rotation-wrong-password",
            Some("fictional wrong password"),
            TestKit::Own,
            "current master password is not correct",
        );
    }

    #[test]
    fn rotation_refuses_an_empty_recovery_kit() {
        rotation_is_refused(
            "rotation-empty-kit",
            Some("fictional old password"),
            TestKit::Given("   "),
            "Enter your recovery kit",
        );
    }

    #[test]
    fn the_recovery_kit_alone_resets_a_forgotten_master_password() {
        let directory = test_path("rotation-kit-only");
        let path = directory.join("vault.sesame");
        let (mut session, kit) = unlocked_with_kit_at(path.clone(), "fictional old password");
        persist_session(&mut session).expect("initial persisted session");

        let rotation = rotate_master_password_for_session(
            &mut session,
            RotationCredentials {
                current_password: None,
                recovery_kit: Some(&kit.to_ascii_lowercase()),
            },
            "fictional new password",
        )
        .expect("reset with the recovery kit");

        let file: VaultFile =
            serde_json::from_slice(&fs::read(&path).expect("vault bytes")).expect("vault file");
        assert!(open_vault_with_password(&file, "fictional new password").is_ok());
        assert!(open_vault_with_recovery_kit(&file, &rotation.recovery_kit).is_ok());
        assert!(open_vault_with_recovery_kit(&file, &kit).is_err());
        fs::remove_dir_all(directory).expect("removed test directory");
    }

    #[test]
    fn a_vault_without_a_recovery_wrapper_still_needs_the_current_password() {
        let directory = test_path("rotation-no-recovery-wrapper");
        let path = directory.join("vault.sesame");
        let mut session = unlocked_at(path.clone(), "fictional old password");
        session.recovery_wrap = None;
        session.recovery_kdf = None;

        let refused = rotate_master_password_for_session(
            &mut session,
            RotationCredentials {
                current_password: None,
                recovery_kit: Some("FICTIONAL-KIT"),
            },
            "fictional new password",
        );
        assert!(refused
            .err()
            .expect("refused without a password")
            .contains("Enter your current master password"));

        persist_session(&mut session).expect("initial persisted session");
        rotate_master_password_for_session(
            &mut session,
            RotationCredentials {
                current_password: Some("fictional old password"),
                recovery_kit: None,
            },
            "fictional new password",
        )
        .expect("rotated with the password");
        fs::remove_dir_all(directory).expect("removed test directory");
    }

    #[test]
    fn a_recovery_kit_request_opens_only_for_its_own_vault() {
        let (session, _) = unlocked_with_kit_at(
            test_path("replacement-seal").join("vault.sesame"),
            "fictional master password",
        );
        let (other, _) = unlocked_with_kit_at(
            test_path("replacement-other").join("vault.sesame"),
            "fictional other password",
        );
        let sealed =
            seal_recovery_replacement_request(&session, 1_700_000_000).expect("sealed request");

        assert_eq!(
            open_recovery_replacement_request(&session, &sealed),
            Ok(1_700_000_000)
        );
        assert!(open_recovery_replacement_request(&other, &sealed).is_err());
        let mut tampered = sealed.clone();
        tampered.ciphertext = seal_recovery_replacement_request(&session, 1)
            .expect("second request")
            .ciphertext;
        assert!(open_recovery_replacement_request(&session, &tampered).is_err());
    }

    #[test]
    fn a_recovery_kit_request_waits_the_full_delay() {
        let requested_at = 1_700_000_000;
        assert!(!recovery_replacement_ready(requested_at, requested_at));
        assert!(!recovery_replacement_ready(
            requested_at,
            requested_at + RECOVERY_REPLACEMENT_DELAY_SECS - 1
        ));
        assert!(recovery_replacement_ready(
            requested_at,
            requested_at + RECOVERY_REPLACEMENT_DELAY_SECS
        ));
        assert!(!recovery_replacement_ready(requested_at, requested_at - 1));
    }

    #[test]
    fn replacing_the_recovery_kit_keeps_the_password_and_drops_the_old_kit() {
        let directory = test_path("replacement-complete");
        let path = directory.join("vault.sesame");
        let password = "fictional master password";
        let (mut session, old_kit) = unlocked_with_kit_at(path.clone(), password);
        persist_session(&mut session).expect("initial persisted session");
        let before = fs::read(&path).expect("vault bytes");
        let requested_at = 1_700_000_000;
        let ready_at = requested_at + RECOVERY_REPLACEMENT_DELAY_SECS;

        assert!(replace_recovery_kit_for_session(
            &mut session,
            password,
            requested_at,
            ready_at - 1,
            false
        )
        .is_err());
        assert!(replace_recovery_kit_for_session(
            &mut session,
            password,
            requested_at,
            requested_at - 1,
            false
        )
        .is_err());
        assert_eq!(fs::read(&path).expect("vault bytes"), before);

        let replacement =
            replace_recovery_kit_for_session(&mut session, password, requested_at, ready_at, false)
                .expect("replaced kit");
        let file: VaultFile =
            serde_json::from_slice(&fs::read(&path).expect("vault bytes")).expect("vault file");
        assert!(open_vault_with_password(&file, password).is_ok());
        assert!(open_vault_with_recovery_kit(&file, &replacement.recovery_kit).is_ok());
        assert!(open_vault_with_recovery_kit(&file, &old_kit).is_err());
        assert!(!path.with_extension("sesame.prev").exists());
        fs::remove_dir_all(directory).expect("removed test directory");
    }
}
