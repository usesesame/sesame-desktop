#[path = "support/stack_probe.rs"]
mod stack_probe;

use std::fs;
use std::hint::black_box;
use std::panic::{catch_unwind, AssertUnwindSafe};

use sesame_core::api::{create_vault, open_vault_with_password, unwrap_key_with_password};
use sesame_core::crypto::{decrypt_bytes, default_kdf_params, derive_key, encrypt_bytes};
use sesame_core::key_bytes::{with_cleared_stack, KeyBytes};
use sesame_core::storage::{commit_payload_change, persist_session};
use sesame_core::{random_id, UnlockedVault, VaultEntry};
use stack_probe::StackLeftovers;

const PASSWORD: &str = "fictional master password";
const FRAME_ALLOWANCE: usize = 2048;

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
fn key_work_stays_inside_the_cleared_stack() {
    let cleared = StackLeftovers::after(|| with_cleared_stack(|| ())).depth();
    let key = KeyBytes::random().expect("key");
    let kdf = default_kdf_params();
    let sealed = encrypt_bytes(&key, &[7; 4096], b"fictional").expect("sealed");

    let deriving = StackLeftovers::after(|| drop(derive_key(PASSWORD, &kdf))).depth();
    let sealing =
        StackLeftovers::after(|| drop(encrypt_bytes(&key, &[7; 4096], b"fictional"))).depth();
    let opening =
        StackLeftovers::after(|| drop(decrypt_bytes(&key, &sealed, b"fictional"))).depth();

    for (work, depth) in [
        ("deriving", deriving),
        ("sealing", sealing),
        ("opening", opening),
    ] {
        assert!(
            depth <= cleared + FRAME_ALLOWANCE,
            "{work} reached {depth} bytes, cleared {cleared}"
        );
    }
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
