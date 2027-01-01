use super::*;
use latticeui::platform::{App, ClipboardRequest};
use sesame_app::application::release_record::{ReleaseRecordQuery, release_record_page_in_state};
use sesame_core::release_record::EntryKind;
use sesame_core::{
    CustomFieldEntry, Folder, LegacyField, Passkey, SecureNote, TaggedItem, VaultEntry,
};

const CODE_SEED: &str = "JBSWY3DPEHPK3PXP";

fn harbor() -> VaultEntry {
    let mut entry = VaultEntry::default();
    entry.id = "fictional-harbor-1".into();
    entry.title = "Harbor".into();
    entry.url = "https://harbor.example/sign-in".into();
    entry.urls = vec!["https://staff.harbor.example".into()];
    entry.tags = vec!["travel, work".into()];
    entry.username = "alex".into();
    entry.email = " alex@harbor.example ".into();
    entry.password = "fictional-harbor-password".into();
    entry.folder_id = Some("fictional-missing-folder".into());
    entry.totp = Some(CODE_SEED.into());
    entry.backup_codes = vec!["fictional-code".into()];
    entry.recovery_phone = Some(" +370 600 00000 ".into());
    entry.recovery_not_applicable = true;
    entry.updated_at = 123;
    entry.password_updated_at = 123;
    entry.revision = 1;
    entry.legacy_fields = vec![
        LegacyField {
            label: "Old PIN".into(),
            value: "fictional-old-pin".into(),
            secret: true,
        },
        LegacyField {
            label: "Branch".into(),
            value: "North pier".into(),
            secret: false,
        },
    ];
    entry.custom_fields = vec![CustomFieldEntry {
        label: "Member number".into(),
        value: "H-1024".into(),
        kind: "text".into(),
    }];
    entry
}

fn opened(dir: &TempDataDir, entry: VaultEntry) -> (Window, HostSession, Arc<HostCore>) {
    let password = Secret::from(fictional_password());
    let core = HostCore::new(AppPaths::from_data_dir(dir.0.clone()));
    let mut access = NativeSignIn(core.clone());
    let kit = access.create(password.clone(), &|| true).unwrap();
    access.confirm(kit, &|| true).unwrap();
    {
        let mut guard = core.state.session.lock().unwrap();
        let session = guard.as_mut().unwrap();
        let mut payload = session.open_payload().unwrap().clone();
        payload.folders.push(Folder {
            id: "fictional-folder-1".into(),
            name: "Boats".into(),
        });
        payload.entries.push(entry);
        let mut note = SecureNote::default();
        note.id = "fictional-pier-note".into();
        note.title = "Pier notes".into();
        note.content = "Fictional pier text".into();
        note.created_at = 123;
        note.updated_at = 123;
        note.revision = 1;
        note.legacy_fields = vec![
            LegacyField {
                label: "Gate code".into(),
                value: "fictional-gate-code".into(),
                secret: true,
            },
            LegacyField {
                label: "Berth".into(),
                value: "North berth".into(),
                secret: false,
            },
        ];
        payload.secure_notes.push(note);
        sesame_core::storage::commit_payload_change(session, payload).unwrap();
    }
    LatticeVaultHost::new(core).lock();
    let (mut w, session, core) = open_window(dir, false);
    enter(&mut w, "master-password", password.expose());
    click(&mut w, "unlock-vault");
    wait_for(&mut w, |w| w.runtime.program.page() == Some(Page::Vault));
    (w, session, core)
}

fn saved(core: &HostCore) -> VaultEntry {
    let guard = core.state.session.lock().unwrap();
    let item = guard
        .as_ref()
        .unwrap()
        .open_item("fictional-harbor-1")
        .unwrap();
    let TaggedItem::Login(entry) = &*item else {
        panic!("wrong kind")
    };
    entry.clone()
}

