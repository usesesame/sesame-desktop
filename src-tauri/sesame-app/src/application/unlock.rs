use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use zeroize::{Zeroize, Zeroizing};

use crate::application::lifecycle::{
    begin_unlock, confirm_unlock_survived, finish_unlock, install_unlocked_session,
    key_settings_in_state, unlock_with_derived_key, LOCKED_DURING_UNLOCK,
};
use crate::application::DesktopEffects;
use crate::release::ReleasePresence;
use crate::vault::crypto::decrypt_bytes;
use crate::vault::key_proof::{
    KeySettings, NewKeyWraps, NewPinWrap, NewRecoveryKit, SecretProof, VAULT_CHANGED_DURING_CHECK,
};
use crate::vault::storage::{
    commit_master_password_rotation, complete_recovery_setup_with, derive_pin_wrapping_key,
    drop_unlock_pin_with, prove_pin_revocation, prove_rotation_credentials,
    remove_hello_for_session, require_removable_pin, resume_recovery_setup_with,
    revoke_unlock_pin_with, set_hello_for_session, set_pin_with, validate_new_unlock_pin,
    validate_unlock_pin, write_vault_file, RotationCredentials, WRONG_CURRENT_PASSWORD,
    WRONG_RECOVERY_KIT,
};
use crate::vault::throttle::PinAttemptGuard;
use crate::vault::util::{random_id, read_file_with_limit};
use crate::vault::windows_hello;
use crate::vault::{
    ChangeMasterPasswordRequest, ChangeMasterPasswordResult, HelloWrap, MasterPasswordRequest,
    RemoveUnlockPinRequest, RemoveUnlockPinResult, SetUnlockPinRequest, UnlockedVault, VaultResult,
    VaultSetup, VaultSnapshot, VaultState, VaultStatus, HELLO_KEY_NAME_PREFIX,
    MAX_VAULT_FILE_BYTES, PIN_WRAP_AAD,
};

pub fn establish_pin_throttle_state(
    state: &VaultState,
    effects: &dyn DesktopEffects,
) -> VaultResult<()> {
    let mut guard = state
        .pin_guard
        .lock()
        .map_err(|_| "Sesame could not read the PIN protection state.".to_string())?;
    guard.record_success();
    effects.write_pin_throttle_state(&guard)?;
    state.mark_pin_throttle_loaded();
    Ok(())
}

pub fn discard_pin_throttle_state(state: &VaultState, effects: &dyn DesktopEffects) {
    if let Ok(mut guard) = state.pin_guard.lock() {
        guard.record_success();
        state.mark_pin_throttle_loaded();
    }
    let _ = effects.clear_pin_throttle_state();
}

