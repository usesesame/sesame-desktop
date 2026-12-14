use std::sync::{Arc, Barrier};
use std::time::{Duration, Instant};

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};

use super::logins::{delete_login_in_state, merge_duplicate_logins_in_state};
use super::record_writes::{add_document_attachment_in_state, remove_document_attachment_in_state};
use crate::release::{ReleasePresence, PRESENCE_REQUIRED};
use crate::test_support::{grant, TestVault};
use crate::vault::{
    Attachment, DocumentMetadata, MergeChoices, MergeDuplicateLoginsRequest, VaultEntry,
};

const DOCUMENT: &str = "fictional-document";
const ATTACHMENT: &str = "fictional-attachment";
const LOCKED_REMOVE: &str = "Unlock your vault before removing an attachment.";

#[derive(Debug, PartialEq)]
struct Kept {
    bytes: Vec<u8>,
    previous: Option<Vec<u8>>,
    backups: Vec<String>,
    logins: Vec<String>,
    attachments: Vec<String>,
    epoch: u64,
}

fn vault() -> TestVault {
    let vault = TestVault::with_login("login-a", "https://northwind.example");
    vault.seed(|payload| {
        let mut second = VaultEntry::default();
        second.id = "login-b".to_string();
        second.title = "Northwind".to_string();
        second.url = "https://northwind.example".to_string();
        second.username = "fictional-user".to_string();
        second.password = "fictional-other-secret".to_string();
        payload.entries.push(second);
        let mut other = VaultEntry::default();
        other.id = "fictional-other".to_string();
        other.title = "Elsewhere".to_string();
        payload.entries.push(other);
        let mut document = DocumentMetadata::default();
        document.id = DOCUMENT.to_string();
        document.title = "Fictional document".to_string();
        document.attachments = vec![Attachment {
            id: ATTACHMENT.to_string(),
            filename: "fictional.txt".to_string(),
            content_type: "text/plain".to_string(),
            size: 9,
            data: b"fictional".to_vec(),
        }];
        payload.documents.push(document);
    });
    vault
}

fn merge(vault: &TestVault, presence: &ReleasePresence) -> Result<(), String> {
    merge_duplicate_logins_in_state(
        &vault.state,
        presence,
        MergeDuplicateLoginsRequest {
            keep_id: "login-a".to_string(),
            remove_ids: vec!["login-b".to_string()],
            choices: MergeChoices::default(),
        },
    )
    .map(|_| ())
}

fn remove(vault: &TestVault, presence: &ReleasePresence) -> Result<(), String> {
    remove_document_attachment_in_state(&vault.state, presence, DOCUMENT, ATTACHMENT).map(|_| ())
}

