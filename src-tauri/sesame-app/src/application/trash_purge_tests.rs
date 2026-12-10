use std::sync::{Arc, Barrier};
use std::time::{Duration, Instant};

use super::history::{
    delete_trashed_item_in_state, empty_trash_in_state, restore_trashed_item_in_state,
};
use super::logins::delete_login_in_state;
use crate::release::{ReleasePresence, PRESENCE_REQUIRED};
use crate::test_support::{grant, TestVault};
use crate::vault::storage::payload_with_saved_login;
use crate::vault::trash::TRASH_RETENTION_SECONDS;
use crate::vault::util::unix_timestamp;
use crate::vault::{TaggedItem, TrashedItem, VaultEntry, VaultState};

const LOCKED_PURGE: &str = "Unlock your vault before deleting an item for good.";
const LOCKED_EMPTY: &str = "Unlock your vault before emptying the trash.";

struct Kept {
    bytes: Vec<u8>,
    previous: Option<Vec<u8>>,
    trash: Vec<(String, u64)>,
    history: usize,
    epoch: u64,
}

fn vault_with_trash() -> TestVault {
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    vault.seed(|payload| {
        let mut edited = payload.entries[0].clone();
        edited.password = "fictional-overwritten-secret".to_string();
        let mut other = VaultEntry::default();
        other.id = "fictional-other".to_string();
        other.title = "Elsewhere".to_string();
        let mut later = VaultEntry::default();
        later.id = "fictional-later".to_string();
        later.title = "Later".to_string();
        *payload = payload_with_saved_login(
            payload,
            edited,
            Some("fictional-overwritten-secret".to_string()),
            unix_timestamp(),
        )
        .expect("edited");
        payload.entries.push(other);
        payload.entries.push(later);
    });
    delete_login_in_state(&vault.state, "fictional-login").expect("moved to trash");
    vault
}

fn shown(vault: &TestVault) -> Vec<(String, u64)> {
    let session = vault.state.session.lock().expect("session lock");
    session
        .as_ref()
        .expect("session")
        .open_payload()
        .expect("payload")
        .trash
        .iter()
        .map(|entry| (entry.item.id().to_string(), entry.deleted_at))
        .collect()
}

fn history(vault: &TestVault) -> usize {
    let session = vault.state.session.lock().expect("session lock");
    session
        .as_ref()
        .expect("session")
        .open_payload()
        .expect("payload")
        .history
        .len()
}

fn previous_path(vault: &TestVault) -> std::path::PathBuf {
    vault.path().with_extension("sesame.prev")
}

fn kept(vault: &TestVault) -> Kept {
    Kept {
        bytes: std::fs::read(vault.path()).expect("vault bytes"),
        previous: std::fs::read(previous_path(vault)).ok(),
        trash: shown(vault),
        history: history(vault),
        epoch: vault.state.session_epoch(),
    }
}

fn assert_unchanged(vault: &TestVault, before: &Kept) {
    assert_eq!(
        std::fs::read(vault.path()).expect("vault bytes"),
        before.bytes
    );
    assert_eq!(std::fs::read(previous_path(vault)).ok(), before.previous);
    assert_eq!(shown(vault), before.trash);
    assert_eq!(history(vault), before.history);
    assert_eq!(vault.state.session_epoch(), before.epoch);
}

fn assert_both_refused(vault: &TestVault, presence: &ReleasePresence) {
    let before = kept(vault);
    let (id, deleted_at) = before.trash[0].clone();
    assert_eq!(
        delete_trashed_item_in_state(&vault.state, presence, &id, deleted_at).err(),
        Some(PRESENCE_REQUIRED.to_string())
    );
    assert_unchanged(vault, &before);
    assert_eq!(
        empty_trash_in_state(&vault.state, presence, &before.trash).err(),
        Some(PRESENCE_REQUIRED.to_string())
    );
    assert_unchanged(vault, &before);
}

#[test]
fn strict_mode_with_no_grant_refuses_both_purges_and_keeps_everything() {
    let vault = vault_with_trash();
    let presence = ReleasePresence::default();
    presence.set_strict_secret_presence(true);
    assert!(previous_path(&vault).exists());
    assert_both_refused(&vault, &presence);
}

#[test]
fn everyday_mode_with_an_unused_read_budget_still_refuses_both_purges() {
    let vault = vault_with_trash();
    let presence = ReleasePresence::default();
    assert!(!presence.strict_secret_presence());
    assert!(presence
        .check_everyday_release(vault.state.session_epoch(), vault.state.lock_generation())
        .is_ok());
    assert_both_refused(&vault, &presence);
}