fn copied(w: &mut Window) -> String {
    let requests = w.clipboard();
    let [
        ClipboardRequest::Copy {
            text,
            sensitive: true,
            clear_after: Some(_),
        },
    ] = requests.as_slice()
    else {
        panic!("expected one protected copy, got {}", requests.len())
    };
    let text = text.expose().to_owned();
    w.clipboard_written(true);
    text
}

fn shown(w: &Window, text: &str) -> bool {
    let doc = &w.runtime.view().doc;
    doc.descendants(doc.root())
        .into_iter()
        .any(|n| doc.text(n).is_some_and(|s| s.contains(text)))
}

fn kinds(core: &HostCore) -> Vec<EntryKind> {
    release_record_page_in_state(
        &core.state,
        ReleaseRecordQuery {
            item_id: Some("fictional-harbor-1".into()),
            ..Default::default()
        },
    )
    .unwrap()
    .entries
    .into_iter()
    .map(|entry| entry.kind)
    .collect()
}

#[test]
fn copying_details_and_codes_records_when_the_login_was_used() {
    #[cfg(target_os = "linux")]
    if run_in_test_wallet() {
        return;
    }
    let dir = TempDataDir::new("item-copies");
    let (mut w, _session, core) = opened(&dir, harbor());
    assert!(saved(&core).last_used_at.is_none());
    click(&mut w, "account-0");
    click(&mut w, "copy-login-email-detail");
    assert_eq!(copied(&mut w), " alex@harbor.example ");
    wait_for(&mut w, |_| saved(&core).last_used_at.is_some());
    wait_for(&mut w, |w| shown(w, "email copied"));
    assert!(!kinds(&core).contains(&EntryKind::Copy));

    let fresh_code = |w: &Window| {
        let left = 30 - std::time::UNIX_EPOCH.elapsed().unwrap().as_secs() % 30;
        let left_label = format!("{left} seconds left");
        let doc = &w.runtime.view().doc;
        (4..=28).contains(&left)
            && doc.descendants(doc.root()).into_iter().any(|n| {
                doc.element(n)
                    .is_some_and(|e| e.get_attr("aria-label") == Some(left_label.as_str()))
            })
    };
    wait_for(&mut w, |w| {
        fresh_code(w)
            && node(w, "copy-code").is_some_and(|n| {
                w.runtime
                    .view()
                    .doc
                    .element(n)
                    .unwrap()
                    .get_attr("disabled")
                    .is_none()
            })
    });
    click(&mut w, "copy-code");
    let code = copied(&mut w);
    assert!(code.len() == 6 && code.bytes().all(|b| b.is_ascii_digit()));
    wait_for(&mut w, |_| kinds(&core).contains(&EntryKind::Copy));
    assert_eq!(saved(&core).password, "fictional-harbor-password");
}

#[test]
fn a_password_copy_is_recorded_only_once_the_clipboard_has_it() {
    #[cfg(target_os = "linux")]
    if run_in_test_wallet() {
        return;
    }
    let dir = TempDataDir::new("item-copy-record");
    let (mut w, _session, core) = opened(&dir, harbor());
    w.bind_broker(core.clone());
    click(&mut w, "account-0");
    let copies = |core: &HostCore| {
        let copied = |kind: &EntryKind| *kind == EntryKind::Copy;
        kinds(core).into_iter().filter(copied).count()
    };
    let arrive = |w: &mut Window| {
        for _ in 0..40 {
            w.runtime.advance(Duration::from_millis(5));
            std::thread::sleep(Duration::from_millis(5));
        }
    };

    click(&mut w, "copy-password");
    arrive(&mut w);
    w.event(&latticeui::platform::Event::Focus(false));
    assert!(w.clipboard().is_empty());

    click(&mut w, "copy-password");
    arrive(&mut w);
    assert_eq!(w.clipboard().len(), 1);
    w.clipboard_written(false);

    click(&mut w, "copy-password");
    arrive(&mut w);
    click(&mut w, "copy-login-email-detail");
    assert_eq!(copied(&mut w), " alex@harbor.example ");
    arrive(&mut w);
    assert_eq!(copies(&core), 0);

    click(&mut w, "copy-password");
    arrive(&mut w);
    assert_eq!(copies(&core), 0);
    let busy = core.state.session.lock().unwrap();
    assert_eq!(copied(&mut w), "fictional-harbor-password");
    drop(busy);
    wait_for(&mut w, |_| copies(&core) == 1);

    click(&mut w, "reveal-password");
    wait_for(&mut w, |_| kinds(&core).contains(&EntryKind::Reveal));
    assert_eq!(copies(&core), 1);
}

