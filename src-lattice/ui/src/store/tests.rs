use super::*;
use backend::{Fields, Password, Record, Source};
use latticeui::platform::App;
use latticeui::{
    layout::FixedAdvance,
    platform::{AccessAction, AccessRequest},
    view::Action,
};
use std::collections::VecDeque;
use std::sync::mpsc;
use std::time::Instant;

type Test = Runtime<Desktop, FixedAdvance>;

fn record(id: &str, revision: u64) -> Record {
    Record {
        id: id.into(),
        row: Row {
            fields: Fields {
                name: id.into(),
                ..Default::default()
            },
            has_password: true,
            favourite: false,
            revision,
        },
    }
}

fn snapshot(records: Vec<Record>) -> Snapshot {
    Snapshot {
        records,
        ..Snapshot::default()
    }
}

type Write = (String, u64, Option<String>);

struct Fixture {
    snapshots: VecDeque<Snapshot>,
    writes: mpsc::Sender<Write>,
    response: Option<Record>,
}

impl RecordVault for Fixture {
    fn save(
        &mut self,
        draft: Draft<String, String>,
        proof: Option<Secret>,
        live: &dyn Fn() -> bool,
    ) -> Result<Record, Failure> {
        assert!(live() && proof.is_none() && matches!(draft.password, Password::Unchanged));
        let (id, revision) = draft.target.unwrap();
        self.writes
            .send((id.clone(), revision, draft.fields.folder.clone()))
            .unwrap();
        if let Some(response) = self.response.take() {
            return Ok(response);
        }
        let mut saved = record(&id, revision + 1);
        saved.row.fields = draft.fields;
        Ok(saved)
    }
    fn refresh(&mut self) -> Result<Snapshot, Failure> {
        self.snapshots.pop_front().ok_or(Failure::Storage)
    }
    fn reopen(&mut self) -> Result<Snapshot, Failure> {
        Ok(self
            .snapshots
            .pop_front()
            .unwrap_or_else(|| snapshot(vec![record("Cloud", 1)])))
    }
    fn bulk_mutate(
        &mut self,
        _: backend::BulkMutation,
        _: &dyn Fn() -> bool,
    ) -> Result<Snapshot, Failure> {
        panic!("invalid selection reached the bulk writer")
    }
    fn search(&mut self, query: &str) -> Result<Vec<String>, Failure> {
        match query {
            "missing" | "Ash" => Ok(vec!["Unknown".into()]),
            "mixed" => Ok(vec!["Bay".into(), "Card".into(), "Ash".into()]),
            "duplicate" => Ok(vec!["Bay".into(), "Bay".into()]),
            _ => Ok(vec!["Bay".into()]),
        }
    }
    fn lock(&mut self) {}
}

fn click(rt: &mut Test, id: &str) {
    let n = input::node(rt, id).unwrap_or_else(|| panic!("missing {id}"));
    rt.apply(vec![Action::Click(n)]);
    rt.view_mut().update().unwrap();
}

fn editing(snapshots: VecDeque<Vec<Record>>) -> (Test, mpsc::Receiver<Write>) {
    open_editor(
        snapshot(vec![record("Ash", 1), record("Bay", 3)]),
        snapshots.into_iter().map(snapshot).collect(),
    )
}

fn open_editor(initial: Snapshot, snapshots: VecDeque<Snapshot>) -> (Test, mpsc::Receiver<Write>) {
    open_with_reply(initial, snapshots, None)
}

fn open_with_reply(
    initial: Snapshot,
    snapshots: VecDeque<Snapshot>,
    response: Option<Record>,
) -> (Test, mpsc::Receiver<Write>) {
    let (writes, rx) = mpsc::channel();
    let model = Desktop::with_records(
        false,
        initial,
        Fixture {
            snapshots,
            writes,
            response,
        },
    )
    .unwrap();
    let css = Stylesheet::parse(
        "button,input,textarea{display:block;width:120px;height:40px} .editor-fields{display:grid;overflow:auto;height:400px} .entry-list{height:400px;overflow:auto;display:grid}.entry-row{height:60px}.native-editor{position:fixed;inset:0}.editor-fields[hidden]{display:none}.editor-folders{width:180px;display:grid}",
    );
    let mut rt =
        Application::new(model).into_runtime(stylist(css, 1100., 800., false), FixedAdvance);
    rt.view_mut().update().unwrap();
    click(&mut rt, "account-1");
    click(&mut rt, "edit-login");
    let title = input::node(&rt, "login-title").unwrap();
    let target = rt.view().doc.handle(title).unwrap().generation();
    rt.accessibility("Fixture", true);
    dispatch(
        &mut rt,
        &Event::Access(AccessRequest {
            target,
            action: AccessAction::SetValue("Draft".into()),
        }),
    );
    (rt, rx)
}