pub fn get_vault_status_in_state(
    state: &VaultState,
    effects: &dyn DesktopEffects,
) -> VaultResult<VaultStatus> {
    let path = effects.vault_path()?;
    let exists = path.exists();
    let pin_unlock_available = if !exists {
        state.cache_pin_unlock(false);
        false
    } else if let Some(cached) = state.cached_pin_unlock() {
        cached
    } else {
        let available = stored_vault_has_pin(&path);
        state.cache_pin_unlock(available);
        available
    };
    let hello_unlock_available = if !exists {
        state.cache_hello_unlock(false);
        false
    } else if let Some(cached) = state.cached_hello_unlock() {
        cached
    } else {
        let available = stored_vault_has_hello(&path);
        state.cache_hello_unlock(available);
        available
    };
    let session = state
        .session
        .lock()
        .map_err(|_| "Sesame could not read the vault state.".to_string())?;
    let unlocked = session.is_some();
    let (vault_id, revision, onboarding_required) = if let Some(session) = session.as_ref() {
        let snapshot = session.snapshot();
        (
            snapshot.vault_id,
            snapshot.revision,
            !session.setup_complete,
        )
    } else {
        Default::default()
    };
    drop(session);

    Ok(VaultStatus {
        exists,
        unlocked,
        preview: false,
        pin_unlock_available,
        hello_unlock_available,
        onboarding_required,
        vault_id,
        revision,
    })
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredVaultPinStatus {
    #[serde(default)]
    pin_wrap: Option<serde::de::IgnoredAny>,
}

fn stored_vault_has_pin(path: &std::path::Path) -> bool {
    let Ok(bytes) = read_file_with_limit(path, MAX_VAULT_FILE_BYTES) else {
        return false;
    };
    serde_json::from_slice::<StoredVaultPinStatus>(&bytes)
        .ok()
        .and_then(|status| status.pin_wrap)
        .is_some()
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredHelloName {
    key_name: String,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredVaultHelloStatus {
    #[serde(default)]
    hello_wrap: Option<StoredHelloName>,
}

pub(crate) fn stored_vault_has_hello(path: &std::path::Path) -> bool {
    let Ok(bytes) = read_file_with_limit(path, MAX_VAULT_FILE_BYTES) else {
        return false;
    };
    serde_json::from_slice::<StoredVaultHelloStatus>(&bytes)
        .ok()
        .and_then(|status| status.hello_wrap)
        .is_some_and(|wrap| windows_hello::is_sesame_key_name(&wrap.key_name))
}

pub fn create_vault_in_state(
    state: &VaultState,
    effects: &dyn DesktopEffects,
    master_password: Zeroizing<String>,
) -> VaultResult<VaultSetup> {
    let lock_generation = state.lock_generation();
    let (opened, recovery_kit_for_display) =
        sesame_core::api::create_vault(&master_password, "My Sesame vault")?;
    drop(master_password);
    state.pause_for_test("vaultDerived");
    // Session guard first: a concurrent restore must not race the file creation.
    let mut session = state
        .session
        .lock()
        .map_err(|_| "Sesame could not open the vault session.".to_string())?;
    if state.lock_generation() != lock_generation {
        return Err(LOCKED_DURING_UNLOCK.into());
    }
    let path = effects.vault_path()?;
    if path.exists() {
        return Err("A local Sesame vault already exists on this device.".into());
    }
    write_vault_file(&path, &opened.file)?;
    state.cache_pin_unlock(false);
    state.cache_hello_unlock(false);
    let _ = crate::application::unlock::establish_pin_throttle_state(state, effects);

    // `OpenedVault` zeroizes on drop, so clone and let it drop rather than moving fields out.
    let unlocked = UnlockedVault::from_opened(path, &opened)?;
    effects.report_key_page_fallback(&unlocked);
    let snapshot = unlocked.snapshot();
    state.install_session(&mut session, unlocked);
    state.advance_session_epoch();
    Ok(VaultSetup {
        snapshot,
        recovery_kit: recovery_kit_for_display,
    })
}

/// Replacement kit for an interrupted setup; only the still-empty pending vault can use this path.
pub fn resume_recovery_setup_in_state(state: &VaultState) -> VaultResult<String> {
    const LOCKED: &str = "Unlock your vault before resuming recovery setup.";
    let checked = key_settings_in_state(state, LOCKED)?;
    let recovery = NewRecoveryKit::generate()?;
    state.pause_for_test("recoverySetupPrepared");
    let mut session = state
        .session
        .lock()
        .map_err(|_| "Sesame could not read the vault session.".to_string())?;
    let session = same_session(session.as_mut().ok_or(LOCKED)?, &checked)?;
    resume_recovery_setup_with(session, &recovery)
}

/// Host-owned recovery gate: a renderer preference cannot satisfy it.
pub fn complete_recovery_setup_in_state(
    state: &VaultState,
    recovery_kit: Zeroizing<String>,
) -> VaultResult<()> {
    const LOCKED: &str = "Unlock your vault before completing recovery setup.";
    let settings = key_settings_in_state(state, LOCKED)?;
    let proof = SecretProof::recovery_kit(&settings, &recovery_kit)?;
    drop(recovery_kit);
    let mut session = state
        .session
        .lock()
        .map_err(|_| "Sesame could not read the vault session.".to_string())?;
    let session = session.as_mut().ok_or(LOCKED)?;
    complete_recovery_setup_with(session, &proof)
}

pub fn unlock_recovery_vault_in_state(
    state: &VaultState,
    effects: &dyn DesktopEffects,
    recovery_kit: Zeroizing<String>,
) -> VaultResult<VaultSnapshot> {
    let turn = begin_unlock(state)?;
    let (snapshot, _) = unlock_with_derived_key(state, effects, &turn, |file| {
        sesame_core::api::unwrap_key_with_recovery_kit(file, &recovery_kit)
    })?;
    drop(recovery_kit);
    finish_unlock(state, &turn, || {
        let _ = establish_pin_throttle_state(state, effects);
    })?;
    drop(turn);
    Ok(snapshot)
}

fn prove_master_password(
    state: &VaultState,
    presence: &ReleasePresence,
    settings: &KeySettings,
    master_password: &str,
    locked: &str,
) -> VaultResult<()> {
    let _checking = presence.begin_secret_check()?;
    let proof = SecretProof::master_password(settings, master_password)?;
    let session = state
        .session
        .lock()
        .map_err(|_| "Sesame could not read the unlocked vault session.".to_string())?;
    if proof.opens(session.as_ref().ok_or(locked)?)? {
        presence.count_right_secret()
    } else {
        presence.count_wrong_secret()?;
        Err(WRONG_CURRENT_PASSWORD.into())
    }
}

fn same_session<'a>(
    session: &'a mut UnlockedVault,
    checked: &KeySettings,
) -> VaultResult<&'a mut UnlockedVault> {
    if checked.same_session(session) {
        Ok(session)
    } else {
        Err(VAULT_CHANGED_DURING_CHECK.into())
    }
}

fn unchanged_keys<'a>(
    session: &'a mut UnlockedVault,
    checked: &KeySettings,
) -> VaultResult<&'a mut UnlockedVault> {
    if checked.same_session(session) && checked.still_match(session) {
        Ok(session)
    } else {
        Err(VAULT_CHANGED_DURING_CHECK.into())
    }
}