#[test]
fn noting_a_use_keeps_a_shown_password_and_an_open_editor() {
    #[cfg(target_os = "linux")]
    if run_in_test_wallet() {
        return;
    }
    let dir = TempDataDir::new("item-use");
    let (mut w, _session, core) = opened(&dir, harbor());
    click(&mut w, "account-0");
    click(&mut w, "reveal-password");
    wait_for(&mut w, |w| shown(w, "fictional-harbor-password"));
    click(&mut w, "copy-login-email-detail");
    let before = saved(&core).last_used_at;
    copied(&mut w);
    for _ in 0..20 {
        w.runtime.advance(Duration::from_millis(5));
        std::thread::sleep(Duration::from_millis(5));
    }
    w.runtime.view_mut().update().unwrap();
    assert!(saved(&core).last_used_at >= before);
    assert!(shown(&w, "fictional-harbor-password"));

    click(&mut w, "copy-login-email-detail");
    copied(&mut w);
    click(&mut w, "edit-login");
    enter(&mut w, "login-title", "Harbor office");
    wait_for(&mut w, |w| node(w, "login-title").is_some());
    click(&mut w, "save-login");
    wait_for(&mut w, |w| !w.runtime.program.editing());
    assert_eq!(saved(&core).title, "Harbor office");
}

#[test]
fn a_save_pressed_while_a_use_is_being_noted_goes_through() {
    #[cfg(target_os = "linux")]
    if run_in_test_wallet() {
        return;
    }
    let dir = TempDataDir::new("item-use-save");
    let (mut w, _session, core) = opened(&dir, harbor());
    click(&mut w, "account-0");
    let noting = core.state.session.lock().unwrap();
    click(&mut w, "copy-login-email-detail");
    copied(&mut w);
    w.runtime.advance(Duration::from_millis(5));
    w.runtime.view_mut().update().unwrap();
    click(&mut w, "edit-login");
    enter(&mut w, "login-title", "Harbor office");
    click(&mut w, "save-login");
    for _ in 0..20 {
        w.runtime.advance(Duration::from_millis(5));
        std::thread::sleep(Duration::from_millis(5));
    }
    w.runtime.view_mut().update().unwrap();
    assert!(w.runtime.program.editing());
    assert!(!shown(&w, "The vault is busy"));
    drop(noting);
    wait_for(&mut w, |w| !w.runtime.program.editing());
    assert_eq!(saved(&core).title, "Harbor office");
    assert!(saved(&core).last_used_at.is_some());
}

#[test]
fn a_waiting_save_that_stops_still_lets_the_list_refresh() {
    #[cfg(target_os = "linux")]
    if run_in_test_wallet() {
        return;
    }
    let dir = TempDataDir::new("item-use-refresh");
    let (mut w, _session, core) = opened(&dir, harbor());
    click(&mut w, "account-0");
    let mut noting = core.state.session.lock().unwrap();
    click(&mut w, "copy-login-email-detail");
    copied(&mut w);
    w.runtime.advance(Duration::from_millis(5));
    w.runtime.view_mut().update().unwrap();
    click(&mut w, "edit-login");
    enter(&mut w, "login-title", "");
    click(&mut w, "save-login");
    let vault = noting.as_mut().unwrap();
    let mut payload = vault.open_payload().unwrap().clone();
    let mut entry = harbor();
    entry.id = "fictional-harbor-2".into();
    entry.title = "Lighthouse".into();
    payload.entries.push(entry);
    sesame_core::storage::commit_payload_change(vault, payload).unwrap();
    w.runtime
        .sender()
        .send(sesame_native_ui::Msg::Live(
            sesame_native_ui::approval::Event::Refresh,
        ))
        .unwrap();
    w.runtime.advance(Duration::from_millis(5));
    drop(noting);
    wait_for(&mut w, |w| shown(w, "Lighthouse"));
    assert!(w.runtime.program.editing());
}