#[test]
fn a_grant_from_before_a_lock_and_unlock_or_past_its_lifetime_is_refused() {
    let vault = vault_with_trash();
    let presence = ReleasePresence::default();
    grant(&vault, &presence);
    vault.state.lock_for_lifecycle().expect("locked");
    vault.reopen();
    assert_both_refused(&vault, &presence);

    let expired = ReleasePresence::default();
    expired.grant_until(
        vault.state.session_epoch(),
        Instant::now() - Duration::from_secs(1),
    );
    assert_both_refused(&vault, &expired);
}

#[test]
fn a_grant_followed_by_another_vault_write_is_refused() {
    let vault = vault_with_trash();
    let presence = ReleasePresence::default();
    grant(&vault, &presence);
    delete_login_in_state(&vault.state, "fictional-other").expect("another write");
    assert_both_refused(&vault, &presence);
}

#[test]
fn a_current_grant_purges_the_shown_entries_and_keeps_later_ones() {
    let vault = vault_with_trash();
    let listed = shown(&vault);
    let later = "fictional-later".to_string();
    delete_login_in_state(&vault.state, &later).expect("trashed after the list was shown");
    let presence = ReleasePresence::default();
    presence.set_strict_secret_presence(true);
    grant(&vault, &presence);

    let snapshot = empty_trash_in_state(&vault.state, &presence, &listed).expect("emptied");

    let left: Vec<&str> = snapshot
        .trash
        .iter()
        .map(|entry| entry.id.as_str())
        .collect();
    assert_eq!(left, vec![later.as_str()]);
    assert!(!previous_path(&vault).exists());
    assert!(restore_trashed_item_in_state(&vault.state, "fictional-login").is_err());
}

#[test]
fn a_current_grant_deletes_one_trashed_item_for_good() {
    let vault = vault_with_trash();
    let (id, deleted_at) = shown(&vault)[0].clone();
    let presence = ReleasePresence::default();
    grant(&vault, &presence);
    let epoch = vault.state.session_epoch();

    let snapshot =
        delete_trashed_item_in_state(&vault.state, &presence, &id, deleted_at).expect("deleted");

    assert!(snapshot.trash.is_empty());
    assert_eq!(vault.state.session_epoch(), epoch + 1);
    assert_eq!(history(&vault), 0);
}

#[test]
fn one_grant_covers_one_purge_even_when_two_race() {
    let vault = Arc::new(vault_with_trash());
    let (id, deleted_at) = shown(&vault)[0].clone();
    let presence = Arc::new(ReleasePresence::default());
    grant(&vault, &presence);
    let barrier = Arc::new(Barrier::new(2));
    let handles: Vec<_> = (0..2)
        .map(|index| {
            let vault = Arc::clone(&vault);
            let presence = Arc::clone(&presence);
            let barrier = Arc::clone(&barrier);
            let id = id.clone();
            std::thread::spawn(move || {
                barrier.wait();
                if index == 0 {
                    delete_trashed_item_in_state(&vault.state, &presence, &id, deleted_at)
                        .map(|_| ())
                } else {
                    empty_trash_in_state(&vault.state, &presence, &[(id, deleted_at)]).map(|_| ())
                }
            })
        })
        .collect();
    let results: Vec<_> = handles
        .into_iter()
        .map(|handle| handle.join().expect("joined"))
        .collect();
    assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
    assert!(results
        .iter()
        .any(|result| result.as_ref().err() == Some(&PRESENCE_REQUIRED.to_string())));
}

fn purge_while_another_holds_the_session(
    vault: &TestVault,
    presence: &ReleasePresence,
    empty: bool,
    change: impl FnOnce(&VaultState, &mut Option<crate::vault::UnlockedVault>),
) -> Result<(), String> {
    let listed = shown(vault);
    let (id, deleted_at) = listed[0].clone();
    let started = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|scope| {
        let mut guard = vault.state.session.lock().expect("session lock");
        let purge = scope.spawn(|| {
            started.store(true, std::sync::atomic::Ordering::SeqCst);
            if empty {
                empty_trash_in_state(&vault.state, presence, &listed).map(|_| ())
            } else {
                delete_trashed_item_in_state(&vault.state, presence, &id, deleted_at).map(|_| ())
            }
        });
        while !started.load(std::sync::atomic::Ordering::SeqCst) {
            std::thread::yield_now();
        }
        std::thread::sleep(Duration::from_millis(200));
        change(&vault.state, &mut *guard);
        drop(guard);
        purge.join().expect("joined")
    })
}

#[test]
fn the_check_runs_under_the_session_lock_so_a_write_in_between_refuses() {
    for empty in [false, true] {
        let vault = vault_with_trash();
        let presence = ReleasePresence::default();
        grant(&vault, &presence);
        let before = kept(&vault);
        assert_eq!(
            purge_while_another_holds_the_session(&vault, &presence, empty, |state, _| {
                state.advance_session_epoch();
            }),
            Err(PRESENCE_REQUIRED.to_string())
        );
        assert_eq!(std::fs::read(vault.path()).expect("bytes"), before.bytes);
        assert_eq!(shown(&vault), before.trash);
    }
}

