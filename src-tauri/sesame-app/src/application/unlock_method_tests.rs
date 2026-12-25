use std::sync::Arc;

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use zeroize::Zeroizing;

use crate::release::{ReleasePresence, PRESENCE_REQUIRED};
use crate::test_support::{grant, TestVault};
use sesame_core::api::{open_vault_bytes, open_vault_with_key, unwrap_key_with_password};

use crate::vault::crypto::{decrypt_bytes, default_kdf_params, derive_key, encrypt_bytes};
use crate::vault::key_proof::VAULT_CHANGED_DURING_CHECK;
use crate::vault::storage::{
    persist_session, NO_PIN_TO_REMOVE, PIN_REMOVAL_NEEDS_KIT, WRONG_CURRENT_PASSWORD,
    WRONG_RECOVERY_KIT,
};
use crate::vault::types::VaultFile;
use crate::vault::{
    ChangeMasterPasswordRequest, HelloWrap, MasterPasswordRequest, PinWrap, RemoveUnlockPinRequest,
    RemoveUnlockPinResult, SetUnlockPinRequest, VaultState, PIN_WRAP_AAD,
};

use super::lifecycle::unlock_vault_in_state;
use super::tests::FakeEffects;
use super::unlock::{
    disable_windows_hello_in_state, enable_windows_hello_in_state, remove_unlock_pin_in_state,
    set_unlock_pin_in_state, PIN_REMOVAL_WAITS_FOR_KIT_REQUEST,
};
use super::DesktopEffects;
use crate::sync::coordinator::Coordinator;

#[path = "../../../sesame-core/tests/support/stack_probe.rs"]
mod stack_probe;
use stack_probe::StackLeftovers;

const PIN: &str = "135790";
const MASTER_PASSWORD: &str = "fictional master password";

fn vault() -> TestVault {
    TestVault::with_login("fictional-login", "https://northwind.example")
}

fn vault_bytes(vault: &TestVault) -> Vec<u8> {
    std::fs::read(vault.path()).expect("vault bytes")
}

fn session_has_pin(vault: &TestVault) -> bool {
    vault
        .state
        .session
        .lock()
        .expect("session lock")
        .as_ref()
        .expect("session")
        .pin_wrap
        .is_some()
}

fn session_has_hello(vault: &TestVault) -> bool {
    vault
        .state
        .session
        .lock()
        .expect("session lock")
        .as_ref()
        .expect("session")
        .hello_wrap
        .is_some()
}

fn store_pin_wrap(vault: &TestVault) {
    let mut session = vault.state.session.lock().expect("session lock");
    let session = session.as_mut().expect("session");
    let kdf = default_kdf_params();
    let protected_pepper = URL_SAFE_NO_PAD.encode([9_u8; 32]);
    let wrapping_key = derive_key(&format!("{PIN}:{protected_pepper}"), &kdf).expect("derived key");
    let key_wrap = session
        .expose_vault_key(|key| encrypt_bytes(&wrapping_key, key, PIN_WRAP_AAD))
        .expect("wrapped key");
    session.pin_wrap = Some(PinWrap {
        kdf,
        protected_pepper,
        key_wrap,
    });
    persist_session(session).expect("persisted pin wrap");
}

fn store_hello_wrap(vault: &TestVault) {
    let mut session = vault.state.session.lock().expect("session lock");
    let session = session.as_mut().expect("session");
    session.hello_wrap = Some(HelloWrap {
        key_name: "sesame-vault-hello-fictional-key_01".to_string(),
        ciphertext: URL_SAFE_NO_PAD.encode([3_u8; 64]),
    });
    persist_session(session).expect("persisted hello wrap");
}

fn set_pin(master_password: &str, pin: &str) -> SetUnlockPinRequest {
    SetUnlockPinRequest {
        pin: pin.to_string(),
        master_password: master_password.to_string(),
    }
}

fn password(master_password: &str) -> MasterPasswordRequest {
    MasterPasswordRequest {
        master_password: master_password.to_string(),
    }
}

