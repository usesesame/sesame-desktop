use super::account::page;
use super::sync::opened;
use super::vault_key::{Held, sent};
use super::*;
use crate::backend::{LocalBackup, SavedVersion, Version};

fn saved(version: Version, when: &str) -> SavedVersion {
    let in_trash = matches!(version, Version::Trash(_));
    SavedVersion {
        item_id: "harbor".into(),
        kind: Some(RecordKind::Login),
        restored: false,
        removed: false,
        in_trash,
        deleted_at: in_trash.then(current_unix_secs),
        version,
        title: if in_trash { "Login" } else { "Harbor" }.into(),
        changed: "Name, website".into(),
        when: when.into(),
    }
}

fn in_trash(id: &str, deleted_at: u64) -> SavedVersion {
    SavedVersion {
        item_id: id.into(),
        deleted_at: Some(deleted_at),
        ..saved(Version::Trash(id.into()), "20 Dec 2026, 15:23")
    }
}

fn reload(rt: &mut TestRt) {
    rt.sender().send(Msg::Refresh).unwrap();
    pump_worker(rt);
}

fn with_something_to_recover() -> (TestRt, Arc<Mutex<Held>>) {
    let (mut rt, held, _) = opened(Default::default());
    {
        let mut held = held.lock().unwrap();
        held.revision = 5;
        held.history = ["new", "old"]
            .map(|id| saved(Version::History(id.into()), "20 Dec 2026, 15:23"))
            .into();
        held.trash = vec![in_trash("first", 11), in_trash("second", 12)];
        held.backups = Some(vec![LocalBackup {
            name: "sesame-2026-12-20.sesame".into(),
            when: "20 Dec 2026, 09:00".into(),
            bytes: 2_049,
            external: false,
            modified: 1,
        }]);
    }
    reload(&mut rt);
    (rt, held)
}

fn open_backups(rt: &mut TestRt) {
    click(rt, "nav-history");
    click(rt, "nav-backups");
}

fn check_backup(rt: &mut TestRt) {
    click(rt, "backup-verify-0");
    type_secret(rt, "backup-secret", "backup password");
    click(rt, "backup-submit");
    pump_worker(rt);
}

fn ask(rt: &mut TestRt, serial: u64, action: ServiceAction) {
    rt.program
        .service_action(serial, action, &mut Context::default());
    pump_worker(rt);
}

#[test]
fn an_older_version_says_what_changed_before_it_is_restored() {
    let (mut rt, held) = with_something_to_recover();
    click(&mut rt, "nav-history");
    assert!(page(&rt).contains("You changed the name and website"));
    assert!(input::node(&rt, "history-restore-1").is_none());
    let serial = rt.program.store.connected.serial;
    ask(&mut rt, serial, ServiceAction::Restore(1));
    assert!(sent(&held).is_empty());

    click(&mut rt, "history-preview-1");
    pump_worker(&mut rt);
    let serial = rt.program.store.connected.serial;
    ask(&mut rt, serial, ServiceAction::Restore(0));
    assert!(sent(&held).is_empty());
    click(&mut rt, "history-restore-1");
    pump_worker(&mut rt);
    assert_eq!(sent(&held), ["restore-old"]);
}

#[test]
fn an_older_version_of_a_removed_item_is_not_restored() {
    let (mut rt, held) = with_something_to_recover();
    held.lock().unwrap().history[1].removed = true;
    reload(&mut rt);
    click(&mut rt, "nav-history");
    click(&mut rt, "history-preview-1");
    pump_worker(&mut rt);
    assert!(input::node(&rt, "history-restore-1").is_none());
    let serial = rt.program.store.connected.serial;
    ask(&mut rt, serial, ServiceAction::Restore(1));
    assert!(sent(&held).is_empty());
}

#[test]
fn one_item_leaves_trash_for_good_only_after_it_was_viewed_and_the_password_typed() {
    let (mut rt, held) = with_something_to_recover();
    click(&mut rt, "nav-trash");
    assert!(input::node(&rt, "trash-purge-1").is_none());
    let serial = rt.program.store.connected.serial;
    ask(&mut rt, serial, ServiceAction::Purge(Some(1)));
    assert!(input::node(&rt, "purge-confirm").is_none());

    click(&mut rt, "trash-preview-1");
    pump_worker(&mut rt);
    click(&mut rt, "trash-purge-1");
    assert!(page(&rt).contains("Permanently delete this item?"));
    click(&mut rt, "purge-confirm");
    pump_worker(&mut rt);
    assert!(sent(&held).is_empty());

    type_secret(&mut rt, "purge-proof", "fictional");
    click(&mut rt, "purge-cancel");
    assert!(rt.program.store.connected.proof.is_empty());
    assert!(input::node(&rt, "trash-preview-1").is_some());

    click(&mut rt, "trash-preview-1");
    pump_worker(&mut rt);
    click(&mut rt, "trash-purge-1");
    type_secret(&mut rt, "purge-proof", "fictional");
    click(&mut rt, "purge-confirm");
    pump_worker(&mut rt);
    assert_eq!(sent(&held), ["purge"]);
    assert_eq!(held.lock().unwrap().purged, [("second".to_owned(), 12)]);
}