pub fn set_unlock_pin_in_state(
    state: &VaultState,
    presence: &ReleasePresence,
    effects: &dyn DesktopEffects,
    request: SetUnlockPinRequest,
) -> VaultResult<()> {
    let pin = Zeroizing::new(request.pin);
    let master_password = Zeroizing::new(request.master_password);
    validate_new_unlock_pin(&pin)?;
    let checked = key_settings_in_state(state, SET_PIN_LOCKED)?;
    prove_master_password(state, presence, &checked, &master_password, SET_PIN_LOCKED)?;
    drop(master_password);
    let wrap = NewPinWrap::prepare(&pin)?;
    drop(pin);
    apply_unlock_pin_in_state(state, effects, &checked, &wrap)
}

const SET_PIN_LOCKED: &str = "Unlock your vault before setting a PIN.";

pub fn apply_unlock_pin_in_state(
    state: &VaultState,
    effects: &dyn DesktopEffects,
    checked: &KeySettings,
    wrap: &NewPinWrap,
) -> VaultResult<()> {
    {
        let mut session = state
            .session
            .lock()
            .map_err(|_| "Sesame could not read the unlocked vault session.".to_string())?;
        let session = unchanged_keys(session.as_mut().ok_or(SET_PIN_LOCKED)?, checked)?;
        if !checked.same_pin(session) {
            return Err(VAULT_CHANGED_DURING_CHECK.into());
        }
        set_pin_with(session, wrap)?;
        state.pause_for_test("pinSaved");
        state.cache_pin_unlock(true);
    }
    state.pause_for_test("pinSessionReleased");
    let _ = crate::application::unlock::establish_pin_throttle_state(state, effects);
    Ok(())
}

const REMOVE_PIN_LOCKED: &str = "Unlock your vault before removing the PIN.";
pub const PIN_REMOVAL_WAITS_FOR_KIT_REQUEST: &str =
    "Finish or cancel the new recovery kit request before removing the PIN, because removing it changes the vault key.";