const COOLDOWN: &str = "Too many attempts. Try again in 5 seconds.";

#[test]
fn setting_a_pin_without_the_master_password_is_refused_and_writes_nothing() {
    let vault = vault();
    let effects = FakeEffects::new(vault.path().to_path_buf());
    let before = vault_bytes(&vault);
    let presence = ReleasePresence::default();
    grant(&vault, &presence);
    for wrong in ["fictional wrong password", ""] {
        assert_eq!(
            set_unlock_pin_in_state(&vault.state, &presence, &effects, set_pin(wrong, PIN)),
            Err(WRONG_CURRENT_PASSWORD.to_string()),
            "{wrong:?}"
        );
        assert_eq!(vault_bytes(&vault), before);
        assert!(!session_has_pin(&vault));
    }
}

#[test]
fn wrong_passwords_for_a_pin_count_toward_the_cooldown() {
    let vault = vault();
    let effects = FakeEffects::new(vault.path().to_path_buf());
    let presence = ReleasePresence::default();
    for _ in 0..3 {
        assert_eq!(
            set_unlock_pin_in_state(
                &vault.state,
                &presence,
                &effects,
                set_pin("fictional wrong password", PIN)
            ),
            Err(WRONG_CURRENT_PASSWORD.to_string())
        );
    }
    assert_eq!(
        set_unlock_pin_in_state(
            &vault.state,
            &presence,
            &effects,
            set_pin(MASTER_PASSWORD, PIN)
        ),
        Err(COOLDOWN.to_string())
    );
    assert!(!session_has_pin(&vault));
}

#[test]
fn a_malformed_pin_is_refused_before_the_password_is_checked() {
    let vault = vault();
    let effects = FakeEffects::new(vault.path().to_path_buf());
    let presence = ReleasePresence::default();
    for _ in 0..4 {
        let refused = set_unlock_pin_in_state(
            &vault.state,
            &presence,
            &effects,
            set_pin("fictional wrong password", "12"),
        );
        assert!(
            matches!(&refused, Err(message) if message != WRONG_CURRENT_PASSWORD && message != COOLDOWN)
        );
    }
}

#[test]
fn setting_a_pin_with_the_master_password_gets_past_the_check() {
    let vault = vault();
    let effects = FakeEffects::new(vault.path().to_path_buf());
    let saved = set_unlock_pin_in_state(
        &vault.state,
        &ReleasePresence::default(),
        &effects,
        set_pin(MASTER_PASSWORD, PIN),
    );
    match &saved {
        Ok(()) => assert!(session_has_pin(&vault)),
        Err(message) => {
            assert!(
                message.contains("wallet")
                    || message.contains("Secret Service")
                    || message.contains("Device protection"),
                "{message}"
            );
            assert!(!session_has_pin(&vault));
        }
    }
}

#[test]
fn a_pin_survives_a_record_save_while_it_is_prepared() {
    let vault = vault();
    let checked = {
        let session = vault.state.session.lock().expect("session lock");
        crate::vault::key_proof::KeySettings::of(session.as_ref().expect("session"))
    };
    vault.seed(|payload| payload.entries[0].title = "Northwind renamed".to_string());
    vault.state.advance_session_epoch();
    assert_eq!(
        super::unlock::apply_unlock_pin_in_state(
            &vault.state,
            &FakeEffects::new(vault.path().to_path_buf()),
            &checked,
            &crate::vault::key_proof::NewPinWrap::for_tests(&[4_u8; 32]),
        ),
        Ok(())
    );
    assert!(session_has_pin(&vault));
}