#[test]
fn a_lock_while_a_purge_waits_for_the_session_writes_nothing() {
    for (empty, message) in [(false, LOCKED_PURGE), (true, LOCKED_EMPTY)] {
        let vault = vault_with_trash();
        let presence = ReleasePresence::default();
        grant(&vault, &presence);
        let bytes = std::fs::read(vault.path()).expect("bytes");
        assert_eq!(
            purge_while_another_holds_the_session(&vault, &presence, empty, |_, session| {
                *session = None;
            }),
            Err(message.to_string())
        );
        assert_eq!(std::fs::read(vault.path()).expect("bytes"), bytes);
    }
}

#[test]
fn a_locked_vault_is_refused_with_the_unlock_message_before_the_presence_check() {
    let vault = vault_with_trash();
    let listed = shown(&vault);
    let presence = ReleasePresence::default();
    vault.state.lock_for_lifecycle().expect("locked");
    assert_eq!(
        delete_trashed_item_in_state(&vault.state, &presence, &listed[0].0, listed[0].1).err(),
        Some(LOCKED_PURGE.to_string())
    );
    assert_eq!(
        empty_trash_in_state(&vault.state, &presence, &listed).err(),
        Some(LOCKED_EMPTY.to_string())
    );
}

#[test]
fn a_recovery_kit_unlock_gives_no_grant_so_a_purge_still_asks() {
    let vault = vault_with_trash();
    let presence = ReleasePresence::default();
    grant(&vault, &presence);
    let effects = crate::application::tests::FakeEffects::new(vault.path().to_path_buf());
    vault.state.lock_for_lifecycle().expect("locked");
    crate::application::unlock::unlock_recovery_vault_in_state(
        &vault.state,
        &effects,
        zeroize::Zeroizing::new(vault.recovery_kit.clone()),
    )
    .expect("recovery kit unlocked");
    assert_both_refused(&vault, &presence);
}

#[test]
fn a_master_password_unlock_counts_as_the_check_for_one_purge() {
    let vault = vault_with_trash();
    let presence = ReleasePresence::default();
    presence.set_strict_secret_presence(true);
    let effects = crate::application::tests::FakeEffects::new(vault.path().to_path_buf());
    vault.state.lock_for_lifecycle().expect("locked");
    crate::application::lifecycle::unlock_vault_in_state(
        &vault.state,
        &presence,
        &effects,
        zeroize::Zeroizing::new("fictional master password".to_string()),
    )
    .expect("master password unlocked");
    let listed = shown(&vault);
    delete_trashed_item_in_state(&vault.state, &presence, &listed[0].0, listed[0].1)
        .expect("purged right after a master password unlock");
    assert_eq!(
        empty_trash_in_state(&vault.state, &presence, &shown(&vault)).err(),
        Some(PRESENCE_REQUIRED.to_string())
    );
}

#[test]
fn the_thirty_day_purge_still_runs_without_a_grant() {
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    let expired_at = unix_timestamp() - TRASH_RETENTION_SECONDS - 1;
    vault.seed(|payload| {
        let mut entry = VaultEntry::default();
        entry.id = "fictional-expired".to_string();
        entry.title = "Expired".to_string();
        payload.trash.push(TrashedItem {
            item: TaggedItem::Login(entry),
            deleted_at: expired_at,
        });
    });
    vault.reopen();
    let presence = ReleasePresence::default();
    presence.set_strict_secret_presence(true);

    delete_login_in_state(&vault.state, "fictional-login").expect("moved to trash with no grant");

    let left: Vec<String> = shown(&vault).into_iter().map(|(id, _)| id).collect();
    assert_eq!(left, vec!["fictional-login".to_string()]);
}

#[test]
fn moving_items_to_the_trash_needs_no_grant_in_strict_mode() {
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    let presence = ReleasePresence::default();
    presence.set_strict_secret_presence(true);
    assert!(presence.require(vault.state.session_epoch()).is_err());
    delete_login_in_state(&vault.state, "fictional-login").expect("trashed");
    assert_eq!(shown(&vault).len(), 1);
}

#[test]
fn the_pentest_purge_probe_is_refused_and_keeps_the_login_recoverable() {
    let vault = vault_with_trash();
    let presence = ReleasePresence::default();
    presence.set_strict_secret_presence(true);
    let listed = shown(&vault);
    let history_before = history(&vault);
    assert!(history_before > 0);
    assert!(previous_path(&vault).exists());

    assert_eq!(
        empty_trash_in_state(&vault.state, &presence, &listed).err(),
        Some(PRESENCE_REQUIRED.to_string())
    );

    assert!(previous_path(&vault).exists());
    vault.reopen();
    assert_eq!(shown(&vault), listed);
    assert_eq!(history(&vault), history_before);
    restore_trashed_item_in_state(&vault.state, "fictional-login").expect("still restorable");
}