pub(super) fn vault_key_choice(
    effects: &dyn DesktopEffects,
) -> crate::vault::storage::VaultKeyChoice {
    if sync_set_up(effects) {
        crate::vault::storage::VaultKeyChoice::Keep
    } else {
        crate::vault::storage::VaultKeyChoice::Replace
    }
}

pub(super) fn sync_set_up(effects: &dyn DesktopEffects) -> bool {
    effects
        .sync_store()
        .is_none_or(|store| store.state_path().exists() || store.identity_path().exists())
}

pub fn remove_unlock_pin_in_state(
    state: &VaultState,
    presence: &ReleasePresence,
    effects: &dyn DesktopEffects,
    request: RemoveUnlockPinRequest,
) -> VaultResult<RemoveUnlockPinResult> {
    let master_password = Zeroizing::new(request.master_password);
    let recovery_kit = Zeroizing::new(request.recovery_kit);
    {
        let session = state
            .session
            .lock()
            .map_err(|_| "Sesame could not read the unlocked vault session.".to_string())?;
        require_removable_pin(session.as_ref().ok_or(REMOVE_PIN_LOCKED)?)?;
    }
    let change_key = !sync_set_up(effects);
    if change_key && effects.recovery_replacement_path()?.exists() {
        return Err(PIN_REMOVAL_WAITS_FOR_KIT_REQUEST.into());
    }
    let settings = key_settings_in_state(state, REMOVE_PIN_LOCKED)?;
    let proofs = {
        let _checking = presence.begin_secret_check()?;
        let proofs = prove_pin_revocation(&settings, &master_password, &recovery_kit)?;
        state.pause_for_test("pinRemovalProofDerived");
        let session = state
            .session
            .lock()
            .map_err(|_| "Sesame could not read the unlocked vault session.".to_string())?;
        let session = session.as_ref().ok_or(REMOVE_PIN_LOCKED)?;
        let password_opens = proofs.master_password().opens(session)?;
        let kit_opens = proofs.recovery_kit().opens(session)?;
        if !password_opens || !kit_opens {
            presence.count_wrong_secret()?;
            return Err(if password_opens {
                WRONG_RECOVERY_KIT
            } else {
                WRONG_CURRENT_PASSWORD
            }
            .into());
        }
        presence.count_right_secret()?;
        proofs
    };
    let wraps = if change_key {
        Some(NewKeyWraps::keeping(&master_password, &recovery_kit)?)
    } else {
        None
    };
    drop(master_password);
    drop(recovery_kit);
    state.pause_for_test("pinRemovalDerived");
    let mut guard = state
        .session
        .lock()
        .map_err(|_| "Sesame could not read the unlocked vault session.".to_string())?;
    let session = unchanged_keys(guard.as_mut().ok_or(REMOVE_PIN_LOCKED)?, &settings)?;
    if change_key != !sync_set_up(effects) {
        return Err(VAULT_CHANGED_DURING_CHECK.into());
    }
    if change_key && effects.recovery_replacement_path()?.exists() {
        return Err(PIN_REMOVAL_WAITS_FOR_KIT_REQUEST.into());
    }
    let Some(wraps) = wraps else {
        drop_unlock_pin_with(session, &proofs)?;
        state.cache_pin_unlock(false);
        drop(guard);
        crate::application::unlock::discard_pin_throttle_state(state, effects);
        return Ok(RemoveUnlockPinResult {
            key_changed: false,
            backups_remaining: None,
        });
    };
    let backups_remaining = revoke_unlock_pin_with(session, &proofs, &wraps)?;
    retire_unlock_methods_after_key_rotation(state, effects);
    crate::application::release_record::open_release_record(state, session);
    effects.report_key_page_fallback(session);
    Ok(RemoveUnlockPinResult {
        key_changed: true,
        backups_remaining,
    })
}

const HELLO_ON_LOCKED: &str = "Unlock your vault before turning on Windows Hello unlock.";
const HELLO_OFF_LOCKED: &str = "Unlock your vault before turning off Windows Hello unlock.";