#[test]
fn a_password_change_counts_wrong_secrets_toward_the_cooldown() {
    let vault = vault();
    let effects = FakeEffects::without_sync(vault.path().to_path_buf());
    let presence = ReleasePresence::default();
    let kit = vault.recovery_kit.clone();
    let change = |current: &str, kit: &str| ChangeMasterPasswordRequest {
        current_password: Some(current.to_string()),
        recovery_kit: Some(kit.to_string()),
        new_password: "fictional replacement passphrase 9031".to_string(),
    };
    assert!(super::unlock::change_master_password_in_state(
        &vault.state,
        &presence,
        &effects,
        change("fictional wrong password", &kit)
    )
    .is_err());
    assert!(super::unlock::change_master_password_in_state(
        &vault.state,
        &presence,
        &effects,
        change(MASTER_PASSWORD, "AAAA-BBBB-CCCC-DDDD")
    )
    .is_err());
    assert!(super::unlock::change_master_password_in_state(
        &vault.state,
        &presence,
        &effects,
        change("fictional wrong password", &kit)
    )
    .is_err());
    assert_eq!(
        super::unlock::change_master_password_in_state(
            &vault.state,
            &presence,
            &effects,
            change(MASTER_PASSWORD, &kit)
        )
        .err(),
        Some(COOLDOWN.to_string())
    );
    assert!(open_vault_bytes(&vault_bytes(&vault), MASTER_PASSWORD).is_ok());
}

#[test]
fn password_change_guesses_made_at_the_same_time_still_meet_the_cooldown() {
    let vault = vault();
    let presence = ReleasePresence::default();
    let kit = vault.recovery_kit.clone();
    let results: Vec<_> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..5)
            .map(|_| {
                let (vault, presence, kit) = (&vault, &presence, kit.clone());
                scope.spawn(move || {
                    super::unlock::change_master_password_in_state(
                        &vault.state,
                        presence,
                        &FakeEffects::without_sync(vault.path().to_path_buf()),
                        ChangeMasterPasswordRequest {
                            current_password: Some("fictional wrong password".to_string()),
                            recovery_kit: Some(kit),
                            new_password: "fictional replacement passphrase 9031".to_string(),
                        },
                    )
                    .err()
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|handle| handle.join().expect("guess"))
            .collect()
    });
    let cooled = results
        .iter()
        .filter(|result| result.as_deref() == Some(COOLDOWN))
        .count();
    assert_eq!(cooled, 2, "{results:?}");
}

fn removal(vault: &TestVault, master_password: &str, recovery_kit: &str) -> RemoveUnlockPinRequest {
    let _ = vault;
    RemoveUnlockPinRequest {
        master_password: master_password.to_string(),
        recovery_kit: recovery_kit.to_string(),
    }
}

fn right_removal(vault: &TestVault) -> RemoveUnlockPinRequest {
    removal(vault, MASTER_PASSWORD, &vault.recovery_kit)
}

fn stored_file(vault: &TestVault) -> VaultFile {
    serde_json::from_slice(&vault_bytes(vault)).expect("vault file")
}

fn old_key_from_pin(file: &VaultFile) -> [u8; 32] {
    let wrap = file.pin_wrap.as_ref().expect("pin wrap");
    let wrapping_key =
        derive_key(&format!("{PIN}:{}", wrap.protected_pepper), &wrap.kdf).expect("derived key");
    decrypt_bytes(&wrapping_key, &wrap.key_wrap, PIN_WRAP_AAD)
        .expect("old vault key")
        .as_slice()
        .try_into()
        .expect("32 byte key")
}

fn local_effects(vault: &TestVault) -> FakeEffects<'static> {
    let data_dir = vault
        .path()
        .parent()
        .expect("vault folder")
        .join("sync-data");
    std::fs::create_dir_all(&data_dir).expect("sync data folder");
    FakeEffects::with_sync(vault.path().to_path_buf(), data_dir, Coordinator::new())
}

fn synced_effects(vault: &TestVault) -> FakeEffects<'static> {
    let data_dir = vault
        .path()
        .parent()
        .expect("vault folder")
        .join("sync-data");
    std::fs::create_dir_all(&data_dir).expect("sync data folder");
    let store = crate::application::sync::SyncStore::new(data_dir.clone());
    std::fs::write(store.identity_path(), b"fictional identity").expect("sync identity");
    FakeEffects::with_sync(vault.path().to_path_buf(), data_dir, Coordinator::new())
}

