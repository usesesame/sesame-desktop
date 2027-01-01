use super::*;

fn vault(presence: bool) -> (TestRt, Arc<Mutex<CapableVaultState>>) {
    let (vault, snap, state) = CapableVault::new();
    state.lock().unwrap().require_presence = presence;
    let model = Desktop::with_records(false, snap, vault).unwrap();
    (make_runtime(model), state)
}

fn shifted(rt: &mut TestRt, key: char) {
    crate::dispatch(
        rt,
        &Event::Key(KeyEvent {
            key: Key::Char(key),
            pressed: true,
            repeat: false,
            text: None,
            modifiers: Modifiers {
                ctrl: true,
                shift: true,
                ..Default::default()
            },
        }),
    );
    rt.view_mut().update().unwrap();
}

fn copied(rt: &mut TestRt) -> Option<String> {
    pump_worker(rt);
    let requests = rt.clipboard();
    let [ClipboardRequest::Copy { text, .. }] = requests.as_slice() else {
        return None;
    };
    Some(text.expose().to_owned())
}

#[test]
fn copy_shortcuts_use_the_open_item_and_leave_text_fields_alone() {
    let (mut rt, _) = vault(false);
    click(&mut rt, "account-0");
    vault_chord(&mut rt, 'c');
    assert_eq!(
        copied(&mut rt).as_deref(),
        Some("fictional-harbor-secret-99")
    );
    shifted(&mut rt, 'c');
    assert_eq!(copied(&mut rt).as_deref(), Some("alex@harbor.test"));
    vault_chord(&mut rt, 'e');
    assert!(rt.program.editing());
    let title = input::node(&rt, "login-title").unwrap();
    rt.view_mut().focus(Some(title), true);
    vault_chord(&mut rt, 'c');
    assert_ne!(
        copied(&mut rt).as_deref(),
        Some("fictional-harbor-secret-99")
    );
}

#[test]
fn a_list_copy_stays_in_the_list_until_the_password_is_needed() {
    for presence in [false, true] {
        let (mut rt, _) = vault(presence);
        assert!(!rt.program.list.detail);
        let row = input::node(&rt, "account-1").unwrap();
        rt.view_mut().focus(Some(row), true);
        vault_chord(&mut rt, 'c');
        let copy = copied(&mut rt);
        assert_eq!(rt.program.list.detail, presence);
        if presence {
            assert!(copy.is_none());
            assert_eq!(rt.program.list.selected, Some(1));
            assert!(input::node(&rt, "presence-proof").is_some());
        } else {
            assert_eq!(copy.as_deref(), Some("fictional-studio-secret-88"));
        }
    }
}

fn slow_copy(open: &str, row: &str) -> (TestRt, mpsc::Sender<()>) {
    let (mut rt, state) = vault(false);
    let (started_tx, started) = mpsc::channel();
    let (resume, resume_rx) = mpsc::channel();
    state.lock().unwrap().pause_release = Some((started_tx, resume_rx));
    click(&mut rt, open);
    if open != row {
        click(&mut rt, "back");
    }
    let row = input::node(&rt, row).unwrap();
    rt.view_mut().focus(Some(row), true);
    vault_chord(&mut rt, 'c');
    started.recv_timeout(Duration::from_secs(5)).unwrap();
    (rt, resume)
}

#[test]
fn a_password_still_on_its_way_never_replaces_a_newer_copy() {
    for (row, again, notes_arrive_first) in [
        ("account-0", false, false),
        ("account-0", false, true),
        ("account-0", true, false),
        ("account-0", true, true),
        ("account-1", false, false),
        ("account-1", false, true),
    ] {
        let (mut rt, resume) = slow_copy("account-0", row);
        if again {
            vault_chord(&mut rt, 'c');
        }
        click(&mut rt, "account-0");
        click(&mut rt, "copy-notes");
        if notes_arrive_first {
            assert_eq!(copied(&mut rt).as_deref(), Some("Primary console"));
            finish_copy(&mut rt);
            resume.send(()).unwrap();
            assert_eq!(copied(&mut rt), None);
        } else {
            resume.send(()).unwrap();
            assert_eq!(copied(&mut rt).as_deref(), Some("Primary console"));
            finish_copy(&mut rt);
        }
        assert_eq!(confirming(&rt), ["Copy notes"]);

        click(&mut rt, "copy-password");
        assert_eq!(
            copied(&mut rt).as_deref(),
            Some("fictional-harbor-secret-99")
        );
    }
}