pub fn enable_windows_hello_in_state(
    state: &VaultState,
    presence: &ReleasePresence,
    request: MasterPasswordRequest,
) -> VaultResult<()> {
    let master_password = Zeroizing::new(request.master_password);
    let checked = key_settings_in_state(state, HELLO_ON_LOCKED)?;
    prove_master_password(state, presence, &checked, &master_password, HELLO_ON_LOCKED)?;
    drop(master_password);
    let mut session = state
        .session
        .lock()
        .map_err(|_| "Sesame could not read the unlocked vault session.".to_string())?;
    let session = unchanged_keys(session.as_mut().ok_or(HELLO_ON_LOCKED)?, &checked)?;
    let key_name = format!("{HELLO_KEY_NAME_PREFIX}{}", random_id());
    let material =
        session.expose_vault_key(|key| windows_hello::create_and_wrap(&key_name, key))?;
    let wrap = HelloWrap {
        key_name: material.key_name,
        ciphertext: URL_SAFE_NO_PAD.encode(material.ciphertext),
    };
    set_hello_for_session(session, wrap)?;
    state.cache_hello_unlock(true);
    Ok(())
}

pub fn disable_windows_hello_in_state(
    state: &VaultState,
    presence: &ReleasePresence,
    request: MasterPasswordRequest,
) -> VaultResult<()> {
    let master_password = Zeroizing::new(request.master_password);
    let checked = key_settings_in_state(state, HELLO_OFF_LOCKED)?;
    prove_master_password(
        state,
        presence,
        &checked,
        &master_password,
        HELLO_OFF_LOCKED,
    )?;
    drop(master_password);
    let mut session = state
        .session
        .lock()
        .map_err(|_| "Sesame could not read the unlocked vault session.".to_string())?;
    let session = unchanged_keys(session.as_mut().ok_or(HELLO_OFF_LOCKED)?, &checked)?;
    remove_hello_for_session(session)?;
    state.cache_hello_unlock(false);
    Ok(())
}

/// A stale Hello wrap is caught by the payload's own authenticated encryption, like a wrong password.
pub fn unlock_with_windows_hello_in_state(
    state: &VaultState,
    effects: &dyn DesktopEffects,
) -> VaultResult<VaultSnapshot> {
    let mut session = state
        .session
        .lock()
        .map_err(|_| "Sesame could not open the vault session.".to_string())?;
    let path = effects.vault_path()?;
    let file = sesame_core::loader::VaultLoader::read(&path)?;
    let wrap = file
        .hello_wrap
        .as_ref()
        .ok_or("This vault does not have Windows Hello unlock set up.")?;
    let ciphertext = URL_SAFE_NO_PAD
        .decode(&wrap.ciphertext)
        .map_err(|_| "The Windows Hello unlock data for this vault is invalid.".to_string())?;
    let mut key_array = windows_hello::open_and_unwrap(&wrap.key_name, &ciphertext)?;
    let result = install_unlocked_session(state, &mut session, path, key_array, file, effects)
        .map_err(|_| {
            "Windows Hello unlock no longer matches this vault. Use your master password or recovery kit."
                .to_string()
        });
    key_array.zeroize();
    drop(session);
    if result.is_ok() {
        let _ = crate::application::unlock::establish_pin_throttle_state(state, effects);
    }
    result.map(|(snapshot, _)| snapshot)
}

pub fn unlock_pin_vault_in_state(
    state: &VaultState,
    effects: &dyn DesktopEffects,
    pin: String,
) -> VaultResult<VaultSnapshot> {
    let mut pin = pin;
    let result = unlock_pin_vault_inner(state, effects, &pin);
    pin.zeroize();
    result
}