fn kept(vault: &TestVault) -> Kept {
    let session = vault.state.session.lock().expect("session lock");
    let payload = session
        .as_ref()
        .expect("session")
        .open_payload()
        .expect("payload");
    let backups_dir = vault.path().parent().expect("vault folder").join("backups");
    let mut backups: Vec<String> = std::fs::read_dir(backups_dir)
        .map(|entries| {
            entries
                .filter_map(|entry| entry.ok())
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    backups.sort();
    Kept {
        bytes: std::fs::read(vault.path()).expect("vault bytes"),
        previous: std::fs::read(vault.path().with_extension("sesame.prev")).ok(),
        backups,
        logins: payload
            .entries
            .iter()
            .map(|entry| entry.id.clone())
            .collect(),
        attachments: payload
            .documents
            .iter()
            .flat_map(|document| document.attachments.iter().map(|item| item.id.clone()))
            .collect(),
        epoch: vault.state.session_epoch(),
    }
}

fn assert_both_refused(vault: &TestVault, presence: &ReleasePresence) {
    let before = kept(vault);
    assert_eq!(merge(vault, presence), Err(PRESENCE_REQUIRED.to_string()));
    assert_eq!(kept(vault), before);
    assert_eq!(remove(vault, presence), Err(PRESENCE_REQUIRED.to_string()));
    assert_eq!(kept(vault), before);
}

#[test]
fn strict_mode_with_no_grant_refuses_a_merge_and_an_attachment_removal() {
    let vault = vault();
    let presence = ReleasePresence::default();
    presence.set_strict_secret_presence(true);
    assert_both_refused(&vault, &presence);
}

#[test]
fn everyday_mode_with_an_unused_read_budget_still_refuses_both() {
    let vault = vault();
    let presence = ReleasePresence::default();
    assert!(presence
        .check_everyday_release(vault.state.session_epoch(), vault.state.lock_generation())
        .is_ok());
    assert_both_refused(&vault, &presence);
}

#[test]
fn a_refused_merge_leaves_no_revision_backup_behind() {
    let vault = vault();
    let presence = ReleasePresence::default();
    assert!(kept(&vault).backups.is_empty());
    assert_eq!(merge(&vault, &presence), Err(PRESENCE_REQUIRED.to_string()));
    assert!(kept(&vault).backups.is_empty());
}

#[test]
fn a_grant_from_before_a_lock_and_unlock_or_past_its_lifetime_is_refused() {
    let vault = vault();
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
    let vault = vault();
    let presence = ReleasePresence::default();
    grant(&vault, &presence);
    delete_login_in_state(&vault.state, "fictional-other").expect("another write");
    assert_both_refused(&vault, &presence);
}

#[test]
fn a_current_grant_runs_one_merge_and_the_next_erase_asks_again() {
    let vault = vault();
    let presence = ReleasePresence::default();
    grant(&vault, &presence);
    let epoch = vault.state.session_epoch();

    merge(&vault, &presence).expect("merged");

    let after = kept(&vault);
    assert_eq!(after.logins, vec!["login-a", "fictional-other"]);
    assert_eq!(after.backups.len(), 1);
    assert_eq!(after.epoch, epoch + 1);
    assert_eq!(
        remove(&vault, &presence),
        Err(PRESENCE_REQUIRED.to_string())
    );
    assert_eq!(kept(&vault), after);
}

#[test]
fn a_current_grant_removes_one_attachment_and_the_next_erase_asks_again() {
    let vault = vault();
    let presence = ReleasePresence::default();
    grant(&vault, &presence);
    let epoch = vault.state.session_epoch();

    remove(&vault, &presence).expect("removed");

    let after = kept(&vault);
    assert!(after.attachments.is_empty());
    assert_eq!(after.epoch, epoch + 1);
    assert_eq!(merge(&vault, &presence), Err(PRESENCE_REQUIRED.to_string()));
    assert_eq!(kept(&vault), after);
}

#[test]
fn one_grant_covers_one_erase_even_when_two_race() {
    let vault = Arc::new(vault());
    let presence = Arc::new(ReleasePresence::default());
    grant(&vault, &presence);
    let barrier = Arc::new(Barrier::new(2));
    let handles: Vec<_> = (0..2)
        .map(|index| {
            let vault = Arc::clone(&vault);
            let presence = Arc::clone(&presence);
            let barrier = Arc::clone(&barrier);
            std::thread::spawn(move || {
                barrier.wait();
                if index == 0 {
                    merge(&vault, &presence)
                } else {
                    remove(&vault, &presence)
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

#[test]
fn a_locked_vault_refuses_a_removal_with_the_unlock_message() {
    let vault = vault();
    vault.state.lock_for_lifecycle().expect("locked");
    assert_eq!(
        remove(&vault, &ReleasePresence::default()),
        Err(LOCKED_REMOVE.to_string())
    );
}

#[test]
fn adding_an_attachment_and_moving_a_login_to_the_trash_need_no_grant() {
    let vault = vault();
    let presence = ReleasePresence::default();
    presence.set_strict_secret_presence(true);
    add_document_attachment_in_state(
        &vault.state,
        DOCUMENT,
        "fictional-2.txt",
        "text/plain",
        &URL_SAFE_NO_PAD.encode(b"fictional attachment"),
    )
    .expect("attachment added");
    delete_login_in_state(&vault.state, "fictional-other").expect("moved to trash");
    assert_eq!(kept(&vault).attachments.len(), 2);
}

fn while_another_holds_the_session<T: Send>(
    vault: &TestVault,
    lock: bool,
    action: impl FnOnce() -> Result<T, String> + Send,
) -> Result<T, String> {
    let started = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|scope| {
        let mut guard = vault.state.session.lock().expect("session lock");
        let running = scope.spawn(|| {
            started.store(true, std::sync::atomic::Ordering::SeqCst);
            action()
        });
        while !started.load(std::sync::atomic::Ordering::SeqCst) {
            std::thread::yield_now();
        }
        std::thread::sleep(Duration::from_millis(200));
        if lock {
            *guard = None;
        } else {
            vault.state.advance_session_epoch();
        }
        drop(guard);
        running.join().expect("joined")
    })
}

#[test]
fn merge_and_removal_check_under_the_session_lock_so_a_write_in_between_refuses_and_a_lock_writes_nothing(
) {
    for lock in [false, true] {
        for erase in [
            merge as fn(&TestVault, &ReleasePresence) -> Result<(), String>,
            remove,
        ] {
            let vault = vault();
            let presence = ReleasePresence::default();
            grant(&vault, &presence);
            let before = kept(&vault);
            let result = while_another_holds_the_session(&vault, lock, || erase(&vault, &presence));
            if lock {
                assert!(result.is_err());
                assert_ne!(result, Err(PRESENCE_REQUIRED.to_string()));
            } else {
                assert_eq!(result, Err(PRESENCE_REQUIRED.to_string()));
                let after = kept(&vault);
                assert_eq!(after.epoch, before.epoch + 1);
                assert_eq!(
                    Kept {
                        epoch: before.epoch,
                        ..after
                    },
                    before
                );
            }
        }
    }
}

pub(super) fn run_while_another_holds_the_session<T: Send>(
    vault: &TestVault,
    lock: bool,
    action: impl FnOnce() -> Result<T, String> + Send,
) -> Result<T, String> {
    while_another_holds_the_session(vault, lock, action)
}