#[test]
fn an_item_comes_back_from_trash_once_it_was_viewed() {
    let (mut rt, held) = with_something_to_recover();
    held.lock().unwrap().history.clear();
    reload(&mut rt);
    click(&mut rt, "nav-trash");
    assert!(input::node(&rt, "trash-restore-1").is_none());
    click(&mut rt, "trash-preview-1");
    pump_worker(&mut rt);
    click(&mut rt, "trash-restore-1");
    pump_worker(&mut rt);
    assert_eq!(sent(&held), ["restore-from-trash"]);
}

#[test]
fn emptying_trash_deletes_only_what_was_listed_when_it_was_confirmed() {
    let (mut rt, held) = with_something_to_recover();
    click(&mut rt, "nav-trash");
    click(&mut rt, "empty-trash");
    assert!(page(&rt).contains("Permanently delete all 2 items in Trash?"));
    type_secret(&mut rt, "purge-proof", "fictional");
    let confirmed = rt.program.store.connected.serial;

    held.lock().unwrap().trash.push(in_trash("third", 13));
    reload(&mut rt);
    ask(&mut rt, confirmed, ServiceAction::ConfirmPurge);
    assert!(sent(&held).is_empty());
    assert!(input::node(&rt, "purge-confirm").is_none());

    click(&mut rt, "empty-trash");
    assert!(page(&rt).contains("Permanently delete all 3 items in Trash?"));
    type_secret(&mut rt, "purge-proof", "fictional");
    click(&mut rt, "purge-confirm");
    pump_worker(&mut rt);
    assert_eq!(sent(&held), ["empty-trash"]);
    let purged = held.lock().unwrap().purged.clone();
    assert_eq!(
        purged,
        [("first", 11), ("second", 12), ("third", 13)].map(|(id, at)| (id.to_owned(), at))
    );
}

#[test]
fn a_backup_replaces_the_vault_only_after_a_check_and_a_yes_to_losing_newer_changes() {
    let (mut rt, held) = with_something_to_recover();
    open_backups(&mut rt);
    held.lock().unwrap().refuse = Some(backend::Failure::Denied);
    check_backup(&mut rt);
    assert!(sent(&held).is_empty());
    assert!(input::node(&rt, "backup-restore-0").is_none());

    check_backup(&mut rt);
    assert_eq!(sent(&held), ["verify"]);
    click(&mut rt, "backup-restore-0");
    assert!(page(&rt).contains("Restoring it replaces your newer changes."));
    type_secret(&mut rt, "backup-secret", "backup password");
    type_secret(&mut rt, "backup-proof", "fictional");
    let serial = rt.program.store.connected.serial;
    ask(&mut rt, serial, ServiceAction::ConfirmBackup);
    assert!(sent(&held).is_empty());
    assert!(rt.program.page.is_some());

    click(&mut rt, "backup-accept-rollback");
    click(&mut rt, "backup-submit");
    pump_worker(&mut rt);
    assert_eq!(sent(&held), ["restore"]);
    assert!(rt.program.page.is_none());
    assert!(page(&rt).contains("Backup restored."));
}

#[test]
fn leaving_or_locking_drops_what_was_chosen_for_recovery() {
    for lock in [false, true] {
        for (page, actions, typed) in [
            ("history", &["history-preview-0"][..], None),
            ("trash", &["trash-preview-0"][..], None),
            (
                "trash",
                &["trash-preview-0", "trash-purge-0"][..],
                Some("purge-proof"),
            ),
            ("trash", &["empty-trash"][..], Some("purge-proof")),
            ("backups", &["backup-restore-0"][..], Some("backup-secret")),
        ] {
            let (mut rt, held) = with_something_to_recover();
            click(&mut rt, "nav-history");
            click(&mut rt, &format!("nav-{page}"));
            if page == "backups" {
                check_backup(&mut rt);
                sent(&held);
            }
            for id in actions {
                click(&mut rt, id);
                pump_worker(&mut rt);
            }
            if let Some(field) = typed {
                type_secret(&mut rt, field, "fictional");
            }
            let nothing_chosen = |rt: &TestRt| {
                let state = &rt.program.store.connected;
                state.selection.is_none()
                    && state.preview.is_none()
                    && state.purge.is_none()
                    && state.backup.is_none()
                    && !state.accept_rollback
                    && state.proof.is_empty()
                    && state.backup_secret.is_empty()
            };
            assert!(!nothing_chosen(&rt), "{actions:?}");
            if lock {
                rt.sender().send(Msg::Lock).unwrap();
                pump_worker(&mut rt);
                assert!(rt.program.page.is_none());
            } else {
                click(&mut rt, "nav-tools");
            }
            assert!(nothing_chosen(&rt), "{actions:?} lock {lock}");
            assert!(sent(&held).is_empty());
        }
    }
}