fn unlock_pin_vault_inner(
    state: &VaultState,
    effects: &dyn DesktopEffects,
    pin: &str,
) -> VaultResult<VaultSnapshot> {
    // A malformed PIN is rejected before the attempt budget is touched.
    validate_unlock_pin(pin)?;
    ensure_pin_throttle_loaded(state, effects)?;
    let turn = begin_unlock(state)?;
    charge_pin_attempt(state, effects)?;
    let (snapshot, _) = unlock_with_derived_key(state, effects, &turn, |file| {
        let pin_wrap = file
            .pin_wrap
            .as_ref()
            .ok_or("This vault does not have a PIN set up.")?;
        let wrapping_key = Zeroizing::new(derive_pin_wrapping_key(pin, pin_wrap)?);
        let vault_key = decrypt_bytes(&wrapping_key, &pin_wrap.key_wrap, PIN_WRAP_AAD)
            .map_err(|_| "That PIN is not correct.".to_string())?;
        let key_array: [u8; 32] = vault_key
            .as_slice()
            .try_into()
            .map_err(|_| "The local vault key is invalid.".to_string())?;
        Ok(key_array)
    })?;
    if let Ok(mut guard) = state.pin_guard.lock() {
        guard.record_success();
        let _ = effects.write_pin_throttle_state(&guard);
    }
    confirm_unlock_survived(state, &turn)?;
    drop(turn);
    Ok(snapshot)
}

fn charge_pin_attempt(state: &VaultState, effects: &dyn DesktopEffects) -> VaultResult<()> {
    let mut guard = state
        .pin_guard
        .lock()
        .map_err(|_| "Sesame could not read the PIN protection state.".to_string())?;
    guard.check().map_err(|seconds| {
        format!("Too many incorrect PIN attempts. Wait {seconds} seconds, then try again.")
    })?;
    guard.record_failure();
    effects.write_pin_throttle_state(&guard).map_err(|_| {
        "Sesame could not record this PIN attempt. Use your master password instead.".to_string()
    })
}

fn ensure_pin_throttle_loaded(state: &VaultState, effects: &dyn DesktopEffects) -> VaultResult<()> {
    let mut guard = state
        .pin_guard
        .lock()
        .map_err(|_| "Sesame could not read the PIN protection state.".to_string())?;
    if state.pin_throttle_loaded() {
        return Ok(());
    }
    let persisted = effects.read_pin_throttle_state()?.ok_or_else(|| {
        "Sesame cannot verify how many PIN attempts have been made. Unlock with your master password or recovery kit to re-enable the PIN."
            .to_string()
    })?;
    *guard = PinAttemptGuard::from_persisted(persisted);
    state.mark_pin_throttle_loaded();
    Ok(())
}

pub fn retire_unlock_methods_after_key_rotation(state: &VaultState, effects: &dyn DesktopEffects) {
    state.cache_pin_unlock(false);
    state.cache_hello_unlock(false);
    crate::application::unlock::discard_pin_throttle_state(state, effects);
    effects.discard_recovery_replacement();
    state.advance_session_epoch();
}

pub const STAGED_KIT_NEEDS_SYNC: &str =
    "Sync is off on this device, so there is no vault key change to do with the password change.";

pub fn change_master_password_in_state(
    state: &VaultState,
    presence: &ReleasePresence,
    effects: &dyn DesktopEffects,
    request: ChangeMasterPasswordRequest,
) -> VaultResult<ChangeMasterPasswordResult> {
    change_master_password_with(
        state,
        presence,
        effects,
        request,
        vault_key_choice(effects),
        None,
    )
}

pub fn change_master_password_before_a_key_change_in_state(
    state: &VaultState,
    presence: &ReleasePresence,
    effects: &dyn DesktopEffects,
    prepared: &crate::sync::key_change::PreparedKeyChange,
    request: ChangeMasterPasswordRequest,
    shown_kit: &str,
) -> VaultResult<ChangeMasterPasswordResult> {
    let choice = vault_key_choice(effects);
    if choice != crate::vault::storage::VaultKeyChoice::Keep {
        return Err(STAGED_KIT_NEEDS_SYNC.to_string());
    }
    let kit = prepared.staged_kit_shown(shown_kit, std::time::Instant::now())?;
    change_master_password_with(
        state,
        presence,
        effects,
        request,
        choice,
        Some((prepared, kit)),
    )
}