#[test]
fn a_password_still_on_its_way_is_dropped_once_the_person_moves_on() {
    for (row, step) in [
        ("account-1", "account-0"),
        ("account-0", "item-more"),
        ("account-0", "another app"),
        ("account-1", "another app"),
    ] {
        let (mut rt, resume) = slow_copy("account-0", row);
        if step == "another app" {
            let away = crate::approval::Event::Focus(false);
            rt.sender().send(Msg::Live(away)).unwrap();
            rt.advance(Duration::ZERO);
        } else {
            click(&mut rt, step);
        }
        resume.send(()).unwrap();
        assert_eq!(copied(&mut rt), None, "{row} then {step}");
        assert!(rt.program.copy.result(true).is_none());
    }
}

#[test]
fn a_password_still_on_its_way_arrives_when_nothing_else_happens() {
    for (row, password) in [
        ("account-0", "fictional-harbor-secret-99"),
        ("account-1", "fictional-studio-secret-88"),
    ] {
        let (mut rt, resume) = slow_copy("account-0", row);
        resume.send(()).unwrap();
        assert_eq!(copied(&mut rt).as_deref(), Some(password));
    }
}

#[test]
fn copying_something_else_still_shows_a_password_on_its_way() {
    let (mut rt, state) = vault(false);
    let (started_tx, started) = mpsc::channel();
    let (resume, resume_rx) = mpsc::channel();
    state.lock().unwrap().pause_release = Some((started_tx, resume_rx));
    click(&mut rt, "account-0");
    click(&mut rt, "reveal-password");
    started.recv_timeout(Duration::from_secs(5)).unwrap();
    click(&mut rt, "copy-notes");
    resume.send(()).unwrap();
    pump_worker(&mut rt);
    assert!(rt.program.has_revealed_secret());
}

#[test]
fn the_delete_question_blocks_other_actions_and_goes_away_on_lock() {
    let (mut rt, state) = vault(false);
    click(&mut rt, "account-0");
    click(&mut rt, "item-more");
    click(&mut rt, "account-delete");
    assert!(input::node(&rt, "delete-confirm").is_some());
    vault_chord(&mut rt, 'c');
    assert!(copied(&mut rt).is_none());
    rt.sender().send(Msg::BeginEdit(Some(0))).unwrap();
    rt.advance(Duration::ZERO);
    assert!(!rt.program.editing());
    rt.sender().send(Msg::Lock).unwrap();
    rt.advance(Duration::ZERO);
    rt.view_mut().update().unwrap();
    assert!(rt.program.items.deleting.is_none());
    assert_eq!(state.lock().unwrap().records.len(), 2);
}

#[test]
fn an_expired_undo_only_clears_its_own_offer() {
    let (mut rt, _) = vault(false);
    click(&mut rt, "account-0");
    click(&mut rt, "item-more");
    click(&mut rt, "account-delete");
    click(&mut rt, "delete-confirm");
    pump_worker(&mut rt);
    assert_eq!(rt.program.shown_count(), 1);
    rt.sender()
        .send(Msg::Item(ItemMsg::DropUndo(u64::MAX)))
        .unwrap();
    rt.advance(Duration::from_secs(13));
    rt.view_mut().update().unwrap();
    assert!(input::node(&rt, "undo-delete").is_none());
}

#[test]
fn choosing_a_tag_narrows_the_list() {
    let (mut rt, _) = vault(false);
    assert_eq!(rt.program.shown_count(), 2);
    click(&mut rt, "account-0");
    click(&mut rt, "tag-0");
    assert_eq!(rt.program.shown_count(), 1);
    assert_eq!(rt.program.entry_title(0), Some("Harbor"));
}

#[test]
fn deleting_a_folder_says_where_its_items_go_and_waits_for_a_second_press() {
    let (mut rt, state) = vault(false);
    let folder = rt
        .program
        .logins
        .iter()
        .find_map(|row| match &row.folder {
            Some(Destination::Stored(folder)) => Some(folder.clone()),
            _ => None,
        })
        .unwrap();
    rt.program.list.collection = Collection::Stored(folder);
    rt.program.workflows.folder_panel_open = true;
    rt.program.refresh_shown();
    rt.sender().send(Msg::Dismiss).unwrap();
    rt.advance(Duration::ZERO);
    click(&mut rt, "delete-folder");
    assert!(screen_text(
        &rt,
        "Delete this folder? Its item moves to Unfiled."
    ));
    click(&mut rt, "keep-folder");
    pump_worker(&mut rt);
    assert_eq!(state.lock().unwrap().folders.len(), 2);
    click(&mut rt, "delete-folder");
    click(&mut rt, "confirm-delete-folder");
    pump_worker(&mut rt);
    assert_eq!(state.lock().unwrap().folders.len(), 1);
    assert_eq!(state.lock().unwrap().records.len(), 2);
}