#[test]
fn removing_a_pin_without_both_secrets_keeps_it_and_writes_nothing() {
    let vault = vault();
    store_pin_wrap(&vault);
    let effects = local_effects(&vault);
    let before = vault_bytes(&vault);
    let kit = vault.recovery_kit.clone();
    let cases = [
        (
            "a wrong master password",
            removal(&vault, "fictional wrong password", &kit),
            WRONG_CURRENT_PASSWORD,
        ),
        (
            "both wrong",
            removal(&vault, "fictional wrong password", "AAAA-BBBB-CCCC-DDDD"),
            WRONG_CURRENT_PASSWORD,
        ),
        (
            "a wrong recovery kit",
            removal(&vault, MASTER_PASSWORD, "AAAA-BBBB-CCCC-DDDD"),
            WRONG_RECOVERY_KIT,
        ),
    ];
    for (name, request, message) in cases {
        let presence = ReleasePresence::default();
        assert_eq!(
            remove_unlock_pin_in_state(&vault.state, &presence, &effects, request),
            Err(message.to_string()),
            "{name}"
        );
        assert_eq!(vault_bytes(&vault), before, "{name}");
        assert!(session_has_pin(&vault), "{name}");
    }
    assert!(effects.calls().is_empty());
}

#[test]
fn wrong_recovery_kits_count_toward_the_cooldown() {
    let vault = vault();
    store_pin_wrap(&vault);
    let effects = local_effects(&vault);
    let presence = ReleasePresence::default();
    for _ in 0..3 {
        assert_eq!(
            remove_unlock_pin_in_state(
                &vault.state,
                &presence,
                &effects,
                removal(&vault, MASTER_PASSWORD, "AAAA-BBBB-CCCC-DDDD")
            ),
            Err(WRONG_RECOVERY_KIT.to_string())
        );
    }
    assert_eq!(
        remove_unlock_pin_in_state(&vault.state, &presence, &effects, right_removal(&vault)),
        Err("Too many attempts. Try again in 5 seconds.".to_string())
    );
    assert!(session_has_pin(&vault));
}

#[test]
fn removing_a_pin_that_is_not_set_or_without_a_kit_is_refused() {
    let vault = vault();
    let effects = local_effects(&vault);
    assert_eq!(
        remove_unlock_pin_in_state(
            &vault.state,
            &ReleasePresence::default(),
            &effects,
            right_removal(&vault)
        ),
        Err(NO_PIN_TO_REMOVE.to_string())
    );
    store_pin_wrap(&vault);
    {
        let mut session = vault.state.session.lock().expect("session lock");
        let session = session.as_mut().expect("session");
        session.recovery_wrap = None;
        session.recovery_kdf = None;
        persist_session(session).expect("persisted vault without a kit");
    }
    let before = vault_bytes(&vault);
    assert_eq!(
        remove_unlock_pin_in_state(
            &vault.state,
            &ReleasePresence::default(),
            &effects,
            right_removal(&vault)
        ),
        Err(PIN_REMOVAL_NEEDS_KIT.to_string())
    );
    assert_eq!(vault_bytes(&vault), before);
}

