use super::*;
use sesame_app::application::record_writes::save_record_in_state;
use sesame_app::vault::{SecureNote, SecureNoteInput};
use sesame_native_ui::backend::{Draft, Fields, Password};

fn seed(dir: &TempDataDir, password: &Secret, locked: bool) -> (String, String, Secret) {
    let core = HostCore::new(AppPaths::from_data_dir(dir.0.clone()));
    let mut access = NativeSignIn(core.clone());
    let kit = access.create(password.clone(), &|| true).unwrap();
    access.confirm(kit, &|| true).unwrap();
    let mut host = LatticeVaultHost::new(core.clone());
    let login_password = Secret::from(random_id());
    let login = host
        .save(
            Draft {
                changes: Default::default(),
                target: None,
                fields: Fields {
                    name: "A Harbor login".into(),
                    website: "https://harbor.example".into(),
                    username: "alex".into(),
                    ..Default::default()
                },
                password: Password::Create(login_password.clone()),
            },
            Some(password.clone()),
            &|| true,
        )
        .unwrap();
    core.presence
        .grant_with_password_in(&core.state, password.expose())
        .unwrap();
    let saved = save_record_in_state(
        SecureNoteInput {
            id: None,
            title: "Harbor".into(),
            content: "Fictional hidden text".into(),
            locked,
            tags: vec!["travel".into()],
            kept_secrets: vec![],
        },
        &core.state,
        &core.presence,
        "Locked",
        |input| {
            Ok(SecureNote {
                id: random_id(),
                title: input.title,
                content: input.content,
                locked: input.locked,
                tags: input.tags,
                created_at: 123,
                updated_at: 123,
                revision: 1,
                folder_id: None,
                favourite: false,
                last_used_at: Some(125),
                legacy_fields: vec![sesame_core::LegacyField {
                    label: "Imported detail".into(),
                    value: "Fictional imported text".into(),
                    secret: true,
                }],
            })
        },
        None,
    )
    .unwrap();
    assert_eq!(
        host.search("Harbor").unwrap(),
        [saved.id.clone(), login.id.clone()]
    );
    let body_matches = host.search("hidden").unwrap();
    if locked {
        assert!(body_matches.is_empty());
    } else {
        assert_eq!(body_matches, std::slice::from_ref(&saved.id));
    }
    host.lock();
    (saved.id, login.id, login_password)
}

fn unlock(dir: &TempDataDir, password: &Secret) -> (Window, HostSession, Arc<HostCore>) {
    let (mut w, session, core) = open_window(dir, false);
    enter(&mut w, "master-password", password.expose());
    click(&mut w, "unlock-vault");
    wait_for(&mut w, |w| w.runtime.program.page() == Some(Page::Vault));
    core.presence.revoke();
    (w, session, core)
}

fn contains(w: &Window, text: &str) -> bool {
    let doc = &w.runtime.view().doc;
    doc.descendants(doc.root())
        .into_iter()
        .any(|n| doc.text(n).is_some_and(|s| s.contains(text)))
}

#[test]
fn ranked_search_and_rename_survive_reopen() {
    #[cfg(target_os = "linux")]
    if run_in_test_wallet() {
        return;
    }
    let dir = TempDataDir::new("mixed");
    let password = Secret::from(fictional_password());
    let (note_id, login_id, login_password) = seed(&dir, &password, true);
    let (mut w, mut session, core) = unlock(&dir, &password);
    enter(&mut w, "vault-search", "Harbor");
    wait_for(&mut w, |w| {
        w.runtime.program.shown_indices() == [1, 0] || contains(w, "Search failed")
    });
    assert_eq!(w.runtime.program.shown_indices(), &[1, 0]);
    click(&mut w, "account-1");
    assert_eq!(w.runtime.program.selected_title(), Some("Harbor"));
    assert!(!contains(&w, "Fictional hidden text"));
    assert!(!contains(&w, "Fictional imported text"));
    assert!(!contains(&w, "No notes saved for this account."));
    click(&mut w, "toggle-note-lock");
    assert!(node(&w, "unlock-note-proof").is_some());
    assert!(!contains(&w, "Fictional hidden text"));
    click(&mut w, "note-lock-cancel");
    click(&mut w, "edit-login");
    assert!(node(&w, "typed-secret").is_none());
    assert!(node(&w, "typed-primary").is_none());
    enter(&mut w, "typed-title", " ");
    click(&mut w, "typed-save");
    assert!(node(&w, "typed-title").is_some());
    enter(&mut w, "typed-title", "Harbor schedule");
    click(&mut w, "typed-save");
    wait_for(&mut w, |w| {
        node(w, "typed-title").is_none() && w.runtime.program.shown_count() == 2
    });
    assert_eq!(w.runtime.program.entry_title(1), Some("Harbor schedule"));
    click(&mut w, "account-0");
    click(&mut w, "edit-login");
    enter(&mut w, "login-title", "A Harbor account");
    click(&mut w, "save-login");
    wait_for(&mut w, |w| {
        !w.runtime.program.editing() && w.runtime.program.shown_count() == 2
    });
    session.notify(HostState::Blocked);
    session.notify(HostState::Active);
    assert!(w.runtime.advance(Duration::ZERO).session_reset);
    w.runtime.view_mut().update().unwrap();
    assert_eq!(w.runtime.program.entry_count(), 0);
    assert!(w.runtime.program.query().is_empty());
    assert!(w.runtime.program.shown_indices().is_empty());
    assert!(!contains(&w, "Harbor"));
    wait_for(&mut w, |_| core.state.session.lock().unwrap().is_none());
    drop(w);
    let (mut w, _session, core) = unlock(&dir, &password);
    enter(&mut w, "vault-search", "schedule");
    wait_for(&mut w, |w| w.runtime.program.shown_indices() == [1]);
    assert_eq!(w.runtime.program.entry_title(1), Some("Harbor schedule"));
    let login =
        sesame_app::application::records::login_card_in_state(&core.state, &login_id).unwrap();
    assert_eq!(login.title, "A Harbor account");
    assert_eq!(login.username, "alex");
    assert!(login.has_password);
    let guard = core.state.session.lock().unwrap();
    let original = guard.as_ref().unwrap().open_item(&login_id).unwrap();
    let sesame_app::vault::TaggedItem::Login(saved) = &*original else {
        panic!("wrong login kind")
    };
    assert!(saved.password == login_password.expose());
    let item = guard.as_ref().unwrap().open_item(&note_id).unwrap();
    let sesame_app::vault::TaggedItem::SecureNote(note) = &*item else {
        panic!("wrong kind")
    };
    assert!(note.locked && note.content == "Fictional hidden text");
    assert_eq!(note.tags, ["travel"]);
    assert_eq!(note.created_at, 123);
    assert_eq!(note.last_used_at, Some(125));
    assert_eq!(note.legacy_fields.len(), 1);
    assert!(
        note.legacy_fields[0].secret && note.legacy_fields[0].value == "Fictional imported text"
    );
    assert_eq!(note.revision, 2);
}