#[test]
fn the_filter_menu_lists_every_tag_once_and_the_items_without_a_folder() {
    let (mut rt, _) = vault(false);
    let rows = Rc::make_mut(&mut rt.program.logins);
    Rc::make_mut(&mut rows[0]).tags = vec!["Boats".into(), "archive".into()];
    Rc::make_mut(&mut rows[1]).tags = vec!["boats".into()];
    Rc::make_mut(&mut rows[1]).folder = None;
    rt.program.refresh_shown();
    let places = rt.program.collections();
    let tags: Vec<_> = places
        .iter()
        .filter(|place| matches!(place, Collection::Tag(_)))
        .map(Collection::label)
        .collect();
    assert_eq!(tags, ["archive", "Boats"]);
    let at = |wanted: &str| {
        let found = places.iter().position(|place| place.label() == wanted);
        format!("filter-{}", found.unwrap())
    };
    for (place, shown) in [
        ("Boats", vec![0, 1]),
        ("archive", vec![0]),
        ("Unfiled", vec![1]),
    ] {
        click(&mut rt, "filter");
        let entry = input::node(&rt, &at(place)).unwrap();
        let doc = &rt.view().doc;
        let words: String = doc
            .descendants(entry)
            .into_iter()
            .filter_map(|node| doc.text(node))
            .collect();
        assert_eq!(words, format!("{place}{}", shown.len()));
        click(&mut rt, &at(place));
        assert_eq!(rt.program.shown_indices(), shown, "{place}");
    }
}

#[test]
fn the_lock_shortcut_works_over_every_dialog() {
    let request = |rt: &mut TestRt, display| {
        let (mut offer, answer) = super::shown::offer(1);
        offer.display = display;
        let show = crate::approval::Event::Show(Arc::new(offer));
        rt.sender().send(Msg::Live(show)).unwrap();
        super::typing::refresh_view(rt);
        answer
    };
    let locks = |mut rt: TestRt, dialog: &str| {
        assert!(input::node(&rt, dialog).is_some(), "{dialog}");
        vault_chord(&mut rt, 'l');
        assert!(rt.program.page.is_none(), "{dialog}");
        assert!(input::node(&rt, dialog).is_none(), "{dialog}");
    };
    let code = crate::approval::Display::Code("fictional-pairing-code".into());
    for display in [None, Some(code)] {
        let (mut rt, _) = vault(false);
        let answer = request(&mut rt, display);
        locks(rt, "live-decline");
        assert!(matches!(
            answer.try_recv(),
            Ok(crate::approval::Reply::Unavailable)
        ));
    }
    for (steps, dialog) in [
        (
            &["account-0", "item-more", "account-delete"][..],
            "delete-confirm",
        ),
        (&["account-0", "edit-login"], "editor-heading"),
    ] {
        let (mut rt, _) = vault(false);
        for step in steps {
            click(&mut rt, step);
        }
        locks(rt, dialog);
    }
    let (mut rt, _) = vault(false);
    let focus = crate::approval::Event::Focus(true);
    rt.sender().send(Msg::Live(focus)).unwrap();
    rt.sender().send(Msg::OpenQuick).unwrap();
    super::typing::refresh_view(&mut rt);
    locks(rt, "quick-search");
    for (steps, dialog) in [
        (&["change-master-password"][..], "key-current"),
        (&["nav-vault", "add-item", "add-secure-note"], "typed-title"),
    ] {
        let (mut rt, _) = super::vault_key::security();
        for step in steps {
            click(&mut rt, step);
        }
        locks(rt, dialog);
    }
    let (mut rt, _) = super::vault_key::security();
    click(&mut rt, "request-kit");
    type_into(&mut rt, "key-current", "fictional");
    click(&mut rt, "key-submit");
    locks(rt, "key-submit");
    let (rt, _, _) = super::sync::opened(crate::backend::DesktopServices {
        rollback: Some((4, 24)),
        ..Default::default()
    });
    locks(rt, "older-keep");
}

#[test]
fn the_lock_shortcut_leaves_a_replacement_recovery_kit_on_screen() {
    let (mut rt, _) = vault(false);
    let (mut offer, answer) = super::shown::offer(1);
    offer.display = Some(crate::approval::Display::Kit("FICTIONAL-KIT".into()));
    let show = crate::approval::Event::Show(Arc::new(offer));
    rt.sender().send(Msg::Live(show)).unwrap();
    super::typing::refresh_view(&mut rt);
    vault_chord(&mut rt, 'l');
    assert!(rt.program.page.is_some() && input::node(&rt, "live-code").is_some());
    assert!(answer.try_recv().is_err());
    click(&mut rt, "live-decline");
    assert!(matches!(
        answer.try_recv(),
        Ok(crate::approval::Reply::Declined)
    ));
}