#[test]
fn removing_a_pin_gives_the_vault_a_new_key_and_keeps_the_password_and_kit() {
    let vault = vault();
    store_pin_wrap(&vault);
    store_hello_wrap(&vault);
    let copy_with_pin = stored_file(&vault);
    let old_key = old_key_from_pin(&copy_with_pin);
    let epoch = vault.state.session_epoch();
    let effects = local_effects(&vault);
    let presence = ReleasePresence::default();
    grant(&vault, &presence);
    assert!(presence.require(epoch).is_ok());
    let spaced_kit = format!("  {}  ", vault.recovery_kit.to_ascii_lowercase());

    assert_eq!(
        remove_unlock_pin_in_state(
            &vault.state,
            &presence,
            &effects,
            removal(&vault, MASTER_PASSWORD, &spaced_kit)
        ),
        Ok(RemoveUnlockPinResult {
            key_changed: true,
            backups_remaining: Some(0),
        })
    );

    let after = stored_file(&vault);
    assert!(after.pin_wrap.is_none());
    assert!(after.hello_wrap.is_none());
    assert!(!session_has_pin(&vault));
    assert!(!session_has_hello(&vault));
    assert_ne!(after.key_wrap.ciphertext, copy_with_pin.key_wrap.ciphertext);
    assert!(open_vault_bytes(&vault_bytes(&vault), MASTER_PASSWORD).is_ok());
    assert!(open_vault_bytes(&vault_bytes(&vault), &vault.recovery_kit).is_ok());
    assert!(open_vault_with_key(&after, &old_key).is_err());
    assert!(open_vault_with_key(&copy_with_pin, &old_key).is_ok());
    assert_ne!(vault.state.session_epoch(), epoch);
    assert_eq!(
        presence.require(vault.state.session_epoch()),
        Err(PRESENCE_REQUIRED.to_string())
    );
}

#[test]
fn unlocking_and_changing_the_vault_key_leave_no_key_on_the_stack() {
    let vault = vault();
    store_pin_wrap(&vault);
    let before = stored_file(&vault);
    let old_key = unwrap_key_with_password(&before, MASTER_PASSWORD).expect("old key");
    let effects = local_effects(&vault);
    let presence = ReleasePresence::default();
    *vault.state.session.lock().expect("session lock") = None;

    let leftovers = StackLeftovers::after(|| {
        unlock_vault_in_state(
            &vault.state,
            &presence,
            &effects,
            Zeroizing::new(MASTER_PASSWORD.to_string()),
        )
        .expect("unlocked vault");
        grant(&vault, &presence);
        remove_unlock_pin_in_state(&vault.state, &presence, &effects, right_removal(&vault))
            .expect("changed key");
    });

    let new_key = unwrap_key_with_password(&stored_file(&vault), MASTER_PASSWORD).expect("new key");
    assert_ne!(*old_key, *new_key);
    assert!(!leftovers.contain_part_of(&old_key));
    assert!(!leftovers.contain_part_of(&new_key));
}

#[test]
fn a_vault_that_locks_while_the_keys_are_derived_keeps_its_pin() {
    let vault = vault();
    store_pin_wrap(&vault);
    let effects = local_effects(&vault);
    let before = vault_bytes(&vault);
    *vault.state.test_pause.lock().expect("pause") = Some(Arc::new(|state, point| {
        if point == "pinRemovalDerived" {
            let unlocked = state.session.lock().expect("session lock").take();
            assert_eq!(state.lock_if_unlocked(), Ok(false));
            if let Some(unlocked) = unlocked {
                state.install_session(&mut state.session.lock().expect("session lock"), unlocked);
                state.advance_session_epoch();
            }
        }
    }));
    let removed = remove_unlock_pin_in_state(
        &vault.state,
        &ReleasePresence::default(),
        &effects,
        right_removal(&vault),
    );
    *vault.state.test_pause.lock().expect("pause") = None;
    assert_eq!(removed, Err(VAULT_CHANGED_DURING_CHECK.to_string()));
    assert_eq!(vault_bytes(&vault), before);
    assert!(session_has_pin(&vault));
}