#[test]
fn login_first_keeps_the_next_note_edit_current() {
    #[cfg(target_os = "linux")]
    if run_in_test_wallet() {
        return;
    }
    let dir = TempDataDir::new("mixed-reverse");
    let password = Secret::from(fictional_password());
    let (note_id, _, _) = seed(&dir, &password, false);
    let (mut w, _session, core) = unlock(&dir, &password);
    click(&mut w, "account-0");
    click(&mut w, "edit-login");
    enter(&mut w, "login-title", "Saved first");
    click(&mut w, "save-login");
    wait_for(&mut w, |w| !w.runtime.program.editing());
    click(&mut w, "account-1");
    click(&mut w, "edit-login");
    enter(&mut w, "typed-title", "Saved second");
    click(&mut w, "typed-save");
    wait_for(&mut w, |w| {
        node(w, "typed-title").is_none() || contains(w, "couldn't confirm")
    });
    assert_eq!(w.runtime.program.entry_title(1), Some("Saved second"));
    let guard = core.state.session.lock().unwrap();
    let item = guard.as_ref().unwrap().open_item(&note_id).unwrap();
    let sesame_app::vault::TaggedItem::SecureNote(note) = &*item else {
        panic!("wrong kind")
    };
    assert!(!note.locked && note.content == "Fictional hidden text");
}

#[test]
fn note_writes_reject_invalid_targets_titles_and_replays() {
    use crate::notes::NativeNotes;
    use sesame_native_ui::backend::SecureNotes;
    #[cfg(target_os = "linux")]
    if run_in_test_wallet() {
        return;
    }
    let dir = TempDataDir::new("mixed-proof");
    let password = Secret::from(fictional_password());
    let (id, login, _) = seed(&dir, &password, true);
    let core = HostCore::new(AppPaths::from_data_dir(dir.0.clone()));
    let mut host = LatticeVaultHost::new(core.clone());
    let notes = NativeNotes(core.clone());
    assert!(matches!(notes.catalog(), Err(Failure::Denied)));
    host.unlock(password.clone(), &|| true).unwrap();
    let current = notes.catalog().unwrap();
    assert_eq!(current.notes.len(), 1);
    assert_eq!(current.notes[0].title, "Harbor");
    assert_eq!(current.notes[0].tags, ["travel"]);
    let rev = current.revision;
    for target in [&login[..], "unknown", ""] {
        assert_eq!(
            notes.rename(target, rev, "Wrong".into(), &|| true),
            Err(Failure::Conflict)
        );
    }
    for title in [" ".to_owned(), "Bad\nname".into(), "X".repeat(161)] {
        assert_eq!(
            notes.rename(&id, rev, title.into(), &|| true),
            Err(Failure::Conflict)
        );
    }
    assert_eq!(
        notes.rename(&id, rev, "Canceled".into(), &|| false),
        Err(Failure::Conflict)
    );
    assert_eq!(notes.catalog().unwrap().revision, rev);
    notes
        .rename(&id, rev, "New title".into(), &|| true)
        .unwrap();
    assert_eq!(
        notes.rename(&id, rev, "Replay".into(), &|| true),
        Err(Failure::Conflict)
    );
    let now = notes.catalog().unwrap();
    assert_eq!(now.notes[0].title, "New title");
    let calls = std::cell::Cell::new(0);
    assert_eq!(
        notes.rename(&id, now.revision, "Interrupted".into(), &|| {
            calls.set(calls.get() + 1);
            calls.get() == 1
        }),
        Err(Failure::Conflict)
    );
    assert!(notes.catalog().is_err());
    host.unlock(password.clone(), &|| true).unwrap();
    assert_eq!(notes.catalog().unwrap().notes[0].title, "New title");
    calls.set(0);
    assert_eq!(
        notes.rename(&id, now.revision, "Saved before lock".into(), &|| {
            calls.set(calls.get() + 1);
            calls.get() <= 2
        }),
        Err(Failure::Conflict)
    );
    assert!(notes.catalog().is_err());
    host.unlock(password, &|| true).unwrap();
    assert_eq!(notes.catalog().unwrap().notes[0].title, "Saved before lock");
    host.lock();
}

fn show_text(w: &mut Window, password: &Secret) {
    click(w, "show-note");
    wait_for(w, |w| node(w, "presence-proof").is_some());
    enter(w, "presence-proof", password.expose());
    click(w, "presence-submit");
    wait_for(w, |w| node(w, "note-text").is_some());
}

#[test]
fn note_text_requires_confirmation_and_retires_on_timeout_selection_and_lock() {
    #[cfg(target_os = "linux")]
    if run_in_test_wallet() {
        return;
    }
    let dir = TempDataDir::new("note-body").asking_for_password();
    let password = Secret::from(fictional_password());
    let (id, _, _) = seed(&dir, &password, true);
    let (mut w, mut session, core) = unlock(&dir, &password);
    click(&mut w, "account-1");
    assert!(node(&w, "note-text").is_none());
    click(&mut w, "show-note");
    wait_for(&mut w, |w| node(w, "presence-proof").is_some());
    enter(&mut w, "presence-proof", &random_id());
    click(&mut w, "presence-submit");
    wait_for(&mut w, |w| contains(w, "Verification failed"));
    assert!(node(&w, "note-text").is_none());
    enter(&mut w, "presence-proof", password.expose());
    click(&mut w, "presence-submit");
    wait_for(&mut w, |w| node(w, "note-text").is_some());
    let field = node(&w, "note-text").unwrap();
    assert!(w.runtime.view().field(field).unwrap().value() == "Fictional hidden text");
    assert!(
        w.runtime
            .view()
            .doc
            .element(field)
            .unwrap()
            .get_attr("value")
            .is_none()
    );
    use latticeui::platform::{App, Event, Key, KeyEvent, Modifiers};
    w.runtime.view_mut().focus(Some(field), true);
    for ch in ['a', 'c', 'x'] {
        w.event(&Event::Key(KeyEvent {
            key: Key::Char(ch),
            pressed: true,
            repeat: false,
            text: None,
            modifiers: Modifiers {
                ctrl: true,
                ..Default::default()
            },
        }));
    }
    assert!(w.runtime.take_clipboard().is_empty());
    assert!(w.runtime.view().field(field).unwrap().value() == "Fictional hidden text");
    assert!(w.runtime.view_mut().text_input().is_none());
    w.runtime.advance(Duration::from_secs(20));
    enter(&mut w, "note-text", "Keep this draft");
    for _ in 0..3 {
        w.runtime.advance(Duration::from_secs(31));
        w.runtime.view_mut().update().unwrap();
        assert!(node(&w, "note-text").is_some());
    }
    click(&mut w, "hide-note");
    assert!(node(&w, "note-text").is_none());
    core.presence.revoke();
    show_text(&mut w, &password);
    w.runtime.advance(Duration::from_secs(31));
    w.runtime.view_mut().update().unwrap();
    assert!(node(&w, "note-text").is_none());
    core.presence.revoke();
    show_text(&mut w, &password);
    click(&mut w, "account-0");
    click(&mut w, "account-1");
    assert!(node(&w, "note-text").is_none());
    core.presence.revoke();
    show_text(&mut w, &password);
    enter(&mut w, "note-text", "Fictional ferry\nDock 2");
    enter(&mut w, "note-password", &random_id());
    click(&mut w, "save-note");
    wait_for(&mut w, |w| contains(w, "Check your master password"));
    let proof = node(&w, "note-password").unwrap();
    assert!(w.runtime.view().field(proof).unwrap().value().is_empty());
    enter(&mut w, "note-password", password.expose());
    click(&mut w, "save-note");
    wait_for(&mut w, |w| node(w, "note-text").is_none());
    core.presence.revoke();
    show_text(&mut w, &password);
    session.notify(HostState::Blocked);
    session.notify(HostState::Active);
    assert!(w.runtime.advance(Duration::ZERO).session_reset);
    w.runtime.view_mut().update().unwrap();
    assert!(node(&w, "note-text").is_none());
    wait_for(&mut w, |_| core.state.session.lock().unwrap().is_none());
    drop(w);
    let (mut w, _session, core) = unlock(&dir, &password);
    click(&mut w, "account-1");
    show_text(&mut w, &password);
    let field = node(&w, "note-text").unwrap();
    assert!(w.runtime.view().field(field).unwrap().value() == "Fictional ferry\nDock 2");
    let guard = core.state.session.lock().unwrap();
    let item = guard.as_ref().unwrap().open_item(&id).unwrap();
    let sesame_app::vault::TaggedItem::SecureNote(note) = &*item else {
        panic!("wrong kind")
    };
    assert!(
        note.locked && note.title == "Harbor" && note.tags == ["travel"] && note.created_at == 123
    );
    assert!(
        note.legacy_fields[0].secret && note.legacy_fields[0].value == "Fictional imported text"
    );
}