#[test]
fn deleting_from_the_item_page_can_be_undone() {
    #[cfg(target_os = "linux")]
    if run_in_test_wallet() {
        return;
    }
    let dir = TempDataDir::new("item-undo");
    let (mut w, _session, core) = opened(&dir, harbor());
    let before = saved(&core);
    click(&mut w, "account-0");
    click(&mut w, "item-more");
    click(&mut w, "account-delete");
    click(&mut w, "delete-cancel");
    assert_eq!(w.runtime.program.shown_count(), 2);
    click(&mut w, "item-more");
    click(&mut w, "account-delete");
    click(&mut w, "delete-confirm");
    wait_for(&mut w, |w| node(w, "undo-delete").is_some());
    assert_eq!(w.runtime.program.shown_count(), 1);
    click(&mut w, "undo-delete");
    wait_for(&mut w, |w| w.runtime.program.shown_count() == 2);
    assert!(node(&w, "undo-delete").is_none());
    let after = saved(&core);
    assert_eq!(after.password, before.password);
    assert_eq!(after.custom_fields.len(), before.custom_fields.len());
}

#[test]
fn imported_fields_show_and_hidden_ones_wait_for_a_reveal() {
    #[cfg(target_os = "linux")]
    if run_in_test_wallet() {
        return;
    }
    let dir = TempDataDir::new("item-imported");
    let (mut w, _session, _core) = opened(&dir, harbor());
    click(&mut w, "account-1");
    assert!(shown(&w, "North berth") && shown(&w, "Gate code"));
    assert!(!shown(&w, "fictional-gate-code"));
    click(&mut w, "reveal-imported-0");
    wait_for(&mut w, |w| shown(w, "fictional-gate-code"));
    click(&mut w, "copy-imported-1");
    assert_eq!(copied(&mut w), "North berth");
}

#[test]
fn renaming_a_login_keeps_the_details_the_editor_cannot_show() {
    #[cfg(target_os = "linux")]
    if run_in_test_wallet() {
        return;
    }
    let dir = TempDataDir::new("item-unusual");
    let (mut w, _session, core) = opened(&dir, harbor());
    let before = saved(&core);
    click(&mut w, "account-0");
    click(&mut w, "edit-login");
    enter(&mut w, "login-title", "Harbor office");
    click(&mut w, "save-login");
    wait_for(&mut w, |w| !w.runtime.program.editing());
    let after = saved(&core);
    assert_eq!(after.title, "Harbor office");
    assert_eq!(after.tags, ["travel", "work"]);
    assert_eq!(after.url, before.url);
    assert_eq!(
        after.urls,
        [
            "https://harbor.example/sign-in",
            "https://staff.harbor.example"
        ]
    );
    assert_eq!(after.password, before.password);
    assert_eq!(after.backup_codes, before.backup_codes);
    assert_eq!(after.email.trim(), before.email.trim());
    assert_eq!(
        after.recovery_phone.as_deref().map(str::trim),
        before.recovery_phone.as_deref().map(str::trim)
    );
    assert!(!after.recovery_not_applicable);
    assert_eq!(after.totp, before.totp);
    assert_eq!(before.custom_fields.len(), 3);
    assert_eq!(after.custom_fields.len(), 3);
    assert_eq!(after.custom_fields[1].value, "fictional-old-pin");
}