#[test]
fn a_master_password_change_while_the_keys_are_derived_wins() {
    let vault = vault();
    store_pin_wrap(&vault);
    let effects = local_effects(&vault);
    let kit = vault.recovery_kit.clone();
    let path = vault.path().to_path_buf();
    *vault.state.test_pause.lock().expect("pause") = Some(Arc::new(move |state, point| {
        if point == "pinRemovalDerived" {
            *state.test_pause.lock().expect("pause") = None;
            super::unlock::change_master_password_in_state(
                state,
                &crate::release::ReleasePresence::default(),
                &FakeEffects::without_sync(path.clone()),
                ChangeMasterPasswordRequest {
                    current_password: Some(MASTER_PASSWORD.to_string()),
                    recovery_kit: Some(kit.clone()),
                    new_password: "fictional replacement passphrase 9031".to_string(),
                },
            )
            .expect("changed the master password");
        }
    }));
    let removed = remove_unlock_pin_in_state(
        &vault.state,
        &ReleasePresence::default(),
        &effects,
        right_removal(&vault),
    );
    assert!(removed.is_err());
    assert!(open_vault_bytes(
        &vault_bytes(&vault),
        "fictional replacement passphrase 9031"
    )
    .is_ok());
}

#[test]
fn a_failed_write_keeps_the_old_key_and_the_pin() {
    let vault = vault();
    store_pin_wrap(&vault);
    let effects = local_effects(&vault);
    let before = vault_bytes(&vault);
    let path = vault.path().to_path_buf();
    let saved = path.with_extension("saved");
    let (blocked_path, blocked_saved) = (path.clone(), saved.clone());
    *vault.state.test_pause.lock().expect("pause") = Some(Arc::new(move |_, point| {
        if point == "pinRemovalDerived" {
            std::fs::rename(&blocked_path, &blocked_saved).expect("moved the vault aside");
            std::fs::create_dir(&blocked_path).expect("a folder where the vault file goes");
        }
    }));
    let removed = remove_unlock_pin_in_state(
        &vault.state,
        &ReleasePresence::default(),
        &effects,
        right_removal(&vault),
    );
    *vault.state.test_pause.lock().expect("pause") = None;
    std::fs::remove_dir(&path).expect("removed the blocking folder");
    std::fs::rename(&saved, &path).expect("put the vault back");
    assert!(removed.is_err());
    assert_eq!(vault_bytes(&vault), before);
    assert!(session_has_pin(&vault));
    let session = vault.state.session.lock().expect("session lock");
    let session = session.as_ref().expect("session");
    let old_key = old_key_from_pin(&serde_json::from_slice(&before).expect("vault file"));
    assert!(session
        .expose_vault_key(|key| Ok(key.as_slice() == old_key.as_slice()))
        .expect("vault key"));
}

#[test]
fn wrong_master_passwords_count_toward_the_cooldown() {
    let vault = vault();
    store_pin_wrap(&vault);
    let effects = local_effects(&vault);
    let presence = ReleasePresence::default();
    let kit = vault.recovery_kit.clone();
    for _ in 0..3 {
        assert_eq!(
            remove_unlock_pin_in_state(
                &vault.state,
                &presence,
                &effects,
                removal(&vault, "fictional wrong password", &kit)
            ),
            Err(WRONG_CURRENT_PASSWORD.to_string())
        );
    }
    assert_eq!(
        remove_unlock_pin_in_state(&vault.state, &presence, &effects, right_removal(&vault)),
        Err("Too many attempts. Try again in 5 seconds.".to_string())
    );
    assert!(session_has_pin(&vault));
}

#[test]
fn guesses_made_at_the_same_time_still_meet_the_cooldown() {
    let vault = vault();
    store_pin_wrap(&vault);
    let presence = ReleasePresence::default();
    let kit = vault.recovery_kit.clone();
    let results: Vec<_> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..5)
            .map(|_| {
                let (vault, presence, kit) = (&vault, &presence, kit.clone());
                scope.spawn(move || {
                    remove_unlock_pin_in_state(
                        &vault.state,
                        presence,
                        &local_effects(vault),
                        removal(vault, "fictional wrong password", &kit),
                    )
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|handle| handle.join().expect("guess"))
            .collect()
    });
    let refused_by_cooldown = results
        .iter()
        .filter(|result| {
            result.as_ref().err().map(String::as_str)
                == Some("Too many attempts. Try again in 5 seconds.")
        })
        .count();
    assert_eq!(refused_by_cooldown, 2, "{results:?}");
    assert!(session_has_pin(&vault));
}