#[test]
fn a_typed_note_survives_a_change_made_elsewhere() {
    use crate::notes::NativeNotes;
    use sesame_native_ui::backend::SecureNotes;
    #[cfg(target_os = "linux")]
    if run_in_test_wallet() {
        return;
    }
    let dir = TempDataDir::new("note-draft").asking_for_password();
    let password = Secret::from(fictional_password());
    let (id, _, _) = seed(&dir, &password, true);
    let (mut w, _session, core) = unlock(&dir, &password);
    let notes = NativeNotes(core.clone());
    click(&mut w, "account-1");
    show_text(&mut w, &password);
    enter(&mut w, "note-text", "Ferry at nine");
    let revision = notes.catalog().unwrap().revision;
    notes
        .replace(
            &id,
            revision,
            "Ferry at ten".into(),
            password.clone(),
            &|| true,
        )
        .unwrap();
    enter(&mut w, "note-password", password.expose());
    click(&mut w, "save-note");
    wait_for(&mut w, |w| {
        contains(w, "This note changed while you were typing")
    });
    refresh_again(&mut w);
    assert!(contains(&w, "This note changed while you were typing"));
    let field = node(&w, "note-text").unwrap();
    assert!(w.runtime.view().field(field).unwrap().value() == "Ferry at nine");
    enter(&mut w, "note-password", password.expose());
    click(&mut w, "save-note");
    wait_for(&mut w, |w| node(w, "note-text").is_none());
    let revision = notes.catalog().unwrap().revision;
    let saved = notes
        .read(&id, revision, password.clone(), &|| true)
        .unwrap();
    assert!(saved.expose() == "Ferry at nine");
}