#[test]
fn a_passkey_shows_on_its_login_and_survives_an_edit() {
    #[cfg(target_os = "linux")]
    if run_in_test_wallet() {
        return;
    }
    let dir = TempDataDir::new("item-passkey");
    let mut entry = harbor();
    let mut passkey = Passkey::default();
    passkey.credential_id = "fictional-credential".into();
    passkey.rp_id = "harbor.example".into();
    passkey.username = "alex.passkey".into();
    passkey.private_key = "fictional-private-key".into();
    passkey.created_at = 1_779_969_600;
    let mut second = passkey.clone();
    second.rp_id = "id.harbor.example".into();
    entry.passkeys = vec![passkey, second];
    let (mut w, _session, core) = opened(&dir, entry);
    click(&mut w, "account-0");
    assert!(shown(&w, "alex.passkey"));
    assert!(shown(&w, "Created "));
    assert!(shown(&w, "id.harbor.example, created "));
    assert!(!shown(&w, "fictional-private-key"));

    click(&mut w, "edit-login");
    enter(&mut w, "login-title", "Harbor office");
    click(&mut w, "save-login");
    wait_for(&mut w, |w| !w.runtime.program.editing());
    let after = saved(&core);
    assert_eq!(after.title, "Harbor office");
    assert_eq!(after.passkeys.len(), 2);
    assert_eq!(after.passkeys[0].private_key, "fictional-private-key");
}

#[test]
fn a_reviewed_recovery_and_note_tags_reach_the_vault() {
    #[cfg(target_os = "linux")]
    if run_in_test_wallet() {
        return;
    }
    let dir = TempDataDir::new("item-review");
    let mut entry = harbor();
    entry.backup_codes.clear();
    entry.recovery_phone = None;
    entry.recovery_not_applicable = false;
    let (mut w, _session, core) = opened(&dir, entry);
    click(&mut w, "nav-security");
    let kind = "show-recovery-details-to-review";
    let finding = "finding-recovery-details-to-review-0";
    wait_for(&mut w, |w| {
        node(w, kind).is_some() || node(w, finding).is_some()
    });
    if node(&w, kind).is_some() {
        click(&mut w, kind);
    }
    click(&mut w, finding);
    click(&mut w, "fix-no-recovery");
    wait_for(&mut w, |_| saved(&core).recovery_not_applicable);
    wait_for(&mut w, |w| node(w, "fix-no-recovery").is_none());
    assert_eq!(saved(&core).password, "fictional-harbor-password");

    click(&mut w, "account-1");
    click(&mut w, "edit-login");
    enter(&mut w, "typed-tags", "harbour, plans");
    click(&mut w, "typed-save");
    wait_for(&mut w, |w| node(w, "typed-tags").is_none());
    let guard = core.state.session.lock().unwrap();
    let item = guard
        .as_ref()
        .unwrap()
        .open_item("fictional-pier-note")
        .unwrap();
    let TaggedItem::SecureNote(note) = &*item else {
        panic!("wrong kind")
    };
    assert_eq!(note.tags, ["harbour", "plans"]);
    assert_eq!(note.title, "Pier notes");
    assert_eq!(note.content, "Fictional pier text");
    assert_eq!(note.legacy_fields.len(), 2);
}

#[test]
fn a_new_folder_from_the_menu_receives_the_item_and_deleting_it_asks_first() {
    #[cfg(target_os = "linux")]
    if run_in_test_wallet() {
        return;
    }
    let dir = TempDataDir::new("item-folder");
    let (mut w, _session, core) = opened(&dir, harbor());
    click(&mut w, "account-0");
    click(&mut w, "item-more");
    click(&mut w, "account-move");
    click(&mut w, "destination-new");
    enter(&mut w, "folder-name-input", "Piers");
    click(&mut w, "create-folder");
    let folder_id = |core: &HostCore| {
        let guard = core.state.session.lock().unwrap();
        guard
            .as_ref()
            .unwrap()
            .snapshot()
            .folders
            .into_iter()
            .find(|folder| folder.name == "Piers")
            .map(|folder| folder.id.clone())
    };
    wait_for(&mut w, |_| {
        let id = folder_id(&core);
        id.is_some() && saved(&core).folder_id == id
    });
}