fn settle(rt: &mut Test) {
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        rt.advance(Duration::ZERO);
        if !rt.program.saving()
            && rt.program.store.refreshing.is_none()
            && rt.program.store.reopening.is_none()
            && rt.program.store.searching.is_none()
        {
            rt.view_mut().update().unwrap();
            return;
        }
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn refresh(rt: &mut Test) {
    rt.sender().send(Msg::Refresh).unwrap();
    settle(rt);
}

#[test]
fn unified_recent_tracks_stable_records_across_refresh_and_removal() {
    let (mut rt, _) = editing(
        [
            vec![record("Bay", 3), record("Ash", 2)],
            vec![record("Bay", 3)],
            vec![record("Ash", 1), record("Bay", 3)],
        ]
        .into(),
    );
    rt.program.list.open(0);
    rt.program.list.open(1);
    refresh(&mut rt);
    assert_eq!(rt.program.list.recent_keys(), [1, 0]);
    assert_eq!(rt.program.recent_item(0).unwrap().title, "Ash");
    refresh(&mut rt);
    assert_eq!(rt.program.list.recent_keys(), [1]);
    refresh(&mut rt);
    assert_eq!(rt.program.entry_count(), 2);
    assert_eq!(rt.program.list.recent_keys(), [1]);
}

#[test]
fn reordered_records_keep_selection_search_and_save_on_the_original_id() {
    let (mut rt, writes) =
        editing([vec![record("Bay", 3), record("Cloud", 1), record("Ash", 2)]].into());
    refresh(&mut rt);
    assert_eq!(rt.program.entry_count(), 3);
    assert_eq!(rt.program.selected_title(), Some("Bay"));
    click(&mut rt, "save-login");
    settle(&mut rt);
    assert_eq!(writes.try_recv().unwrap(), ("Bay".into(), 3, None));
    assert!(!rt.program.editing());
    assert_eq!(rt.program.selected_title(), Some("Draft"));
    rt.sender().send(Msg::Search("draft".into())).unwrap();
    settle(&mut rt);
    assert_eq!(rt.program.store.matches, Some(vec![1]));
    assert_eq!(rt.program.shown_indices(), &[1]);
}

#[test]
fn changed_or_recreated_target_keeps_the_draft_and_never_writes() {
    for changed in [true, false] {
        let snapshot = if changed {
            vec![record("Bay", 4)]
        } else {
            vec![record("Cloud", 3)]
        };
        let (mut rt, writes) = editing([snapshot, vec![record("Bay", 3)]].into());
        refresh(&mut rt);
        assert!(rt.program.editor_error());
        if !changed {
            assert_eq!(rt.program.selected_index(), None);
            refresh(&mut rt);
            assert_eq!(rt.program.shown_indices(), &[3]);
        }
        click(&mut rt, "save-login");
        settle(&mut rt);
        assert!(rt.program.editing() && rt.program.editor_error());
        let title = input::node(&rt, "login-title").unwrap();
        assert_eq!(rt.view().field(title).unwrap().value(), "Draft");
        assert!(writes.try_recv().is_err());
    }
}

#[test]
fn bad_snapshots_are_atomic_and_retired_replies_cannot_restore_data() {
    let (mut rt, writes) = editing(
        [
            vec![record("Bay", 5), record("Bay", 6)],
            vec![record("Bay", 2)],
            vec![record(" ", 1)],
            vec![record("Ash", 1), record("Bay", 3)],
        ]
        .into(),
    );
    for _ in 0..3 {
        refresh(&mut rt);
        assert!(rt.program.store.notice.take().is_some());
        assert_eq!(rt.program.entry_count(), 2);
        assert!(rt.program.editor_error());
    }
    click(&mut rt, "refresh-vault");
    settle(&mut rt);
    assert!(writes.try_recv().is_err());
    click(&mut rt, "save-login");
    settle(&mut rt);
    assert_eq!(writes.try_recv().unwrap(), ("Bay".into(), 3, None));
    click(&mut rt, "edit-login");
    let ticket = rt.program.store.ticket();
    rt.program.store.refreshing = Some(ticket);
    rt.sender().send(Msg::Lock).unwrap();
    assert!(rt.advance(Duration::ZERO).session_reset);
    let stale = ResultData::Refreshed(Arc::new(Loaded::legacy(vec![Row {
        fields: Fields {
            name: "Old".into(),
            ..Default::default()
        },
        has_password: false,
        favourite: false,
        revision: 1,
    }])));
    rt.sender()
        .send(Msg::Finished(ReplyMessage(ticket, Ok(stale))))
        .unwrap();
    settle(&mut rt);
    assert_eq!(rt.program.entry_count(), 0);
    assert!(!rt.program.editing());
    assert!(rt.program.page.is_none());
}

#[test]
fn adapter_rejects_mismatched_results_and_revoked_writes() {
    let mut wrong_folder = record("Bay", 4);
    wrong_folder.row.fields.folder = Some("a".into());
    for response in [
        record("Ash", 4),
        record("Bay", 3),
        record("", 4),
        wrong_folder,
    ] {
        let (writes, rx) = mpsc::channel();
        let (mut indexed, _) = Indexed::new(
            catalog(&[("a", "One")]),
            Fixture {
                snapshots: VecDeque::new(),
                writes,
                response: Some(response),
            },
        )
        .unwrap();
        for query in ["missing", "duplicate"] {
            assert_eq!(indexed.search(query), Err(Failure::Conflict));
        }
        let draft = Draft {
            changes: Default::default(),
            target: Some((1, 3)),
            fields: Fields::default(),
            password: Password::Unchanged,
        };
        assert!(matches!(
            indexed.save(draft.clone(), None, &|| false),
            Err(Failure::Conflict)
        ));
        assert!(rx.try_recv().is_err());
        assert!(matches!(
            indexed.save(draft.clone(), None, &|| true),
            Err(Failure::Conflict)
        ));
        assert_eq!(rx.try_recv().unwrap(), ("Bay".into(), 3, None));
        assert_eq!(
            indexed
                .save(draft.clone(), None, &|| true)
                .unwrap()
                .revision,
            4
        );
        indexed.lock();
        assert!(matches!(
            indexed.save(draft, None, &|| true),
            Err(Failure::Conflict)
        ));
        assert_eq!(indexed.reopen().unwrap().rows.len(), 1);
        assert!(indexed.search("old").is_err());
    }
}

#[test]
fn a_conflicting_save_refreshes_once_and_a_failed_refresh_blocks_retry() {
    for available in [true, false] {
        let mut newer = record("Bay", 4);
        newer.row.fields.name = "Updated".into();
        let snapshots = available
            .then(|| snapshot(vec![newer]))
            .into_iter()
            .collect();
        let (mut rt, writes) = open_with_reply(
            snapshot(vec![record("Ash", 1), record("Bay", 3)]),
            snapshots,
            Some(record("Bay", 3)),
        );
        click(&mut rt, "save-login");
        settle(&mut rt);
        assert_eq!(writes.try_recv().unwrap(), ("Bay".into(), 3, None));
        assert_eq!(rt.program.store.refresh_required, !available);
        assert_eq!(
            rt.program.entry_title(1),
            Some(if available { "Updated" } else { "Bay" })
        );
        assert!(rt.program.editing() && rt.program.editor_error());
        let title = input::node(&rt, "login-title").unwrap();
        assert_eq!(rt.view().field(title).unwrap().value(), "Draft");
        if available {
            click(&mut rt, "save-login");
        } else {
            assert!(input::node(&rt, "save-login").is_none());
            click(&mut rt, "refresh-vault");
        }
        settle(&mut rt);
        assert!(writes.try_recv().is_err());
    }
}

#[test]
fn pending_refresh_blocks_save_and_coalesces_later_notifications() {
    let (mut rt, writes) = editing(
        [
            vec![record("Bay", 3)],
            vec![record("Bay", 4), record("Cloud", 1)],
        ]
        .into(),
    );
    for _ in 0..3 {
        rt.sender().send(Msg::Refresh).unwrap();
    }
    rt.advance(Duration::ZERO);
    click(&mut rt, "save-login");
    settle(&mut rt);
    assert_eq!(rt.program.entry_count(), 2);
    assert!(rt.program.editor_error());
    assert!(rt.program.store.notice.is_none());
    assert!(writes.try_recv().is_err());
}

fn filed(id: &str, folder: &str) -> Record {
    let mut entry = record(id, 3);
    entry.row.fields.folder = Some(folder.into());
    entry
}

fn catalog(folders: &[(&str, &str)]) -> Snapshot {
    Snapshot {
        folders: folders
            .iter()
            .map(|(id, name)| Folder {
                id: (*id).into(),
                name: (*name).into(),
            })
            .collect(),
        records: vec![record("Ash", 1), record("Bay", 3)],
    }
}

fn choose(rt: &mut Test, index: usize) {
    click(rt, "login-folder");
    click(rt, &format!("login-folder-option-{index}"));
}

fn folder_value(rt: &Test) -> &str {
    rt.view()
        .doc
        .element(input::node(rt, "login-folder").unwrap())
        .unwrap()
        .get_attr("aria-valuetext")
        .unwrap()
}

#[test]
fn rename_and_reorder_keep_the_destination_and_retire_old_options() {
    let (mut rt, writes) = open_editor(
        catalog(&[("a", "One"), ("b", "Two")]),
        [catalog(&[("b", "Renamed"), ("a", "Two")])].into(),
    );
    choose(&mut rt, 2);
    click(&mut rt, "login-folder");
    let option = input::node(&rt, "login-folder-option-1").unwrap();
    let previous = rt.view().doc.handle(option).unwrap();
    let target = previous.generation();
    rt.accessibility("Fixture", true);
    refresh(&mut rt);
    assert!(rt.view().doc.resolve(previous).is_none());
    assert_eq!(folder_value(&rt), "Renamed");
    assert_eq!(rt.view().focused(), input::node(&rt, "login-folder"));
    click(&mut rt, "login-folder");
    assert!(
        rt.view()
            .visible_bounds(input::node(&rt, "login-folder-list").unwrap())
            .is_some()
    );
    rt.accessibility("Fixture", true);
    dispatch(
        &mut rt,
        &Event::Access(AccessRequest {
            target,
            action: AccessAction::Click,
        }),
    );
    assert!(input::node(&rt, "login-folder-list").is_some());
    click(&mut rt, "login-folder-option-1");
    click(&mut rt, "save-login");
    settle(&mut rt);
    assert_eq!(
        writes.try_recv().unwrap(),
        ("Bay".into(), 3, Some("b".into()))
    );
    assert_eq!(rt.program.folder(1), Some("Renamed"));
    rt.sender().send(Msg::Lock).unwrap();
    rt.advance(Duration::ZERO);
    assert!(rt.program.store.folders.is_none());
    assert_eq!(rt.program.entry_count(), 0);
}

#[test]
fn replacing_a_folder_with_the_same_label_requires_an_explicit_choice() {
    for index in [0, 1] {
        let (mut rt, writes) = open_editor(
            catalog(&[("old", "School")]),
            [catalog(&[("new", "School")]), catalog(&[("old", "School")])].into(),
        );
        choose(&mut rt, 1);
        refresh(&mut rt);
        refresh(&mut rt);
        assert_eq!(folder_value(&rt), "Choose a folder");
        assert!(rt.program.editor_error());
        click(&mut rt, "save-login");
        settle(&mut rt);
        assert!(rt.program.editing() && writes.try_recv().is_err());
        choose(&mut rt, index);
        click(&mut rt, "save-login");
        settle(&mut rt);
        assert_eq!(
            writes.try_recv().unwrap().2,
            (index == 1).then(|| "old".into())
        );
    }
}

#[test]
fn inconsistent_snapshots_cannot_change_displayed_data_or_authorize_a_save() {
    let mut foreign = catalog(&[("a", "One")]);
    foreign.records[1] = filed("Bay", "absent");
    let mut changed = catalog(&[("a", "One")]);
    changed.records[1].row.fields.name = "Unversioned".into();
    let invalid = [
        foreign,
        changed,
        catalog(&[("a", "One"), ("a", "Two")]),
        catalog(&[("a", "One"), ("b", "one")]),
        catalog(&[("a", "X\u{202e}Y")]),
        catalog(&[(" ", "One")]),
        catalog(&[("a", " One")]),
        catalog(&[("a", "One\nTwo")]),
        catalog(&[("a", "NO FOLDER")]),
        catalog(&[("a", "All items")]),
        catalog(&[("a", "Favourites")]),
    ];
    let count = invalid.len();
    let (mut rt, writes) = open_editor(
        catalog(&[("a", "One")]),
        invalid
            .into_iter()
            .chain([catalog(&[("a", "One")])])
            .collect(),
    );
    choose(&mut rt, 1);
    refresh(&mut rt);
    for _ in 1..count {
        assert_eq!(rt.program.selected_title(), Some("Bay"));
        assert_eq!(folder_value(&rt), "One");
        assert!(input::node(&rt, "save-login").is_none());
        let attr = |id, name| {
            rt.view()
                .doc
                .element(input::node(&rt, id).unwrap())
                .unwrap()
                .get_attr(name)
        };
        assert_eq!(attr("login-title", "aria-invalid"), None);
        assert_eq!(attr("refresh-error", "role"), Some("alert"));
        assert_eq!(
            attr("refresh-vault", "aria-describedby"),
            Some("refresh-error")
        );
        click(&mut rt, "refresh-vault");
        settle(&mut rt);
        assert!(rt.program.editor_error() && writes.try_recv().is_err());
    }
    click(&mut rt, "refresh-vault");
    settle(&mut rt);
    assert!(input::node(&rt, "refresh-error").is_none());
    assert!(writes.try_recv().is_err());
    click(&mut rt, "save-login");
    settle(&mut rt);
    assert_eq!(writes.try_recv().unwrap().2, Some("a".into()));
}

#[test]
fn removal_during_confirmation_retires_the_proof_before_retry() {
    let (mut rt, writes) = open_editor(catalog(&[("a", "One")]), [catalog(&[("b", "One")])].into());
    choose(&mut rt, 1);
    let enter = |rt: &mut Test, id: &str| {
        let target = input::node(rt, id).unwrap();
        rt.apply(vec![Action::Input {
            target,
            value: Secret::from("fictional".to_owned()),
        }]);
        rt.view_mut().update().unwrap();
    };
    enter(&mut rt, "login-password");
    click(&mut rt, "save-login");
    enter(&mut rt, "confirm-password");
    let previous = rt
        .view()
        .doc
        .handle(input::node(&rt, "confirm-save").unwrap())
        .unwrap();
    refresh(&mut rt);
    assert!(rt.program.editor_error());
    assert!(rt.view().doc.resolve(previous).is_none());
    assert!(input::node(&rt, "confirm-password").is_none());
    choose(&mut rt, 1);
    click(&mut rt, "save-login");
    let field = input::node(&rt, "confirm-password").unwrap();
    assert!(rt.view().field(field).unwrap().value().is_empty());
    click(&mut rt, "confirm-save");
    assert!(rt.program.editor_error() && writes.try_recv().is_err());
}

#[test]
fn malformed_startup_and_reopen_cannot_install_a_partial_catalog() {
    let bad = || catalog(&[("a", "One"), ("a", "Other")]);
    let fixture = || Fixture {
        snapshots: [bad()].into(),
        writes: mpsc::channel().0,
        response: None,
    };
    assert!(matches!(
        Desktop::with_records(false, bad(), fixture()),
        Err(Failure::Conflict)
    ));
    let (mut indexed, _) = Indexed::new(catalog(&[("a", "One")]), fixture()).unwrap();
    indexed.lock();
    assert!(matches!(indexed.reopen(), Err(Failure::Conflict)));
    assert!(indexed.search("old").is_err());
}

#[test]
fn the_filter_follows_a_renamed_folder_and_forgets_a_removed_one() {
    let by_name = |name: &str| {
        let mut data = catalog(&[("a", name), ("b", "Two")]);
        data.records[1] = filed("Bay", "a");
        data
    };
    let (mut rt, _) = open_editor(
        by_name("One"),
        [by_name("Studio"), snapshot(vec![record("Ash", 1)])].into(),
    );
    click(&mut rt, "cancel-login");
    click(&mut rt, "discard");
    click(&mut rt, "filter");
    click(&mut rt, "filter-2");
    assert_eq!(rt.program.shown_indices(), &[1]);
    refresh(&mut rt);
    assert_eq!(rt.program.list.collection.label(), "Studio");
    assert_eq!(rt.program.shown_indices(), &[1]);
    refresh(&mut rt);
    assert_eq!(rt.program.list.collection, Collection::All);
    assert_eq!(rt.program.shown_indices(), &[0]);
}

#[test]
fn attached_login_disables_every_detail_copy_action() {
    let (mut rt, _writes) = editing(VecDeque::new());
    click(&mut rt, "cancel-login");
    click(&mut rt, "discard");
    for id in ["copy-username", "copy-password", "copy-website"] {
        let node = input::node(&rt, id).unwrap();
        assert!(
            rt.view()
                .doc
                .element(node)
                .unwrap()
                .get_attr("disabled")
                .is_some()
        );
        rt.apply(vec![latticeui::view::Action::Click(node)]);
        assert!(rt.clipboard().is_empty());
    }
}

#[test]
fn attached_editor_refuses_clipboard_export_but_keeps_paste() {
    use latticeui::platform::{ClipboardRequest, Modifiers};
    let (mut rt, _writes) = editing(VecDeque::new());
    let title = input::node(&rt, "login-title").unwrap();
    rt.view_mut().focus(Some(title), true);
    let ctrl = |c| KeyEvent {
        key: Key::Char(c),
        pressed: true,
        repeat: false,
        text: None,
        modifiers: Modifiers {
            ctrl: true,
            ..Default::default()
        },
    };
    rt.event(&Event::Key(ctrl('a')));
    assert_eq!(rt.view().field(title).unwrap().selection(), (0, 5));
    rt.event(&Event::Key(ctrl('c')));
    rt.event(&Event::Key(ctrl('x')));
    rt.cut_selection(&ctrl('x'), &mut |_| panic!("vault export"));
    rt.context().copy_text("fictional");
    rt.advance(Duration::ZERO);
    assert!(rt.clipboard().is_empty());
    assert_eq!(rt.view().field(title).unwrap().value(), "Draft");
    rt.event(&Event::Key(ctrl('v')));
    assert_eq!(rt.clipboard(), vec![ClipboardRequest::Paste]);
    dispatch(&mut rt, &Event::Pasted("New".into()));
    rt.view_mut().update().unwrap();
    assert_eq!(rt.view().field(title).unwrap().value(), "New");
}

mod unlock;

#[test]
fn vault_design_pending_search_does_not_report_a_missing_item() {
    let mut model = Desktop::overview(false, true, 0);
    model.list.query = "fictional".into();
    model.store.searching = Some(1);
    model.store.matches = Some(Vec::new());
    let mut rt = Application::new(model).into_runtime(
        stylist(Stylesheet::parse(""), 1100., 800., false),
        FixedAdvance,
    );
    rt.view_mut().update().unwrap();
    let doc = &rt.view().doc;
    let labels: Vec<_> = doc
        .descendants(doc.root())
        .into_iter()
        .filter_map(|n| doc.text(n))
        .collect();
    assert!(labels.contains(&"Searching…"));
    assert!(!labels.contains(&"No matching items"));
    assert!(!labels.contains(&"0 items"));
    assert!(input::node(&rt, "reset-results").is_none());
}

#[test]
fn ranked_search_discards_replaced_failed_and_locked_results() {
    let (mut rt, _) = editing(VecDeque::new());
    click(&mut rt, "cancel-login");
    click(&mut rt, "discard");
    let stale = rt.program.store.ticket();
    rt.program.store.searching = Some(stale);
    rt.sender().send(Msg::Search("Bay".into())).unwrap();
    rt.sender()
        .send(Msg::Finished(ReplyMessage(
            stale,
            Ok(ResultData::Matches(vec![0])),
        )))
        .unwrap();
    settle(&mut rt);
    assert_eq!(rt.program.shown_indices(), &[1]);
    let send_reply = |rt: &mut Test, id, result| {
        rt.sender()
            .send(Msg::Finished(ReplyMessage(id, result)))
            .unwrap();
        rt.advance(Duration::ZERO);
    };
    send_reply(&mut rt, stale, Ok(ResultData::Matches(vec![0])));
    assert_eq!(rt.program.shown_indices(), &[1]);
    rt.sender().send(Msg::Search("Ash".into())).unwrap();
    settle(&mut rt);
    assert!(rt.program.shown_indices().is_empty());
    assert!(rt.program.store.notice.is_some());
    rt.sender().send(Msg::Search("Bay".into())).unwrap();
    settle(&mut rt);
    assert_eq!(rt.program.shown_indices(), &[1]);
    let last = rt.program.store.ticket();
    rt.program.store.searching = Some(last);
    rt.sender().send(Msg::Lock).unwrap();
    assert!(rt.advance(Duration::ZERO).session_reset);
    send_reply(&mut rt, last, Ok(ResultData::Matches(vec![1])));
    assert!(rt.program.shown_indices().is_empty() && rt.program.store.matches.is_none());
}

#[test]
fn ranked_search_validates_mixed_ids_before_any_write() {
    struct Notes(&'static str, u64);
    impl backend::SecureNotes for Notes {
        fn catalog(&self) -> Result<backend::NoteCatalog, Failure> {
            let note = backend::NoteSummary {
                payload: backend::ItemPayload::SecureNote {
                    locked: true,
                    body: String::new(),
                },
                id: self.0.into(),
                title: "Bay".into(),
                tags: vec!["One, two".into()],
                folder: None,
                favourite: false,
            };
            Ok(backend::NoteCatalog {
                revision: self.1,
                notes: vec![note],
                unsupported: vec!["Card".into()],
            })
        }
        fn read(
            &self,
            _: &str,
            _: u64,
            proof: Secret,
            _: &dyn Fn() -> bool,
        ) -> Result<Secret, Failure> {
            assert!(proof.is_empty());
            Err(Failure::Denied)
        }
        fn rename(
            &self,
            _: &str,
            _: u64,
            _: backend::NoteDetails,
            _: &dyn Fn() -> bool,
        ) -> Result<(), Failure> {
            panic!("invalid request reached the note writer")
        }
    }
    let fixture = |notes| {
        Indexed::locked(
            Fixture {
                snapshots: [snapshot(vec![record("Ash", 3)])].into(),
                writes: mpsc::channel().0,
                response: None,
            },
            Some(Box::new(notes)),
        )
    };
    for malformed in [
        Notes("Ash", 3),
        Notes("Card", 3),
        Notes("", 3),
        Notes("Bay", 2),
    ] {
        assert!(matches!(
            fixture(malformed).refresh(),
            Err(Failure::Conflict)
        ));
    }
    let mut indexed = fixture(Notes("Bay", 3));
    let loaded = indexed.refresh().unwrap();
    assert_eq!(loaded.notes[&1].0, ["One, two"]);
    assert_eq!(indexed.search("mixed"), Ok(vec![1, 0]));
    assert_eq!(indexed.search("missing"), Err(Failure::Conflict));
    for (field, kind, proof) in [
        (
            SecretField::Password,
            ReleaseKind::Reveal,
            Some(Secret::from("invalid")),
        ),
        (
            SecretField::SecureNoteBody,
            ReleaseKind::Copy,
            Some(Secret::from("invalid")),
        ),
        (
            SecretField::SecureNoteBody,
            ReleaseKind::AutoType,
            Some(Secret::from("invalid")),
        ),
        (SecretField::SecureNoteBody, ReleaseKind::Reveal, None),
    ] {
        assert!(matches!(
            indexed.release_secret(1, field, kind, proof, &|| true),
            Err(Failure::Denied)
        ));
    }
    for (key, rev) in [(0, 3), (1, 2), (2, 3)] {
        assert!(matches!(
            indexed.replace_note(key, rev, Secret::new(), Secret::new(), &|| true),
            Err(Failure::Conflict)
        ));
        assert!(matches!(
            indexed.rename_note(key, rev, "Wrong".into(), &|| true),
            Err(Failure::Conflict)
        ));
    }
    assert!(matches!(
        indexed.save(
            Draft {
                changes: Default::default(),
                target: Some((1, 3)),
                fields: Fields::default(),
                password: Password::Unchanged
            },
            None,
            &|| true
        ),
        Err(Failure::Conflict)
    ));
    assert!(matches!(
        indexed.bulk_mutate(BulkRequest::Delete { keys: vec![0, 1] }, &|| true),
        Err(Failure::Unsupported)
    ));
}

#[test]
fn ranked_search_keeps_only_the_latest_query_while_the_host_is_busy() {
    struct SlowSearch {
        requests: mpsc::Sender<String>,
        resume: mpsc::Receiver<()>,
    }

    impl RecordVault for SlowSearch {
        fn save(
            &mut self,
            _: Draft<String, String>,
            _: Option<Secret>,
            _: &dyn Fn() -> bool,
        ) -> Result<Record, Failure> {
            unreachable!()
        }
        fn refresh(&mut self) -> Result<Snapshot, Failure> {
            unreachable!()
        }
        fn search(&mut self, query: &str) -> Result<Vec<String>, Failure> {
            self.requests.send(query.to_owned()).unwrap();
            if query == "H" {
                self.resume.recv_timeout(Duration::from_secs(5)).unwrap();
                return Ok(vec!["Hill".into()]);
            }
            Ok(vec!["Harbor".into()])
        }
        fn lock(&mut self) {}
    }

    const QUERY: &str = "Harbor Logistics GmbH";
    for action in [None, Some(Msg::ClearSearch), Some(Msg::Lock)] {
        let (resume, wait) = mpsc::channel();
        let (requests, received) = mpsc::channel();
        let model = Desktop::with_records(
            false,
            snapshot(vec![record("Hill", 1), record("Harbor", 1)]),
            SlowSearch {
                requests,
                resume: wait,
            },
        )
        .unwrap();
        let mut rt = Application::new(model).into_runtime(
            stylist(Stylesheet::parse(""), 1100., 800., false),
            FixedAdvance,
        );
        rt.view_mut().update().unwrap();
        for end in 1..=QUERY.len() {
            let target = input::node(&rt, SEARCH_ID).unwrap();
            rt.apply(vec![Action::Input {
                target,
                value: Secret::from(QUERY[..end].to_owned()),
            }]);
            rt.view_mut().update().unwrap();
            if end == 1 {
                assert_eq!(received.recv_timeout(Duration::from_secs(5)).unwrap(), "H");
            }
        }
        let clear = matches!(action, Some(Msg::ClearSearch));
        let lock = matches!(action, Some(Msg::Lock));
        if let Some(action) = action {
            rt.sender().send(action).unwrap();
            rt.advance(Duration::ZERO);
        }
        if clear {
            assert_eq!(rt.program.shown_count(), 2);
            assert!(!rt.program.store.searching());
        }
        resume.send(()).unwrap();
        settle(&mut rt);
        if lock {
            assert!(rt.program.page().is_none() && rt.program.store.matches.is_none());
        } else if clear {
            assert_eq!(rt.program.shown_count(), 2);
            assert!(rt.program.store.matches.is_none());
        } else {
            assert_eq!(rt.program.query(), QUERY);
            assert_eq!(rt.program.shown_indices(), &[1]);
            assert_eq!(received.try_recv().unwrap(), QUERY);
        }
        assert!(rt.program.store.notice.is_none());
        drop(rt);
        assert!(received.try_recv().is_err());
    }
}

#[test]
fn attached_note_without_release_has_no_enabled_show_action() {
    let (mut rt, _) = editing(VecDeque::new());
    click(&mut rt, "cancel-login");
    click(&mut rt, "discard");
    let item = Rc::make_mut(&mut Rc::make_mut(&mut rt.program.logins)[0]);
    item.kind = backend::RecordKind::SecureNote;
    item.payload = backend::ItemPayload::SecureNote {
        locked: true,
        body: String::new(),
    };
    click(&mut rt, "account-0");
    let show = input::node(&rt, "show-note").unwrap();
    assert!(
        rt.view()
            .doc
            .element(show)
            .unwrap()
            .get_attr("disabled")
            .is_some()
    );
}

#[test]
fn attached_refresh_denial_after_note_commit_is_not_a_bad_password() {
    struct Notes(std::sync::atomic::AtomicBool);
    impl backend::SecureNotes for Notes {
        fn catalog(&self) -> Result<backend::NoteCatalog, Failure> {
            if self.0.load(std::sync::atomic::Ordering::SeqCst) {
                return Err(Failure::Denied);
            }
            Ok(backend::NoteCatalog {
                revision: 3,
                notes: vec![backend::NoteSummary {
                    payload: backend::ItemPayload::SecureNote {
                        locked: true,
                        body: String::new(),
                    },
                    id: "note".into(),
                    title: "Packing".into(),
                    tags: vec![],
                    folder: None,
                    favourite: false,
                }],
                unsupported: vec![],
            })
        }
        fn rename(
            &self,
            _: &str,
            _: u64,
            _: backend::NoteDetails,
            _: &dyn Fn() -> bool,
        ) -> Result<(), Failure> {
            unreachable!()
        }
        fn replace(
            &self,
            _: &str,
            _: u64,
            _: Secret,
            proof: Secret,
            _: &dyn Fn() -> bool,
        ) -> Result<(), Failure> {
            if proof.is_empty() {
                return Err(Failure::Denied);
            }
            self.0.store(true, std::sync::atomic::Ordering::SeqCst);
            Ok(())
        }
    }
    let mut indexed = Indexed::locked(
        Fixture {
            snapshots: [3, 4].map(|rev| snapshot(vec![record("Ash", rev)])).into(),
            writes: mpsc::channel().0,
            response: None,
        },
        Some(Box::new(Notes(false.into()))),
    );
    indexed.refresh().unwrap();
    let mut save = |proof| indexed.replace_note(1, 3, "fictional".into(), proof, &|| true);
    assert!(matches!(save(Secret::new()), Err(Failure::Denied)));
    assert!(matches!(save("fictional".into()), Err(Failure::Storage)));
}

#[test]
fn attached_kit_copy_requires_a_current_kit_and_host_permission() {
    let mut model = Desktop::locked_records(
        false,
        Fixture {
            snapshots: VecDeque::new(),
            writes: mpsc::channel().0,
            response: None,
        },
    );
    model.workflows.setup.stage = workflows::SetupStage::RecoveryKit;
    model.workflows.setup.recovery_kit = "fictional".into();
    model.store.worker.as_mut().unwrap().sign_in = true;
    assert!(!model.can_copy_setup_kit());
    model
        .store
        .worker
        .as_mut()
        .unwrap()
        .capabilities
        .secret_release = true;
    assert!(model.can_copy_setup_kit());
    model.store.worker.as_mut().unwrap().sign_in = false;
    assert!(!model.can_copy_setup_kit());
    model.store.worker.as_mut().unwrap().sign_in = true;
    model.workflows.setup.stage = workflows::SetupStage::RecoveryInterrupted;
    assert!(!model.can_copy_setup_kit());
    model.workflows.setup.stage = workflows::SetupStage::RecoveryKit;
    model.workflows.setup.recovery_kit.wipe();
    assert!(!model.can_copy_setup_kit());
}

#[test]
fn a_login_with_a_hidden_key_says_why_it_was_not_typed() {
    let (mut rt, _) = editing(VecDeque::new());
    click(&mut rt, "cancel-login");
    click(&mut rt, "discard");
    let key = rt.program.list.selected.unwrap();
    for (failure, expected) in [
        (Failure::Unsupported, "hidden key press, such as Enter"),
        (Failure::Conflict, "Check the target window"),
    ] {
        let ticket = rt.program.store.ticket();
        let (field, kind) = (SecretField::Password, ReleaseKind::AutoType);
        rt.program.store.releasing = Some((ticket, key, field, kind, true));
        rt.sender()
            .send(Msg::Finished(ReplyMessage(ticket, Err(failure))))
            .unwrap();
        rt.advance(Duration::ZERO);
        let notice = rt.program.store.notice.take().unwrap();
        assert!(notice.contains(expected), "{notice}");
        assert!(!rt.program.workflows.presence.active());
    }
}