#[test]
fn a_device_with_sync_drops_the_pin_and_keeps_its_vault_key() {
    let vault = vault();
    store_pin_wrap(&vault);
    let copy_with_pin = stored_file(&vault);
    let old_key = old_key_from_pin(&copy_with_pin);
    let effects = synced_effects(&vault);
    assert_eq!(
        remove_unlock_pin_in_state(
            &vault.state,
            &ReleasePresence::default(),
            &effects,
            right_removal(&vault)
        ),
        Ok(RemoveUnlockPinResult {
            key_changed: false,
            backups_remaining: None,
        })
    );
    let after = stored_file(&vault);
    assert!(after.pin_wrap.is_none());
    assert!(!session_has_pin(&vault));
    assert!(open_vault_with_key(&after, &old_key).is_ok());
}

#[test]
fn a_pending_recovery_kit_request_blocks_a_key_change() {
    let vault = vault();
    store_pin_wrap(&vault);
    let effects = local_effects(&vault);
    std::fs::write(
        effects.recovery_replacement_path().expect("request path"),
        b"fictional pending request",
    )
    .expect("pending request");
    let before = vault_bytes(&vault);
    assert_eq!(
        remove_unlock_pin_in_state(
            &vault.state,
            &ReleasePresence::default(),
            &effects,
            right_removal(&vault)
        ),
        Err(PIN_REMOVAL_WAITS_FOR_KIT_REQUEST.to_string())
    );
    assert_eq!(vault_bytes(&vault), before);
    assert!(session_has_pin(&vault));
}

#[test]
fn a_pin_prepared_before_a_removal_is_not_saved_after_it() {
    let vault = vault();
    store_pin_wrap(&vault);
    let checked = {
        let session = vault.state.session.lock().expect("session lock");
        crate::vault::key_proof::KeySettings::of(session.as_ref().expect("session"))
    };
    assert!(remove_unlock_pin_in_state(
        &vault.state,
        &ReleasePresence::default(),
        &local_effects(&vault),
        right_removal(&vault)
    )
    .is_ok());
    let saved = super::unlock::apply_unlock_pin_in_state(
        &vault.state,
        &FakeEffects::new(vault.path().to_path_buf()),
        &checked,
        &crate::vault::key_proof::NewPinWrap::for_tests(&[4_u8; 32]),
    );
    assert_eq!(saved, Err(VAULT_CHANGED_DURING_CHECK.to_string()));
    assert!(!session_has_pin(&vault));
}

#[test]
fn a_pin_prepared_before_a_removal_on_a_sync_device_is_not_saved_after_it() {
    let vault = vault();
    store_pin_wrap(&vault);
    let checked = {
        let session = vault.state.session.lock().expect("session lock");
        crate::vault::key_proof::KeySettings::of(session.as_ref().expect("session"))
    };
    let removed = remove_unlock_pin_in_state(
        &vault.state,
        &ReleasePresence::default(),
        &synced_effects(&vault),
        right_removal(&vault),
    )
    .expect("removed the PIN");
    assert!(!removed.key_changed);
    let saved = super::unlock::apply_unlock_pin_in_state(
        &vault.state,
        &FakeEffects::new(vault.path().to_path_buf()),
        &checked,
        &crate::vault::key_proof::NewPinWrap::for_tests(&[4_u8; 32]),
    );
    assert_eq!(saved, Err(VAULT_CHANGED_DURING_CHECK.to_string()));
    assert!(!session_has_pin(&vault));
}