fn change_master_password_with(
    state: &VaultState,
    presence: &ReleasePresence,
    effects: &dyn DesktopEffects,
    request: ChangeMasterPasswordRequest,
    choice: crate::vault::storage::VaultKeyChoice,
    staged_kit: Option<(
        &crate::sync::key_change::PreparedKeyChange,
        Zeroizing<String>,
    )>,
) -> VaultResult<ChangeMasterPasswordResult> {
    const LOCKED: &str = "Unlock your vault before changing its master password.";
    let current_password = request.current_password.map(Zeroizing::new);
    let recovery_kit = request.recovery_kit.map(Zeroizing::new);
    let new_password = Zeroizing::new(request.new_password);
    let settings = key_settings_in_state(state, LOCKED)?;
    let checking = presence.begin_secret_check()?;
    let proofs = prove_rotation_credentials(
        &settings,
        RotationCredentials {
            current_password: current_password.as_deref().map(String::as_str),
            recovery_kit: recovery_kit.as_deref().map(String::as_str),
        },
        &new_password,
    )?;
    drop(current_password);
    drop(recovery_kit);
    {
        let session = state
            .session
            .lock()
            .map_err(|_| "Sesame could not read the unlocked vault session.".to_string())?;
        match proofs.confirm(session.as_ref().ok_or(LOCKED)?) {
            Ok(()) => presence.count_right_secret()?,
            Err(error) if error == WRONG_CURRENT_PASSWORD || error == WRONG_RECOVERY_KIT => {
                presence.count_wrong_secret()?;
                return Err(error);
            }
            Err(error) => return Err(error),
        }
    }
    drop(checking);
    let wraps = match &staged_kit {
        Some((_, kit)) => NewKeyWraps::keeping(&new_password, kit)?,
        None => NewKeyWraps::derive(&new_password)?,
    };
    drop(new_password);
    state.pause_for_test("passwordChangeDerived");
    let mut session = state
        .session
        .lock()
        .map_err(|_| "Sesame could not read the unlocked vault session.".to_string())?;
    let session = session.as_mut().ok_or(LOCKED)?;
    if choice != vault_key_choice(effects) {
        return Err(VAULT_CHANGED_DURING_CHECK.into());
    }
    if let Some((prepared, kit)) = &staged_kit {
        if !prepared.still_shows(kit) {
            return Err(crate::sync::key_change::KIT_REPLACED.into());
        }
    }
    drop(staged_kit);
    let rotation = commit_master_password_rotation(session, &proofs, &wraps, choice)?;
    retire_unlock_methods_after_key_rotation(state, effects);
    crate::application::release_record::open_release_record(state, session);
    effects.report_key_page_fallback(session);
    Ok(ChangeMasterPasswordResult {
        recovery_kit: rotation.recovery_kit,
        backups_remaining: rotation.backups_remaining,
        key_changed: rotation.key_changed,
    })
}

pub fn record_activity() {
    crate::session_activity::record_activity();
}

pub fn set_auto_lock_minutes_in_state(state: &VaultState, minutes: u64) -> VaultResult<()> {
    if !(1..=60).contains(&minutes) {
        return Err("Choose an automatic lock delay between 1 and 60 minutes.".into());
    }
    state.set_auto_lock_minutes(minutes);
    Ok(())
}

pub fn accept_rollback_in_state(
    state: &VaultState,
    effects: &dyn DesktopEffects,
) -> VaultResult<()> {
    let snapshot = state
        .session
        .lock()
        .map_err(|_| "Sesame could not read the vault session.".to_string())?
        .as_ref()
        .map(|unlocked| unlocked.snapshot())
        .ok_or("Unlock your vault first.")?;
    let vault_id = snapshot
        .vault_id
        .ok_or("This vault has no revision record to reset.")?;
    effects.reset_rollback_record(&vault_id, snapshot.revision)
}

pub const OLDER_BACKUP_PREFIX: &str = "olderBackup:";

pub fn require_older_confirmation(
    restored_revision: u64,
    replaced_revision: Option<u64>,
    confirmed: bool,
) -> VaultResult<()> {
    match replaced_revision {
        Some(replaced) if restored_revision < replaced && !confirmed => Err(format!(
            "{OLDER_BACKUP_PREFIX}{restored_revision}:{replaced}"
        )),
        _ => Ok(()),
    }
}