fn refresh_again(w: &mut Window) {
    w.runtime
        .sender()
        .send(sesame_native_ui::Msg::Live(
            sesame_native_ui::approval::Event::Refresh,
        ))
        .unwrap();
    for _ in 0..60 {
        w.runtime.advance(Duration::from_millis(5));
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_note_that_could_not_be_saved_keeps_its_text_and_the_reason() {
    #[cfg(target_os = "linux")]
    if run_in_test_wallet() {
        return;
    }
    let dir = TempDataDir::new("note-refused").asking_for_password();
    let password = Secret::from(fictional_password());
    seed(&dir, &password, true);
    let (mut w, _session, _core) = unlock(&dir, &password);
    click(&mut w, "account-1");
    show_text(&mut w, &password);
    enter(&mut w, "note-text", "Ferry at nine");
    std::fs::write(dir.0.join("vault.sesame"), br#"{"formatVersion":9999}"#).unwrap();
    enter(&mut w, "note-password", password.expose());
    click(&mut w, "save-note");
    let reason = "couldn't confirm the change";
    wait_for(&mut w, |w| contains(w, reason));
    refresh_again(&mut w);
    assert!(contains(&w, reason));
    let field = node(&w, "note-text").unwrap();
    assert!(w.runtime.view().field(field).unwrap().value() == "Ferry at nine");
}

#[test]
fn note_text_checks_proof_revision_length_and_interruption() {
    use crate::notes::NativeNotes;
    use sesame_native_ui::backend::SecureNotes;
    #[cfg(target_os = "linux")]
    if run_in_test_wallet() {
        return;
    }
    let dir = TempDataDir::new("note-text-proof").asking_for_password();
    let password = Secret::from(fictional_password());
    let (id, login, _) = seed(&dir, &password, true);
    let core = HostCore::new(AppPaths::from_data_dir(dir.0.clone()));
    let mut host = LatticeVaultHost::new(core.clone());
    let notes = NativeNotes(core.clone());
    host.unlock(password.clone(), &|| true).unwrap();
    core.presence.revoke();
    let rev = notes.catalog().unwrap().revision;
    assert!(matches!(
        notes.read(&login, rev, password.clone(), &|| true),
        Err(Failure::Conflict)
    ));
    assert!(matches!(
        notes.read(&id, rev, Secret::new(), &|| true),
        Err(Failure::Denied)
    ));
    assert_eq!(
        notes.replace(&id, rev, Secret::new(), Secret::from(random_id()), &|| true),
        Err(Failure::Denied)
    );
    assert_eq!(
        notes.replace(
            &id,
            rev,
            Secret::from("a".repeat(20_001)),
            password.clone(),
            &|| true
        ),
        Err(Failure::Conflict)
    );
    assert!(
        notes
            .read(&id, rev, password.clone(), &|| true)
            .unwrap()
            .expose()
            == "Fictional hidden text"
    );
    assert!(core.presence.require(core.state.session_epoch()).is_ok());
    let calls = std::cell::Cell::new(0);
    assert_eq!(
        notes.replace(
            &id,
            rev,
            Secret::from("Interrupted"),
            password.clone(),
            &|| {
                calls.set(calls.get() + 1);
                calls.get() == 1
            }
        ),
        Err(Failure::Conflict)
    );
    assert!(notes.catalog().is_err());
    host.unlock(password.clone(), &|| true).unwrap();
    assert!(
        notes
            .read(&id, rev, password.clone(), &|| true)
            .unwrap()
            .expose()
            == "Fictional hidden text"
    );
    notes
        .replace(&id, rev, Secret::from("  "), password.clone(), &|| true)
        .unwrap();
    assert_eq!(
        notes.replace(&id, rev, Secret::from("Replay"), password.clone(), &|| true),
        Err(Failure::Conflict)
    );
    assert!(matches!(
        notes.read(&id, rev, password.clone(), &|| true),
        Err(Failure::Conflict)
    ));
    let next = notes.catalog().unwrap().revision;
    assert!(
        notes
            .read(&id, next, password.clone(), &|| true)
            .unwrap()
            .is_empty()
    );
    notes
        .replace(
            &id,
            next,
            Secret::from("  Fictional tide table  "),
            password.clone(),
            &|| true,
        )
        .unwrap();
    let next = notes.catalog().unwrap().revision;
    assert!(notes.read(&id, next, password, &|| true).unwrap().expose() == "Fictional tide table");
    host.lock();
}

#[test]
fn note_text_queued_before_expiry_cannot_reopen_after_timeout_or_reselection() {
    use latticeui::platform::App;
    use std::time::Instant;
    #[cfg(target_os = "linux")]
    if run_in_test_wallet() {
        return;
    }
    let dir = TempDataDir::new("note-queued").asking_for_password();
    let password = Secret::from(fictional_password());
    seed(&dir, &password, true);
    let (mut w, _session, core) = unlock(&dir, &password);
    let settled = |w: &Window| node(w, "item-activity").is_some();
    click(&mut w, "account-1");
    for (reselect, seconds) in [(false, 0), (true, 0), (false, 31)] {
        wait_for(&mut w, settled);
        core.presence.revoke();
        let held = core.state.session.lock().unwrap();
        click(&mut w, "account-0");
        click(&mut w, "account-1");
        click(&mut w, "show-note");
        drop(held);
        wait_for(&mut w, |w| {
            settled(w) && node(w, "presence-proof").is_some()
        });
        enter(&mut w, "presence-proof", password.expose());
        let held = core.state.session.lock().unwrap();
        click(&mut w, "presence-submit");
        let timer = w.task_deadline().unwrap();
        drop(held);
        let start = Instant::now();
        while w.task_deadline().is_none_or(|deadline| deadline >= timer) {
            assert!(
                start.elapsed() < Duration::from_secs(15),
                "missing worker reply"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(node(&w, "note-text").is_none());
        if reselect {
            click(&mut w, "account-0");
            click(&mut w, "account-1");
        }
        w.runtime.advance(Duration::from_secs(seconds));
        w.runtime.view_mut().update().unwrap();
        let left = reselect || seconds > 0;
        assert_eq!(
            node(&w, "note-text").is_none(),
            left,
            "reselect {reselect}, after {seconds} seconds"
        );
    }
}

#[test]
fn first_login_survives_a_window_restart() {
    #[cfg(target_os = "linux")]
    if run_in_test_wallet() {
        return;
    }
    let dir = TempDataDir::new("first-login").asking_for_password();
    let password = Secret::from(fictional_password());
    let core = HostCore::new(AppPaths::from_data_dir(dir.0.clone()));
    let mut access = NativeSignIn(core.clone());
    let kit = access.create(password.clone(), &|| true).unwrap();
    access.confirm(kit, &|| true).unwrap();
    LatticeVaultHost::new(core).lock();
    let (mut w, mut session, core) = unlock(&dir, &password);
    click(&mut w, "add-item");
    click(&mut w, "add-login");
    enter(&mut w, "login-title", "Harbor");
    enter(&mut w, "login-url", "https://harbor.example");
    let saved_password = random_id();
    enter(&mut w, "login-password", &saved_password);
    enter(&mut w, "login-totp", "JBSWY3DPEHPK3PXP");
    enter(
        &mut w,
        "login-backup-codes",
        &format!("{},\n{}", random_id(), random_id()),
    );
    click(&mut w, "login-add-field");
    enter(&mut w, "extra-name-0", "Account");
    enter(&mut w, "extra-value-0", "Fictional");
    click(&mut w, "login-add-field");
    enter(&mut w, "extra-name-1", "Locker");
    click(&mut w, "extra-hidden-1");
    let locker = format!(" {} ", random_id());
    enter(&mut w, "extra-value-1", &locker);
    enter(&mut w, "login-email", "alex@harbor.example");
    enter(&mut w, "login-websites", "https://accounts.harbor.example");
    enter(&mut w, "login-recovery-email", "alex@rescue.example");
    enter(&mut w, "login-recovery-phone", "+12025550123");
    click(&mut w, "save-login");
    enter(&mut w, "confirm-password", password.expose());
    click(&mut w, "confirm-save");
    wait_for(&mut w, |w| {
        !w.runtime.program.editing() || node(w, "login-error").is_some()
    });
    assert!(!w.runtime.program.editing());
    session.notify(HostState::Blocked);
    assert!(w.runtime.advance(Duration::ZERO).session_reset);
    wait_for(&mut w, |_| core.state.session.lock().unwrap().is_none());
    drop(w);
    let (mut w, mut session, core) = unlock(&dir, &password);
    assert_eq!(w.runtime.program.entry_title(0), Some("Harbor"));
    let mut host = LatticeVaultHost::new(core);
    let records = host.refresh().unwrap();
    let options = records.records[0].row.fields.options.as_ref().unwrap();
    assert!(options.has_totp);
    assert_eq!(options.backup_code_count, 2);
    assert_eq!(options.custom.len(), 2);
    assert_eq!(options.custom[0].value.expose(), "Fictional");
    assert!(options.custom[1].hidden && options.custom[1].value.is_empty());
    assert_eq!(options.custom[1].kept_from, Some(1));
    use sesame_native_ui::backend::{ReleaseKind, SecretField};
    let prior = &records.records[0];
    assert_eq!(
        host.release_secret(
            &prior.id,
            prior.row.revision,
            SecretField::CustomField(0),
            ReleaseKind::Reveal,
            Some(password.clone()),
            &|| true
        )
        .map(|value| value.expose() == "Fictional"),
        Err(Failure::Storage)
    );
    assert_eq!(options.email, "alex@harbor.example");
    assert_eq!(options.websites, "https://accounts.harbor.example");
    assert_eq!(options.recovery_email, "alex@rescue.example");
    assert_eq!(options.recovery_phone, "+12025550123");
    click(&mut w, "account-0");
    click(&mut w, "edit-login");
    host.core().presence.revoke();
    click(&mut w, "login-reveal");
    click(&mut w, "confirm-save");
    assert!(w.runtime.program.editor_error());
    assert!(node(&w, "editor-saved-password").is_none());
    click(&mut w, "cancel-confirm");
    enter(&mut w, "login-title", "Marina");
    click(&mut w, "login-reveal");
    enter(&mut w, "confirm-password", &random_id());
    click(&mut w, "confirm-save");
    wait_for(&mut w, |w| w.runtime.program.editor_error());
    assert!(node(&w, "editor-saved-password").is_none());
    enter(&mut w, "confirm-password", password.expose());
    click(&mut w, "confirm-save");
    wait_for(&mut w, |w| node(w, "editor-saved-password").is_some());
    let peek = w
        .runtime
        .view()
        .doc
        .element(node(&w, "editor-saved-password").unwrap())
        .unwrap();
    assert!(peek.get_attr("value").is_none());
    assert!(
        peek.secret
            .as_ref()
            .is_some_and(|s| s.expose() == saved_password)
    );
    assert!(peek.get_attr("readonly").is_some());
    w.runtime.advance(Duration::from_secs(31));
    assert!(node(&w, "editor-saved-password").is_none());
    let field = w
        .runtime
        .view()
        .doc
        .element(node(&w, "login-password").unwrap())
        .unwrap();
    assert!(field.secret.as_ref().is_none_or(Secret::is_empty));
    click(&mut w, "save-login");
    wait_for(&mut w, |w| {
        !w.runtime.program.editing() || w.runtime.program.editor_error()
    });
    assert_eq!(w.runtime.program.entry_title(0), Some("Marina"));
    assert!(
        host.refresh().unwrap().records[0]
            .row
            .fields
            .options
            .as_ref()
            == Some(options)
    );
    click(&mut w, "nav-history");
    click(&mut w, "history-preview-0");
    wait_for(&mut w, |w| node(w, "history-restore-0").is_some());
    click(&mut w, "history-restore-0");
    wait_for(&mut w, |w| {
        w.runtime.program.entry_title(0) == Some("Harbor")
    });
    click(&mut w, "nav-settings");
    click(&mut w, "settings-tab-browser");
    enter(&mut w, "excluded-site", "https://harbor.example");
    click(&mut w, "exclude-site");
    wait_for(&mut w, |w| node(w, "allow-site-0").is_some());
    click(&mut w, "nav-history");
    click(&mut w, "nav-backups");
    click(&mut w, "backup-create");
    wait_for(&mut w, |w| alert_says(w, "Backup saved"));
    assert_eq!(std::fs::read_dir(dir.0.join("backups")).unwrap().count(), 1);
    session.notify(HostState::Blocked);
    assert!(w.runtime.advance(Duration::ZERO).session_reset);
    wait_for(&mut w, |_| {
        host.core().state.session.lock().unwrap().is_none()
    });
    drop(w);
    let (mut w, mut session, reopened) = unlock(&dir, &password);
    assert_eq!(w.runtime.program.entry_title(0), Some("Harbor"));
    click(&mut w, "account-0");
    click(&mut w, "edit-login");
    enter(&mut w, "extra-value-1", "  ");
    click(&mut w, "extra-remove-0");
    click(&mut w, "save-login");
    wait_for(&mut w, |w| {
        !w.runtime.program.editing() || w.runtime.program.editor_error()
    });
    assert!(!w.runtime.program.editing());
    let mut reopened_host = LatticeVaultHost::new(reopened);
    let after = reopened_host.refresh().unwrap();
    let remaining = after.records[0].row.fields.options.as_ref().unwrap();
    assert_eq!(remaining.custom.len(), 1);
    assert_eq!(remaining.custom[0].label, "Locker");
    assert_eq!(remaining.custom[0].kept_from, Some(0));
    assert!(remaining.custom[0].value.is_empty());
    assert!(remaining.has_totp);
    assert_eq!(remaining.backup_code_count, 2);
    let restored = &after.records[0];
    let mut invalid = Draft {
        target: Some((restored.id.clone(), restored.row.revision)),
        fields: restored.row.fields.clone(),
        password: Password::Unchanged,
        changes: Default::default(),
    };
    invalid.changes.totp = Some("  ".into());
    assert!(matches!(
        reopened_host.save(invalid, Some(password.clone()), &|| true),
        Err(Failure::InvalidTotp)
    ));
    let field = SecretField::CustomField(0);
    reopened_host.core().presence.revoke();
    for (revision, kind, proof) in [
        (restored.row.revision, ReleaseKind::Reveal, None),
        (
            restored.row.revision,
            ReleaseKind::Copy,
            Some(random_id().into()),
        ),
        (
            restored.row.revision,
            ReleaseKind::AutoType,
            Some(password.clone()),
        ),
        (
            restored.row.revision.wrapping_sub(1),
            ReleaseKind::Reveal,
            Some(password.clone()),
        ),
    ] {
        assert!(
            reopened_host
                .release_secret(&restored.id, revision, field, kind, proof, &|| true)
                .is_err()
        );
    }
    assert!(
        reopened_host
            .release_secret(
                &restored.id,
                restored.row.revision,
                field,
                ReleaseKind::Reveal,
                Some(password.clone()),
                &|| false
            )
            .is_err()
    );
    let codes = reopened_host
        .release_secret(
            &restored.id,
            restored.row.revision,
            SecretField::BackupCodes,
            ReleaseKind::Copy,
            Some(password.clone()),
            &|| true,
        )
        .unwrap();
    assert_eq!(codes.expose().lines().count(), 2);
    reopened_host.core().presence.revoke();
    click(&mut w, "reveal-login-custom-0");
    wait_for(&mut w, |w| node(w, "presence-proof").is_some());
    enter(&mut w, "presence-proof", password.expose());
    click(&mut w, "presence-submit");
    wait_for(&mut w, |w| {
        w.runtime.program.revealed_secret_for(0, field).is_some()
    });
    assert!(w.runtime.program.revealed_secret_for(0, field) == Some(locker.as_str()));
    w.runtime.advance(Duration::from_secs(31));
    assert!(w.runtime.program.revealed_secret_for(0, field).is_none());
    click(&mut w, "edit-login");
    click(&mut w, "login-remove-totp");
    click(&mut w, "login-keep-codes");
    click(&mut w, "extra-clear-0");
    click(&mut w, "save-login");
    enter(&mut w, "confirm-password", password.expose());
    click(&mut w, "confirm-save");
    wait_for(&mut w, |w| !w.runtime.program.editing());
    session.notify(HostState::Blocked);
    assert!(w.runtime.advance(Duration::ZERO).session_reset);
    wait_for(&mut w, |_| {
        reopened_host.core().state.session.lock().unwrap().is_none()
    });
    drop(w);
    let (mut w, _session, reopened) = unlock(&dir, &password);
    let snapshot = LatticeVaultHost::new(reopened).refresh().unwrap();
    let cleared = snapshot.records[0].row.fields.options.as_ref().unwrap();
    assert!(!cleared.has_totp);
    assert_eq!(cleared.backup_code_count, 0);
    assert_eq!(cleared.custom[0].kept_from, None);
    assert!(cleared.custom[0].value.is_empty());
    click(&mut w, "nav-history");
    assert!(node(&w, "history-preview-0").is_some());
    click(&mut w, "nav-settings");
    click(&mut w, "settings-tab-browser");
    click(&mut w, "allow-site-0");
    wait_for(&mut w, |w| node(w, "allow-site-0").is_none());
}

#[test]
fn login_intent_revision_and_restore_approval_are_bound_to_this_session() {
    #[cfg(target_os = "linux")]
    if run_in_test_wallet() {
        return;
    }
    use sesame_native_ui::backend::{Change, Version};
    let dir = TempDataDir::new("revision").asking_for_password();
    let password = Secret::from(fictional_password());
    let core = HostCore::new(AppPaths::from_data_dir(dir.0.clone()));
    let mut access = NativeSignIn(core.clone());
    let kit = access.create(password.clone(), &|| true).unwrap();
    let mut host = LatticeVaultHost::new(core);
    let mut draft = Draft {
        changes: Default::default(),
        target: None,
        fields: Fields {
            name: "Kayak".into(),
            ..Default::default()
        },
        password: Password::Create(Secret::new()),
    };
    host.core().presence.revoke();
    assert!(matches!(
        host.save(draft.clone(), None, &|| true),
        Err(Failure::Denied)
    ));
    access.confirm(kit, &|| true).unwrap();
    for intent in [
        Password::Unchanged,
        Password::Replace(random_id().into()),
        Password::Create(random_id().into()),
    ] {
        draft.password = intent;
        assert!(
            host.save(draft.clone(), Some(random_id().into()), &|| true)
                .is_err()
        );
    }
    draft.password = Password::Replace(random_id().into());
    assert!(
        host.save(draft.clone(), Some(password.clone()), &|| true)
            .is_err()
    );
    draft.password = Password::Create(Secret::new());
    let saved = host.save(draft.clone(), None, &|| true).unwrap();
    assert!(!saved.row.has_password);
    draft.target = Some((saved.id.clone(), saved.row.revision));
    draft.password = Password::Create(random_id().into());
    assert!(
        host.save(draft.clone(), Some(password.clone()), &|| true)
            .is_err()
    );
    draft.password = Password::Unchanged;
    draft.fields.name = "Boathouse".into();
    draft.fields.website = "https://harbor.example".into();
    draft.fields.options = Some(Box::default());
    draft.fields.options.as_mut().unwrap().websites = draft.fields.website.clone();
    assert!(matches!(
        host.save(draft.clone(), None, &|| true),
        Err(Failure::InvalidSite)
    ));
    draft.fields.options = None;
    draft.changes.totp = Some("invalid!".into());
    host.core().presence.revoke();
    assert!(matches!(
        host.save(draft.clone(), None, &|| true),
        Err(Failure::Denied)
    ));
    assert!(matches!(
        host.save(draft.clone(), Some(password.clone()), &|| true),
        Err(Failure::InvalidTotp)
    ));
    draft.changes.totp = None;
    draft.changes.custom = Some(vec![sesame_native_ui::backend::LoginField {
        hidden: true,
        label: "Locker".into(),
        value: random_id().into(),
        kept_from: None,
    }]);
    host.core().presence.revoke();
    assert!(matches!(
        host.save(draft.clone(), None, &|| true),
        Err(Failure::Denied)
    ));
    draft.changes.custom = None;
    draft.changes.backup_codes = random_id().into();
    host.core().presence.revoke();
    assert!(matches!(
        host.save(draft.clone(), None, &|| true),
        Err(Failure::Denied)
    ));
    draft.changes = Default::default();
    host.save(draft, None, &|| true).unwrap();
    let data = host.services().unwrap().unwrap();
    let stamp = data.stamp;
    let version = data.history[0].version.clone();
    let restore = || Change::Restore(version.clone());
    assert!(host.change(stamp, restore(), &|| true).is_err());
    assert!(
        host.preview(stamp, Version::History("absent".into()), &|| true)
            .is_err()
    );
    assert_eq!(
        host.preview(stamp, version.clone(), &|| true)
            .unwrap()
            .title,
        "Kayak"
    );
    assert!(
        host.change(
            stamp,
            Change::Restore(Version::Trash(saved.id.clone())),
            &|| true
        )
        .is_err()
    );
    assert!(host.change(stamp, restore(), &|| true).is_err());
    host.preview(stamp, version.clone(), &|| true).unwrap();
    assert!(host.change(stamp, restore(), &|| false).is_err());
    assert!(
        host.change(stamp, Change::Exclude("file:///example".into()), &|| true)
            .is_err()
    );
    host.preview(stamp, version.clone(), &|| true).unwrap();
    let mut other = LatticeVaultHost::new(host.core().clone());
    other
        .change(
            stamp,
            Change::Exclude("https://harbor.example".into()),
            &|| true,
        )
        .unwrap();
    assert!(host.change(stamp, restore(), &|| true).is_err());
    assert_eq!(
        host.refresh().unwrap().records[0].row.fields.name,
        "Boathouse"
    );
    let stamp = host.services().unwrap().unwrap().stamp;
    host.preview(stamp, version.clone(), &|| true).unwrap();
    host.lock();
    assert!(host.services().is_err());
    host.unlock(password, &|| true).unwrap();
    assert!(host.preview(stamp, version, &|| true).is_err());
    let stamp = host.services().unwrap().unwrap().stamp;
    host.bulk_mutate(
        sesame_native_ui::backend::BulkMutation::Delete {
            ids: vec![saved.id],
        },
        &|| true,
    )
    .unwrap();
    assert!(host.change(stamp, Change::Backup, &|| true).is_err());
    let data = host.services().unwrap().unwrap();
    let trash = data.trash[0].version.clone();
    assert_eq!(
        host.preview(data.stamp, trash.clone(), &|| true)
            .unwrap()
            .title,
        "Boathouse"
    );
    host.change(data.stamp, Change::Restore(trash), &|| true)
        .unwrap();
    assert!(host.services().unwrap().unwrap().trash.is_empty());
    assert_eq!(
        host.refresh().unwrap().records[0].row.fields.name,
        "Boathouse"
    );
}

#[test]
fn revoked_batch_leaves_every_item_unchanged() {
    #[cfg(target_os = "linux")]
    if run_in_test_wallet() {
        return;
    }
    let dir = TempDataDir::new("batch");
    let core = HostCore::new(AppPaths::from_data_dir(dir.0.clone()));
    let mut access = NativeSignIn(core.clone());
    let kit = access
        .create(fictional_password().into(), &|| true)
        .unwrap();
    access.confirm(kit, &|| true).unwrap();
    let mut host = LatticeVaultHost::new(core.clone());
    let ids = ["Harbor", "Orchard"].map(|name| {
        host.save(
            Draft {
                changes: Default::default(),
                target: None,
                fields: Fields {
                    name: name.into(),
                    ..Default::default()
                },
                password: Password::Create(Secret::new()),
            },
            None,
            &|| true,
        )
        .unwrap()
        .id
    });
    use sesame_native_ui::backend::{BulkMutation, FolderOp};
    let folders = host
        .manage_folder(FolderOp::Create("Work".into()), &|| true)
        .unwrap()
        .folders;
    let folder_id = folders
        .iter()
        .find(|f| f.name == "Work")
        .unwrap()
        .id
        .clone();
    let initial = host.services().unwrap().unwrap().stamp.revision;
    let before = std::fs::read(core.paths().vault_path()).unwrap();
    for allowed in [1, 2] {
        for op in [
            BulkMutation::Delete { ids: ids.to_vec() },
            BulkMutation::SetFavourite {
                ids: ids.to_vec(),
                favourite: true,
            },
            BulkMutation::AddTag {
                ids: ids.to_vec(),
                tag: "travel".into(),
            },
            BulkMutation::MoveFolder {
                ids: ids.to_vec(),
                folder_id: Some(folder_id.clone()),
            },
        ] {
            let checks = std::cell::Cell::new(0);
            let live = || {
                checks.set(checks.get() + 1);
                checks.get() <= allowed
            };
            assert!(host.bulk_mutate(op, &live).is_err());
            assert_eq!(checks.get(), allowed + 1);
            assert!(std::fs::read(core.paths().vault_path()).unwrap() == before);
            assert_eq!(host.services().unwrap().unwrap().stamp.revision, initial);
        }
        for op in [
            Some(FolderOp::Create("New".into())),
            Some(FolderOp::Rename {
                id: folder_id.clone(),
                name: "Other".into(),
            }),
            Some(FolderOp::Delete(folder_id.clone())),
            None,
        ] {
            let checks = std::cell::Cell::new(0);
            let live = || {
                checks.set(checks.get() + 1);
                checks.get() <= allowed
            };
            let result = match op {
                Some(op) => host.manage_folder(op, &live),
                None => host.set_favourite(&ids[0], true, &live),
            };
            assert!(result.is_err());
            assert_eq!(checks.get(), allowed + 1);
            assert!(std::fs::read(core.paths().vault_path()).unwrap() == before);
            assert_eq!(host.services().unwrap().unwrap().stamp.revision, initial);
        }
    }
    let remaining = host.refresh().unwrap();
    assert_eq!(remaining.records.len(), 2);
    assert!(
        ids.iter()
            .all(|id| remaining.records.iter().any(|row| row.id == *id))
    );
    assert_eq!(host.services().unwrap().unwrap().stamp.revision, initial);
}

#[test]
fn create_locked_note_requires_confirmation_and_survives_reopen() {
    #[cfg(target_os = "linux")]
    if run_in_test_wallet() {
        return;
    }
    use sesame_native_ui::backend::Change;
    let dir = TempDataDir::new("new-note").asking_for_password();
    let password = Secret::from(fictional_password());
    let core = HostCore::new(AppPaths::from_data_dir(dir.0.clone()));
    let mut access = NativeSignIn(core.clone());
    let kit = access.create(password.clone(), &|| true).unwrap();
    access.confirm(kit, &|| true).unwrap();
    LatticeVaultHost::new(core).lock();
    let (mut w, mut session, core) = unlock(&dir, &password);
    let mut host = LatticeVaultHost::new(core);
    let stamp = host.services().unwrap().unwrap().stamp;
    let create = |title: &str, body: &str| Change::CreateNote {
        title: title.into(),
        body: body.into(),
        locked: true,
        tags: String::new(),
        proof: password.clone(),
    };
    for (title, body) in [
        ("", "Body"),
        ("two\nlines", "Body"),
        ("Title", " "),
        ("Title", &"x".repeat(20001)),
    ] {
        assert!(host.change(stamp, create(title, body), &|| true).is_err());
    }
    assert!(
        host.change(stamp, create("Title", "Body"), &|| false)
            .is_err()
    );
    let mut stale = stamp;
    stale.epoch = stale.epoch.wrapping_add(1);
    assert!(
        host.change(stale, create("Title", "Body"), &|| true)
            .is_err()
    );
    click(&mut w, "add-item");
    assert!(node(&w, "add-card").is_some());
    click(&mut w, "add-secure-note");
    enter(&mut w, "typed-title", "Packing list");
    let body = random_id();
    enter(&mut w, "typed-note", &body);
    click(&mut w, "typed-note-lock");
    click(&mut w, "typed-save");
    assert!(contains(&w, "Enter your master password"));
    enter(&mut w, "typed-proof", &random_id());
    click(&mut w, "typed-save");
    click(&mut w, "typed-cancel");
    wait_for(&mut w, |w| contains(w, "Check your master password"));
    assert!(host.services().unwrap().unwrap().stamp == stamp);
    enter(&mut w, "typed-proof", password.expose());
    click(&mut w, "typed-save");
    click(&mut w, "typed-save");
    wait_for(&mut w, |w| node(w, "typed-save").is_none());
    assert_eq!(w.runtime.program.entry_title(0), Some("Packing list"));
    assert!(!contains(&w, &body));
    assert!(host.search(&body).unwrap().is_empty());
    assert!(
        host.change(stamp, create("Repeated", "Body"), &|| true)
            .is_err()
    );
    session.notify(HostState::Blocked);
    assert!(w.runtime.advance(Duration::ZERO).session_reset);
    wait_for(&mut w, |_| {
        host.core().state.session.lock().unwrap().is_none()
    });
    drop(w);
    let (mut w, mut session, _core) = unlock(&dir, &password);
    assert_eq!(w.runtime.program.entry_title(0), Some("Packing list"));
    assert_eq!(w.runtime.program.entry_title(1), None);
    click(&mut w, "account-0");
    show_text(&mut w, &password);
    assert!(
        w.runtime
            .program
            .revealed_secret_for(0, sesame_native_ui::backend::SecretField::SecureNoteBody)
            == Some(body.as_str())
    );
    click(&mut w, "hide-note");
    click(&mut w, "add-item");
    click(&mut w, "add-secure-note");
    enter(&mut w, "typed-note", &body);
    session.notify(HostState::Blocked);
    assert!(w.runtime.advance(Duration::ZERO).session_reset);
    assert!(node(&w, "typed-note").is_none());
}

#[test]
fn create_every_item_kind_and_reopen_the_vault() {
    #[cfg(target_os = "linux")]
    if run_in_test_wallet() {
        return;
    }
    use sesame_native_ui::backend::{Change, RecordKind, ReleaseKind, SecretField};
    let dir = TempDataDir::new("item-kinds").asking_for_password();
    let password = Secret::from(fictional_password());
    let core = HostCore::new(AppPaths::from_data_dir(dir.0.clone()));
    let mut access = NativeSignIn(core.clone());
    let kit = access.create(password.clone(), &|| true).unwrap();
    access.confirm(kit, &|| true).unwrap();
    LatticeVaultHost::new(core).lock();
    let (mut w, mut session, core) = unlock(&dir, &password);
    let mut host = LatticeVaultHost::new(core);
    let stamp = host.services().unwrap().unwrap().stamp;
    let request = |kind| Change::SaveItem {
        target: None,
        kind,
        title: "Example".into(),
        fields: Default::default(),
        proof: password.clone(),
    };
    assert!(
        host.change(stamp, request(RecordKind::CustomRecord), &|| true)
            .is_err()
    );
    assert!(
        host.change(stamp, request(RecordKind::Login), &|| true)
            .is_err()
    );
    assert!(
        host.change(stamp, request(RecordKind::Wifi), &|| false)
            .is_err()
    );
    click(&mut w, "add-item");
    for kind in RecordKind::ALL {
        assert!(node(&w, &format!("add-{}", kind.id())).is_some());
    }
    click(&mut w, "add-card");
    enter(&mut w, "typed-title", "Discarded");
    click(&mut w, "typed-cancel");
    click(&mut w, "typed-discard");
    assert!(host.services().unwrap().unwrap().stamp == stamp);
    let hidden = random_id().chars().take(16).collect::<String>();
    for (index, (menu, title, key)) in [
        ("card", "Weekend", "number"),
        ("identity", "River", "full_name"),
        ("wifi", "Cabin", "password"),
        ("ssh-key", "Lab", "private_key"),
        ("software-license", "Studio", "license_key"),
        ("document", "Travel", "document_number"),
        ("custom-record", "Locker", "value-0"),
    ]
    .into_iter()
    .enumerate()
    {
        click(&mut w, "add-item");
        click(&mut w, &format!("add-{menu}"));
        enter(&mut w, "typed-title", title);
        if menu == "wifi" {
            enter(&mut w, "item-ssid", " Cabin ");
        }
        if menu == "card" {
            enter(&mut w, "item-number", "5555");
            enter(&mut w, "item-security_code", "123");
            enter(&mut w, "item-expiry", "9/30");
        }
        if menu == "custom-record" {
            click(&mut w, "typed-save");
            assert!(contains(&w, "Give each field a name"));
            enter(&mut w, "item-label-0", "Combination");
            click(&mut w, "item-secret-0");
            click(&mut w, "item-add-field");
            enter(&mut w, "item-label-1", "Location");
            enter(&mut w, "item-value-1", "Upstairs");
            click(&mut w, "item-add-field");
            enter(&mut w, "item-label-2", "Second");
            click(&mut w, "item-secret-2");
            enter(&mut w, "item-value-2", "Fictional second");
            click(&mut w, "item-add-field");
            enter(&mut w, "item-label-3", "Renewal");
            click(&mut w, "item-date-3");
        }
        let input = format!("item-{key}");
        enter(
            &mut w,
            &input,
            match menu {
                "identity" => "River North",
                "card" => "4242 4242 4242 4242",
                _ => &hidden,
            },
        );
        if menu != "identity" {
            assert!(
                w.runtime
                    .view()
                    .doc
                    .element(node(&w, &input).unwrap())
                    .unwrap()
                    .get_attr("value")
                    .is_none()
            );
        }
        if menu != "custom-record" {
            click(&mut w, "item-more");
        }
        enter(&mut w, "item-tags", "\u{feff}Été, été, , Travel");
        if index == 0 {
            enter(&mut w, "typed-proof", &random_id());
            click(&mut w, "typed-save");
            wait_for(&mut w, |w| contains(w, "Check your master password"));
            assert!(host.services().unwrap().unwrap().stamp == stamp);
        }
        enter(&mut w, "typed-proof", password.expose());
        click(&mut w, "typed-save");
        click(&mut w, "typed-save");
        wait_for(&mut w, |w| node(w, "typed-save").is_none());
        assert_eq!(w.runtime.program.entry_title(index), Some(title));
    }
    assert!(
        host.change(stamp, request(RecordKind::Wifi), &|| true)
            .is_err()
    );
    session.notify(HostState::Blocked);
    assert!(w.runtime.advance(Duration::ZERO).session_reset);
    wait_for(&mut w, |_| {
        host.core().state.session.lock().unwrap().is_none()
    });
    drop(w);
    let (mut w, mut session, core) = unlock(&dir, &password);
    let mut host = LatticeVaultHost::new(core.clone());
    let snapshot = sesame_app::application::records::vault_snapshot_in_state(&core.state).unwrap();
    assert_eq!(snapshot.items.len(), 7);
    for item in &snapshot.items {
        assert_eq!(item.tags, ["Été", "Travel"]);
        let index = (0..7)
            .find(|i| w.runtime.program.entry_title(*i) == Some(item.title.as_str()))
            .unwrap();
        click(&mut w, &format!("account-{index}"));
        assert!(node(&w, "edit-login").is_none());
        let expected = if item.kind == "card" {
            "4242424242424242"
        } else {
            hidden.as_str()
        };
        assert!(!contains(&w, expected));
        if item.kind == "identity" {
            assert!(contains(&w, "River North"));
        } else {
            let field = SecretField::CustomField(if item.kind == "wifi_network" { 1 } else { 0 });
            core.presence.revoke();
            assert!(
                host.release_secret(
                    &item.id,
                    snapshot.revision,
                    field,
                    ReleaseKind::Reveal,
                    None,
                    &|| true
                )
                .is_err()
            );
            let secret = host
                .release_secret(
                    &item.id,
                    snapshot.revision,
                    field,
                    ReleaseKind::Reveal,
                    Some(password.clone()),
                    &|| true,
                )
                .unwrap();
            assert!(secret.expose() == expected);
            if item.kind == "card" {
                core.presence.revoke();
                click(&mut w, "reveal-item-field-0");
                wait_for(&mut w, |w| node(w, "presence-proof").is_some());
                enter(&mut w, "presence-proof", password.expose());
                click(&mut w, "presence-submit");
                wait_for(&mut w, |w| {
                    w.runtime
                        .program
                        .revealed_secret_for(index, field)
                        .is_some()
                });
                assert!(w.runtime.program.revealed_secret_for(index, field) == Some(expected));
            }
        }
        click(&mut w, "back");
    }

    let before = host.services().unwrap().unwrap().stamp;
    let card = snapshot.items.iter().find(|i| i.kind == "card").unwrap();
    let update = |id: &str, kind| Change::SaveItem {
        target: Some(id.to_owned()),
        kind,
        title: "Wrong".into(),
        fields: Default::default(),
        proof: password.clone(),
    };
    for bad in [
        update("missing", RecordKind::Card),
        update(&card.id, RecordKind::Identity),
        update("", RecordKind::Card),
    ] {
        assert!(matches!(
            host.change(before, bad, &|| true),
            Err(Failure::Conflict)
        ));
    }
    assert!(host.services().unwrap().unwrap().stamp == before);

    for item in &snapshot.items {
        let index = (0..7)
            .find(|i| w.runtime.program.entry_title(*i) == Some(&item.title))
            .unwrap();
        click(&mut w, &format!("account-{index}"));
        click(&mut w, "edit-item");
        let title = format!("Edited {}", item.title);
        assert!(!contains(&w, &hidden));
        assert!(!contains(&w, "4242424242424242"));
        if item.kind == "card" {
            enter(&mut w, "typed-title", "Cancel this");
            click(&mut w, "typed-cancel");
            click(&mut w, "typed-discard");
            assert_eq!(
                w.runtime.program.entry_title(index),
                Some(item.title.as_str())
            );
            click(&mut w, "edit-item");
            click(&mut w, "item-clear-security_code");
            enter(&mut w, "typed-proof", &random_id());
            click(&mut w, "typed-save");
            wait_for(&mut w, |w| contains(w, "Check your master password"));
        }
        if item.kind == "custom_record" {
            click(&mut w, "item-remove-0");
        }
        if item.kind == "wifi_network" {
            enter(&mut w, "item-password", " updated fiction ");
        }
        enter(&mut w, "typed-title", &title);
        enter(&mut w, "typed-proof", password.expose());
        click(&mut w, "typed-save");
        click(&mut w, "typed-save");
        wait_for(&mut w, |w| node(w, "typed-save").is_none());
        assert_eq!(w.runtime.program.entry_title(index), Some(title.as_str()));
        click(&mut w, "back");
    }
    assert!(matches!(
        host.change(before, update(&card.id, RecordKind::Card), &|| true),
        Err(Failure::Conflict)
    ));
    session.notify(HostState::Blocked);
    assert!(w.runtime.advance(Duration::ZERO).session_reset);
    wait_for(&mut w, |_| core.state.session.lock().unwrap().is_none());
    drop(w);
    let (_window, _session, core) = unlock(&dir, &password);
    let reopened = sesame_app::application::records::vault_snapshot_in_state(&core.state).unwrap();
    assert_eq!(reopened.items.len(), 7);
    let guard = core.state.session.lock().unwrap();
    let vault = guard.as_ref().unwrap();
    use sesame_core::TaggedItem;
    for original in &snapshot.items {
        let edited = reopened.items.iter().find(|i| i.id == original.id).unwrap();
        assert_eq!(edited.title, format!("Edited {}", original.title));
        assert_eq!(edited.tags, original.tags);
        assert_eq!(
            reopened
                .history
                .iter()
                .filter(|v| v.item_id == original.id)
                .count(),
            1
        );
        let saved = vault.open_item(&edited.id).unwrap();
        match &*saved {
            TaggedItem::Card(c) => {
                assert!(c.number == "4242424242424242" && c.security_code.is_empty());
                assert_eq!((&*c.expiry_month, &*c.expiry_year), ("09", "2030"));
                assert_eq!(c.brand, "Visa");
            }
            TaggedItem::Identity(i) => assert_eq!(i.full_name, "River North"),
            TaggedItem::WifiNetwork(n) => {
                assert!(n.ssid == " Cabin " && n.password == " updated fiction ")
            }
            TaggedItem::SshKey(k) => assert!(k.private_key == hidden),
            TaggedItem::SoftwareLicense(l) => assert!(l.license_key == hidden),
            TaggedItem::Document(d) => assert!(d.document_number == hidden),
            TaggedItem::CustomRecord(r) => {
                assert_eq!(r.fields.len(), 3);
                assert!(r.fields[0].value == "Upstairs");
                assert!(r.fields[1].kind == "secret" && r.fields[1].value == "Fictional second");
                assert!(r.fields[2].kind == "date" && r.fields[2].value.is_empty());
            }
            _ => panic!("unexpected item"),
        }
    }
}

#[test]
fn a_new_note_opens_without_the_password_unless_it_is_locked() {
    use crate::notes::NativeNotes;
    use sesame_native_ui::backend::{Change, SecureNotes};
    #[cfg(target_os = "linux")]
    if run_in_test_wallet() {
        return;
    }
    let dir = TempDataDir::new("note-locks");
    let password = Secret::from(fictional_password());
    let core = HostCore::new(AppPaths::from_data_dir(dir.0.clone()));
    let mut access = NativeSignIn(core.clone());
    let kit = access.create(password.clone(), &|| true).unwrap();
    access.confirm(kit, &|| true).unwrap();
    let mut host = LatticeVaultHost::new(core.clone());
    for (title, locked) in [("Open", false), ("Closed", true)] {
        let stamp = host.services().unwrap().unwrap().stamp;
        host.change(
            stamp,
            Change::CreateNote {
                title: title.into(),
                body: "Fictional tide table".into(),
                locked,
                tags: "boats, , travel".into(),
                proof: Secret::new(),
            },
            &|| true,
        )
        .unwrap();
    }
    core.presence.revoke();
    let notes = NativeNotes(core.clone());
    let catalog = notes.catalog().unwrap();
    assert_eq!(catalog.notes.len(), 2);
    for note in &catalog.notes {
        assert_eq!(note.tags, ["boats", "travel"]);
        let read = notes.read(&note.id, catalog.revision, Secret::new(), &|| true);
        if note.title == "Open" {
            assert!(read.unwrap().expose() == "Fictional tide table");
        } else {
            assert!(matches!(read, Err(Failure::Denied)));
        }
    }
    host.lock();
}