#[test]
fn a_pin_setup_survives_a_record_save_that_leaves_the_pin_alone() {
    let vault = vault();
    let checked = {
        let session = vault.state.session.lock().expect("session lock");
        crate::vault::key_proof::KeySettings::of(session.as_ref().expect("session"))
    };
    {
        let mut session = vault.state.session.lock().expect("session lock");
        let session = session.as_mut().expect("session");
        persist_session(session).expect("saved the records");
    }
    let saved = super::unlock::apply_unlock_pin_in_state(
        &vault.state,
        &FakeEffects::new(vault.path().to_path_buf()),
        &checked,
        &crate::vault::key_proof::NewPinWrap::for_tests(&[4_u8; 32]),
    );
    assert_eq!(saved, Ok(()));
    assert!(session_has_pin(&vault));
}

#[test]
fn turning_windows_hello_on_or_off_without_the_master_password_is_refused() {
    let vault = vault();
    let presence = ReleasePresence::default();
    grant(&vault, &presence);
    let before = vault_bytes(&vault);
    assert_eq!(
        enable_windows_hello_in_state(
            &vault.state,
            &presence,
            password("fictional wrong password")
        ),
        Err(WRONG_CURRENT_PASSWORD.to_string())
    );
    assert!(!session_has_hello(&vault));
    store_hello_wrap(&vault);
    let with_hello = vault_bytes(&vault);
    assert_ne!(with_hello, before);
    assert_eq!(
        disable_windows_hello_in_state(
            &vault.state,
            &presence,
            password("fictional wrong password")
        ),
        Err(WRONG_CURRENT_PASSWORD.to_string())
    );
    assert_eq!(vault_bytes(&vault), with_hello);
    assert!(session_has_hello(&vault));
}

#[test]
fn turning_on_windows_hello_with_the_master_password_gets_past_the_check() {
    let vault = vault();
    let enabled = enable_windows_hello_in_state(
        &vault.state,
        &ReleasePresence::default(),
        password(MASTER_PASSWORD),
    );
    if cfg!(windows) {
        assert_ne!(enabled, Err(WRONG_CURRENT_PASSWORD.to_string()));
        assert_eq!(enabled.is_ok(), session_has_hello(&vault));
    } else {
        let message = enabled.expect_err("no Windows Hello off Windows");
        assert_ne!(message, WRONG_CURRENT_PASSWORD);
        assert!(!session_has_hello(&vault));
    }
}

#[test]
fn turning_off_windows_hello_with_the_master_password_drops_it() {
    let vault = vault();
    store_hello_wrap(&vault);
    assert_eq!(
        disable_windows_hello_in_state(
            &vault.state,
            &ReleasePresence::default(),
            password(MASTER_PASSWORD)
        ),
        Ok(())
    );
    assert!(!session_has_hello(&vault));
}

#[test]
fn a_locked_vault_reports_locked_before_asking_for_the_password() {
    let state = VaultState::default();
    let presence = ReleasePresence::default();
    assert_eq!(
        enable_windows_hello_in_state(&state, &presence, password(MASTER_PASSWORD)),
        Err("Unlock your vault before turning on Windows Hello unlock.".to_string())
    );
    assert_eq!(
        disable_windows_hello_in_state(&state, &presence, password(MASTER_PASSWORD)),
        Err("Unlock your vault before turning off Windows Hello unlock.".to_string())
    );
}

#[test]
fn the_hello_status_counts_only_a_key_name_sesame_created() {
    let directory =
        std::env::temp_dir().join(format!("sesame-hello-status-{}", crate::vault::random_id()));
    std::fs::create_dir_all(&directory).expect("test directory");
    let path = directory.join("vault.sesame");
    for (name, expected) in [
        ("sesame-vault-hello-fictional-key_01", true),
        ("victim-app//someone-elses-key", false),
        ("fictional-hello-key", false),
    ] {
        let file = serde_json::json!({ "helloWrap": { "keyName": name, "ciphertext": "AAAA" } });
        std::fs::write(&path, serde_json::to_vec(&file).expect("json")).expect("written");
        assert_eq!(
            super::unlock::stored_vault_has_hello(&path),
            expected,
            "{name}"
        );
    }
    std::fs::remove_dir_all(&directory).expect("removed test directory");
}
