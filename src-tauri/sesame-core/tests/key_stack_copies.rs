#[path = "support/stack_probe.rs"]
mod stack_probe;

use std::fs;
use std::hint::black_box;
use std::panic::{catch_unwind, AssertUnwindSafe};

use sesame_core::api::{create_vault, open_vault_with_password, unwrap_key_with_password};
use sesame_core::crypto::{decrypt_bytes, default_kdf_params, derive_key, encrypt_bytes};
use sesame_core::key_bytes::{with_cleared_stack, KeyBytes, CLEARED_STACK_BYTES};
use sesame_core::storage::{commit_payload_change, persist_session};
use sesame_core::{random_id, UnlockedVault, VaultEntry, VaultKey};
use stack_probe::StackLeftovers;

const PASSWORD: &str = "fictional master password";

#[inline(never)]
fn leave_a_copy(key: &[u8; 32]) {
    let copy = *key;
    black_box(&copy);
}

#[inline(never)]
fn fail_while_holding_copies(key: &[u8; 32]) {
    let copies = [*key; 64];
    black_box(&copies);
    panic!("fictional failure");
}

fn leftovers_after_a_panic(operation: impl FnOnce()) -> StackLeftovers {
    StackLeftovers::after(|| {
        assert!(catch_unwind(AssertUnwindSafe(operation)).is_err());
    })
}

#[test]
fn the_probe_finds_a_key_left_on_the_stack() {
    let key = KeyBytes::random().expect("key");
    let leftovers = StackLeftovers::after(|| leave_a_copy(&key));
    assert!(leftovers.contain_part_of(&key));
}

#[test]
fn cleared_work_leaves_no_key_on_the_stack() {
    let key = KeyBytes::random().expect("key");
    let leftovers = StackLeftovers::after(|| with_cleared_stack(|| leave_a_copy(&key)));
    assert!(!leftovers.contain_part_of(&key));
}

#[test]
fn work_that_panics_leaves_no_key_on_the_stack() {
    let key = KeyBytes::random().expect("key");
    assert!(leftovers_after_a_panic(|| fail_while_holding_copies(&key)).contain_part_of(&key));
    assert!(
        !leftovers_after_a_panic(|| with_cleared_stack(|| fail_while_holding_copies(&key)))
            .contain_part_of(&key)
    );
}

#[test]
fn unlocking_and_saving_leave_no_key_on_the_stack() {
    let directory = std::env::temp_dir().join(format!("sesame-key-copies-{}", random_id()));
    fs::create_dir_all(&directory).expect("test directory");
    let path = directory.join("vault.sesame");
    let (created, _kit) = create_vault(PASSWORD, "Fictional vault").expect("created vault");
    let file = created.file.clone();
    drop(created);
    let vault_key = unwrap_key_with_password(&file, PASSWORD).expect("vault key");
    let wrapping_key = derive_key(PASSWORD, &file.kdf).expect("wrapping key");

    let leftovers = StackLeftovers::after(|| {
        let opened = open_vault_with_password(&file, PASSWORD).expect("opened vault");
        let mut session = UnlockedVault::from_opened(path.clone(), &opened).expect("session");
        drop(opened);
        session.setup_complete = true;
        persist_session(&mut session).expect("first save");
        let mut payload = session.open_payload().expect("payload").clone();
        let mut entry = VaultEntry::default();
        entry.id = "fictional-login".into();
        entry.password = "fictional password".into();
        payload.entries.push(entry);
        commit_payload_change(&mut session, payload).expect("second save");
        session
            .expose_vault_key(|key| encrypt_bytes(key, b"fictional", b"fictional"))
            .expect("exposed key");
    });
    fs::remove_dir_all(&directory).expect("removed directory");

    assert!(!leftovers.contain_part_of(&vault_key));
    assert!(!leftovers.contain_part_of(&wrapping_key));
}

#[test]
fn deriving_a_key_leaves_it_off_the_stack() {
    let kdf = default_kdf_params();
    let key = derive_key(PASSWORD, &kdf).expect("key");
    let leftovers = StackLeftovers::after(|| drop(derive_key(PASSWORD, &kdf)));
    assert!(!leftovers.contain_part_of(&key));
}

#[test]
fn sealing_with_a_key_leaves_it_off_the_stack() {
    let key = KeyBytes::random().expect("key");
    let sealed_key = KeyBytes::random().expect("sealed key");
    let leftovers = StackLeftovers::after(|| drop(encrypt_bytes(&key, &*sealed_key, b"fictional")));
    assert!(!leftovers.contain_part_of(&key));
    assert!(!leftovers.contain_part_of(&sealed_key));
}

#[test]
fn opening_with_a_key_leaves_it_off_the_stack() {
    let key = KeyBytes::random().expect("key");
    let sealed_key = KeyBytes::random().expect("sealed key");
    let sealed = encrypt_bytes(&key, &*sealed_key, b"fictional").expect("sealed");
    let leftovers = StackLeftovers::after(|| drop(decrypt_bytes(&key, &sealed, b"fictional")));
    assert!(!leftovers.contain_part_of(&key));
    assert!(!leftovers.contain_part_of(&sealed_key));
}

#[test]
fn exposing_a_key_leaves_it_off_the_stack() {
    let key = KeyBytes::random().expect("key");
    let stored = VaultKey::new(&key).expect("stored key");
    let leftovers = StackLeftovers::after(|| {
        stored
            .expose(|key| {
                leave_a_copy(key);
                Ok(())
            })
            .expect("exposed key");
    });
    assert!(!leftovers.contain_part_of(&key));
}

#[inline(never)]
fn use_stack<const BYTES: usize>() {
    let space = [black_box(1_u8); BYTES];
    black_box(&space);
}

#[test]
fn the_probe_measures_how_deep_work_went() {
    let idle = StackLeftovers::after(|| ()).depth();
    let cleared = StackLeftovers::after(|| with_cleared_stack(|| ())).depth();
    let deeper = StackLeftovers::after(use_stack::<{ 2 * CLEARED_STACK_BYTES }>).depth();
    assert!(idle < 4096, "idle work reached {idle} bytes");
    assert!(
        (CLEARED_STACK_BYTES..CLEARED_STACK_BYTES + 4096).contains(&cleared),
        "clearing reached {cleared} bytes"
    );
    assert!(
        deeper >= 2 * CLEARED_STACK_BYTES,
        "deep work reached {deeper} bytes"
    );
}

#[test]
fn a_key_never_prints_its_bytes() {
    assert_eq!(format!("{:?}", KeyBytes::copy_of(&[42; 32])), "KeyBytes");
}

#[test]
fn a_key_of_the_wrong_length_is_refused() {
    assert!(KeyBytes::from_slice(&[1; 31]).is_none());
    assert!(KeyBytes::from_slice(&[1; 33]).is_none());
    assert_eq!(*KeyBytes::from_slice(&[1; 32]).expect("key"), [1; 32]);
}
