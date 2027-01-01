use super::*;
use crate::backend::{
    BulkMutation, Draft, Failure, Fields, Folder, FolderOp, Record, RecordVault, ReleaseKind, Row,
    SecretField, Snapshot, VaultCapabilities,
};
use latticeui::platform::session::{HostSession, HostState, Monitor};
use latticeui::platform::{
    AccessAction, AccessRequest, App, Button, ClipboardRequest, Event, Key, KeyEvent, Modifiers,
};
use latticeui::view::Action;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

type TestRt = Runtime<Desktop, latticeui::layout::FixedAdvance>;

pub(crate) fn make_runtime(model: Desktop) -> TestRt {
    let mut rt = Application::new(model).into_runtime(
        stylist(Stylesheet::parse(""), 1120., 760., false),
        latticeui::layout::FixedAdvance,
    );
    rt.view_mut().update().unwrap();
    rt
}

fn make_monitored_runtime(model: Desktop) -> (TestRt, HostSession) {
    let (monitor, host) = Monitor::from_host(HostState::Active);
    let mut rt = Application::new(model).watch_session(monitor).into_runtime(
        stylist(Stylesheet::parse(""), 1120., 760., false),
        latticeui::layout::FixedAdvance,
    );
    rt.view_mut().update().unwrap();
    (rt, host)
}

pub(crate) fn click<M: TextMeasure>(rt: &mut Runtime<Desktop, M>, id: &str) {
    rt.view_mut().update().unwrap();
    let node = input::node(rt, id).unwrap_or_else(|| panic!("missing node id `{id}`"));
    rt.apply(vec![Action::Click(node)]);
    rt.view_mut().update().unwrap();
}

fn type_into<M: TextMeasure>(rt: &mut Runtime<Desktop, M>, id: &str, text: &str) {
    rt.view_mut().update().unwrap();
    let node = input::node(rt, id).unwrap_or_else(|| panic!("missing node id `{id}`"));
    rt.view_mut().focus(Some(node), true);
    let mut value = Secret::with_capacity(text.len());
    value.push_str(text);
    rt.apply(vec![Action::Input {
        target: node,
        value,
    }]);
    rt.view_mut().update().unwrap();
}

fn type_secret<M: TextMeasure>(rt: &mut Runtime<Desktop, M>, id: &str, value: &str) {
    type_into(rt, id, value);
}

fn pump_worker<M: TextMeasure>(rt: &mut Runtime<Desktop, M>) {
    for _ in 0..40 {
        std::thread::sleep(Duration::from_millis(5));
        rt.advance(Duration::ZERO);
        rt.view_mut().update().unwrap();
    }
}

fn send_key(rt: &mut TestRt, key: Key) {
    rt.event(&Event::Key(KeyEvent {
        key,
        pressed: true,
        repeat: false,
        text: None,
        modifiers: Modifiers::default(),
    }));
    rt.view_mut().update().unwrap();
}

struct CapableVaultState {
    folders: Vec<Folder>,
    records: Vec<Record>,
    secrets: HashMap<String, String>,
    next_id: usize,
    require_presence: bool,
    locked: Option<mpsc::Sender<()>>,
    master_password: String,
    pin: String,
    recovery_kit: String,
    deleted_vault: bool,
    pause_release: Option<(mpsc::Sender<()>, mpsc::Receiver<()>)>,
}

struct CapableVault {
    state: Arc<Mutex<CapableVaultState>>,
}

impl CapableVault {
    fn new() -> (Self, Snapshot, Arc<Mutex<CapableVaultState>>) {
        let folders = vec![
            Folder {
                id: "f-work".into(),
                name: "Work".into(),
            },
            Folder {
                id: "f-home".into(),
                name: "Home".into(),
            },
        ];
        let records = vec![
            Record {
                id: "rec-1".into(),
                row: Row {
                    has_password: true,
                    favourite: false,
                    revision: 1,
                    fields: Fields {
                        options: Some(Box::default()),
                        name: "Harbor".into(),
                        website: "harbor.test".into(),
                        username: "alex@harbor.test".into(),
                        folder: Some("f-work".into()),
                        tags: "ops".into(),
                        notes: "Primary console".into(),
                    },
                },
            },
            Record {
                id: "rec-2".into(),
                row: Row {
                    has_password: true,
                    favourite: false,
                    revision: 1,
                    fields: Fields {
                        options: Some(Box::default()),
                        name: "Studio".into(),
                        website: "studio.test".into(),
                        username: "alex@studio.test".into(),
                        folder: None,
                        tags: String::new(),
                        notes: String::new(),
                    },
                },
            },
        ];
        let mut secrets = HashMap::new();
        secrets.insert("rec-1".into(), "fictional-harbor-secret-99".into());
        secrets.insert("rec-2".into(), "fictional-studio-secret-88".into());
        let snap = Snapshot {
            folders: folders.clone(),
            records: records
                .iter()
                .map(|r| Record {
                    id: r.id.clone(),
                    row: r.row.clone(),
                })
                .collect(),
        };
        let state = Arc::new(Mutex::new(CapableVaultState {
            folders,
            records,
            secrets,
            next_id: 3,
            require_presence: true,
            locked: None,
            master_password: "correct-horse-master-pass".into(),
            pin: "246810".into(),
            recovery_kit: "SESAME-RK-VALID-0001".into(),
            deleted_vault: false,
            pause_release: None,
        }));
        (
            Self {
                state: state.clone(),
            },
            snap,
            state,
        )
    }

    fn snapshot_from(state: &CapableVaultState) -> Snapshot {
        Snapshot {
            folders: state.folders.clone(),
            records: state
                .records
                .iter()
                .map(|r| Record {
                    id: r.id.clone(),
                    row: r.row.clone(),
                })
                .collect(),
        }
    }
}

impl RecordVault for CapableVault {
    fn capabilities(&self) -> VaultCapabilities {
        VaultCapabilities {
            folders: true,
            bulk_and_favourite: true,
            secret_release: true,
            lifecycle: true,
            extended_records: true,
            create_notes: false,
            create_items: false,
        }
    }

    fn save(
        &mut self,
        draft: Draft<String, String>,
        _proof: Option<Secret>,
        live: &dyn Fn() -> bool,
    ) -> Result<Record, Failure> {
        if !live() {
            return Err(Failure::Conflict);
        }
        let mut st = self.state.lock().unwrap();
        if let Some((id, rev)) = draft.target {
            let rec = st
                .records
                .iter_mut()
                .find(|r| r.id == id && r.row.revision == rev)
                .ok_or(Failure::Conflict)?;
            rec.row.fields = draft.fields;
            rec.row.revision += 1;
            return Ok(Record {
                id: rec.id.clone(),
                row: rec.row.clone(),
            });
        }
        let id = format!("rec-{}", st.next_id);
        st.next_id += 1;
        let rec = Record {
            id: id.clone(),
            row: Row {
                has_password: true,
                favourite: false,
                revision: 1,
                fields: draft.fields,
            },
        };
        st.records.push(Record {
            id,
            row: rec.row.clone(),
        });
        Ok(rec)
    }

    fn refresh(&mut self) -> Result<Snapshot, Failure> {
        Ok(Self::snapshot_from(&self.state.lock().unwrap()))
    }

    fn unlock(&mut self, password: Secret, live: &dyn Fn() -> bool) -> Result<Snapshot, Failure> {
        if !live() {
            return Err(Failure::Conflict);
        }
        let st = self.state.lock().unwrap();
        if password.expose() == st.master_password {
            Ok(Self::snapshot_from(&st))
        } else {
            Err(Failure::Denied)
        }
    }

    fn unlock_pin(&mut self, pin: Secret, live: &dyn Fn() -> bool) -> Result<Snapshot, Failure> {
        if !live() {
            return Err(Failure::Conflict);
        }
        let st = self.state.lock().unwrap();
        if st.pin.is_empty() {
            Err(Failure::Storage)
        } else if pin.expose() == st.pin {
            Ok(Self::snapshot_from(&st))
        } else {
            Err(Failure::Denied)
        }
    }

    fn unlock_recovery(
        &mut self,
        kit: Secret,
        live: &dyn Fn() -> bool,
    ) -> Result<Snapshot, Failure> {
        if !live() {
            return Err(Failure::Conflict);
        }
        let st = self.state.lock().unwrap();
        if kit.expose() == st.recovery_kit {
            Ok(Self::snapshot_from(&st))
        } else {
            Err(Failure::Denied)
        }
    }

    fn supports_windows_hello(&self) -> bool {
        true
    }
    fn unlock_windows_hello(&mut self, live: &dyn Fn() -> bool) -> Result<Snapshot, Failure> {
        if !live() {
            return Err(Failure::Conflict);
        }
        Err(Failure::Denied)
    }

    fn search(&mut self, query: &str) -> Result<Vec<String>, Failure> {
        let q = query.to_lowercase();
        let st = self.state.lock().unwrap();
        Ok(st
            .records
            .iter()
            .filter(|r| r.row.fields.name.to_lowercase().contains(&q))
            .map(|r| r.id.clone())
            .collect())
    }

    fn lock(&mut self) {
        if let Some(sender) = &self.state.lock().unwrap().locked {
            let _ = sender.send(());
        }
    }

    fn manage_folder(
        &mut self,
        op: FolderOp,
        live: &dyn Fn() -> bool,
    ) -> Result<Snapshot, Failure> {
        if !live() {
            return Err(Failure::Conflict);
        }
        let mut st = self.state.lock().unwrap();
        match op {
            FolderOp::Create(name) => {
                let id = format!("f-{}", st.next_id);
                st.next_id += 1;
                st.folders.push(Folder { id, name });
            }
            FolderOp::Rename { id, name } => {
                if let Some(f) = st.folders.iter_mut().find(|f| f.id == id) {
                    f.name = name;
                }
            }
            FolderOp::Delete(id) => {
                st.folders.retain(|f| f.id != id);
                for rec in &mut st.records {
                    if rec.row.fields.folder.as_deref() == Some(id.as_str()) {
                        rec.row.fields.folder = None;
                    }
                }
            }
        }
        Ok(Self::snapshot_from(&st))
    }

    fn set_favourite(
        &mut self,
        id: &str,
        favourite: bool,
        live: &dyn Fn() -> bool,
    ) -> Result<Snapshot, Failure> {
        if !live() {
            return Err(Failure::Conflict);
        }
        let mut st = self.state.lock().unwrap();
        if let Some(rec) = st.records.iter_mut().find(|r| r.id == id) {
            rec.row.favourite = favourite;
            rec.row.revision += 1;
        }
        Ok(Self::snapshot_from(&st))
    }

    fn bulk_mutate(
        &mut self,
        op: BulkMutation,
        live: &dyn Fn() -> bool,
    ) -> Result<Snapshot, Failure> {
        if !live() {
            return Err(Failure::Conflict);
        }
        let mut st = self.state.lock().unwrap();
        match op {
            BulkMutation::SetFavourite { ids, favourite } => {
                for rec in &mut st.records {
                    if ids.contains(&rec.id) {
                        rec.row.favourite = favourite;
                        rec.row.revision += 1;
                    }
                }
            }
            BulkMutation::MoveFolder { ids, folder_id } => {
                for rec in &mut st.records {
                    if ids.contains(&rec.id) {
                        rec.row.fields.folder = folder_id.clone();
                        rec.row.revision += 1;
                    }
                }
            }
            BulkMutation::AddTag { ids, tag } => {
                for rec in &mut st.records {
                    if ids.contains(&rec.id) {
                        if rec.row.fields.tags.is_empty() {
                            rec.row.fields.tags = tag.clone();
                        } else if !rec.row.fields.tags.contains(&tag) {
                            rec.row.fields.tags.push_str(", ");
                            rec.row.fields.tags.push_str(&tag);
                        }
                        rec.row.revision += 1;
                    }
                }
            }
            BulkMutation::Delete { ids } => {
                st.records.retain(|r| !ids.contains(&r.id));
            }
        }
        Ok(Self::snapshot_from(&st))
    }

    fn release_secret(
        &mut self,
        id: &str,
        _revision: u64,
        field: SecretField,
        _kind: ReleaseKind,
        proof: Option<Secret>,
        live: &dyn Fn() -> bool,
    ) -> Result<Secret, Failure> {
        let paused = self.state.lock().unwrap().pause_release.take();
        if let Some((started, resume)) = paused {
            let _ = started.send(());
            let _ = resume.recv_timeout(Duration::from_secs(5));
        }
        if !live() {
            return Err(Failure::Conflict);
        }
        let st = self.state.lock().unwrap();
        if st.require_presence {
            let Some(p) = proof else {
                return Err(Failure::Denied);
            };
            if p.expose() != st.master_password {
                return Err(Failure::Denied);
            }
        }
        let rec = st
            .records
            .iter()
            .find(|r| r.id == id)
            .ok_or(Failure::Conflict)?;
        let raw = match field {
            SecretField::Username => rec.row.fields.username.clone(),
            SecretField::Website => rec.row.fields.website.clone(),
            _ => st.secrets.get(id).cloned().unwrap_or_default(),
        };
        let mut secret = Secret::with_capacity(raw.len());
        secret.push_str(&raw);
        Ok(secret)
    }

    fn delete_local_vault(
        &mut self,
        proof: Secret,
        live: &dyn Fn() -> bool,
    ) -> Result<(), Failure> {
        if !live() {
            return Err(Failure::Conflict);
        }
        let mut st = self.state.lock().unwrap();
        if proof.expose() != st.master_password {
            return Err(Failure::Denied);
        }
        st.records.clear();
        st.deleted_vault = true;
        Ok(())
    }
}

#[test]
fn editor_ignores_saved_password_replies_after_timeout_or_lock() {
    for lock in [false, true] {
        let (vault, snap, state) = CapableVault::new();
        let model = Desktop::with_records(false, snap, vault).unwrap();
        let (mut rt, _host) = make_monitored_runtime(model);
        let (started_tx, started_rx) = mpsc::channel();
        let (resume_tx, resume_rx) = mpsc::channel();
        state.lock().unwrap().pause_release = Some((started_tx, resume_rx));
        click(&mut rt, "account-0");
        click(&mut rt, "edit-login");
        click(&mut rt, "login-reveal");
        type_secret(&mut rt, "confirm-password", "correct-horse-master-pass");
        click(&mut rt, "confirm-save");
        started_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        if lock {
            rt.sender().send(Msg::Lock).unwrap();
            rt.advance(Duration::ZERO);
        } else {
            rt.advance(REVEAL_TIMEOUT);
            assert!(input::node(&rt, "login-password").is_some());
        }
        resume_tx.send(()).unwrap();
        pump_worker(&mut rt);
        assert!(input::node(&rt, "editor-saved-password").is_none());
        assert_eq!(rt.program.editing(), !lock);
        assert!(rt.clipboard().is_empty());
    }
}

#[test]
fn attached_copy_activity_requires_a_matching_success() {
    let (vault, snap, state) = CapableVault::new();
    state.lock().unwrap().require_presence = false;
    let (mut rt, _host) =
        make_monitored_runtime(Desktop::with_records(false, snap, vault).unwrap());
    click(&mut rt, "account-0");
    for (button, kind) in [
        ("copy-password", ActivityKind::PasswordCopied),
        ("copy-username", ActivityKind::FieldCopied),
    ] {
        let initial = rt.program.activity_entries().len();
        click(&mut rt, button);
        pump_worker(&mut rt);
        assert_eq!(rt.clipboard().len(), 1);
        assert_eq!(rt.program.activity_entries().len(), initial);
        let late = rt.program.copy.result(true).unwrap();
        rt.sender()
            .send(rt.program.copy.result(false).unwrap())
            .unwrap();
        rt.advance(Duration::ZERO);
        assert_eq!(rt.program.activity_entries().len(), initial);
        click(&mut rt, button);
        pump_worker(&mut rt);
        assert_eq!(rt.clipboard().len(), 1);
        rt.sender().send(late).unwrap();
        rt.advance(Duration::ZERO);
        assert_eq!(rt.program.activity_entries().len(), initial);
        let published = rt.program.copy.result(true).unwrap();
        rt.sender().send(published.clone()).unwrap();
        rt.sender().send(published).unwrap();
        rt.advance(Duration::ZERO);
        assert_eq!(rt.program.activity_entries().len(), initial + 1);
        assert_eq!(rt.program.activity_entries()[0].kind, kind);
    }
}

#[test]
fn attached_capable_vault_routes_folders_bulk_favourite_and_presence_gated_release() {
    let (vault, snap, state) = CapableVault::new();
    let model = Desktop::with_records(false, snap, vault).unwrap();
    let (mut rt, _host) = make_monitored_runtime(model);

    assert!(input::node(&rt, "folder-name-input").is_none());
    assert!(input::node(&rt, "kind-filter-all").is_none());
    click(&mut rt, "filter");
    click(&mut rt, "toggle-folder-form");
    type_into(&mut rt, "folder-name-input", "Favourites");
    click(&mut rt, "create-folder");
    assert!(input::node(&rt, "folder-feedback").is_some());
    assert_eq!(rt.program.workflows.folder_input, "Favourites");
    type_into(&mut rt, "folder-name-input", "Finance");
    click(&mut rt, "create-folder");
    pump_worker(&mut rt);
    assert!(
        rt.program
            .store
            .folders
            .as_ref()
            .unwrap()
            .iter()
            .any(|f| f.name == "Finance")
    );

    click(&mut rt, "account-0");
    assert_eq!(rt.program.favourite(0), Some(false));
    let fav_node = rt
        .view()
        .doc
        .descendants(rt.view().doc.root())
        .into_iter()
        .find(|&n| {
            rt.view()
                .doc
                .element(n)
                .is_some_and(|e| e.has_class("card-favourite"))
        })
        .unwrap();
    rt.apply(vec![Action::Click(fav_node)]);
    pump_worker(&mut rt);
    assert_eq!(rt.program.favourite(0), Some(true));

    click(&mut rt, "copy-password");
    pump_worker(&mut rt);
    assert!(rt.clipboard().is_empty());
    assert!(rt.program.workflows.presence.active());

    type_secret(&mut rt, "presence-proof", "wrong-password");
    click(&mut rt, "presence-submit");
    pump_worker(&mut rt);
    assert!(rt.clipboard().is_empty());
    assert!(rt.program.workflows.presence.error.is_some());

    type_secret(&mut rt, "presence-proof", "correct-horse-master-pass");
    click(&mut rt, "presence-submit");
    pump_worker(&mut rt);
    let clips = rt.clipboard();
    assert!(matches!(
        clips.as_slice(),
        [ClipboardRequest::Copy {
            text,
            sensitive: true,
            clear_after: Some(d)
        }] if text.expose() == "fictional-harbor-secret-99" && *d == Duration::from_secs(30)
    ));
    assert!(!rt.program.workflows.release_armed);
    type_into(&mut rt, SEARCH_ID, "harbor");
    let search = input::node(&rt, SEARCH_ID).unwrap();
    rt.view_mut().focus(Some(search), true);
    let ctrl_key = |ch| KeyEvent {
        key: Key::Char(ch),
        pressed: true,
        repeat: false,
        text: None,
        modifiers: Modifiers {
            ctrl: true,
            ..Default::default()
        },
    };
    rt.event(&Event::Key(ctrl_key('a')));
    rt.event(&Event::Key(ctrl_key('c')));
    rt.event(&Event::Key(ctrl_key('x')));
    assert!(rt.clipboard().is_empty());
    type_into(&mut rt, SEARCH_ID, "");
    pump_worker(&mut rt);
    assert!(!rt.program.workflows.release_armed);
    click(&mut rt, "account-0");

    click(&mut rt, "edit-login");
    let title = input::node(&rt, "login-title").unwrap();
    rt.view_mut().focus(Some(title), true);
    let ctrl_c = KeyEvent {
        key: Key::Char('c'),
        pressed: true,
        repeat: false,
        text: None,
        modifiers: Modifiers {
            ctrl: true,
            ..Default::default()
        },
    };
    rt.event(&Event::Key(ctrl_c));
    rt.context().copy_text("should-be-blocked");
    rt.advance(Duration::ZERO);
    assert!(rt.clipboard().is_empty());
    click(&mut rt, "cancel-login");

    click(&mut rt, "reveal-password");
    pump_worker(&mut rt);
    type_secret(&mut rt, "presence-proof", "correct-horse-master-pass");
    click(&mut rt, "presence-submit");
    pump_worker(&mut rt);
    assert_eq!(
        rt.program.revealed_secret_for(0, SecretField::Password),
        Some("fictional-harbor-secret-99")
    );
    rt.advance(REVEAL_TIMEOUT);
    assert_eq!(
        rt.program.revealed_secret_for(0, SecretField::Password),
        None
    );

    state.lock().unwrap().require_presence = false;
    assert!(input::node(&rt, "autotype-login").is_none());
    assert!(
        rt.program
            .activity_entries()
            .iter()
            .all(|e| !e.target.contains("fictional-harbor-secret-99")
                && !e.outcome.contains("fictional-harbor-secret-99"))
    );

    let (started_tx, started_rx) = mpsc::channel();
    let (resume_tx, resume_rx) = mpsc::channel();
    state.lock().unwrap().pause_release = Some((started_tx, resume_rx));
    click(&mut rt, "copy-password");
    started_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    click(&mut rt, "account-1");
    click(&mut rt, "account-0");
    resume_tx.send(()).unwrap();
    pump_worker(&mut rt);
    assert!(rt.clipboard().is_empty());
    assert!(!rt.program.has_revealed_secret());

    click(&mut rt, "back");
    click(&mut rt, "select");
    click(&mut rt, "check-0");
    click(&mut rt, "tag");
    type_into(&mut rt, "tag-name", "critical");
    click(&mut rt, "submit");
    pump_worker(&mut rt);
    assert!(rt.program.tags(0).unwrap().iter().any(|t| t == "critical"));

    let account1 = input::node(&rt, "account-1").unwrap();
    rt.view_mut().focus(Some(account1), true);
    rt.event(&Event::Key(KeyEvent {
        key: Key::F10,
        pressed: true,
        repeat: false,
        text: None,
        modifiers: Modifiers {
            shift: true,
            ..Default::default()
        },
    }));
    rt.view_mut().update().unwrap();
    click(&mut rt, "account-move");
    click(&mut rt, "destination-0");
    pump_worker(&mut rt);
    assert_eq!(rt.program.folder(1), Some("Work"));
    assert_eq!(
        state.lock().unwrap().records[1]
            .row
            .fields
            .folder
            .as_deref(),
        Some("f-work")
    );

    assert!(input::node(&rt, "add-item").is_none());
    assert!(input::node(&rt, "add-secure-note").is_none());
    assert!(input::node(&rt, "add-login").is_some());
    assert!(input::node(&rt, "new-typed-item").is_none());
    rt.sender()
        .send(Msg::Workflow(WorkflowMsg::OpenTypedCreate(
            RecordKind::SecureNote,
        )))
        .unwrap();
    rt.advance(Duration::ZERO);
    assert!(rt.program.workflows.typed_create.is_none());
    assert_eq!(rt.program.entry_count(), 2);

    let (started_tx, started_rx) = mpsc::channel();
    let (resume_tx, resume_rx) = mpsc::channel();
    state.lock().unwrap().pause_release = Some((started_tx, resume_rx));
    click(&mut rt, "account-0");
    click(&mut rt, "reveal-password");
    started_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    rt.sender().send(Msg::Lock).unwrap();
    rt.advance(Duration::ZERO);
    resume_tx.send(()).unwrap();
    pump_worker(&mut rt);
    assert!(rt.program.page.is_none());
    assert!(!rt.program.has_revealed_secret());
    assert!(rt.clipboard().is_empty());
}

#[test]
fn all_nine_record_types_and_locked_note_and_document_attachments() {
    let mut rt = make_runtime(Desktop::overview(false, true, 4));
    let kinds: [(RecordKind, &str, &str, &str, &str, &str); 8] = [
        (
            RecordKind::Identity,
            "Alex Identity",
            "Alex Rivera",
            "alex@example.test",
            "+1-555-0100",
            "",
        ),
        (
            RecordKind::Card,
            "Travel Card",
            "Alex Rivera",
            "Visa",
            "09/29",
            "4111111111114242",
        ),
        (
            RecordKind::Wifi,
            "Home WiFi",
            "CedarNet-5G",
            "WPA3",
            "",
            "fictional-wifi-pass-77",
        ),
        (
            RecordKind::SshKey,
            "Build Host Key",
            "Ed25519",
            "ssh-ed25519 AAAA-fictional",
            "SHA256:fictional",
            "-----BEGIN OPENSSH PRIVATE KEY-----\nfictional",
        ),
        (
            RecordKind::SoftwareLicense,
            "Design Studio Pro",
            "Design Studio",
            "alex@example.test",
            "2028-01-01",
            "LIC-FICTIONAL-2026-9999",
        ),
        (
            RecordKind::CustomRecord,
            "Router Recovery",
            "Hardware",
            "PIN",
            "Router cabinet",
            "custom-secret-555",
        ),
        (
            RecordKind::SecureNote,
            "Safe Combination",
            "Safe summary",
            "",
            "",
            "Top shelf code 42-18-99",
        ),
        (
            RecordKind::Document,
            "Lease Agreement",
            "Apartment lease copy",
            "lease-2026.pdf",
            "",
            "",
        ),
    ];

    for (kind, title, primary, secondary, extra, secret) in kinds {
        click(&mut rt, "add-item");
        click(&mut rt, &format!("add-{}", kind.id()));
        assert_eq!(
            rt.program.workflows.typed_create.as_ref().unwrap().kind,
            kind
        );
        type_into(&mut rt, "typed-title", title);
        type_into(&mut rt, "typed-primary", primary);
        if !secondary.is_empty() {
            type_into(&mut rt, "typed-secondary", secondary);
        }
        if !extra.is_empty() {
            type_into(&mut rt, "typed-extra", extra);
        }
        if kind == RecordKind::SecureNote {
            click(&mut rt, "typed-note-lock");
        }
        if !secret.is_empty() {
            type_secret(&mut rt, "typed-secret", secret);
        }
        click(&mut rt, "typed-save");
        assert!(rt.program.detail_open());
        let selected = rt.program.list.selected.unwrap();
        assert_eq!(rt.program.logins[selected].kind, kind);
        click(&mut rt, "back");
    }

    click(&mut rt, "filter");
    click(&mut rt, "kind-filter-secure-note");
    assert_eq!(rt.program.shown_count(), 1);
    let note_idx = rt.program.shown_indices()[0];
    click(&mut rt, &format!("account-{note_idx}"));
    assert_eq!(
        rt.program
            .revealed_secret_for(note_idx, SecretField::SecureNoteBody),
        None
    );
    click(&mut rt, "toggle-note-lock");
    if let ItemPayload::SecureNote { locked, body } = &rt.program.logins[note_idx].payload {
        assert!(*locked);
        assert!(body.is_empty());
    }
    click(&mut rt, "reveal-secure-note-body");
    assert_eq!(
        rt.program
            .revealed_secret_for(note_idx, SecretField::SecureNoteBody),
        Some("Top shelf code 42-18-99")
    );
    rt.sender().send(Msg::Lock).unwrap();
    rt.advance(Duration::ZERO);
    assert!(!rt.program.has_revealed_secret());

    type_secret(&mut rt, PASSWORD_ID, "fictional-pass");
    click(&mut rt, "unlock-vault");
    click(&mut rt, "filter");
    click(&mut rt, "kind-filter-wifi");
    let wifi_idx = rt.program.shown_indices()[0];
    click(&mut rt, &format!("account-{wifi_idx}"));
    click(&mut rt, "edit-login");
    type_into(&mut rt, "typed-primary", "CedarNet-6E");
    type_secret(&mut rt, "typed-secret", "updated-wifi-secret-99");
    click(&mut rt, "typed-save");
    assert_eq!(rt.program.logins[wifi_idx].rev, 1);
    if let ItemPayload::Wifi { ssid, .. } = &rt.program.logins[wifi_idx].payload {
        assert_eq!(ssid, "CedarNet-6E");
    } else {
        panic!("expected wifi payload");
    }
    click(&mut rt, "reveal-wifi-passphrase");
    assert_eq!(
        rt.program
            .revealed_secret_for(wifi_idx, SecretField::WifiPassphrase),
        Some("updated-wifi-secret-99")
    );
    click(&mut rt, "back");
    click(&mut rt, "filter");
    click(&mut rt, "kind-filter-document");
    assert_eq!(rt.program.shown_count(), 1);
    let doc_idx = rt.program.shown_indices()[0];
    click(&mut rt, &format!("account-{doc_idx}"));
    rt.apply(vec![]);
    let mut cx = Context::default();
    rt.program.handle_workflow(
        WorkflowMsg::AddAttachment(doc_idx, "../etc/passwd".into(), 12, "text/plain".into()),
        &mut cx,
    );
    if let ItemPayload::Document { attachments, .. } = &rt.program.logins[doc_idx].payload {
        assert_eq!(attachments.len(), 1);
    } else {
        panic!("expected document payload");
    }
    click(&mut rt, "add-sample-attachment");
    if let ItemPayload::Document { attachments, .. } = &rt.program.logins[doc_idx].payload {
        assert_eq!(attachments.len(), 2);
        let remove_id = format!("remove-att-{}", attachments[1].id);
        click(&mut rt, &remove_id);
    }
    if let ItemPayload::Document { attachments, .. } = &rt.program.logins[doc_idx].payload {
        assert_eq!(attachments.len(), 1);
    }
}

#[test]
fn authenticator_totp_add_remove_copy_and_wipe_on_lock() {
    let mut rt = make_runtime(Desktop::overview(false, true, 4));
    rt.sender()
        .send(Msg::Navigate(Page::Authenticator))
        .unwrap();
    rt.advance(Duration::ZERO);
    rt.view_mut().update().unwrap();
    let initial = rt.program.totp_count();

    click(&mut rt, "totp-show-form");
    type_into(&mut rt, "totp-issuer", "Acme");
    type_into(&mut rt, "totp-account", "alex@acme.test");
    type_secret(&mut rt, "totp-secret", "NOT!BASE32!");
    click(&mut rt, "totp-add");
    assert_eq!(rt.program.totp_count(), initial);
    assert!(rt.program.workflows.auth.error.is_some());

    type_secret(&mut rt, "totp-secret", "JBSWY3DPEHPK3PXP");
    click(&mut rt, "totp-add");
    assert_eq!(rt.program.totp_count(), initial + 1);
    let added_id = rt.program.workflows.auth.entries.last().unwrap().id;
    click(&mut rt, &format!("totp-copy-{added_id}"));
    assert!(matches!(
        rt.clipboard().as_slice(),
        [ClipboardRequest::Copy {
            text,
            sensitive: true,
            clear_after: Some(d)
        }] if text.expose().len() == 6 && text.expose().chars().all(|c| c.is_ascii_digit()) && *d == Duration::from_secs(30)
    ));
    click(&mut rt, &format!("totp-remove-{added_id}"));
    assert_eq!(rt.program.totp_count(), initial);

    click(&mut rt, "totp-show-form");
    type_secret(&mut rt, "totp-secret", "JBSWY3DPEHPK3PXP");
    rt.sender().send(Msg::Lock).unwrap();
    rt.advance(Duration::ZERO);
    assert!(rt.program.workflows.auth.secret_input.is_empty());
}

#[test]
fn tools_generator_constraints_copy_and_wipe_on_lock() {
    let mut rt = make_runtime(Desktop::overview(false, true, 4));
    rt.sender().send(Msg::Navigate(Page::Tools)).unwrap();
    rt.advance(Duration::ZERO);
    rt.view_mut().update().unwrap();

    click(&mut rt, "tools-toggle-lower");
    click(&mut rt, "tools-toggle-upper");
    click(&mut rt, "tools-toggle-digits");
    click(&mut rt, "tools-toggle-symbols");
    assert!(rt.program.workflows.tools.error.is_some());
    assert!(rt.program.workflows.tools.generated.is_empty());

    click(&mut rt, "tools-toggle-lower");
    click(&mut rt, "tools-toggle-digits");
    assert!(rt.program.workflows.tools.error.is_none());
    assert_eq!(rt.program.workflows.tools.generated.expose().len(), 20);

    click(&mut rt, "tools-mode-passphrase");
    assert!(rt.program.workflows.tools.generated.expose().contains('-'));
    click(&mut rt, "tools-copy");
    assert!(matches!(
        rt.clipboard().as_slice(),
        [ClipboardRequest::Copy {
            sensitive: true,
            clear_after: Some(d),
            ..
        }] if *d == Duration::from_secs(30)
    ));

    rt.sender().send(Msg::Lock).unwrap();
    rt.advance(Duration::ZERO);
    assert!(rt.program.workflows.tools.generated.is_empty());
}

#[test]
fn activity_history_trash_and_backups_workflows() {
    let mut rt = make_runtime(Desktop::overview(false, true, 6));

    rt.sender().send(Msg::Navigate(Page::Activity)).unwrap();
    rt.advance(Duration::ZERO);
    assert!(!rt.program.activity_entries().is_empty());
    click(&mut rt, "activity-clear");
    click(&mut rt, "activity-confirm");
    assert!(rt.program.activity_entries().is_empty());
    click(&mut rt, "retention-off");
    assert_eq!(rt.program.workflows.retention, RetentionPolicy::Off);

    rt.sender().send(Msg::Navigate(Page::History)).unwrap();
    rt.advance(Duration::ZERO);
    let before_title = rt.program.logins[0].title.clone();
    click(&mut rt, "history-group-0");
    click(&mut rt, "history-preview-0");
    assert_eq!(rt.program.workflows.history_preview, Some(0));
    click(&mut rt, "history-restore-0");
    assert_eq!(rt.program.logins[0].title, "Figma");
    assert!(rt.program.workflows.history.len() >= 2);
    assert!(!before_title.is_empty());

    Rc::make_mut(&mut Rc::make_mut(&mut rt.program.logins)[1]).deleted = true;
    Rc::make_mut(&mut Rc::make_mut(&mut rt.program.logins)[2]).deleted = true;
    rt.sender().send(Msg::Navigate(Page::Trash)).unwrap();
    rt.advance(Duration::ZERO);
    click(&mut rt, "trash-preview-1");
    click(&mut rt, "trash-restore-1");
    assert!(!rt.program.logins[1].deleted);

    rt.sender()
        .send(Msg::Workflow(WorkflowMsg::TrashConfirmPurge))
        .unwrap();
    rt.advance(Duration::ZERO);
    assert!(!rt.program.logins[2].title.is_empty());

    click(&mut rt, "trash-purge-2");
    click(&mut rt, "trash-confirm-purge-2");
    assert!(rt.program.logins[2].title.is_empty());

    rt.sender().send(Msg::Navigate(Page::Backups)).unwrap();
    rt.advance(Duration::ZERO);
    let before_backups = rt.program.backup_count();
    let original_count = rt.program.entry_count();
    click(&mut rt, "backup-create");
    assert_eq!(rt.program.backup_count(), before_backups + 1);
    let created_id = rt.program.workflows.backups[0].id.clone();

    Rc::make_mut(&mut Rc::make_mut(&mut rt.program.logins)[0]).deleted = true;
    rt.program.refresh_shown();
    assert_eq!(rt.program.entry_count(), original_count - 1);

    assert!(rt.program.workflows.backups[0].verified);

    assert!(
        rt.program
            .backup_needs_confirmation(&rt.program.workflows.backups[0])
    );
    click(&mut rt, &format!("backup-restore-{created_id}"));
    click(&mut rt, "backup-confirm-restore");
    assert!(rt.program.workflows.backup_restore_id.is_some());
    click(&mut rt, "backup-accept-rollback");
    click(&mut rt, "backup-confirm-restore");
    assert!(rt.program.workflows.backup_restore_id.is_none());
    assert_eq!(rt.program.entry_count(), original_count);

    rt.program
        .workflows
        .backup_snapshots
        .get_mut(&created_id)
        .unwrap()
        .checksum ^= 1;
    rt.program.workflows.backups[0].verified = false;
    click(&mut rt, "nav-history");
    click(&mut rt, "nav-backups");
    assert!(input::node(&rt, &format!("backup-restore-{created_id}")).is_none());
    click(&mut rt, &format!("backup-verify-{created_id}"));
    assert!(!rt.program.workflows.backups[0].verified);
}

#[test]
fn security_duplicates_merge_and_breach_scan_lifecycle() {
    let mut model = Desktop::overview(false, true, 4);
    let mut dup = (*model.logins[0]).clone();
    dup.notes = "Secondary workspace note".into();
    dup.tags = vec!["merged-tag".into()];
    Rc::make_mut(&mut model.logins).push(Rc::new(dup));
    model.refresh_shown();
    let mut rt = make_runtime(model);

    rt.sender().send(Msg::Navigate(Page::Security)).unwrap();
    rt.advance(Duration::ZERO);
    let groups = rt.program.duplicate_login_groups();
    assert_eq!(groups.len(), 1);
    let (keep, drop_idx) = (groups[0][0], groups[0][1]);
    click(&mut rt, "show-duplicates");
    click(&mut rt, &format!("merge-dup-{keep}-{drop_idx}"));
    assert!(rt.program.logins[drop_idx].deleted);
    assert!(
        rt.program.logins[keep]
            .notes
            .contains("Secondary workspace note")
    );
    assert!(
        rt.program.logins[keep]
            .tags
            .iter()
            .any(|t| t == "merged-tag")
    );

    click(&mut rt, "breach-start");
    assert!(matches!(
        rt.program.workflows.scan_status,
        ScanStatus::Scanning(_)
    ));
    click(&mut rt, "breach-cancel");
    assert_eq!(rt.program.workflows.scan_status, ScanStatus::Idle);

    click(&mut rt, "breach-start");
    rt.sender().send(Msg::Lock).unwrap();
    rt.advance(Duration::from_millis(200));
    assert!(rt.program.page.is_none());
    assert_eq!(rt.program.workflows.scan_status, ScanStatus::Idle);

    type_secret(&mut rt, PASSWORD_ID, "fictional-pass");
    click(&mut rt, "unlock-vault");
    rt.sender().send(Msg::Navigate(Page::Security)).unwrap();
    rt.advance(Duration::ZERO);
    click(&mut rt, "breach-start");
    rt.advance(Duration::from_millis(120));
    assert_eq!(rt.program.workflows.scan_status, ScanStatus::Complete);
}

#[test]
fn settings_all_eight_tabs_security_and_data_lifecycle() {
    let mut rt = make_runtime(Desktop::overview(false, true, 4));
    rt.sender().send(Msg::Navigate(Page::Settings)).unwrap();
    rt.advance(Duration::ZERO);

    let general = input::node(&rt, "settings-tab-general").unwrap();
    rt.view_mut().focus(Some(general), true);
    for expected in [
        SettingsTab::Security,
        SettingsTab::Account,
        SettingsTab::Sync,
        SettingsTab::Browser,
        SettingsTab::Extras,
        SettingsTab::Data,
        SettingsTab::About,
    ] {
        send_key(&mut rt, Key::Down);
        assert_eq!(rt.program.workflows.settings_tab, expected);
    }
    send_key(&mut rt, Key::Home);
    assert_eq!(rt.program.workflows.settings_tab, SettingsTab::General);

    click(&mut rt, "settings-tab-security");
    click(&mut rt, "autolock-15");
    assert_eq!(rt.program.workflows.security_prefs.auto_lock_minutes, 15);
    click(&mut rt, "clipboard-60");
    assert_eq!(rt.program.workflows.security_prefs.clipboard_seconds, 60);

    click(&mut rt, "open-change-password");
    type_secret(&mut rt, "change-pass-current", "old-pass");
    type_secret(&mut rt, "change-pass-next", "short");
    type_secret(&mut rt, "change-pass-confirm", "short");
    click(&mut rt, "submit-change-password");
    assert!(rt.program.workflows.security_prefs.error.is_some());

    type_secret(&mut rt, "change-pass-next", "long-new-master-pass-123");
    type_secret(&mut rt, "change-pass-confirm", "long-new-master-pass-123");
    click(&mut rt, "submit-change-password");
    assert!(rt.program.workflows.security_prefs.error.is_none());

    assert!(input::node(&rt, "change-pass-current").is_none());
    click(&mut rt, "open-pin");
    type_secret(&mut rt, "settings-pin-input", "12a");
    click(&mut rt, "settings-enable-pin");
    assert!(!rt.program.workflows.security_prefs.pin_enabled);
    type_secret(&mut rt, "settings-pin-input", "123456");
    click(&mut rt, "settings-enable-pin");
    assert!(rt.program.workflows.security_prefs.pin_enabled);

    let old_kit = rt
        .program
        .workflows
        .security_prefs
        .recovery_kit
        .expose()
        .to_owned();
    click(&mut rt, "settings-export-recovery");
    assert!(rt.program.workflows.security_prefs.recovery_exported);
    click(&mut rt, "settings-replace-recovery");
    assert_ne!(
        rt.program.workflows.security_prefs.recovery_kit.expose(),
        old_kit
    );

    click(&mut rt, "settings-tab-data");
    type_into(&mut rt, "import-csv-input", "{bad-json");
    click(&mut rt, "import-preview");
    assert!(rt.program.workflows.data.import_error.is_some());

    let before_count = rt.program.entry_count();
    type_into(
        &mut rt,
        "import-csv-input",
        "name,website\nOld,example.test\n",
    );
    click(&mut rt, "import-preview");
    assert!(rt.program.workflows.data.import_preview.is_some());
    type_into(
        &mut rt,
        "import-csv-input",
        "name,website,username,tags\n=Danger,danger.test,alex@danger.test,ops\n",
    );
    assert!(rt.program.workflows.data.import_preview.is_none());
    click(&mut rt, "import-preview");
    assert!(rt.program.workflows.data.import_preview.is_some());
    click(&mut rt, "import-commit");
    assert_eq!(rt.program.entry_count(), before_count + 1);

    click(&mut rt, "export-csv");
    let csv = rt.program.workflows.data.last_export.clone().unwrap();
    assert!(csv.contains("'=Danger"));
    assert!(input::node(&rt, "data-export-output").is_some());

    click(&mut rt, "export-json");
    let json = rt.program.workflows.data.last_export.clone().unwrap();
    let before_json_import = rt.program.entry_count();
    type_into(&mut rt, "import-csv-input", &json);
    click(&mut rt, "import-preview");
    assert!(rt.program.workflows.data.import_preview.is_some());
    click(&mut rt, "import-commit");
    assert!(rt.program.entry_count() > before_json_import);

    click(&mut rt, "diagnostics-export");
    assert!(rt.program.workflows.data.diagnostics_export.is_some());
    assert!(input::node(&rt, "diagnostics-output").is_some());
    click(&mut rt, "diagnostics-clear");
    assert_eq!(rt.program.workflows.data.diagnostics_count, 0);

    click(&mut rt, "delete-local-vault");
    click(&mut rt, "confirm-delete-vault");
    assert!(!rt.program.workflows.data.vault_deleted);
    type_secret(&mut rt, "delete-vault-proof", "fictional-master-pass");
    click(&mut rt, "confirm-delete-vault");
    assert!(rt.program.workflows.data.vault_deleted);
    assert!(rt.program.page.is_none());
}

#[test]
fn setup_onboarding_and_multi_method_unlock_with_pin_lockout() {
    let mut rt = make_runtime(Desktop::setup(false));
    assert!(rt.program.is_setup_active());

    type_secret(&mut rt, "setup-password", "too-short");
    type_secret(&mut rt, "setup-confirm", "too-short");
    click(&mut rt, "setup-create");
    assert_eq!(rt.program.workflows.setup.stage, SetupStage::CreatePassword);
    assert!(rt.program.workflows.setup.error.is_some());

    type_secret(
        &mut rt,
        "setup-password",
        "fictional-strong-passphrase-2026",
    );
    type_secret(&mut rt, "setup-confirm", "fictional-strong-passphrase-2026");
    click(&mut rt, "setup-create");
    assert_eq!(rt.program.workflows.setup.stage, SetupStage::RecoveryKit);
    let kit = rt
        .program
        .workflows
        .security_prefs
        .recovery_kit
        .expose()
        .to_owned();
    assert!(kit.starts_with("SESAME-RK-"));

    click(&mut rt, "setup-interrupt-recovery");
    assert_eq!(
        rt.program.workflows.setup.stage,
        SetupStage::RecoveryInterrupted
    );
    click(&mut rt, "setup-resume-recovery");
    assert_eq!(rt.program.workflows.setup.stage, SetupStage::RecoveryKit);
    click(&mut rt, "setup-complete-recovery");
    assert!(!rt.program.is_setup_active());
    assert_eq!(rt.program.page, Some(Page::Vault));

    rt.sender().send(Msg::Navigate(Page::Settings)).unwrap();
    rt.advance(Duration::ZERO);
    click(&mut rt, "settings-tab-security");
    click(&mut rt, "open-pin");
    type_secret(&mut rt, "settings-pin-input", "135790");
    click(&mut rt, "settings-enable-pin");

    rt.sender().send(Msg::Lock).unwrap();
    rt.advance(Duration::ZERO);
    assert!(rt.program.page.is_none());
    assert!(!rt.program.is_setup_active());

    click(&mut rt, "unlock-method-pin");
    for _ in 0..MAX_PIN_ATTEMPTS {
        type_secret(&mut rt, "unlock-pin", "000000");
        click(&mut rt, "unlock-pin-submit");
    }
    assert_eq!(rt.program.workflows.unlock_method, UnlockMethod::Password);
    assert!(rt.program.unlock.error.is_some());
    let pin_tab = input::node(&rt, "unlock-method-pin").unwrap();
    assert!(
        rt.view()
            .doc
            .element(pin_tab)
            .unwrap()
            .get_attr("disabled")
            .is_some()
    );
    click(&mut rt, "unlock-method-pin");
    assert_eq!(rt.program.workflows.unlock_method, UnlockMethod::Password);
    let mut valid_pin = Secret::with_capacity(6);
    valid_pin.push_str("135790");
    rt.program.workflows.unlock_pin = valid_pin;
    let mut cx = Context::default();
    rt.program
        .handle_workflow(WorkflowMsg::SubmitPinUnlock, &mut cx);
    assert!(rt.program.page.is_none());

    click(&mut rt, "unlock-method-recovery");
    type_secret(&mut rt, "unlock-recovery", "SESAME-RK-OBSOLETE");
    click(&mut rt, "unlock-recovery-submit");
    assert!(rt.program.page.is_none());
    type_secret(&mut rt, "unlock-recovery", &kit);
    click(&mut rt, "unlock-recovery-submit");
    assert_eq!(rt.program.page, Some(Page::Vault));

    rt.sender().send(Msg::Lock).unwrap();
    rt.advance(Duration::ZERO);
    rt.program.workflows.security_prefs.windows_hello_available = false;
    assert!(input::node(&rt, "unlock-method-hello").is_none());
    rt.program
        .handle_workflow(WorkflowMsg::SubmitWindowsHello, &mut cx);
    assert!(rt.program.page.is_none());
    assert!(rt.program.unlock.error.is_some());
}

#[test]
fn attached_settings_cannot_change_a_demo_pin() {
    let (vault, snap, _) = CapableVault::new();
    let model = Desktop::with_records(false, snap, vault).unwrap();
    let (mut rt, _host) = make_monitored_runtime(model);
    rt.sender().send(Msg::Navigate(Page::Settings)).unwrap();
    rt.advance(Duration::ZERO);
    click(&mut rt, "settings-tab-security");
    assert!(input::node(&rt, "submit-change-password").is_none());
    assert!(input::node(&rt, "settings-pin-input").is_none());
    assert!(input::node(&rt, "settings-enable-pin").is_none());
    assert!(input::node(&rt, "settings-remove-pin").is_none());
    rt.program.workflows.security_prefs.pin_attempts = 2;
    for msg in [
        WorkflowMsg::PinDraft("135790".into()),
        WorkflowMsg::EnablePin,
        WorkflowMsg::RemovePin,
    ] {
        rt.sender().send(Msg::Workflow(msg)).unwrap();
        rt.advance(Duration::ZERO);
        let prefs = &rt.program.workflows.security_prefs;
        assert!(prefs.pin_draft.is_empty());
        assert!(prefs.stored_pin.is_empty());
        assert!(!prefs.pin_enabled);
        assert!(prefs.notice.is_none());
        assert_eq!(prefs.pin_attempts, 2);
    }
}

#[test]
fn unlock_method_changes_discard_the_previous_input() {
    let (vault, _, _) = CapableVault::new();
    let (mut rt, _host) = make_monitored_runtime(Desktop::locked_records(false, vault));
    type_secret(&mut rt, PASSWORD_ID, "fictional");
    click(&mut rt, "unlock-method-pin");
    assert!(rt.program.unlock.password.is_empty());
    type_secret(&mut rt, "unlock-pin", "123");
    click(&mut rt, "unlock-method-password");
    assert!(rt.program.workflows.unlock_pin.is_empty());
    click(&mut rt, "unlock-method-recovery");
    type_secret(&mut rt, "unlock-recovery", "fictional");
    click(&mut rt, "unlock-method-password");
    assert!(rt.program.workflows.unlock_recovery.is_empty());
}

#[test]
fn unlock_inputs_lock_on_idle_and_keyboard_shortcut() {
    for (tab, field) in [
        ("unlock-method-pin", "unlock-pin"),
        ("unlock-method-recovery", "unlock-recovery"),
    ] {
        let (vault, _, _) = CapableVault::new();
        let (mut rt, _host) = make_monitored_runtime(Desktop::locked_records(false, vault));
        for idle in [true, false] {
            click(&mut rt, tab);
            type_secret(&mut rt, field, "123");
            assert!(
                !rt.program.workflows.unlock_pin.is_empty()
                    || !rt.program.workflows.unlock_recovery.is_empty()
            );
            if idle {
                assert!(rt.advance(Duration::from_secs(300)).session_reset);
            } else {
                rt.event(&Event::Key(KeyEvent {
                    key: Key::Char('l'),
                    pressed: true,
                    repeat: false,
                    text: None,
                    modifiers: Modifiers {
                        ctrl: true,
                        ..Default::default()
                    },
                }));
            }
            assert!(rt.program.workflows.unlock_pin.is_empty());
            assert!(rt.program.workflows.unlock_recovery.is_empty());
            assert!(rt.program.page.is_none());
        }
    }
}

#[test]
fn unlock_prompt_follows_the_selected_method() {
    let (vault, _, _) = CapableVault::new();
    let (mut rt, _host) = make_monitored_runtime(Desktop::locked_records(false, vault));
    for (tab, expected) in [
        ("unlock-method-pin", "Enter your PIN"),
        ("unlock-method-password", "Open Sesame"),
        ("unlock-method-recovery", "Use your kit"),
        ("unlock-method-hello", "Use Windows Hello"),
        ("unlock-method-password", "Open Sesame"),
    ] {
        click(&mut rt, tab);
        let heading = input::node(&rt, "unlock-heading").unwrap();
        let doc = &rt.view().doc;
        assert_eq!(doc.text(doc.children(heading)[0]), Some(expected));
        let recovery = input::node(&rt, "unlock-method-recovery").is_some();
        let offered = tab != "unlock-method-pin" && tab != "unlock-method-recovery";
        assert_eq!(recovery, offered, "{tab}");
        if tab != "unlock-method-password" {
            assert!(!doc.descendants(doc.root()).into_iter().any(|id| {
                doc.text(id) == Some("This vault opens with the master password you chose.")
            }));
        }
    }
}

#[test]
fn attached_lifecycle_unlock_methods_and_folder_rename_delete() {
    let (vault, _snap, state) = CapableVault::new();
    let model = Desktop::locked_records(false, vault);
    let (mut rt, _host) = make_monitored_runtime(model);

    click(&mut rt, "unlock-method-pin");
    for _ in 0..MAX_PIN_ATTEMPTS {
        type_secret(&mut rt, "unlock-pin", "999999");
        click(&mut rt, "unlock-pin-submit");
        pump_worker(&mut rt);
    }
    assert_eq!(rt.program.workflows.unlock_method, UnlockMethod::Password);
    assert!(rt.program.unlock.error.is_some());

    click(&mut rt, "unlock-method-recovery");
    type_secret(&mut rt, "unlock-recovery", "SESAME-RK-VALID-0001");
    click(&mut rt, "unlock-recovery-submit");
    pump_worker(&mut rt);
    assert_eq!(rt.program.page, Some(Page::Vault));
    assert_eq!(rt.program.entry_count(), 2);

    rt.sender().send(Msg::Lock).unwrap();
    rt.advance(Duration::ZERO);
    click(&mut rt, "unlock-method-hello");
    click(&mut rt, "unlock-hello-submit");
    pump_worker(&mut rt);
    assert!(rt.program.page.is_none());

    click(&mut rt, "unlock-method-pin");
    type_secret(&mut rt, "unlock-pin", "246810");
    click(&mut rt, "unlock-pin-submit");
    pump_worker(&mut rt);
    assert_eq!(rt.program.page, Some(Page::Vault));

    let work_folder = rt
        .program
        .store
        .folders
        .as_ref()
        .unwrap()
        .iter()
        .find(|f| f.id == "f-work")
        .unwrap()
        .clone();
    rt.sender()
        .send(Msg::Collection(Collection::Stored(work_folder)))
        .unwrap();
    rt.advance(Duration::ZERO);
    click(&mut rt, "filter");
    click(&mut rt, "toggle-folder-form");
    type_into(&mut rt, "folder-name-input", "All items");
    click(&mut rt, "rename-folder");
    assert!(input::node(&rt, "folder-feedback").is_some());
    type_into(&mut rt, "folder-name-input", "Engineering");
    click(&mut rt, "rename-folder");
    pump_worker(&mut rt);
    assert!(
        rt.program
            .store
            .folders
            .as_ref()
            .unwrap()
            .iter()
            .any(|f| f.id == "f-work" && f.name == "Engineering")
    );
    let home_folder = rt
        .program
        .store
        .folders
        .as_ref()
        .unwrap()
        .iter()
        .find(|f| f.id == "f-home")
        .unwrap()
        .clone();
    rt.sender()
        .send(Msg::Collection(Collection::Stored(home_folder)))
        .unwrap();
    rt.advance(Duration::ZERO);
    assert_eq!(alert(&rt).as_deref(), Some("Folder renamed to Engineering"));
    click(&mut rt, "filter");
    click(&mut rt, "toggle-folder-form");
    click(&mut rt, "delete-folder");
    click(&mut rt, "confirm-delete-folder");
    pump_worker(&mut rt);
    assert!(
        rt.program
            .store
            .folders
            .as_ref()
            .unwrap()
            .iter()
            .all(|f| f.id != "f-home")
    );

    rt.sender().send(Msg::Navigate(Page::Settings)).unwrap();
    rt.advance(Duration::ZERO);
    click(&mut rt, "settings-tab-data");
    click(&mut rt, "delete-local-vault");
    type_secret(&mut rt, "delete-vault-proof", "correct-horse-master-pass");
    click(&mut rt, "confirm-delete-vault");
    pump_worker(&mut rt);
    assert!(state.lock().unwrap().deleted_vault);
    assert!(rt.program.workflows.data.vault_deleted);
    assert!(rt.program.page.is_none());
}

#[test]
fn round1_regressions_live_audit_timeouts_csv_totp_retirement_and_default_caps() {
    use crate::crypto_util::{
        ImportedLoginRow, export_csv_rows, parse_csv_import, parse_json_import,
    };

    let exported = export_csv_rows(&[ImportedLoginRow {
        name: "  =SUM(A1)".into(),
        website: "notes.example".into(),
        username: "alex@notes.example".into(),
        notes: "line one\nline two\n\"quoted\"".into(),
        folder: Some("Work".into()),
        tags: vec!["ops".into()],
    }]);
    assert!(exported.contains("'  =SUM(A1)"));
    let parsed = parse_csv_import(&exported).unwrap();
    assert_eq!(parsed.len(), 1);
    assert_eq!(parsed[0].notes, "line one\nline two\n\"quoted\"");

    let json_with_surrogate =
        r#"{"items":[{"name":"\uD83D\uDD12Vault","website":"v.test","username":"u"}]}"#;
    let parsed_json = parse_json_import(json_with_surrogate).unwrap();
    assert_eq!(parsed_json[0].name, "🔒Vault");

    let mut rt = make_runtime(Desktop::overview(false, true, 4));
    let mut shared = Secret::with_capacity(24);
    shared.push_str("Shared-Pass-Strong!2026");
    let mut weak = Secret::with_capacity(8);
    weak.push_str("abc123");
    rt.program.passwords.insert(0, shared.clone());
    rt.program.passwords.insert(1, shared);
    rt.program.passwords.insert(2, weak);
    rt.program.recompute_findings();
    let (weak_list, reused) = rt.program.password_audit();
    assert!(weak_list.contains(&2));
    assert_eq!(reused, vec![vec![0, 1]]);
    rt.sender().send(Msg::Navigate(Page::Security)).unwrap();
    rt.advance(Duration::ZERO);
    rt.view_mut().update().unwrap();
    assert!(input::node(&rt, "show-reused-passwords").is_some());

    rt.sender()
        .send(Msg::Navigate(Page::Authenticator))
        .unwrap();
    rt.advance(Duration::ZERO);
    let t0 = rt.program.workflows.auth.now_secs;
    assert!(t0 > 1_700_000_000);
    rt.advance(Duration::from_secs(1));
    rt.advance(Duration::from_secs(1));
    assert_eq!(rt.program.workflows.auth.now_secs, t0 + 2);

    rt.sender().send(Msg::Navigate(Page::Settings)).unwrap();
    rt.advance(Duration::ZERO);
    click(&mut rt, "settings-tab-security");
    click(&mut rt, "autolock-15");
    click(&mut rt, "clipboard-60");
    click(&mut rt, "toggle-strict-presence");
    assert_eq!(
        rt.program.idle_reset().map(|(d, _)| d),
        Some(Duration::from_secs(900))
    );
    rt.sender().send(Msg::Navigate(Page::Vault)).unwrap();
    rt.advance(Duration::ZERO);
    click(&mut rt, "account-0");
    click(&mut rt, "copy-password");
    assert!(rt.clipboard().is_empty());
    assert!(rt.program.workflows.presence.active());
    type_secret(&mut rt, "presence-proof", "fictional-proof");
    click(&mut rt, "presence-submit");
    assert!(matches!(
        rt.clipboard().as_slice(),
        [ClipboardRequest::Copy {
            sensitive: true,
            clear_after: Some(d),
            ..
        }] if *d == Duration::from_secs(60)
    ));

    rt.program.workflows.data.last_export = Some("csv-data".into());
    rt.program.workflows.data.import_input = "name,url".into();
    rt.program.workflows.data.diagnostics_export = Some("diag".into());
    rt.program.document_retired();
    assert!(rt.program.workflows.data.last_export.is_none());
    assert!(rt.program.workflows.data.import_input.is_empty());
    assert!(rt.program.workflows.data.diagnostics_export.is_none());

    struct DefaultCapsVault;
    impl RecordVault for DefaultCapsVault {
        fn save(
            &mut self,
            _: Draft<String, String>,
            _: Option<Secret>,
            _: &dyn Fn() -> bool,
        ) -> Result<Record, Failure> {
            Err(Failure::Unsupported)
        }
        fn refresh(&mut self) -> Result<Snapshot, Failure> {
            Ok(Snapshot::default())
        }
        fn search(&mut self, _: &str) -> Result<Vec<String>, Failure> {
            Ok(Vec::new())
        }
        fn lock(&mut self) {}
    }
    let snap = Snapshot {
        folders: vec![Folder {
            id: "f1".into(),
            name: "Work".into(),
        }],
        records: vec![Record {
            id: "r1".into(),
            row: Row {
                has_password: true,
                favourite: false,
                revision: 1,
                fields: Fields {
                    name: "Locked".into(),
                    website: "locked.test".into(),
                    username: "u@locked.test".into(),
                    ..Default::default()
                },
            },
        }],
    };
    let mut def_rt = make_runtime(Desktop::with_records(false, snap, DefaultCapsVault).unwrap());
    click(&mut def_rt, "filter");
    assert!(input::node(&def_rt, "toggle-folder-form").is_none());
    send_key(&mut def_rt, Key::Escape);
    assert!(input::node(&def_rt, "folder-name-input").is_none());
    assert!(input::node(&def_rt, "create-folder").is_none());
    click(&mut def_rt, "account-0");
    assert!(input::node(&def_rt, "autotype-login").is_none());
    for disabled_id in ["copy-password", "reveal-password"] {
        let node = input::node(&def_rt, disabled_id).unwrap();
        assert!(
            def_rt
                .view()
                .doc
                .element(node)
                .unwrap()
                .get_attr("disabled")
                .is_some()
        );
    }
    def_rt.sender().send(Msg::Lock).unwrap();
    def_rt.advance(Duration::ZERO);
    let mut injected_pin = Secret::with_capacity(6);
    injected_pin.push_str("123456");
    def_rt.program.workflows.unlock_pin = injected_pin;
    let mut cx = Context::default();
    def_rt
        .program
        .handle_workflow(WorkflowMsg::SubmitPinUnlock, &mut cx);
    def_rt
        .program
        .handle_workflow(WorkflowMsg::SubmitWindowsHello, &mut cx);
    assert!(def_rt.program.page.is_none());

    let mut sec_buf = Secret::with_capacity(12);
    sec_buf.push_str("secret-body");
    def_rt.program.workflows.field_secrets.insert(
        (0, Workflows::secret_field_key(SecretField::SecureNoteBody)),
        sec_buf,
    );
    def_rt.program.document_retired();
    assert!(def_rt.program.workflows.field_secrets.is_empty());
    assert!(def_rt.program.workflows.auth.entries.is_empty());
    assert!(
        def_rt
            .program
            .workflows
            .security_prefs
            .recovery_kit
            .is_empty()
    );
    assert!(
        def_rt
            .program
            .workflows
            .security_prefs
            .stored_pin
            .is_empty()
    );
    assert!(def_rt.program.workflows.history.is_empty());
    assert!(def_rt.program.workflows.activity.is_empty());
}

#[test]
fn round2_fixes_lifecycle_guards_typed_edit_preservation_and_totp_catchup() {
    struct DefaultCapsVault;
    impl RecordVault for DefaultCapsVault {
        fn save(
            &mut self,
            _: Draft<String, String>,
            _: Option<Secret>,
            _: &dyn Fn() -> bool,
        ) -> Result<Record, Failure> {
            Err(Failure::Unsupported)
        }
        fn refresh(&mut self) -> Result<Snapshot, Failure> {
            Ok(Snapshot::default())
        }
        fn search(&mut self, _: &str) -> Result<Vec<String>, Failure> {
            Ok(Vec::new())
        }
        fn lock(&mut self) {}
    }
    let snap = Snapshot {
        folders: vec![],
        records: vec![Record {
            id: "r1".into(),
            row: Row {
                has_password: true,
                favourite: false,
                revision: 1,
                fields: Fields {
                    name: "Bank".into(),
                    website: "bank.test".into(),
                    username: "u@bank.test".into(),
                    ..Default::default()
                },
            },
        }],
    };
    let mut def_rt = make_runtime(Desktop::with_records(false, snap, DefaultCapsVault).unwrap());
    def_rt.sender().send(Msg::Navigate(Page::Settings)).unwrap();
    def_rt.advance(Duration::ZERO);
    click(&mut def_rt, "settings-tab-data");
    click(&mut def_rt, "delete-local-vault");
    type_secret(&mut def_rt, "delete-vault-proof", "any-proof");
    click(&mut def_rt, "confirm-delete-vault");
    assert!(def_rt.program.workflows.data.delete_error.is_some());
    assert!(!def_rt.program.workflows.data.vault_deleted);
    assert_eq!(def_rt.program.entry_count(), 1);
    assert_eq!(def_rt.program.page, Some(Page::Settings));

    let mut rt = make_runtime(Desktop::overview(false, true, 4));
    let mut id_item = Login {
        kind: RecordKind::Identity,
        payload: ItemPayload::Identity {
            full_name: "Alex".into(),
            email: "alex@example.test".into(),
            phone: "555-0101".into(),
            address: "10 Cedar Way".into(),
            company: "Northwind".into(),
        },
        title: "Work ID".into(),
        title_lower: "work id".into(),
        initials: "WI".into(),
        ..Default::default()
    };
    let id_idx = rt.program.logins.len();
    Rc::make_mut(&mut rt.program.logins).push(Rc::new(id_item.clone()));
    id_item.kind = RecordKind::SecureNote;
    id_item.title = "Locked Note".into();
    id_item.title_lower = "locked note".into();
    id_item.payload = ItemPayload::SecureNote {
        locked: true,
        body: String::new(),
    };
    let note_idx = rt.program.logins.len();
    Rc::make_mut(&mut rt.program.logins).push(Rc::new(id_item));
    let mut note_sec = Secret::with_capacity(16);
    note_sec.push_str("vault-code-999");
    rt.program.workflows.field_secrets.insert(
        (
            note_idx,
            Workflows::secret_field_key(SecretField::SecureNoteBody),
        ),
        note_sec,
    );
    rt.program.refresh_shown();

    click(&mut rt, "filter");
    click(&mut rt, "kind-filter-identity");
    click(&mut rt, &format!("account-{id_idx}"));
    click(&mut rt, "edit-login");
    type_into(&mut rt, "typed-primary", "Alex Rivera");
    click(&mut rt, "typed-save");
    if let ItemPayload::Identity {
        full_name,
        address,
        company,
        ..
    } = &rt.program.logins[id_idx].payload
    {
        assert_eq!(full_name, "Alex Rivera");
        assert_eq!(address, "10 Cedar Way");
        assert_eq!(company, "Northwind");
    } else {
        panic!("expected identity payload");
    }

    click(&mut rt, "back");
    click(&mut rt, "filter");
    click(&mut rt, "kind-filter-secure-note");
    click(&mut rt, &format!("account-{note_idx}"));
    click(&mut rt, "edit-login");
    assert!(input::node(&rt, "typed-note-lock").is_none());
    let mut cx = Context::default();
    rt.program
        .handle_workflow(WorkflowMsg::TypedToggleLocked, &mut cx);
    click(&mut rt, "typed-save");
    if let ItemPayload::SecureNote { locked, body } = &rt.program.logins[note_idx].payload {
        assert!(*locked);
        assert!(body.is_empty());
    } else {
        panic!("expected secure note payload");
    }

    rt.program.workflows.auth.now_secs = 1_000_000;
    rt.sender()
        .send(Msg::Navigate(Page::Authenticator))
        .unwrap();
    rt.advance(Duration::ZERO);
    assert!(rt.program.workflows.auth.now_secs > 1_700_000_000);
}

fn small_window() -> TestRt {
    let mut rt = Application::new(Desktop::scene(false, true, "list")).into_runtime(
        stylist(
            Stylesheet::parse(&crate::assets::styles()),
            1280.,
            800.,
            false,
        ),
        latticeui::layout::FixedAdvance,
    );
    rt.view_mut().update().unwrap();
    rt
}

fn opened_login_form() -> TestRt {
    let mut rt = small_window();
    click(&mut rt, "add-item");
    click(&mut rt, "add-login");
    click(&mut rt, "login-more");
    rt
}

#[test]
fn keeping_an_edit_returns_to_the_last_field_used() {
    for way in ["keep-editing", "editor-close", "escape"] {
        let mut rt = opened_login_form();
        type_into(&mut rt, "login-title", "Harbor");
        type_into(&mut rt, "login-notes", "Fictional note");
        for field in ["login-notes", "login-more"] {
            if field == "login-more" {
                click(&mut rt, field);
            }
            click(&mut rt, "cancel-login");
            assert!(input::node(&rt, "discard").is_some());
            match way {
                "escape" => send_key(&mut rt, Key::Escape),
                _ => click(&mut rt, way),
            }
            rt.view_mut().update().unwrap();
            assert!(input::node(&rt, "discard").is_none(), "{field}, {way}");
            let node = input::node(&rt, field).unwrap();
            assert_eq!(rt.view().focused(), Some(node), "{field}, {way}");
            assert!(rt.view().visible_bounds(node).is_some(), "{field}, {way}");
        }
    }
}

#[test]
fn closing_a_dropdown_leaves_the_form_where_it_was() {
    let press = |rt: &mut TestRt, id: &str| {
        let bounds = input::node(rt, id)
            .and_then(|node| rt.view().visible_bounds(node))
            .unwrap_or_else(|| panic!("{id} is out of sight"));
        let (x, y) = (bounds.x + bounds.width / 2., bounds.y + bounds.height / 2.);
        crate::dispatch(rt, &Event::PointerMoved { x, y });
        for pressed in [true, false] {
            let button = Button::Left;
            crate::dispatch(rt, &Event::PointerButton { button, pressed });
            rt.view_mut().update().unwrap();
        }
    };
    for trigger in ["login-folder", "login-matching"] {
        for way in ["choose", "keep", "escape", "outside", "trigger"] {
            let mut rt = opened_login_form();
            let form = input::node(&rt, "login-fields").unwrap();
            let field = input::node(&rt, trigger).unwrap();
            rt.view_mut().scroll_into_view(field);
            rt.view_mut().scroll_by(form, 0., 60.);
            rt.view_mut().update().unwrap();
            let before = rt.view().scroll_offset(form);
            assert!(before.1 > 0.);
            press(&mut rt, trigger);
            assert!(input::node(&rt, &format!("{trigger}-list")).is_some());
            match way {
                "choose" => press(&mut rt, &format!("{trigger}-option-1")),
                "keep" => press(&mut rt, &format!("{trigger}-option-0")),
                "escape" => send_key(&mut rt, Key::Escape),
                "outside" => press(&mut rt, "editor-heading"),
                _ => press(&mut rt, trigger),
            }
            rt.view_mut().update().unwrap();
            assert!(input::node(&rt, &format!("{trigger}-list")).is_none());
            assert_eq!(rt.view().scroll_offset(form), before, "{trigger}, {way}");
            assert_eq!(rt.view().focused(), Some(field), "{trigger}, {way}");
        }
    }
}

#[test]
fn a_computer_that_cannot_report_its_screen_lock_warns_and_still_opens() {
    use latticeui::platform::session::{HostState, Monitor};

    let warnings = |unwatched| {
        let mut model = Desktop::overview(false, true, 4);
        model.unwatched_screen = unwatched;
        let mut rt = make_runtime(model);
        rt.sender().send(Msg::Navigate(Page::Settings)).unwrap();
        rt.advance(Duration::ZERO);
        click(&mut rt, "settings-tab-security");
        let in_settings = input::node(&rt, "screen-lock-warning").is_some();
        rt.sender().send(Msg::Lock).unwrap();
        rt.advance(Duration::ZERO);
        assert!(input::node(&rt, "unlock-heading").is_some());
        [
            in_settings,
            input::node(&rt, "screen-lock-warning").is_some(),
        ]
    };
    let (_monitor, session) = Monitor::from_host(HostState::Active);
    assert_eq!(warnings(None), [false, false]);
    assert_eq!(warnings(Some(session)), [true, true]);
}

#[test]
fn a_blocked_start_explains_itself_and_only_offers_to_quit() {
    let mut rt = make_runtime(Desktop::blocked(false, "The vault copy failed."));
    let doc = &rt.view().doc;
    let text: String = doc
        .descendants(doc.root())
        .into_iter()
        .filter_map(|node| doc.text(node))
        .collect();
    assert!(text.contains("Sesame can't open your vault"));
    assert!(text.contains("The vault copy failed."));
    assert!(input::node(&rt, "unlock-password").is_none());
    click(&mut rt, "blocked-quit");
    assert_eq!(rt.program.window_command, Some(WindowCommand::Close));
}

#[test]
fn all_workflow_views_render_at_desktop_and_phone_in_light_and_dark() {
    use latticeui::raster::Canvas;
    use latticeui::style::value::Rgba;

    let scenes = [
        "setup",
        "locked",
        "detail",
        "authenticator",
        "tools",
        "activity",
        "history",
        "trash",
        "backups",
        "security",
        "settings-security",
        "settings-data",
    ];
    let sizes = [(1120usize, 760usize), (390usize, 800usize)];
    let out_dir = std::env::var_os("SESAME_RENDER_OUT").map(std::path::PathBuf::from);

    if let Some(out) = out_dir {
        std::fs::create_dir_all(&out).unwrap();
        let capture_scenes = [
            "icons",
            "blocked",
            "setup",
            "locked",
            "detail",
            "authenticator",
            "tools",
            "settings-security",
            "settings-data",
            "security",
        ];
        for scene in capture_scenes {
            for dark in [false, true] {
                for (w, h) in sizes {
                    let loaded = crate::load();
                    let model = if scene == "icons" {
                        connected::icon_prompt(dark, w > 960)
                    } else if scene == "blocked" {
                        Desktop::blocked(dark, sesame_core::profile_lock::PROFILE_IN_USE)
                    } else {
                        Desktop::scene(dark, w > 960, scene)
                    };
                    let sheet = crate::stylist(loaded.sheet, w as f32, h as f32, dark);
                    let mut rt = Runtime::new(model, sheet, loaded.text);
                    crate::start(&mut rt);
                    let bg = if dark {
                        Rgba::new(0.08, 0.08, 0.09, 1.0)
                    } else {
                        Rgba::WHITE
                    };
                    let mut canvas = Canvas::new(w, h, 1.0, bg);
                    let _ = rt.view_mut().draw(&mut canvas);
                    rt.advance(Duration::from_secs(2));
                    let areas = rt.view_mut().draw(&mut canvas);
                    let _ = areas;
                    let theme = if dark { "dark" } else { "light" };
                    let tag = if w > 960 { "desktop" } else { "phone" };
                    let path = out.join(format!("{scene}-{tag}-{theme}.ppm"));
                    let mut bytes = Vec::with_capacity(32 + w * h * 3);
                    bytes.extend_from_slice(format!("P6\n{w} {h}\n255\n").as_bytes());
                    for y in 0..h {
                        for x in 0..w {
                            let [r, g, b, _] = canvas.pixel(x, y);
                            bytes.push(r);
                            bytes.push(g);
                            bytes.push(b);
                        }
                    }
                    std::fs::write(&path, bytes).unwrap();
                }
            }
        }
        return;
    }

    for scene in scenes {
        for dark in [false, true] {
            for (w, h) in sizes {
                let model = Desktop::scene(dark, w > 960, scene);
                let sheet = Stylesheet::parse(include_str!("../../design/base.css"));
                let stylist = crate::stylist(sheet, w as f32, h as f32, dark);
                let mut rt =
                    Application::new(model).into_runtime(stylist, latticeui::layout::FixedAdvance);
                let mut canvas = Canvas::new(w, h, 1.0, Rgba::WHITE);
                let areas = rt.view_mut().draw(&mut canvas);
                assert!(!areas.is_empty(), "empty draw for {scene} {w}x{h}");
            }
        }
    }
}

fn finish_copy(rt: &mut TestRt) {
    let result = rt.program.copy.result(true).unwrap();
    rt.sender().send(result).unwrap();
    rt.advance(Duration::ZERO);
    rt.view_mut().update().unwrap();
}

fn confirming(rt: &TestRt) -> Vec<String> {
    let doc = &rt.view().doc;
    vault_nodes(rt, "copied")
        .into_iter()
        .map(|node| {
            doc.element(node)
                .unwrap()
                .get_attr("aria-label")
                .unwrap()
                .into()
        })
        .collect()
}

pub(crate) fn alert(rt: &TestRt) -> Option<String> {
    let doc = &rt.view().doc;
    let shown = vault_nodes(rt, "toast").into_iter().next()?;
    let words = doc
        .descendants(shown)
        .into_iter()
        .find(|&node| doc.element(node).is_some_and(|element| element.tag == "p"))?;
    Some(
        doc.descendants(words)
            .into_iter()
            .filter_map(|node| doc.text(node))
            .collect(),
    )
}

#[test]
fn a_copy_from_elsewhere_never_marks_the_open_item() {
    let mut rt = make_runtime(Desktop::scene(false, true, "detail"));
    let open = rt.program.selected_index().unwrap();
    click(&mut rt, "copy-password");
    finish_copy(&mut rt);
    assert_eq!(confirming(&rt), ["Copy password"]);
    rt.program.copy.begin_from(
        "Password copied",
        crate::details::CopiedFrom::Secret(open + 1, backend::SecretField::Password),
    );
    finish_copy(&mut rt);
    assert!(confirming(&rt).is_empty());
    let title = rt.program.logins[open + 1].title.clone();
    assert_eq!(alert(&rt), Some(format!("{title} password copied")));
}

#[test]
fn a_copy_from_the_list_or_a_shown_note_is_confirmed_on_screen() {
    let mut rt = make_runtime(Desktop::scene(false, true, "list"));
    rt.program.copy.begin_from(
        "Password copied",
        crate::details::CopiedFrom::Secret(0, backend::SecretField::Password),
    );
    finish_copy(&mut rt);
    let title = rt.program.logins[0].title.clone();
    assert_eq!(alert(&rt), Some(format!("{title} password copied")));
    let mut rt = make_runtime(Desktop::scene(false, true, "detail"));
    rt.program.copy.begin("Note copied");
    finish_copy(&mut rt);
    assert!(confirming(&rt).is_empty());
    assert_eq!(alert(&rt).as_deref(), Some("Note copied"));
}

#[test]
fn one_code_card_confirms_when_two_share_an_issuer() {
    let mut model = Desktop::scene(false, true, "authenticator");
    let issuer = model.workflows.auth.entries[0].issuer.clone();
    model.workflows.auth.entries[1].issuer = issuer;
    let id = model.workflows.auth.entries[1].id;
    let mut rt = make_runtime(model);
    click(&mut rt, &format!("totp-copy-{id}"));
    finish_copy(&mut rt);
    assert_eq!(vault_nodes(&rt, "copied").len(), 1);
}

#[test]
fn recent_items_stay_within_reach_in_a_narrow_window() {
    let mut rt = make_runtime(Desktop::scene(false, false, "list"));
    let plain = rt
        .program
        .logins
        .iter()
        .position(|login| !login.favourite && !login.deleted)
        .unwrap();
    let id = format!("recent-{plain}");
    assert!(input::node(&rt, &id).is_none());
    click(&mut rt, &format!("account-{plain}"));
    click(&mut rt, "back");
    rt.view_mut().update().unwrap();
    click(&mut rt, &id);
    assert_eq!(rt.program.selected_index(), Some(plain));
    click(&mut rt, "back");
    let favourite = rt
        .program
        .logins
        .iter()
        .position(|login| login.favourite && !login.deleted)
        .unwrap();
    click(&mut rt, &format!("pass-{favourite}"));
    assert_eq!(rt.program.selected_index(), Some(favourite));
    click(&mut rt, "back");
    assert!(input::node(&rt, &format!("pass-{favourite}")).is_some());
    assert!(input::node(&rt, &format!("recent-{favourite}")).is_none());
}

#[test]
fn the_filter_menu_lists_only_logins_that_need_a_look() {
    let mut rt = make_runtime(Desktop::scene(false, true, "list"));
    click(&mut rt, "filter");
    click(&mut rt, "filter-flagged");
    let shown = rt.program.shown_indices().to_vec();
    assert!(!shown.is_empty() && shown.len() < rt.program.logins.len());
    assert!(shown.iter().all(|&i| rt.program.logins[i].needs_work));
    assert_eq!(shown.len(), rt.program.findings());
    let missing = shown
        .iter()
        .copied()
        .find(|&i| rt.program.logins[i].site.is_empty())
        .unwrap();
    click(&mut rt, &format!("account-{missing}"));
    assert!(screen_text(&rt, "Website missing"));
}

#[test]
fn only_the_copied_row_confirms_and_only_after_success() {
    for success in [true, false] {
        let mut rt = make_runtime(Desktop::scene(false, true, "detail"));
        let copied = |rt: &TestRt, id: &str| {
            let node = input::node(rt, id).unwrap();
            rt.view().doc.element(node).unwrap().has_class("copied")
        };
        click(&mut rt, "copy-password");
        assert!(!copied(&rt, "copy-password"));
        let result = rt.program.copy.result(success).unwrap();
        rt.sender().send(result).unwrap();
        rt.advance(Duration::ZERO);
        rt.view_mut().update().unwrap();
        assert_eq!(copied(&rt, "copy-password"), success);
        assert!(!copied(&rt, "copy-username"));
        rt.advance(Duration::from_secs(4));
        rt.view_mut().update().unwrap();
        assert!(!copied(&rt, "copy-password"));
    }
}

fn vault_nodes(rt: &TestRt, class: &str) -> Vec<usize> {
    let doc = &rt.view().doc;
    doc.descendants(doc.root())
        .into_iter()
        .filter(|&n| doc.element(n).is_some_and(|e| e.has_class(class)))
        .collect()
}

#[test]
fn vault_design_lock_delay_and_security_summary_follow_the_model() {
    let mut model = Desktop::scene(false, true, "list");
    model.findings_count = 1;
    model.workflows.security_prefs.auto_lock_minutes = 10;
    let mut rt = make_runtime(model);
    let lock = vault_nodes(&rt, "lock-button")[0];
    let security = input::node(&rt, "nav-security").unwrap();
    let doc = &rt.view().doc;
    let delay = input::node(&rt, "lock-delay").unwrap();
    assert!(doc.descendants(lock).contains(&delay));
    assert!(
        doc.children(delay)
            .iter()
            .any(|&n| doc.text(n) == Some("Auto-lock after 10 min"))
    );
    assert!(
        doc.element(lock)
            .unwrap()
            .get_attr("aria-keyshortcuts")
            .is_some()
    );
    assert_eq!(
        doc.element(lock).unwrap().get_attr("aria-describedby"),
        Some("lock-delay")
    );
    assert!(vault_nodes(&rt, "sidebar-build").is_empty());
    assert_eq!(
        doc.element(security).unwrap().get_attr("aria-label"),
        Some("Security, 1 login needs a look")
    );
    let tree = rt.accessibility("Preview", true);
    let lock_node = tree
        .nodes
        .iter()
        .map(|(_, n)| n)
        .find(|n| n.label() == Some("Lock vault"))
        .unwrap();
    assert_eq!(lock_node.description(), Some("Auto-lock after 10 min"));
    assert_eq!(
        lock_node.keyboard_shortcut(),
        Some(if cfg!(target_os = "macos") {
            "Meta+L"
        } else {
            "Control+L"
        })
    );
    let summary = vault_nodes(&rt, "security-summary-button")[0];
    rt.apply(vec![Action::Click(summary)]);
    assert_eq!(rt.program.page(), Some(Page::Security));
    let lock = vault_nodes(&rt, "lock-button")[0];
    rt.apply(vec![Action::Click(lock)]);
    assert!(rt.program.page().is_none());
}

#[test]
fn vault_design_rows_keep_warnings_and_record_icons_with_the_right_item() {
    let mut model = Desktop::scene(false, false, "list");
    let items = Rc::make_mut(&mut model.logins);
    let first = Rc::make_mut(&mut items[0]);
    first.needs_work = true;
    first.username = "Very long fictional username".repeat(12);
    let note = Rc::make_mut(&mut items[1]);
    note.kind = RecordKind::SecureNote;
    note.site.clear();
    note.username.clear();
    let mut rt = make_runtime(model);
    let doc = &rt.view().doc;
    let row = input::node(&rt, "account-0").unwrap();
    let details = vault_nodes(&rt, "entry-details")
        .into_iter()
        .find(|&n| doc.parent(n) == Some(row))
        .unwrap();
    for class in ["entry-title", "entry-warning"] {
        assert!(
            vault_nodes(&rt, class)
                .iter()
                .any(|&n| doc.parent(n) == Some(details))
        );
    }
    let warning = vault_nodes(&rt, "entry-warning")
        .into_iter()
        .find(|&n| doc.parent(n) == Some(details))
        .unwrap();
    assert_eq!(
        doc.element(warning).unwrap().get_attr("aria-label"),
        Some("Needs a look")
    );
    assert_eq!(
        doc.element(row).unwrap().get_attr("aria-describedby"),
        Some("entry-warning-0")
    );
    assert!(
        vault_nodes(&rt, "website-icon-content")
            .iter()
            .any(|&n| doc.descendants(row).contains(&n))
    );
    let row = input::node(&rt, "account-1").unwrap();
    assert!(
        doc.element(row)
            .unwrap()
            .get_attr("aria-label")
            .unwrap()
            .ends_with(", Secure note")
    );
    assert!(
        doc.descendants(row)
            .iter()
            .any(|&n| doc.text(n) == Some("Secure note"))
    );
    let expected = crate::icons::graphic("note").unwrap();
    let avatar = vault_nodes(&rt, "entry-avatar")
        .into_iter()
        .find(|&n| doc.parent(n) == Some(row))
        .unwrap();
    assert!(doc.descendants(avatar).iter().any(|&n| {
        doc.element(n)
            .is_some_and(|e| e.graphic.as_ref() == Some(&expected))
    }));
    click(&mut rt, "account-1");
    let avatar = vault_nodes(&rt, "large-entry")[0];
    let doc = &rt.view().doc;
    assert!(doc.descendants(avatar).iter().any(|&n| {
        doc.element(n)
            .is_some_and(|e| e.graphic.as_ref() == Some(&expected))
    }));
}

#[test]
fn vault_design_one_add_trigger_supports_keyboard_and_lock() {
    let sheet = Stylesheet::parse(
        "
        .app-chrome,.sidebar,.sr-only,.panel-heading{display:none}
        .vault-view-header,.vault-list-tools{display:flex;height:48px}
        .choice-menu{position:absolute;display:grid;align-content:start}
        button{height:32px;width:140px}
    ",
    );
    let mut rt = Application::new(Desktop::scene(false, true, "list")).into_runtime(
        stylist(sheet, 1120., 760., false),
        latticeui::layout::FixedAdvance,
    );
    rt.view_mut().update().unwrap();
    assert!(input::node(&rt, "new-typed-item").is_none());
    assert!(input::node(&rt, "toggle-folder-form").is_none());
    click(&mut rt, "add-item");
    assert_eq!(rt.view().focused(), input::node(&rt, "add-login"));
    send_key(&mut rt, Key::End);
    assert_eq!(rt.view().focused(), input::node(&rt, "add-custom-record"));
    send_key(&mut rt, Key::Escape);
    assert_eq!(rt.view().focused(), input::node(&rt, "add-item"));
    click(&mut rt, "add-item");
    click(&mut rt, "sort");
    assert!(input::node(&rt, "add-login").is_none());
    assert!(input::node(&rt, "sort-0").is_some());
    click(&mut rt, "filter");
    assert!(input::node(&rt, "sort-0").is_none());
    assert!(input::node(&rt, "filter-1").is_some());
    send_key(&mut rt, Key::Escape);
    click(&mut rt, "select");
    assert!(input::node(&rt, "add-item").is_none());
    click(&mut rt, "select");
    click(&mut rt, "add-item");
    rt.sender().send(Msg::Lock).unwrap();
    rt.advance(Duration::ZERO);
    assert!(input::node(&rt, "add-login").is_none());
    assert!(rt.program.page().is_none());
}

fn only_kind(rt: &mut TestRt, kind: RecordKind) {
    rt.sender().send(Msg::KindFilter(Some(kind))).unwrap();
    rt.advance(Duration::ZERO);
    rt.view_mut().update().unwrap();
}

#[test]
fn the_filter_menu_lists_only_the_kinds_the_vault_holds() {
    let mut rt = make_runtime(Desktop::scene(false, true, "list"));
    click(&mut rt, "filter");
    assert!(input::node(&rt, "filter-1").is_some());
    assert!(input::node(&rt, "kind-filter-all").is_none());
    assert!(!screen_text(&rt, "Item type"));
    send_key(&mut rt, Key::Escape);

    click(&mut rt, "add-item");
    click(&mut rt, "add-card");
    type_into(&mut rt, "typed-title", "Fictional card");
    click(&mut rt, "typed-save");
    click(&mut rt, "back");
    click(&mut rt, "filter");
    for held in ["all", "login", "card"] {
        assert!(input::node(&rt, &format!("kind-filter-{held}")).is_some());
    }
    for missing in ["wifi", "secure-note", "identity"] {
        assert!(input::node(&rt, &format!("kind-filter-{missing}")).is_none());
    }
    click(&mut rt, "kind-filter-card");
    assert_eq!(rt.program.shown_count(), 1);

    let card = rt.program.shown_indices()[0];
    Rc::make_mut(&mut Rc::make_mut(&mut rt.program.logins)[card]).deleted = true;
    rt.program.refresh_shown();
    click(&mut rt, "filter");
    assert!(input::node(&rt, "kind-filter-card").is_some());
    click(&mut rt, "kind-filter-all");
    click(&mut rt, "filter");
    assert!(input::node(&rt, "kind-filter-all").is_none());
}

#[test]
fn vault_design_filter_recovery_keeps_the_search() {
    let mut rt = make_runtime(Desktop::scene(false, true, "list"));
    type_into(&mut rt, "vault-search", "google");
    click(&mut rt, "filter");
    click(&mut rt, "filter-1");
    only_kind(&mut rt, RecordKind::SecureNote);
    assert_eq!(rt.program.shown_count(), 0);
    click(&mut rt, "clear-kind-filter");
    assert_eq!(rt.program.list.collection, Collection::Favourites);
    assert_eq!(rt.program.shown_count(), 1);
    only_kind(&mut rt, RecordKind::SecureNote);
    click(&mut rt, "clear-collection-filter");
    assert_eq!(rt.program.list.kind_filter, Some(RecordKind::SecureNote));
    assert_eq!(rt.program.shown_count(), 0);
    click(&mut rt, "reset-results");
    assert_eq!(rt.program.query(), "google");
    assert_eq!(rt.program.shown_count(), 2);
    assert!(rt.program.list.kind_filter.is_none());
    click(&mut rt, "filter");
    click(&mut rt, "filter-1");
    only_kind(&mut rt, RecordKind::SecureNote);
    click(&mut rt, "reset-results");
    assert_eq!(rt.program.list.collection, Collection::All);
    assert_eq!(rt.program.shown_count(), 2);
    only_kind(&mut rt, RecordKind::SecureNote);
    rt.sender().send(Msg::Lock).unwrap();
    rt.advance(Duration::ZERO);
    assert!(rt.program.list.kind_filter.is_none());
}

#[test]
fn vault_design_retired_preview_rebuilds_cleared_results() {
    let mut rt = make_runtime(Desktop::scene(false, true, "list"));
    let expected = rt.program.list.order.keys().to_vec();
    assert!(!expected.is_empty());
    type_into(&mut rt, "vault-search", "google");
    only_kind(&mut rt, RecordKind::SecureNote);
    assert_eq!(rt.program.shown_count(), 0);
    rt.program.document_retired();
    assert!(rt.program.query().is_empty());
    assert!(rt.program.list.kind_filter.is_none());
    assert_eq!(rt.program.list.order.keys(), expected);
}

#[test]
fn vault_design_retired_connected_vault_discards_rows() {
    let (vault, snap, _state) = CapableVault::new();
    let mut model = Desktop::with_records(false, snap, vault).unwrap();
    assert_eq!(model.shown_count(), 2);
    model.document_retired();
    assert!(model.logins.is_empty());
    assert_eq!(model.shown_count(), 0);
}

#[test]
fn vault_design_empty_vault_saves_a_first_note() {
    let mut rt = make_runtime(Desktop::overview(true, true, 0));
    click(&mut rt, "add-item");
    click(&mut rt, "add-secure-note");
    type_into(&mut rt, "typed-title", "Archive");
    type_into(&mut rt, "typed-primary", "Fictional note");
    click(&mut rt, "typed-save");
    assert_eq!(rt.program.shown_count(), 1);
    let body = input::node(&rt, "secure-note-plain").unwrap();
    let doc = &rt.view().doc;
    assert!(
        doc.descendants(body)
            .into_iter()
            .any(|n| doc.text(n) == Some("Fictional note"))
    );
}

#[test]
fn vault_design_empty_connected_vault_only_offers_login() {
    let (vault, mut snap, state) = CapableVault::new();
    state.lock().unwrap().records.clear();
    snap.records.clear();
    let model = Desktop::with_records(false, snap, vault).unwrap();
    let (mut rt, _host) = make_monitored_runtime(model);
    assert_eq!(vault_nodes(&rt, "empty-workspace").len(), 1);
    assert!(input::node(&rt, "add-item").is_none());
    click(&mut rt, "add-login");
    assert!(rt.program.editing());
}

#[test]
fn vault_design_empty_vault_offers_a_first_login() {
    let mut rt = make_runtime(Desktop::overview(false, false, 0));
    assert!(input::node(&rt, "vault-search").is_none());
    assert!(input::node(&rt, "filter").is_none());
    assert_eq!(vault_nodes(&rt, "empty-workspace").len(), 1);
    click(&mut rt, "add-item");
    click(&mut rt, "add-login");
    assert!(rt.program.editing());
}

#[test]
fn vault_design_warning_marks_only_the_flagged_row_and_keeps_its_subtitle() {
    let mut model = Desktop::scene(false, false, "list");
    let items = Rc::make_mut(&mut model.logins);
    Rc::make_mut(&mut items[0]).needs_work = true;
    Rc::make_mut(&mut items[1]).needs_work = false;
    let sheet = Stylesheet::parse(
        "
        .app-chrome,.sidebar,.sr-only,.panel-heading{display:none}
        .entry-details{display:flex;width:200px;container-type:inline-size}
        .entry-row{display:flex;height:56px}.entry-row-main{display:flex;width:280px}
        .entry-list{height:400px;overflow:auto}
    ",
    );
    let mut style = stylist(sheet, 390., 800., false);
    style.add_stylesheet(Stylesheet::parse(include_str!("../../design/vault.css")));
    let mut rt = Application::new(model).into_runtime(style, latticeui::layout::FixedAdvance);
    rt.view_mut().update().unwrap();
    let opacity = |rt: &TestRt, index| {
        let row = input::node(rt, &format!("account-{index}")).unwrap();
        let doc = &rt.view().doc;
        let subtitle = doc
            .descendants(row)
            .into_iter()
            .find(|&n| {
                doc.element(n)
                    .is_some_and(|e| e.has_class("entry-subtitle"))
            })
            .unwrap();
        rt.view()
            .frame()
            .unwrap()
            .styles
            .style(subtitle)
            .unwrap()
            .opacity
    };
    for index in 0..=1 {
        let row = input::node(&rt, &format!("account-{index}")).unwrap();
        rt.view_mut().focus(Some(row), true);
        rt.view_mut().update().unwrap();
        assert_eq!(opacity(&rt, 0), 1.);
        assert_eq!(opacity(&rt, 1), 1.);
    }
    assert!(input::node(&rt, "entry-warning-0").is_some());
    assert!(input::node(&rt, "entry-warning-1").is_none());
}

#[test]
fn vault_design_saved_note_has_no_empty_account_message() {
    let mut rt = make_runtime(Desktop::scene(false, true, "list"));
    only_kind(&mut rt, RecordKind::Login);
    click(&mut rt, "add-item");
    click(&mut rt, "add-secure-note");
    type_into(&mut rt, "typed-title", "Archive");
    type_into(&mut rt, "typed-primary", "Fictional note");
    click(&mut rt, "typed-save");
    let doc = &rt.view().doc;
    assert!(input::node(&rt, "secure-note-plain").is_some());
    assert!(
        !doc.descendants(doc.root())
            .into_iter()
            .any(|n| doc.text(n) == Some("No notes saved for this account."))
    );
    click(&mut rt, "back");
    assert_eq!(
        rt.program.store.notice,
        Some("This item doesn't match the current filters.")
    );
}

#[test]
fn vault_design_sidebar_hover_follows_motion_preference() {
    use latticeui::{raster::Canvas, style::value::Rgba};
    for reduced in [false, true] {
        let sheet = Stylesheet::parse(
            "
            .app-chrome,.sidebar-brand,.sr-only,.workspace {display:none}
            .sidebar nav button {display:block;width:160px;height:40px;background:white}
            .sidebar nav button:hover {background:green}
            .sidebar svg {height:16px;width:16px}
        ",
        );
        let mut style = stylist(sheet, 1120., 760., false);
        for css in [
            include_str!("../../design/tokens.css"),
            include_str!("../../design/base.css"),
        ] {
            style.add_stylesheet(Stylesheet::parse(css));
        }
        style.env.reduced_motion = reduced;
        let mut rt = Application::new(Desktop::scene(false, true, "list"))
            .into_runtime(style, latticeui::layout::FixedAdvance);
        let mut c = Canvas::new(1120, 760, 1., Rgba::WHITE);
        rt.view_mut().draw(&mut c);
        let nav = input::node(&rt, "nav-security").unwrap();
        let b = rt
            .view()
            .frame()
            .unwrap()
            .layout
            .get(nav)
            .unwrap()
            .border_box;
        rt.event(&Event::PointerMoved {
            x: b.x + b.width * 0.5,
            y: b.y + b.height * 0.5,
        });
        rt.view_mut().draw(&mut c);
        assert!(
            rt.view()
                .doc
                .state(nav)
                .contains(latticeui::dom::State::HOVER)
        );
        assert_eq!(rt.view().motion().transition_count() > 0, !reduced);
        rt.advance(Duration::from_secs(1));
        rt.view_mut().draw(&mut c);
        assert_eq!(rt.view().motion().transition_count(), 0);
    }
}

#[test]
fn vault_design_long_title_wraps_before_the_detail_actions() {
    let mut model = Desktop::scene(false, false, "detail");
    let i = model.list.selected.unwrap();
    let login = Rc::make_mut(&mut Rc::make_mut(&mut model.logins)[i]);
    login.title = "Archive".repeat(12);
    let mut style=stylist(Stylesheet::parse("
        .app-chrome,.sidebar,.sr-only,.vault-view-header,.entry-list-panel,.panel-resizer {display:none}
        .login-title-row{display:flex;width:220px;align-items:center;gap:8px}
        .login-title-row > div:nth-child(2){min-width:0}
        .login-title-row h2{margin:0;font-size:18px;line-height:24px}
        .entry-avatar{flex:none;width:24px}
        .login-title-actions{display:flex;flex:none}
        .login-title-actions button{width:32px;height:32px}
    "),320.,600.,false);
    style.add_stylesheet(Stylesheet::parse(include_str!("../../design/vault.css")));
    let mut rt = Application::new(model).into_runtime(style, latticeui::text::SystemText::new());
    rt.view_mut().update().unwrap();
    let view = rt.view();
    let doc = &view.doc;
    let title = doc
        .descendants(doc.root())
        .into_iter()
        .find(|&n| {
            doc.element(n).is_some_and(|el| el.tag == "h2")
                && doc.ancestors(n).any(|p| {
                    doc.element(p)
                        .is_some_and(|el| el.has_class("login-title-row"))
                })
        })
        .unwrap();
    let rect = view.frame().unwrap().layout.get(title).unwrap().border_box;
    assert!(rect.height > 24.);
    for id in ["toggle-favourite", "edit-login"] {
        let n = input::node(&rt, id).unwrap();
        let bounds = view.visible_bounds(n).unwrap();
        assert!(rect.x + rect.width <= bounds.x && bounds.x + bounds.width <= 320.);
        let hit = view
            .hit_test(
                bounds.x + bounds.width * 0.5,
                bounds.y + bounds.height * 0.5,
            )
            .unwrap();
        assert!(hit == n || doc.ancestors(hit).any(|p| p == n));
    }
}

#[test]
fn vault_design_real_presses_switch_only_between_menu_triggers() {
    use latticeui::platform::Button;
    let sheet = Stylesheet::parse(
        "
        .app-chrome,.sidebar,.sr-only,.panel-heading{display:none}
        .vault-view-header,.vault-list-tools{display:flex;height:48px}
        .choice-menu{position:absolute;width:168px;display:grid;align-content:start}
        button{height:32px;width:140px;overflow:hidden}
        svg{width:16px;height:16px;pointer-events:none}
        #add-item,#sort,#filter,#select{position:fixed;top:8px}
        #add-item{left:10px}#sort{left:210px}#filter{left:410px}#select{left:610px}
    ",
    );
    let mut rt = Application::new(Desktop::scene(false, true, "list")).into_runtime(
        stylist(sheet, 1120., 760., false),
        latticeui::layout::FixedAdvance,
    );
    rt.view_mut().update().unwrap();
    let press = |rt: &mut TestRt, id: &str, touch: bool| {
        let n = input::node(rt, id).unwrap();
        let b = rt.view().visible_bounds(n).unwrap();
        let (x, y) = (b.x + b.width * 0.5, b.y + b.height * 0.5);
        let hit = rt.view().hit_test(x, y).unwrap();
        assert!(
            hit == n || rt.view().doc.ancestors(hit).any(|p| p == n),
            "{id} {b:?} hit {:?}",
            rt.view().doc.element(hit).unwrap().id
        );
        if touch {
            rt.event(&Event::TouchDown { id: 1, x, y });
            rt.event(&Event::TouchUp { id: 1 });
        } else {
            rt.event(&Event::PointerMoved { x, y });
            for pressed in [true, false] {
                rt.event(&Event::PointerButton {
                    button: Button::Left,
                    pressed,
                });
            }
        }
        rt.view_mut().update().unwrap();
    };
    press(&mut rt, "add-item", false);
    assert_eq!(rt.program.list.menu, Some(VaultMenu::Add));
    press(&mut rt, "filter", false);
    assert_eq!(rt.program.list.menu, Some(VaultMenu::Filter));
    let add = input::node(&rt, "add-item").unwrap();
    let bounds = rt.view().visible_bounds(add).unwrap();
    rt.event(&Event::TouchDown {
        id: 1,
        x: bounds.x + 10.,
        y: bounds.y + 10.,
    });
    rt.event(&Event::TouchCancel);
    rt.event(&Event::TouchUp { id: 1 });
    assert_eq!(rt.program.list.menu, Some(VaultMenu::Filter));
    press(&mut rt, "sort", true);
    assert_eq!(rt.program.list.menu, Some(VaultMenu::Sort));
    press(&mut rt, "select", false);
    assert_eq!(rt.program.list.menu, None);
    assert!(rt.program.bulk.is_none());
    press(&mut rt, "select", false);
    assert!(rt.program.bulk.is_some());
    press(&mut rt, "filter", false);
    assert!(input::node(&rt, "add-item").is_none());
    assert_eq!(rt.program.list.menu, Some(VaultMenu::Filter));
    press(&mut rt, "filter", false);
    assert_eq!(rt.program.list.menu, None);
    assert!(!rt.program.editing());
    assert!(rt.program.bulk.is_some());
}

#[test]
fn vault_design_accessibility_describes_only_the_flagged_row() {
    for wide in [false, true] {
        let mut model = Desktop::scene(false, wide, "list");
        let items = Rc::make_mut(&mut model.logins);
        Rc::make_mut(&mut items[0]).needs_work = true;
        Rc::make_mut(&mut items[1]).needs_work = false;
        let mut rt = make_runtime(model);
        let tree = rt.accessibility("Preview", true);
        for (index, expected) in [(0, Some("Needs a look")), (1, None)] {
            let n = input::node(&rt, &format!("account-{index}")).unwrap();
            let id = rt.view().doc.handle(n).unwrap().generation();
            let (_, button) = tree.nodes.iter().find(|(node, _)| node.0 == id).unwrap();
            assert_eq!(button.description(), expected);
        }
    }
}

#[test]
fn attached_setup_and_recovery_cannot_use_demo_actions() {
    let (vault, snap, _) = CapableVault::new();
    let mut model = Desktop::with_records(false, snap, vault).unwrap();
    model.page = None;
    model.workflows.setup.stage = SetupStage::CreatePassword;
    let (mut rt, _host) = make_monitored_runtime(model);
    type_secret(&mut rt, "setup-password", "fictional-orchard-valley-393");
    type_secret(&mut rt, "setup-confirm", "fictional-orchard-valley-393");
    click(&mut rt, "setup-create");
    assert!(rt.program.workflows.setup.recovery_kit.is_empty());
    assert!(rt.program.page.is_none());
}

#[test]
fn attached_settings_never_offer_demo_recovery() {
    let (vault, snap, _) = CapableVault::new();
    let model = Desktop::with_records(false, snap, vault).unwrap();
    let (mut rt, _host) = make_monitored_runtime(model);
    rt.sender().send(Msg::Navigate(Page::Settings)).unwrap();
    rt.advance(Duration::ZERO);
    click(&mut rt, "settings-tab-security");
    assert!(input::node(&rt, "settings-export-recovery").is_none());
    assert!(input::node(&rt, "settings-replace-recovery").is_none());
    assert!(rt.program.workflows.security_prefs.recovery_kit.is_empty());
}

struct PendingHost {
    refuses: Option<Failure>,
    entered: mpsc::Sender<()>,
    resume: mpsc::Receiver<()>,
}

impl backend::SignIn for PendingHost {
    fn open(&mut self, _: Secret, _: &dyn Fn() -> bool) -> Result<backend::Admission, Failure> {
        Ok(backend::Admission::Complete)
    }
    fn create(&mut self, _: Secret, _: &dyn Fn() -> bool) -> Result<Secret, Failure> {
        self.entered.send(()).unwrap();
        self.resume.recv_timeout(Duration::from_secs(5)).unwrap();
        Ok("fictional".into())
    }
    fn replace_pending_kit(&mut self, _: &dyn Fn() -> bool) -> Result<Secret, Failure> {
        Err(Failure::Denied)
    }
    fn confirm(&mut self, _: Secret, _: &dyn Fn() -> bool) -> Result<(), Failure> {
        Err(Failure::Denied)
    }
    fn pin_enabled(&self) -> Result<bool, Failure> {
        Ok(false)
    }
    fn change_pin(
        &mut self,
        change: backend::PinChange,
        _: &dyn Fn() -> bool,
    ) -> Result<backend::PinOutcome, Failure> {
        self.entered.send(()).unwrap();
        self.resume.recv_timeout(Duration::from_secs(5)).unwrap();
        if let Some(failure) = self.refuses.clone() {
            return Err(failure);
        }
        Ok(match change {
            backend::PinChange::Set { .. } => backend::PinOutcome::Enabled,
            backend::PinChange::Remove { .. } => backend::PinOutcome::Removed {
                key_changed: true,
                backups_remaining: Some(0),
            },
        })
    }
}

fn paused_sign_in(create: bool) -> (TestRt, HostSession, mpsc::Receiver<()>, mpsc::Sender<()>) {
    paused_host(create, None)
}

fn paused_host(
    create: bool,
    refuses: Option<Failure>,
) -> (TestRt, HostSession, mpsc::Receiver<()>, mpsc::Sender<()>) {
    let (vault, _, _) = CapableVault::new();
    let (entered, started) = mpsc::channel();
    let (release, resume) = mpsc::channel();
    let (monitor, session) = Monitor::from_host(HostState::Active);
    let mut rt = Application::with_sign_in(
        false,
        vault,
        PendingHost {
            refuses,
            entered,
            resume,
        },
        None,
        create,
        monitor,
    )
    .into_runtime(
        stylist(Stylesheet::parse(""), 1120., 760., false),
        latticeui::layout::FixedAdvance,
    );
    rt.view_mut().update().unwrap();
    (rt, session, started, release)
}

#[test]
fn setup_lock_discards_a_late_kit_and_prevents_repeated_creation() {
    let (mut rt, mut host, started, release) = paused_sign_in(true);
    let stale = rt.sender();
    click(&mut rt, "setup-start");
    for id in ["setup-password", "setup-confirm"] {
        type_secret(&mut rt, id, "fictional-orchard-valley-393");
    }
    let create = input::node(&rt, "setup-create").unwrap();
    rt.apply(vec![Action::Click(create), Action::Click(create)]);
    started.recv_timeout(Duration::from_secs(2)).unwrap();
    host.notify(HostState::Blocked);
    host.notify(HostState::Active);
    assert!(rt.advance(Duration::ZERO).session_reset);
    release.send(()).unwrap();
    pump_worker(&mut rt);
    assert!(stale.send(Msg::Refresh).is_err());
    assert!(started.try_recv().is_err());
    assert!(rt.program.page.is_none());
    assert!(input::node(&rt, "master-password").is_some());
    assert!(input::node(&rt, "setup-recovery-kit").is_none());
    assert!(rt.program.workflows.setup.recovery_kit.is_empty());
}

#[test]
fn device_pin_form_forgets_secrets_and_late_approval() {
    let (mut rt, mut host, started, release) = paused_sign_in(false);
    type_secret(&mut rt, PASSWORD_ID, "fictional");
    click(&mut rt, "unlock-vault");
    pump_worker(&mut rt);
    rt.sender().send(Msg::Navigate(Page::Settings)).unwrap();
    rt.advance(Duration::ZERO);
    click(&mut rt, "settings-tab-security");
    assert!(input::node(&rt, "submit-change-password").is_none());
    assert!(input::node(&rt, "toggle-strict-presence").is_none());
    assert!(input::node(&rt, "toggle-screen-capture").is_none());
    click(&mut rt, "open-pin");
    type_secret(&mut rt, "device-password", "fictional");
    type_secret(&mut rt, "device-pin", "135790");
    click(&mut rt, "settings-tab-general");
    let prefs = &rt.program.workflows.security_prefs;
    assert!(prefs.device.password.is_empty() && prefs.device.pin.is_empty());
    click(&mut rt, "settings-tab-security");
    click(&mut rt, "open-pin");
    type_secret(&mut rt, "device-password", "fictional");
    type_secret(&mut rt, "device-pin", "135790");
    type_secret(&mut rt, "device-confirm", "135790");
    let save = input::node(&rt, "save-device-pin").unwrap();
    rt.apply(vec![Action::Click(save), Action::Click(save)]);
    started.recv_timeout(Duration::from_secs(2)).unwrap();
    let fields = &rt.program.workflows.security_prefs.device;
    assert!(fields.password.is_empty() && fields.pin.is_empty() && fields.confirm.is_empty());
    host.notify(HostState::Blocked);
    host.notify(HostState::Active);
    assert!(rt.advance(Duration::ZERO).session_reset);
    release.send(()).unwrap();
    pump_worker(&mut rt);
    assert!(started.try_recv().is_err());
    assert!(rt.program.page.is_none());
    assert!(!rt.program.workflows.security_prefs.pin_enabled);
    assert!(rt.program.workflows.security_prefs.device.notice.is_none());
}

#[test]
fn a_pin_change_that_fails_says_so_after_the_form_was_left() {
    for (elsewhere, fails_while_away) in [
        ("settings-tab-general", false),
        ("settings-tab-general", true),
        ("nav-trash", false),
        ("nav-trash", true),
    ] {
        let (mut rt, _host, started, release) = paused_host(false, Some(Failure::Storage));
        type_secret(&mut rt, PASSWORD_ID, "fictional");
        click(&mut rt, "unlock-vault");
        pump_worker(&mut rt);
        let open_tab = |rt: &mut TestRt| {
            rt.sender().send(Msg::Navigate(Page::Settings)).unwrap();
            rt.advance(Duration::ZERO);
            click(rt, "settings-tab-security");
        };
        open_tab(&mut rt);
        click(&mut rt, "open-pin");
        type_secret(&mut rt, "device-password", "fictional");
        type_secret(&mut rt, "device-pin", "135790");
        type_secret(&mut rt, "device-confirm", "135790");
        click(&mut rt, "save-device-pin");
        started.recv_timeout(Duration::from_secs(2)).unwrap();
        click(&mut rt, elsewhere);
        if fails_while_away {
            release.send(()).unwrap();
            pump_worker(&mut rt);
            assert!(input::node(&rt, "device-error").is_none());
            open_tab(&mut rt);
        } else {
            open_tab(&mut rt);
            assert!(input::node(&rt, "device-error").is_none());
            release.send(()).unwrap();
            pump_worker(&mut rt);
        }
        assert!(input::node(&rt, "save-device-pin").is_none());
        let shown = input::node(&rt, "device-error").unwrap();
        assert_eq!(
            rt.view().doc.element(shown).unwrap().get_attr("role"),
            Some("alert")
        );
        assert!(screen_text(
            &rt,
            "Sesame could not save the PIN change. Lock and reopen your vault to check it."
        ));
        assert!(!rt.program.workflows.security_prefs.pin_enabled);
        if fails_while_away {
            click(&mut rt, "settings-tab-general");
            click(&mut rt, "settings-tab-security");
        } else {
            click(&mut rt, "open-pin");
        }
        assert!(input::node(&rt, "device-error").is_none());
    }
}

#[test]
fn a_waiting_pin_error_does_not_outlive_a_lock() {
    let (mut rt, _host, started, release) = paused_host(false, Some(Failure::Storage));
    type_secret(&mut rt, PASSWORD_ID, "fictional");
    click(&mut rt, "unlock-vault");
    pump_worker(&mut rt);
    rt.sender().send(Msg::Navigate(Page::Settings)).unwrap();
    rt.advance(Duration::ZERO);
    click(&mut rt, "settings-tab-security");
    click(&mut rt, "open-pin");
    type_secret(&mut rt, "device-password", "fictional");
    type_secret(&mut rt, "device-pin", "135790");
    type_secret(&mut rt, "device-confirm", "135790");
    click(&mut rt, "save-device-pin");
    started.recv_timeout(Duration::from_secs(2)).unwrap();
    click(&mut rt, "nav-trash");
    release.send(()).unwrap();
    pump_worker(&mut rt);
    let waiting = |rt: &TestRt| rt.program.workflows.security_prefs.device.error.is_some();
    assert!(waiting(&rt));
    rt.sender().send(Msg::Lock).unwrap();
    rt.advance(Duration::ZERO);
    assert!(!waiting(&rt));
}

#[test]
fn setup_denies_unmonitored_requests_and_locks_if_the_view_disappears() {
    use crate::worker::{Request, Worker};
    use backend::{Indexed, SetupRequest};
    let (vault, _, state) = CapableVault::new();
    let (locked, observed) = mpsc::channel();
    let (entered, started) = mpsc::channel();
    let (release, resume) = mpsc::channel();
    let mut worker = Worker::with_sign_in(
        Indexed::locked(vault, None),
        Some(Box::new(PendingHost {
            refuses: None,
            entered,
            resume,
        })),
    );
    state.lock().unwrap().locked = Some(locked);
    let rt = make_runtime(Desktop::new(false));
    let create = || Request::Setup(SetupRequest::Create("fictional".into()));
    assert_eq!(
        worker.submit(1, create(), rt.sender()),
        Err(Failure::Denied)
    );
    let (monitor, _session) = Monitor::from_host(HostState::Active);
    worker.gate = Some(monitor.gate());
    worker.submit(2, create(), rt.sender()).unwrap();
    started.recv_timeout(Duration::from_secs(2)).unwrap();
    drop(rt);
    release.send(()).unwrap();
    observed.recv_timeout(Duration::from_secs(2)).unwrap();
}

#[test]
fn the_vault_opens_with_the_logins_to_fix_and_why() {
    let mut rt = make_runtime(Desktop::scene(false, true, "list"));
    let due: Vec<usize> = (0..rt.program.logins.len())
        .filter(|&i| rt.program.logins[i].needs_work && !rt.program.logins[i].deleted)
        .collect();
    assert!(!due.is_empty());
    let shown = |rt: &TestRt, prefix: &str| {
        let doc = &rt.view().doc;
        doc.descendants(doc.root())
            .into_iter()
            .filter_map(|n| {
                doc.element(n)?
                    .id
                    .as_deref()?
                    .strip_prefix(prefix)?
                    .parse()
                    .ok()
            })
            .collect::<Vec<usize>>()
    };
    let mut listed = shown(&rt, "look-");
    listed.sort_unstable();
    assert_eq!(listed, due);
    let doc = &rt.view().doc;
    let reasons: Vec<String> = vault_nodes(&rt, "home-reason")
        .into_iter()
        .map(|node| {
            let inside = doc.descendants(node).into_iter();
            inside.filter_map(|node| doc.text(node)).collect()
        })
        .collect();
    assert_eq!(
        reasons,
        ["Weak password", "Weak password", "Website missing"]
    );
    click(&mut rt, "open-security");
    assert_eq!(rt.program.page, Some(Page::Security));

    let mut rt = make_runtime(Desktop::scene(false, true, "list"));
    click(&mut rt, &format!("look-{}", due[0]));
    assert_eq!(rt.program.list.selected, Some(due[0]));

    let mut model = Desktop::scene(false, true, "list");
    for i in due {
        Rc::make_mut(&mut Rc::make_mut(&mut model.logins)[i]).needs_work = false;
    }
    model.findings_count = 0;
    let rt = make_runtime(model);
    assert!(shown(&rt, "look-").is_empty());
    assert!(screen_text(&rt, "No issues found"));
}

#[test]
fn password_and_pin_forms_open_on_request_and_forget_what_was_typed() {
    let mut rt = make_runtime(Desktop::overview(false, true, 4));
    rt.sender().send(Msg::Navigate(Page::Settings)).unwrap();
    rt.advance(Duration::ZERO);
    click(&mut rt, "settings-tab-security");
    for id in ["change-pass-current", "settings-pin-input"] {
        assert!(input::node(&rt, id).is_none(), "{id}");
    }

    click(&mut rt, "open-change-password");
    assert_eq!(input::node(&rt, "change-pass-current"), rt.view().focused());
    type_secret(&mut rt, "change-pass-current", "fictional");
    type_secret(&mut rt, "change-pass-next", "fictional-next");
    click(&mut rt, "cancel-change-password");
    let prefs = &rt.program.workflows.security_prefs;
    assert!(prefs.change_current.is_empty() && prefs.change_next.is_empty());
    assert_eq!(
        input::node(&rt, "open-change-password"),
        rt.view().focused()
    );

    click(&mut rt, "open-change-password");
    type_secret(&mut rt, "change-pass-current", "fictional");
    click(&mut rt, "open-pin");
    assert!(input::node(&rt, "change-pass-current").is_none());
    let prefs = &rt.program.workflows.security_prefs;
    assert!(prefs.change_current.is_empty());
    type_secret(&mut rt, "settings-pin-input", "1357");
    click(&mut rt, "settings-tab-general");
    assert!(rt.program.workflows.security_prefs.pin_draft.is_empty());
    click(&mut rt, "settings-tab-security");
    assert!(input::node(&rt, "settings-pin-input").is_none());

    click(&mut rt, "open-pin");
    type_secret(&mut rt, "settings-pin-input", "1357");
    rt.sender().send(Msg::Lock).unwrap();
    rt.advance(Duration::ZERO);
    let prefs = &rt.program.workflows.security_prefs;
    assert!(prefs.pin_draft.is_empty() && prefs.form.is_none());
}

#[test]
fn unified_recent_is_bounded_and_reads_the_live_title() {
    let mut model = Desktop::scene(false, true, "list");
    for i in 0..8 {
        model.list.open(i);
    }
    model.list.open(4);
    assert_eq!(model.list.recent_keys(), [4, 7, 6, 5, 3, 2]);
    assert!(model.recent_item(4).is_none());
    assert!(model.recent_item(0).is_none());
    let rows = Rc::make_mut(&mut model.logins);
    Rc::make_mut(&mut rows[6]).deleted = true;
    Rc::make_mut(&mut rows[7]).title = "Renamed\u{202e}item".into();
    let mut rt = make_runtime(model);
    assert!(input::node(&rt, "recent-7").is_none());
    click(&mut rt, "back");
    assert!(input::node(&rt, "recent-6").is_none());
    let chip = input::node(&rt, "recent-7").unwrap();
    assert_eq!(
        rt.view().doc.element(chip).unwrap().get_attr("title"),
        Some("Renamed?item")
    );
    rt.sender().send(Msg::Recent(7)).unwrap();
    rt.advance(Duration::ZERO);
    assert_eq!(rt.program.selected_index(), Some(4));
    rt.program.document_retired();
    assert!(rt.program.list.recent.is_empty());
}

#[test]
fn unified_filters_follow_host_kinds_and_ranked_search() {
    let (vault, snap, _) = CapableVault::new();
    let mut model = Desktop::with_records(false, snap, vault).unwrap();
    model.store.matches = Some(vec![1, 0]);
    model.refresh_shown();
    let (mut rt, _host) = make_monitored_runtime(model);
    assert_eq!(rt.program.shown_indices(), &[1, 0]);
    click(&mut rt, "sort");
    for id in ["sort-value", "sort-0"] {
        let n = input::node(&rt, id).unwrap();
        let doc = &rt.view().doc;
        assert!(
            doc.descendants(n)
                .into_iter()
                .any(|child| doc.text(child) == Some("Relevance"))
        );
    }
    click(&mut rt, "filter");
    assert!(input::node(&rt, "kind-filter-all").is_none());
    assert!(input::node(&rt, "kind-filter-login").is_none());
    send_key(&mut rt, Key::Escape);
    only_kind(&mut rt, RecordKind::SecureNote);
    click(&mut rt, "filter");
    assert!(input::node(&rt, "kind-filter-secure-note").is_some());
    assert!(input::node(&rt, "kind-filter-card").is_none());
    let manage = input::node(&rt, "toggle-folder-form").unwrap();
    let doc = &rt.view().doc;
    assert!(!doc.ancestors(manage).any(|n| {
        doc.element(n)
            .is_some_and(|e| e.get_attr("aria-label") == Some("Item type"))
    }));
    rt.program.workflows.presence.field = Some(SecretField::Password);
    click(&mut rt, "kind-filter-secure-note");
    assert!(!rt.program.workflows.presence.active());
    assert_eq!(rt.program.shown_count(), 0);
    assert!(rt.program.list.kind_filter.is_some());
}

#[test]
fn unified_search_focuses_the_only_action_in_an_empty_vault() {
    let mut rt = make_runtime(Desktop::overview(false, false, 0));
    rt.sender().send(Msg::ShellQuickAccess).unwrap();
    rt.advance(Duration::ZERO);
    rt.view_mut().update().unwrap();
    assert_eq!(
        rt.view().focused(),
        Some(input::node(&rt, "add-item").unwrap())
    );
}

#[test]
fn an_empty_vault_is_drawn_on_the_light_sheet() {
    let sheet = Stylesheet::parse(&crate::assets::styles());
    let mut rt = Application::new(Desktop::overview(false, true, 0)).into_runtime(
        stylist(sheet, 1280., 800., false),
        latticeui::layout::FixedAdvance,
    );
    rt.view_mut().update().unwrap();
    let idle = vault_nodes(&rt, "vault-idle")[0];
    let style = rt.view().frame().unwrap().styles.style(idle).unwrap();
    let shown = style.background_color;
    assert!(shown.a == 1. && shown.r > 0.8, "{shown:?}");
}

#[test]
fn unified_recent_distinguishes_accounts_and_wipes_prior_reveals() {
    let mut model = Desktop::scene(false, true, "list");
    let rows = Rc::make_mut(&mut model.logins);
    for (key, name) in [(0, "Home"), (1, "Office")] {
        let row = Rc::make_mut(&mut rows[key]);
        row.title = "Portal".into();
        row.username = name.into();
    }
    for key in [0, 1, 2] {
        model.list.open(key);
    }
    let mut rt = make_runtime(model);
    click(&mut rt, "back");
    for (key, name) in [(0, "Home"), (1, "Office")] {
        let id = input::node(&rt, &format!("recent-{key}")).unwrap();
        let doc = &rt.view().doc;
        let label = doc.element(id).unwrap().get_attr("title").unwrap();
        assert!(label.contains(name));
    }
    let shown = &mut rt.program.workflows.revealed;
    shown.field = Some(SecretField::SecureNoteBody);
    shown.key = 2;
    shown.value = Secret::from("fictional note".to_string());
    shown.proof = Secret::from("fictional proof".to_string());
    click(&mut rt, "recent-1");
    assert_eq!(rt.program.selected_index(), Some(1));
    let shown = &rt.program.workflows.revealed;
    assert!(shown.field.is_none() && shown.value.is_empty() && shown.proof.is_empty());
    rt.sender().send(Msg::Lock).unwrap();
    rt.advance(Duration::ZERO);
    assert!(rt.program.list.recent.is_empty());
}

#[test]
fn unified_recent_forgets_reused_slots_after_restoring_a_backup() {
    let mut rt = make_runtime(Desktop::overview(false, true, 1));
    click(&mut rt, "nav-history");
    click(&mut rt, "nav-backups");
    click(&mut rt, "backup-create");
    let id = rt.program.workflows.backups[0].id.clone();
    click(&mut rt, "nav-vault");
    click(&mut rt, "add-item");
    click(&mut rt, "add-secure-note");
    type_into(&mut rt, "typed-title", "Packing");
    type_into(&mut rt, "typed-primary", "Water bottle");
    click(&mut rt, "typed-save");
    assert_eq!(rt.program.list.recent_keys(), [1]);
    click(&mut rt, "nav-history");
    click(&mut rt, "nav-backups");
    click(&mut rt, &format!("backup-restore-{id}"));
    click(&mut rt, "backup-accept-rollback");
    click(&mut rt, "backup-confirm-restore");
    assert_eq!(rt.program.entry_count(), 1);
    click(&mut rt, "nav-settings");
    click(&mut rt, "settings-tab-data");
    type_into(
        &mut rt,
        "import-csv-input",
        "name,website,username,tags\nHarbor,harbor.test,alex,work\n",
    );
    click(&mut rt, "import-preview");
    click(&mut rt, "import-commit");
    assert_eq!(rt.program.entry_count(), 2);
    click(&mut rt, "nav-vault");
    click(&mut rt, "account-0");
    assert!(input::node(&rt, "recent-1").is_none());
    assert_eq!(rt.program.list.recent_keys(), [0]);
}

#[test]
fn unified_search_cannot_leave_a_pending_deletion() {
    let mut rt = make_runtime(Desktop::scene(false, true, "settings-data"));
    click(&mut rt, "delete-local-vault");
    type_secret(&mut rt, "delete-vault-proof", "fictional");
    let button = input::node(&rt, "confirm-delete-vault").unwrap();
    rt.view_mut().focus(Some(button), true);
    let search = Event::Key(KeyEvent {
        key: Key::Char('k'),
        pressed: true,
        repeat: false,
        text: None,
        modifiers: Modifiers {
            ctrl: true,
            ..Default::default()
        },
    });
    dispatch(&mut rt, &search);
    assert_eq!(rt.program.page(), Some(Page::Settings));
    assert_eq!(rt.view().focused(), Some(button));
    rt.sender().send(Msg::ShellQuickAccess).unwrap();
    rt.advance(Duration::ZERO);
    assert_eq!(rt.program.page(), Some(Page::Settings));
    click(&mut rt, "nav-security");
    assert!(rt.program.workflows.data.delete_proof.is_empty());
    assert!(!rt.program.workflows.data.delete_confirm);
    dispatch(&mut rt, &search);
    assert_eq!(rt.program.page(), Some(Page::Vault));
}

#[test]
fn unified_search_leaves_a_dirty_note_intact_from_its_save_button() {
    let (vault, snap, _) = CapableVault::new();
    let mut model = Desktop::with_records(false, snap, vault).unwrap();
    let item = Rc::make_mut(&mut Rc::make_mut(&mut model.logins)[0]);
    item.kind = RecordKind::SecureNote;
    item.payload = ItemPayload::SecureNote {
        locked: true,
        body: String::new(),
    };
    model.list.open(0);
    model.workflows.revealed.field = Some(SecretField::SecureNoteBody);
    let (mut rt, _host) = make_monitored_runtime(model);
    type_secret(&mut rt, "note-text", "Bring a notebook");
    type_secret(&mut rt, "note-password", "fictional");
    let button = input::node(&rt, "save-note").unwrap();
    rt.view_mut().focus(Some(button), true);
    for ch in ['k', 'f', '/'] {
        dispatch(
            &mut rt,
            &Event::Key(KeyEvent {
                key: Key::Char(ch),
                pressed: true,
                repeat: false,
                text: None,
                modifiers: Modifiers {
                    ctrl: ch != '/',
                    ..Default::default()
                },
            }),
        );
        assert_eq!(rt.view().focused(), Some(button));
        assert!(rt.program.workflows.revealed.dirty);
    }
    rt.sender().send(Msg::ShellQuickAccess).unwrap();
    rt.advance(Duration::ZERO);
    let draft = &rt.program.workflows.revealed;
    assert_eq!(draft.value.expose(), "Bring a notebook");
    assert!(!draft.proof.is_empty());
    click(&mut rt, "hide-note");
    assert!(!rt.program.workflows.revealed.dirty);
}

#[test]
fn unified_pin_change_updates_revisions_or_blocks_writes_after_an_invalid_refresh() {
    for invalid in [false, true] {
        let (vault, _, state) = CapableVault::new();
        let (entered, started) = mpsc::channel();
        let (release, resume) = mpsc::channel();
        let (monitor, _host) = Monitor::from_host(HostState::Active);
        let mut rt = Application::with_sign_in(
            false,
            vault,
            PendingHost {
                refuses: None,
                entered,
                resume,
            },
            None,
            false,
            monitor,
        )
        .into_runtime(
            stylist(Stylesheet::parse(""), 1120., 760., false),
            latticeui::layout::FixedAdvance,
        );
        rt.view_mut().update().unwrap();
        type_secret(&mut rt, PASSWORD_ID, "fictional");
        click(&mut rt, "unlock-vault");
        pump_worker(&mut rt);
        click(&mut rt, "nav-settings");
        click(&mut rt, "settings-tab-security");
        click(&mut rt, "open-pin");
        type_secret(&mut rt, "device-password", "fictional");
        type_secret(&mut rt, "device-pin", "135790");
        type_secret(&mut rt, "device-confirm", "135790");
        click(&mut rt, "save-device-pin");
        started.recv_timeout(Duration::from_secs(2)).unwrap();
        state.lock().unwrap().records[0].row.revision = if invalid { 0 } else { 2 };
        release.send(()).unwrap();
        pump_worker(&mut rt);
        assert!(rt.program.workflows.security_prefs.pin_enabled);
        assert_eq!(rt.program.store.refresh_required, invalid);
        assert_eq!(rt.program.logins[0].rev, if invalid { 1 } else { 2 });
        if invalid {
            assert_eq!(rt.program.store.notice, Some(store::REFRESH_FAILED));
            click(&mut rt, "nav-vault");
            click(&mut rt, "account-0");
            click(&mut rt, "toggle-favourite");
            pump_worker(&mut rt);
            assert!(!state.lock().unwrap().records[0].row.favourite);
            state.lock().unwrap().records[0].row.revision = 2;
            rt.sender().send(Msg::Refresh).unwrap();
            pump_worker(&mut rt);
            assert!(!rt.program.store.refresh_required);
            click(&mut rt, "nav-settings");
            click(&mut rt, "settings-tab-security");
            click(&mut rt, "open-pin");
            type_secret(&mut rt, "device-password", "fictional");
            type_secret(&mut rt, "device-recovery", "fictional");
            click(&mut rt, "save-device-pin");
            started.recv_timeout(Duration::from_secs(2)).unwrap();
            state.lock().unwrap().records[0].row.revision = 3;
            release.send(()).unwrap();
            pump_worker(&mut rt);
            assert!(!rt.program.workflows.security_prefs.pin_enabled);
            assert_eq!(rt.program.logins[0].rev, 3);
        }
        click(&mut rt, "nav-vault");
        click(&mut rt, "account-0");
        click(&mut rt, "edit-login");
        type_into(&mut rt, "login-title", "Harbor schedule");
        click(&mut rt, "save-login");
        pump_worker(&mut rt);
        assert_eq!(
            state.lock().unwrap().records[0].row.fields.name,
            "Harbor schedule"
        );
    }
}

#[test]
fn unified_login_save_waits_for_a_pending_pin_change() {
    let (mut rt, _session, started, release) = paused_sign_in(false);
    type_secret(&mut rt, PASSWORD_ID, "fictional");
    click(&mut rt, "unlock-vault");
    pump_worker(&mut rt);
    click(&mut rt, "nav-settings");
    click(&mut rt, "settings-tab-security");
    click(&mut rt, "open-pin");
    type_secret(&mut rt, "device-password", "fictional");
    type_secret(&mut rt, "device-pin", "135790");
    type_secret(&mut rt, "device-confirm", "135790");
    click(&mut rt, "save-device-pin");
    started.recv_timeout(Duration::from_secs(2)).unwrap();
    click(&mut rt, "nav-vault");
    click(&mut rt, "account-0");
    click(&mut rt, "edit-login");
    type_into(&mut rt, "login-title", "Harbor timetable");
    click(&mut rt, "save-login");
    let blocked = !rt.program.saving() && rt.program.editor_error();
    release.send(()).unwrap();
    assert!(blocked);
    pump_worker(&mut rt);
    assert!(rt.program.editing());
    assert_eq!(rt.program.selected_title(), Some("Harbor"));
    click(&mut rt, "save-login");
    pump_worker(&mut rt);
    assert_eq!(rt.program.selected_title(), Some("Harbor timetable"));
}

#[test]
fn native_pages_activity_requires_current_confirmation() {
    let mut rt = make_runtime(Desktop::overview(false, true, 4));
    click(&mut rt, "nav-history");
    click(&mut rt, "nav-activity");
    let count = rt.program.activity_entries().len();
    click(&mut rt, "retention-off");
    rt.program
        .workflows
        .log_activity(ActivityKind::FieldCopied, "Studio", "Copied");
    assert_eq!(rt.program.activity_entries().len(), count);
    click(&mut rt, "retention-on");
    rt.program
        .workflows
        .log_activity(ActivityKind::FieldCopied, "Studio", "Copied");
    let count = count + 1;
    assert_eq!(rt.program.activity_entries().len(), count);
    click(&mut rt, "activity-clear");
    click(&mut rt, "activity-cancel");
    assert_eq!(rt.program.activity_entries().len(), count);
    click(&mut rt, "activity-clear");
    click(&mut rt, "nav-history");
    click(&mut rt, "nav-activity");
    assert!(input::node(&rt, "activity-confirm").is_none());
    click(&mut rt, "activity-clear");
    click(&mut rt, "activity-confirm");
    assert!(rt.program.activity_entries().is_empty());
}

#[test]
fn native_pages_revision_requires_preview_and_tracks_local_edits() {
    let mut rt = make_runtime(Desktop::overview(false, true, 4));
    let before = rt.program.logins[0].title.clone();
    click(&mut rt, "account-0");
    click(&mut rt, "edit-login");
    type_into(&mut rt, "login-title", "Other studio");
    click(&mut rt, "save-login");
    rt.advance(Duration::from_millis(40));
    assert_eq!(rt.program.logins[0].title, "Other studio");
    assert_eq!(rt.program.workflows.history[0].title, before);
    click(&mut rt, "nav-history");
    click(&mut rt, "history-group-0");
    for close in [false, true] {
        if close {
            click(&mut rt, "history-preview-0");
            click(&mut rt, "history-group-0");
        }
        rt.program
            .handle_workflow(WorkflowMsg::HistoryRestore(0), &mut Context::default());
        rt.advance(Duration::ZERO);
        assert_eq!(rt.program.logins[0].title, "Other studio");
    }
    click(&mut rt, "history-group-0");
    click(&mut rt, "history-preview-0");
    click(&mut rt, "history-restore-0");
    assert_eq!(rt.program.logins[0].title, before);
    assert_eq!(rt.program.logins[0].initials, "NM");
}

#[test]
fn native_pages_trash_requires_selection_and_excludes_purged_slots() {
    let mut model = Desktop::overview(false, true, 4);
    Rc::make_mut(&mut Rc::make_mut(&mut model.logins)[1]).deleted = true;
    let mut rt = make_runtime(model);
    click(&mut rt, "nav-trash");
    click(&mut rt, "trash-preview-1");
    click(&mut rt, "trash-close");
    rt.program
        .handle_workflow(WorkflowMsg::TrashRestore(1), &mut Context::default());
    rt.advance(Duration::ZERO);
    assert!(rt.program.logins[1].deleted);
    click(&mut rt, "trash-purge-1");
    click(&mut rt, "trash-confirm-purge-1");
    assert!(input::node(&rt, "trash-preview-1").is_none());
    assert!(input::node(&rt, "trash-purge-1").is_none());
}

#[test]
fn native_pages_backups_only_offer_real_snapshots_and_cancel_on_leave() {
    let mut rt = make_runtime(Desktop::overview(false, true, 4));
    click(&mut rt, "nav-history");
    click(&mut rt, "nav-backups");
    assert_eq!(rt.program.backup_count(), 0);
    click(&mut rt, "backup-create");
    let id = rt.program.workflows.backups[0].id.clone();
    assert!(rt.program.workflows.backups[0].verified);
    click(&mut rt, &format!("backup-restore-{id}"));
    click(&mut rt, "nav-history");
    assert!(rt.program.workflows.backup_restore_id.is_none());
    click(&mut rt, "nav-backups");
    click(&mut rt, &format!("backup-restore-{id}"));
    click(&mut rt, "backup-confirm-restore");
    assert!(rt.program.workflows.history.is_empty());
}

#[test]
fn native_pages_authenticator_search_and_dismissal() {
    let mut rt = make_runtime(Desktop::overview(false, true, 4));
    click(&mut rt, "nav-authenticator");
    type_into(&mut rt, "totp-search", "  HARBOR ");
    assert!(input::node(&rt, "totp-copy-1").is_none());
    click(&mut rt, "totp-copy-2");
    rt.sender()
        .send(rt.program.copy.result(true).unwrap())
        .unwrap();
    rt.advance(Duration::ZERO);
    assert_eq!(rt.program.activity_entries()[0].target, "Harbor Bank");
    type_into(&mut rt, "totp-search", "EXAMPLE");
    assert!(input::node(&rt, "totp-copy-1").is_some());
    type_into(&mut rt, "totp-search", "nobody");
    assert!(input::node(&rt, "totp-no-results").is_some());
    type_into(&mut rt, "totp-search", "");
    click(&mut rt, "totp-remove-1");
    click(&mut rt, "totp-remove-2");
    assert!(input::node(&rt, "totp-empty").is_some());
    for id in ["totp-cancel", "nav-history"] {
        click(&mut rt, "totp-show-form");
        type_secret(&mut rt, "totp-secret", "FICTIONAL");
        click(&mut rt, id);
        assert!(rt.program.workflows.auth.secret_input.is_empty());
    }
}

#[test]
fn native_pages_settings_picker() {
    let mut rt = make_runtime(Desktop::overview(false, false, 4));
    rt.sender().send(Msg::Navigate(Page::Settings)).unwrap();
    rt.advance(Duration::ZERO);
    assert!(input::node(&rt, "settings-tab-security").is_none());
    click(&mut rt, "settings-picker");
    click(&mut rt, "settings-picker-option-1");
    assert!(input::node(&rt, "settings-picker-option-1").is_none());
    assert!(input::node(&rt, "autolock-15").is_some());
    assert!(input::node(&rt, "settings-tab-security").is_none());
}

#[test]
fn native_pages_tools_tabs_strength_and_generation() {
    let mut rt = make_runtime(Desktop::scene(false, true, "tools"));
    type_into(&mut rt, "tools-range", "36");
    assert_eq!(rt.program.workflows.tools.generated.expose().len(), 36);
    let pw = input::node(&rt, "tools-mode-password").unwrap();
    rt.view_mut().focus(Some(pw), true);
    send_key(&mut rt, Key::Right);
    click(&mut rt, "tools-separator-dot");
    for (name, pressed) in [("dot", "true"), ("dash", "false")] {
        let node = input::node(&rt, &format!("tools-separator-{name}")).unwrap();
        let element = rt.view().doc.element(node).unwrap();
        assert_eq!(element.get_attr("aria-pressed"), Some(pressed));
    }
    assert!(rt.program.workflows.tools.generated.expose().contains('.'));
    type_into(&mut rt, "tools-range", "10");
    assert_eq!(rt.program.workflows.tools.passphrase_opts.words, 10);
    let phrase = input::node(&rt, "tools-mode-passphrase").unwrap();
    rt.view_mut().focus(Some(phrase), true);
    send_key(&mut rt, Key::End);
    assert!(input::node(&rt, "tools-copy").is_none());
    type_secret(&mut rt, "tools-check", "fictional");
    assert!(!rt.program.workflows.tools.checked.is_empty());
    click(&mut rt, "tools-mode-password");
    let mut stale = Secret::new();
    stale.push_str("fictional");
    rt.program
        .handle_workflow(WorkflowMsg::ToolsCheck(stale), &mut Context::default());
    assert!(rt.program.workflows.tools.checked.is_empty());
    click(&mut rt, "tools-mode-strength");
    type_secret(&mut rt, "tools-check", "fictional");
    click(&mut rt, "tools-clear");
    assert!(rt.program.workflows.tools.checked.is_empty());
    assert_eq!(input::node(&rt, "tools-check"), rt.view().focused());
    type_secret(&mut rt, "tools-check", "fictional");
    click(&mut rt, "nav-history");
    assert!(rt.program.workflows.tools.checked.is_empty());
    click(&mut rt, "nav-tools");
    click(&mut rt, "tools-mode-strength");
    type_secret(&mut rt, "tools-check", "fictional");
    rt.sender().send(Msg::Lock).unwrap();
    rt.advance(Duration::ZERO);
    assert!(rt.program.workflows.tools.checked.is_empty());
}

#[test]
fn native_pages_generator_opens_an_unsaved_login() {
    let mut rt = make_runtime(Desktop::scene(false, true, "tools"));
    let count = rt.program.entry_count();
    let generated = rt.program.workflows.tools.generated.clone();
    click(&mut rt, "tools-use");
    assert!(rt.program.editing());
    assert_eq!(rt.program.entry_count(), count);
    assert!(rt.clipboard().is_empty());
    type_into(&mut rt, "login-title", "Demo studio");
    click(&mut rt, "save-login");
    rt.advance(Duration::from_millis(40));
    assert_eq!(rt.program.entry_count(), count + 1);
    assert!(rt.program.passwords[&(rt.program.logins.len() - 1)].expose() == generated.expose());
}

#[test]
fn native_pages_security_counts_only_live_logins_and_waits_for_scan() {
    let mut model = Desktop::overview(false, true, 4);
    let rows = Rc::make_mut(&mut model.logins);
    Rc::make_mut(&mut rows[0]).kind = RecordKind::SecureNote;
    Rc::make_mut(&mut rows[1]).deleted = true;
    let mut rt = make_runtime(model);
    click(&mut rt, "nav-security");
    let doc = &rt.view().doc;
    let summary = input::node(&rt, "security-total").unwrap();
    assert!(doc.children(summary).iter().any(|&node| {
        doc.text(node)
            .is_some_and(|text| text.ends_with("of 2 in good shape"))
    }));
    assert!(vault_nodes(&rt, "breach-check-list").is_empty());
    click(&mut rt, "breach-start");
    assert!(vault_nodes(&rt, "breach-check-list").is_empty());
    rt.advance(Duration::from_millis(120));
    rt.view_mut().update().unwrap();
    assert_eq!(vault_nodes(&rt, "breach-check-list").len(), 1);
    click(&mut rt, "breach-start");
    click(&mut rt, "breach-cancel");
    assert!(vault_nodes(&rt, "breach-check-list").is_empty());
}

#[test]
fn native_pages_slider_paints_and_handles_keys_in_both_modes() {
    for (scene, dark, wide, length) in [
        ("tools", false, true, 21),
        ("tools-passphrase", true, true, 6),
        ("tools", true, false, 21),
        ("tools-passphrase", false, false, 6),
    ] {
        let sheet = Stylesheet::parse(&crate::assets::styles());
        let mut rt = Application::new(Desktop::scene(dark, wide, scene)).into_runtime(
            stylist(sheet, if wide { 1260. } else { 390. }, 844., dark),
            latticeui::layout::FixedAdvance,
        );
        rt.view_mut().update().unwrap();
        let slider = input::node(&rt, "tools-range").unwrap();
        let knob = |rt: &TestRt| {
            let doc = &rt.view().doc;
            let node = doc
                .descendants(doc.root())
                .into_iter()
                .find(|&node| {
                    doc.element(node).is_some_and(|e| e.has_class("knob"))
                        && doc
                            .parent(node)
                            .and_then(|p| doc.element(p))
                            .is_some_and(|e| e.has_class("slider-face"))
                })
                .unwrap();
            rt.view()
                .frame()
                .unwrap()
                .layout
                .get(node)
                .unwrap()
                .border_box
        };
        let before = knob(&rt);
        let layout = &rt.view().frame().unwrap().layout;
        let output = layout
            .get(input::node(&rt, "tools-copy").unwrap())
            .unwrap()
            .border_box;
        let range = layout.get(slider).unwrap().border_box;
        assert!(output.y + output.height <= range.y, "{scene}");
        rt.view_mut().focus(Some(slider), true);
        send_key(&mut rt, Key::Right);
        let state = &rt.program.workflows.tools;
        assert_eq!(
            if scene == "tools" {
                state.password_opts.length
            } else {
                state.passphrase_opts.words
            },
            length
        );
        rt.view_mut().update().unwrap();
        assert!(knob(&rt).x > before.x, "{scene}");
    }
}

#[test]
fn dragging_the_length_slider_follows_the_pointer_until_release() {
    let sheet = Stylesheet::parse(&crate::assets::styles());
    let mut rt = Application::new(Desktop::scene(false, true, "tools")).into_runtime(
        stylist(sheet, 1260., 844., false),
        latticeui::layout::FixedAdvance,
    );
    rt.view_mut().update().unwrap();
    let slider = input::node(&rt, "tools-range").unwrap();
    let track = rt.view().visible_bounds(slider).unwrap();
    let length = |rt: &TestRt| rt.program.workflows.tools.password_opts.length;
    let middle = track.y + track.height / 2.;
    let move_to = |rt: &mut TestRt, x: f32, y: f32| {
        crate::dispatch(rt, &Event::PointerMoved { x, y });
    };
    let button = |rt: &mut TestRt, pressed| {
        crate::dispatch(
            rt,
            &Event::PointerButton {
                button: latticeui::platform::Button::Left,
                pressed,
            },
        );
    };
    let knob_at = |value: usize| {
        let share = (value - 8) as f32 / 56.;
        track.x + 13. + share * (track.width - 26.)
    };
    let start = length(&rt);
    let first = rt.program.workflows.tools.generated.clone();
    move_to(&mut rt, knob_at(start) + 11., middle);
    button(&mut rt, true);
    assert_eq!(length(&rt), start);
    move_to(&mut rt, knob_at(40) + 11., middle);
    assert_eq!(length(&rt), 40);
    move_to(&mut rt, knob_at(12) + 11., middle + 200.);
    assert_eq!(length(&rt), 12);
    move_to(&mut rt, track.x + track.width + 400., middle);
    assert_eq!(length(&rt), 64);
    button(&mut rt, false);
    assert!(rt.program.workflows.tools.recent[0].expose() == first.expose());
    move_to(&mut rt, knob_at(20), middle);
    assert_eq!(length(&rt), 64);
    let ended = rt.program.workflows.tools.generated.clone();
    button(&mut rt, true);
    assert_eq!(length(&rt), 20);
    assert!(rt.program.workflows.tools.recent[0].expose() == ended.expose());
    let kept = rt.program.workflows.tools.recent.len();
    for value in 21..=33 {
        move_to(&mut rt, knob_at(value), middle);
        assert_eq!(length(&rt), value);
    }
    button(&mut rt, false);
    let tools = &rt.program.workflows.tools;
    assert_eq!(tools.recent.len(), kept);
    assert_eq!(tools.generated.expose().chars().count(), 33);

    let dragged = rt.program.workflows.tools.generated.clone();
    rt.view_mut().focus(Some(slider), true);
    for value in 34..=36 {
        send_key(&mut rt, Key::Right);
        assert_eq!(length(&rt), value);
    }
    let tools = &rt.program.workflows.tools;
    assert!(tools.recent[0].expose() == dragged.expose());
    let typed = tools.generated.clone();
    move_to(&mut rt, knob_at(50), middle);
    button(&mut rt, true);
    assert_eq!(length(&rt), 50);
    assert!(rt.program.workflows.tools.recent[0].expose() == typed.expose());
    button(&mut rt, false);
    let settles = |rt: &TestRt| {
        let output = input::node(rt, "tools-output").unwrap();
        !rt.view()
            .doc
            .element(output)
            .unwrap()
            .classes
            .iter()
            .any(|class| class == "slid")
    };
    click(&mut rt, "tools-copy");
    assert!(!settles(&rt));
    click(&mut rt, "tools-regenerate");
    assert!(settles(&rt));
}

#[test]
fn a_password_stays_recent_however_its_length_was_chosen() {
    use latticeui::platform::Button::Left;
    type Step = fn(&mut TestRt);
    fn middle(rt: &TestRt, id: &str) -> (f32, f32) {
        let node = input::node(rt, id).unwrap();
        let area = rt.view().visible_bounds(node).unwrap();
        (area.x + area.width / 2., area.y + area.height / 2.)
    }
    fn press(rt: &mut TestRt, id: &str) {
        let (x, y) = middle(rt, id);
        crate::dispatch(rt, &Event::PointerMoved { x, y });
        for pressed in [true, false] {
            crate::dispatch(
                rt,
                &Event::PointerButton {
                    button: Left,
                    pressed,
                },
            );
        }
        rt.view_mut().update().unwrap();
    }
    fn key(rt: &mut TestRt, id: &str, key: Key) {
        let node = input::node(rt, id);
        rt.view_mut().focus(node, true);
        for pressed in [true, false] {
            crate::dispatch(
                rt,
                &Event::Key(KeyEvent {
                    key: key.clone(),
                    pressed,
                    repeat: false,
                    text: None,
                    modifiers: Modifiers::default(),
                }),
            );
        }
        rt.view_mut().update().unwrap();
    }
    fn reader(rt: &mut TestRt, id: &str, action: AccessAction) {
        let node = input::node(rt, id).unwrap();
        let target = rt.view().doc.handle(node).unwrap().generation();
        rt.accessibility("Sesame", true);
        crate::dispatch(rt, &Event::Access(AccessRequest { target, action }));
        rt.view_mut().update().unwrap();
    }
    fn drag(rt: &mut TestRt, end: Event) {
        let (x, y) = middle(rt, "tools-range");
        crate::dispatch(rt, &Event::PointerMoved { x, y });
        crate::dispatch(
            rt,
            &Event::PointerButton {
                button: Left,
                pressed: true,
            },
        );
        crate::dispatch(rt, &Event::PointerMoved { x: x + 40., y });
        crate::dispatch(rt, &end);
        rt.view_mut().update().unwrap();
    }
    let arrow: Step = |rt| key(rt, "tools-range", Key::Right);
    let more: Step = |rt| press(rt, "tools-len-plus");
    let less: Step = |rt| press(rt, "tools-len-minus");
    let slide: Step = |rt| press(rt, "tools-range");
    let tap: Step = |rt| {
        let (x, y) = middle(rt, "tools-range");
        crate::dispatch(rt, &Event::TouchDown { id: 1, x, y });
        crate::dispatch(rt, &Event::TouchUp { id: 1 });
        rt.view_mut().update().unwrap();
    };
    let enter: Step = |rt| key(rt, "tools-len-plus", Key::Enter);
    let space: Step = |rt| key(rt, "tools-len-minus", Key::Space);
    let away: Step = |rt| {
        key(rt, "tools-range", Key::Right);
        key(rt, "tools-range", Key::Tab);
    };
    let reader_more: Step = |rt| reader(rt, "tools-len-plus", AccessAction::Click);
    let reader_arrow: Step = |rt| reader(rt, "tools-range", AccessAction::Increment);
    let reader_value: Step = |rt| reader(rt, "tools-range", AccessAction::SetNumericValue(41.));
    let left: Step = |rt| drag(rt, Event::PointerLeft);
    let switched: Step = |rt| drag(rt, Event::Focus(false));
    let resized: Step = |rt| {
        drag(
            rt,
            Event::Resized {
                width: 1200.,
                height: 844.,
                scale: 1.,
            },
        )
    };
    let cancelled: Step = |rt| {
        let (x, y) = middle(rt, "tools-range");
        crate::dispatch(rt, &Event::TouchDown { id: 1, x, y });
        crate::dispatch(
            rt,
            &Event::TouchMoved {
                id: 1,
                x: x + 40.,
                y,
            },
        );
        crate::dispatch(rt, &Event::TouchCancel);
        rt.view_mut().update().unwrap();
    };
    for (name, chosen, next) in [
        ("enter, enter", enter, enter),
        ("enter, space", enter, space),
        ("enter, arrow", enter, arrow),
        ("space, arrow", space, arrow),
        ("arrow, enter", arrow, enter),
        ("arrow and away, arrow", away, arrow),
        ("reader more, reader more", reader_more, reader_more),
        ("reader more, reader arrow", reader_more, reader_arrow),
        ("reader arrow, reader more", reader_arrow, reader_more),
        ("reader value, arrow", reader_value, arrow),
        ("reader value, reader arrow", reader_value, reader_arrow),
        ("drag out of the window, arrow", left, arrow),
        ("drag and switch window, arrow", switched, arrow),
        ("drag and resize, arrow", resized, arrow),
        ("drag cancelled, arrow", cancelled, arrow),
        ("more, arrow", more, arrow),
        ("more, enter", more, enter),
        ("less, arrow", less, arrow),
        ("more, less", more, less),
        ("slider, arrow", slide, arrow),
        ("slider, more", slide, more),
        ("tap, arrow", tap, arrow),
        ("tap, more", tap, more),
        ("arrow, more", arrow, more),
        ("arrow, slider", arrow, slide),
        ("arrow, tap", arrow, tap),
    ] {
        let sheet = Stylesheet::parse(&crate::assets::styles());
        let mut rt = Application::new(Desktop::scene(false, true, "tools")).into_runtime(
            stylist(sheet, 1260., 844., false),
            latticeui::layout::FixedAdvance,
        );
        rt.view_mut().update().unwrap();
        let first = rt.program.workflows.tools.generated.clone();
        chosen(&mut rt);
        let kept = rt.program.workflows.tools.generated.clone();
        assert!(first.expose() != kept.expose(), "{name}");
        next(&mut rt);
        let tools = &rt.program.workflows.tools;
        assert!(tools.generated.expose() != kept.expose(), "{name}");
        assert!(tools.recent[0].expose() == kept.expose(), "{name}");
    }
}

#[test]
fn native_pages_attached_vault_does_not_inherit_samples() {
    for locked in [false, true] {
        let (vault, snap, _) = CapableVault::new();
        let model = if locked {
            Desktop::locked_records(true, vault)
        } else {
            Desktop::with_records(false, snap, vault).unwrap()
        };
        assert!(model.activity_entries().is_empty());
        assert_eq!(model.totp_count(), 0);
        assert!(model.workflows.history.is_empty());
        if !locked {
            let (mut rt, _host) = make_monitored_runtime(model);
            for (nav, hidden) in [
                ("nav-authenticator", "totp-show-form"),
                ("nav-trash", "trash-empty"),
                ("nav-history", "history-group-0"),
                ("nav-backups", "backup-create"),
                ("nav-security", "breach-start"),
            ] {
                click(&mut rt, nav);
                assert!(input::node(&rt, hidden).is_none());
            }
        }
    }
}

#[test]
fn native_pages_restore_confirmation_has_one_target() {
    let mut rt = make_runtime(Desktop::scene(false, true, "backups"));
    click(&mut rt, "backup-create");
    let id = rt.program.workflows.backups[0].id.clone();
    click(&mut rt, &format!("backup-restore-{id}"));
    assert!(input::node(&rt, "backup-create").is_none());
    assert!(input::node(&rt, &format!("backup-restore-{id}")).is_none());
    click(&mut rt, "backup-cancel-restore");
    assert!(input::node(&rt, "backup-create").is_some());
}

#[test]
fn native_pages_trash_only_purges_confirmed_rows() {
    let mut rt = make_runtime(Desktop::scene(false, true, "trash"));
    let title = rt.program.logins[1].title.clone();
    let can_restore = |rt: &TestRt| input::node(rt, "trash-restore-1").is_some();
    assert!(!can_restore(&rt));
    click(&mut rt, "trash-purge-1");
    assert!(!can_restore(&rt));
    click(&mut rt, "trash-cancel-purge");
    click(&mut rt, "trash-preview-1");
    assert!(can_restore(&rt));
    click(&mut rt, "trash-purge-1");
    assert!(!can_restore(&rt));
    Rc::make_mut(&mut Rc::make_mut(&mut rt.program.logins)[1]).rev += 1;
    rt.sender().send(Msg::Theme(true)).unwrap();
    rt.advance(Duration::ZERO);
    rt.view_mut().update().unwrap();
    click(&mut rt, "trash-confirm-purge-1");
    assert_eq!(rt.program.logins[1].title, title);
    click(&mut rt, "trash-empty");
    Rc::make_mut(&mut Rc::make_mut(&mut rt.program.logins)[0]).deleted = true;
    click(&mut rt, "trash-confirm-empty");
    assert_eq!(rt.program.logins[1].title, title);
    assert!(!rt.program.logins[0].title.is_empty());
    click(&mut rt, "trash-empty");
    click(&mut rt, "trash-cancel-empty");
    assert_eq!(rt.program.logins[1].title, title);
    click(&mut rt, "trash-empty");
    click(&mut rt, "trash-confirm-empty");
    assert!(rt.program.logins[0].title.is_empty());
    assert!(rt.program.logins[1].title.is_empty());
    assert!(rt.program.workflows.history.is_empty());
    assert!(input::node(&rt, "trash-empty").is_none());
}

#[test]
fn native_pages_copy_feedback_waits_for_publication() {
    for (scene, id, message) in [
        (
            "authenticator",
            "totp-copy-1",
            "GitHub authenticator code copied",
        ),
        ("tools", "tools-copy", "Password copied"),
    ] {
        for success in [true, false] {
            let mut rt = make_runtime(Desktop::scene(false, true, scene));
            click(&mut rt, id);
            assert_eq!(alert(&rt), None);
            rt.sender()
                .send(rt.program.copy.result(success).unwrap())
                .unwrap();
            rt.advance(Duration::ZERO);
            rt.view_mut().update().unwrap();
            let expected = if success {
                message
            } else {
                "Couldn't copy. Try again"
            };
            assert_eq!(alert(&rt).as_deref(), Some(expected));
            rt.advance(Duration::from_secs(9));
            rt.view_mut().update().unwrap();
            rt.advance(Duration::from_secs(1));
            rt.view_mut().update().unwrap();
            assert_eq!(alert(&rt), None);
        }
    }
}

#[test]
fn native_pages_purge_removes_only_the_confirmed_items_and_their_secrets() {
    for empty in [false, true] {
        let mut model = Desktop::overview(false, true, 3);
        model.workflows.history.clear();
        let field = Workflows::secret_field_key(SecretField::Password);
        for i in 0..3 {
            let item = Rc::make_mut(&mut Rc::make_mut(&mut model.logins)[i]);
            item.deleted = i < 2;
            model.workflows.remember_login(i, item, "Before edit");
            let mut password = Secret::new();
            password.push_str(&format!("fictional password {i}"));
            model.passwords.insert(i, password);
            let mut value = Secret::new();
            value.push_str(&format!("fictional field {i}"));
            model.workflows.field_secrets.insert((i, field), value);
        }
        let mut rt = make_runtime(model);
        click(&mut rt, "nav-trash");
        if empty {
            click(&mut rt, "trash-empty");
            click(&mut rt, "trash-confirm-empty");
        } else {
            click(&mut rt, "trash-purge-0");
            click(&mut rt, "trash-confirm-purge-0");
        }
        for i in 0..3 {
            let removed = i == 0 || (empty && i == 1);
            let workflows = &rt.program.workflows;
            assert_eq!(rt.program.logins[i].title.is_empty(), removed);
            assert_eq!(
                workflows.history.iter().any(|v| v.record_index == i),
                !removed
            );
            if removed {
                assert!(!rt.program.passwords.contains_key(&i));
                assert!(!workflows.field_secrets.keys().any(|&(index, _)| index == i));
            } else {
                assert!(rt.program.passwords[&i].expose() == format!("fictional password {i}"));
                assert!(
                    workflows.field_secrets[&(i, field)].expose() == format!("fictional field {i}")
                );
            }
        }
    }
}

#[test]
fn native_pages_code_activity_waits_for_matching_success() {
    let mut rt = make_runtime(Desktop::overview(false, true, 4));
    click(&mut rt, "nav-authenticator");
    let initial = rt.program.activity_entries().len();
    click(&mut rt, "totp-copy-1");
    let late = rt.program.copy.result(true).unwrap();
    rt.sender()
        .send(rt.program.copy.result(false).unwrap())
        .unwrap();
    rt.advance(Duration::ZERO);
    assert_eq!(rt.program.activity_entries().len(), initial);
    click(&mut rt, "totp-copy-2");
    rt.sender().send(late).unwrap();
    let before_tick = rt.program.workflows.auth.now_secs;
    rt.advance(Duration::from_secs(1));
    assert!(rt.program.workflows.auth.now_secs > before_tick);
    assert_eq!(rt.program.activity_entries().len(), initial);
    let ok = rt.program.copy.result(true).unwrap();
    rt.sender().send(ok.clone()).unwrap();
    rt.sender().send(ok).unwrap();
    rt.advance(Duration::ZERO);
    assert_eq!(rt.program.activity_entries().len(), initial + 1);
    let entry = &rt.program.activity_entries()[0];
    assert_eq!(entry.kind, ActivityKind::TotpCopied);
    assert_eq!(entry.target, "Harbor Bank");
    click(&mut rt, "totp-copy-1");
    let retired = rt.program.copy.result(true).unwrap();
    click(&mut rt, "nav-history");
    rt.sender().send(retired).unwrap();
    rt.advance(Duration::ZERO);
    assert_eq!(rt.program.activity_entries().len(), initial + 1);
}

#[test]
fn native_pages_history_preserves_the_password_while_updating_initials() {
    for explicit in [false, true] {
        let mut rt = make_runtime(Desktop::overview(false, true, 4));
        if explicit {
            let mut password = Secret::new();
            password.push_str("fictional account");
            rt.program.passwords.insert(0, password);
        }
        let before = rt
            .program
            .local_secret_for(0, SecretField::Password)
            .unwrap();
        click(&mut rt, "nav-history");
        click(&mut rt, "history-group-0");
        click(&mut rt, "history-preview-0");
        click(&mut rt, "history-restore-0");
        assert_eq!(rt.program.logins[0].initials, "F");
        let after = rt
            .program
            .local_secret_for(0, SecretField::Password)
            .unwrap();
        assert!(before.expose() == after.expose());
    }
}

#[test]
fn native_pages_lock_and_navigation_dismiss_every_recovery_selection() {
    for lock in [false, true] {
        for (page, actions) in [
            ("history", &["history-group-0", "history-preview-0"][..]),
            ("trash", &["trash-preview-1"][..]),
            ("trash", &["trash-purge-1"][..]),
            ("trash", &["trash-empty"][..]),
            ("backups", &["backup-create", "backup-restore-backup-1"][..]),
            ("activity", &["activity-clear"][..]),
        ] {
            let mut rt = make_runtime(Desktop::scene(lock, true, "trash"));
            let nav = format!("nav-{page}");
            if matches!(page, "backups" | "activity") {
                click(&mut rt, "nav-history");
            }
            click(&mut rt, &nav);
            for &id in actions {
                click(&mut rt, id);
            }
            let has_selection = |state: &Workflows| {
                state.history_group.is_some()
                    || state.history_preview.is_some()
                    || state.trash_preview.is_some()
                    || state.trash_confirm_purge.is_some()
                    || state.trash_confirm_empty.is_some()
                    || state.backup_restore_id.is_some()
                    || state.backup_rollback_accepted
                    || state.clearing
            };
            assert!(has_selection(&rt.program.workflows));
            if lock {
                rt.sender().send(Msg::Lock).unwrap();
                rt.advance(Duration::ZERO);
                assert!(rt.program.page.is_none());
            } else {
                click(&mut rt, "nav-tools");
            }
            assert!(
                !has_selection(&rt.program.workflows),
                "{actions:?} lock {lock}"
            );
            if lock {
                type_secret(&mut rt, PASSWORD_ID, "fictional");
                click(&mut rt, "unlock-vault");
            }
            if matches!(page, "backups" | "activity") {
                click(&mut rt, "nav-history");
            }
            click(&mut rt, &nav);
            assert!(!has_selection(&rt.program.workflows));
            assert!(rt.program.logins[1].deleted);
            for id in [
                "trash-restore-1",
                "trash-confirm-empty",
                "trash-confirm-purge-1",
                "history-restore-0",
                "activity-confirm",
                "backup-confirm-restore",
            ] {
                assert!(input::node(&rt, id).is_none());
            }
        }
    }
}

#[test]
fn attached_note_proof_outlives_the_previous_reveal_request() {
    let (vault, snap, _) = CapableVault::new();
    let mut model = Desktop::with_records(false, snap, vault).unwrap();
    let item = Rc::make_mut(&mut Rc::make_mut(&mut model.logins)[0]);
    item.kind = backend::RecordKind::SecureNote;
    item.payload = backend::ItemPayload::SecureNote {
        locked: true,
        body: String::new(),
    };
    let (mut rt, _host) = make_monitored_runtime(model);
    click(&mut rt, "account-0");
    click(&mut rt, "show-note");
    for proof in ["wrong", "correct-horse-master-pass"] {
        pump_worker(&mut rt);
        type_secret(&mut rt, "presence-proof", proof);
        rt.advance(Duration::from_secs(16));
        assert!(rt.program.workflows.presence.active());
        assert!(rt.program.workflows.presence.proof.expose() == proof);
        click(&mut rt, "presence-submit");
    }
    pump_worker(&mut rt);
    assert!(input::node(&rt, "note-text").is_some());
    rt.advance(Duration::from_secs(31));
    assert!(rt.program.workflows.revealed.value.is_empty());
    click(&mut rt, "show-note");
    pump_worker(&mut rt);
    type_secret(&mut rt, "presence-proof", "unfinished");
    rt.sender().send(Msg::Lock).unwrap();
    rt.advance(Duration::ZERO);
    assert!(rt.program.workflows.presence.proof.is_empty());
}

fn setup_copy_key(rt: &mut TestRt, shift: bool) {
    rt.event(&Event::Key(KeyEvent {
        key: Key::Char('c'),
        pressed: true,
        repeat: false,
        text: None,
        modifiers: Modifiers {
            ctrl: true,
            shift,
            ..Default::default()
        },
    }));
    rt.view_mut().update().unwrap();
}

#[test]
fn attached_kit_copy_requires_the_focused_shortcut_and_confirmation() {
    let (mut rt, mut host, started, release) = paused_sign_in(true);
    click(&mut rt, "setup-start");
    for id in ["setup-password", "setup-confirm"] {
        type_secret(&mut rt, id, "fictional-orchard-valley-393");
    }
    click(&mut rt, "setup-create");
    started.recv_timeout(Duration::from_secs(2)).unwrap();
    release.send(()).unwrap();
    pump_worker(&mut rt);
    assert!(rt.clipboard().is_empty());
    let tree = rt.accessibility("Preview", true);
    for (_, node) in &tree.nodes {
        for text in [node.label(), node.value(), node.description()]
            .into_iter()
            .flatten()
        {
            assert!(!text.contains("fictional"));
        }
    }
    let kit = input::node(&rt, "setup-recovery-kit").unwrap();
    assert_eq!(
        rt.view().doc.element(kit).unwrap().get_attr("aria-hidden"),
        Some("true")
    );
    rt.sender()
        .send(Msg::Workflow(WorkflowMsg::SetupCopyKit))
        .unwrap();
    rt.advance(Duration::ZERO);
    assert!(rt.clipboard().is_empty());
    let lock = input::node(&rt, "setup-interrupt-recovery").unwrap();
    rt.view_mut().focus(Some(lock), true);
    setup_copy_key(&mut rt, true);
    assert!(rt.clipboard().is_empty());
    let saved = input::node(&rt, "setup-saved").unwrap();
    rt.view_mut().focus(Some(saved), true);
    setup_copy_key(&mut rt, false);
    assert!(rt.clipboard().is_empty());
    setup_copy_key(&mut rt, true);
    let requests = rt.clipboard();
    let [
        ClipboardRequest::Copy {
            text,
            sensitive: true,
            clear_after: Some(timeout),
        },
    ] = requests.as_slice()
    else {
        panic!("expected one temporary secret copy");
    };
    assert!(text.expose() == "fictional");
    assert_eq!(*timeout, Duration::from_secs(30));
    assert!(tree.nodes.iter().any(|(_, n)| {
        n.description()
            .is_some_and(|s| s.contains("clipboard history"))
    }));
    for success in [true, false] {
        if !success {
            setup_copy_key(&mut rt, true);
            assert_eq!(rt.clipboard().len(), 1);
        }
        let result = rt.program.copy.result(success).unwrap();
        rt.sender().send(result).unwrap();
        rt.advance(Duration::ZERO);
        rt.view_mut().update().unwrap();
        assert_eq!(rt.view().focused(), Some(saved));
        assert!(input::node(&rt, "utility-copy-feedback").is_some());
        rt.advance(Duration::from_secs(3));
        rt.view_mut().update().unwrap();
        assert_eq!(rt.view().focused(), Some(saved));
        assert!(input::node(&rt, "utility-copy-feedback").is_none());
    }
    send_key(&mut rt, Key::Enter);
    assert!(input::node(&rt, "setup-proof").is_some());
    assert!(rt.program.workflows.setup.recovery_kit.is_empty());
    setup_copy_key(&mut rt, true);
    assert!(rt.clipboard().is_empty());
    host.notify(HostState::Blocked);
    rt.advance(Duration::ZERO);
    setup_copy_key(&mut rt, true);
    assert!(rt.clipboard().is_empty());
}

#[test]
fn attached_pin_notice_only_reports_enrollment() {
    let (mut rt, _host, started, release) = paused_sign_in(false);
    type_secret(&mut rt, PASSWORD_ID, "fictional");
    click(&mut rt, "unlock-vault");
    pump_worker(&mut rt);
    click(&mut rt, "nav-settings");
    click(&mut rt, "settings-tab-security");
    click(&mut rt, "open-pin");
    type_secret(&mut rt, "device-password", "fictional");
    type_secret(&mut rt, "device-pin", "135790");
    type_secret(&mut rt, "device-confirm", "135790");
    click(&mut rt, "save-device-pin");
    started.recv_timeout(Duration::from_secs(2)).unwrap();
    release.send(()).unwrap();
    pump_worker(&mut rt);
    let prefs = &rt.program.workflows.security_prefs;
    assert!(prefs.pin_enabled);
    assert_eq!(alert(&rt).as_deref(), Some("PIN saved"));
}

pub(crate) fn screen_text(rt: &TestRt, label: &str) -> bool {
    let doc = &rt.view().doc;
    doc.descendants(doc.root())
        .into_iter()
        .any(|n| doc.text(n) == Some(label))
}

#[test]
fn screens_unlock_only_offers_available_alternatives() {
    let mut rt = make_runtime(Desktop::scene(false, true, "locked"));
    for id in [
        "unlock-method-pin",
        "unlock-method-hello",
        "unlock-method-password",
    ] {
        assert!(input::node(&rt, id).is_none(), "{id}");
    }
    type_secret(&mut rt, PASSWORD_ID, "fictional");
    click(&mut rt, "unlock-method-recovery");
    assert!(rt.program.unlock.password.is_empty());
    assert_eq!(rt.view().focused(), input::node(&rt, "unlock-recovery"));
    type_secret(&mut rt, "unlock-recovery", "fictional");
    click(&mut rt, "unlock-method-password");
    assert!(rt.program.workflows.unlock_recovery.is_empty());
    assert_eq!(rt.view().focused(), input::node(&rt, PASSWORD_ID));
}

#[test]
fn screens_ring_paints_the_remaining_fraction() {
    use latticeui::{raster::Canvas, style::value::Rgba};
    for (period, remaining, expected) in [
        (30, 21, [true, true, true, false]),
        (60, 15, [true, false, false, false]),
        (30, 30, [true; 4]),
        (30, 3, [false; 4]),
        (0, 0, [false; 4]),
    ] {
        let mut model = Desktop::scene(false, true, "authenticator");
        model.workflows.auth.entries.truncate(1);
        model.workflows.auth.entries[0].period = period;
        model.workflows.auth.now_secs = 3_000_000_000 + period - remaining;
        let sheet = Stylesheet::parse(concat!(
            ":root{--radius-pill:999px;--accent-link:red;--warn-text:blue;--field-bg:white;--key:white;--surface:white}
             .sidebar,.app-chrome,.view-header,.workflow-actions{display:none}
             .authenticator-list {width:600px}",
            include_str!("../../design/pages.css")
        ));
        let mut rt = Application::new(model).into_runtime(
            stylist(sheet, 900., 600., false),
            latticeui::layout::FixedAdvance,
        );
        let mut c = Canvas::new(900, 600, 1., Rgba::WHITE);
        rt.view_mut().draw(&mut c);
        let v = rt.view();
        let n = v
            .doc
            .descendants(v.doc.root())
            .into_iter()
            .find(|&n| {
                v.doc
                    .element(n)
                    .is_some_and(|e| e.has_class("code-countdown"))
            })
            .unwrap();
        let b = v.frame().unwrap().layout.get(n).unwrap().border_box;
        let x = (b.x + b.width / 2.).round() as usize;
        let y = (b.y + b.height / 2.).round() as usize;
        for ((px, py), painted) in [
            (x + 11, y - 12),
            (x + 11, y + 11),
            (x - 12, y + 11),
            (x - 12, y - 12),
        ]
        .into_iter()
        .zip(expected)
        {
            assert_eq!(
                c.pixel(px, py) == [255, 0, 0, 255],
                painted,
                "{remaining}/{period} {px},{py} {b:?} {:?}",
                c.pixel(px, py)
            );
        }
        if remaining == 3 {
            assert_eq!(c.pixel(x + 4, y - 17), [0, 0, 255, 255]);
        }
        if remaining == 0 {
            assert!(!screen_text(&rt, "0"));
        }
        assert_ne!(c.pixel(x + 5, y - 7), [255, 0, 0, 255]);
    }
}

fn drawn_ring(remaining: u64) -> (TestRt, latticeui::raster::Canvas) {
    let mut model = Desktop::scene(false, true, "authenticator");
    model.workflows.auth.entries.truncate(1);
    model.workflows.auth.entries[0].period = 30;
    model.workflows.auth.now_secs = 3_000_000_000 + 30 - remaining;
    let sheet = Stylesheet::parse(concat!(
        include_str!("../../design/tokens.css"),
        ":root{--accent-link:red;--warn-text:red;--field-bg:white;--key:white;--surface:white;--text:white;--text-2:white;--text-muted:white}
         .sidebar,.app-chrome,.view-header,.workflow-actions,.code-countdown small{display:none}
         .authenticator-list {width:600px}",
        include_str!("../../design/pages.css")
    ));
    let rt = Application::new(model).into_runtime(
        stylist(sheet, 900., 600., false),
        latticeui::layout::FixedAdvance,
    );
    let canvas = latticeui::raster::Canvas::new(900, 600, 1., latticeui::style::value::Rgba::WHITE);
    (rt, canvas)
}

fn reds(canvas: &latticeui::raster::Canvas) -> Vec<(usize, usize)> {
    (0..600)
        .flat_map(|y| (0..900).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            let [r, g, b, _] = canvas.pixel(x, y);
            r > 200 && g < 200 && b < 200
        })
        .collect()
}

#[test]
fn a_ring_past_half_way_leaves_nothing_on_the_other_side() {
    let (mut rt, mut canvas) = drawn_ring(12);
    rt.view_mut().draw(&mut canvas);
    rt.advance(Duration::from_secs(1));
    rt.view_mut().draw(&mut canvas);
    rt.advance(Duration::from_millis(900));
    rt.view_mut().draw(&mut canvas);
    let painted = reds(&canvas);
    let ring = vault_nodes(&rt, "code-countdown")[0];
    let area = rt
        .view()
        .frame()
        .unwrap()
        .layout
        .get(ring)
        .unwrap()
        .border_box;
    let (middle, low) = (area.x + area.width / 2. - 1., area.y + area.height * 0.8);
    assert!(!painted.is_empty());
    for (x, y) in painted {
        assert!(
            x as f32 >= middle && (y as f32) < low,
            "{x},{y} in {area:?}"
        );
    }
}

#[test]
fn the_ring_glides_between_two_seconds() {
    let (mut rt, mut canvas) = drawn_ring(25);
    rt.view_mut().draw(&mut canvas);
    rt.advance(Duration::from_millis(1900));
    rt.view_mut().draw(&mut canvas);
    let mut seen = vec![reds(&canvas).len()];
    for _ in 0..8 {
        rt.advance(Duration::from_millis(125));
        rt.view_mut().draw(&mut canvas);
        seen.push(reds(&canvas).len());
    }
    let steps = seen.windows(2).filter(|pair| pair[1] < pair[0]).count();
    assert!(steps >= 6, "{seen:?}");
}

#[test]
fn screens_direct_authenticator_ticks_and_stops() {
    let mut rt = make_runtime(Desktop::scene(false, true, "authenticator"));
    let before = rt.program.workflows.auth.now_secs;
    rt.advance(Duration::from_secs(1));
    assert!(rt.program.workflows.auth.now_secs > before);
    click(&mut rt, "nav-vault");
    assert!(rt.program.workflows.auth.totp_timer.is_none());
}

#[test]
fn screens_history_explains_the_edit_before_preview() {
    let mut rt = make_runtime(Desktop::overview(false, true, 4));
    click(&mut rt, "account-0");
    click(&mut rt, "edit-login");
    type_into(&mut rt, "login-title", "Other studio");
    click(&mut rt, "save-login");
    rt.advance(Duration::from_millis(40));
    click(&mut rt, "nav-history");
    click(&mut rt, "history-group-0");
    assert!(screen_text(&rt, "You changed the name"));
    assert!(input::node(&rt, "history-restore-0").is_none());
}

#[test]
fn screens_general_discloses_shortcuts_and_cancels_invalid_edits() {
    let mut rt = make_runtime(Desktop::scene(false, true, "settings"));
    assert!(input::node(&rt, "shell-toggle-minimized").is_none());
    assert!(screen_text(&rt, "Keyboard shortcuts"));
    assert!(!screen_text(&rt, "Lock the vault"));
    click(&mut rt, "show-shortcuts");
    assert!(screen_text(&rt, "Lock the vault"));
    click(&mut rt, "show-shortcuts");
    assert!(!screen_text(&rt, "Lock the vault"));
    assert!(input::node(&rt, "shell-shortcut-input").is_none());
    click(&mut rt, "shell-edit-shortcut");
    type_into(&mut rt, "shell-shortcut-input", "Ctrl+L");
    click(&mut rt, "shell-apply-shortcut");
    assert!(rt.program.integrations.shell.shortcut_error.is_some());
    click(&mut rt, "shell-cancel-shortcut");
    click(&mut rt, "shell-edit-shortcut");
    let shell = &rt.program.integrations.shell;
    assert_eq!(shell.shortcut_input, shell.quick_access_shortcut);
    assert!(shell.shortcut_error.is_none());
}

#[test]
fn screens_extras_only_keeps_saved_credentials() {
    let mut rt = make_runtime(Desktop::scene(false, true, "settings-extras"));
    assert!(input::node(&rt, "alias-token").is_none());
    for end in [
        "alias-cancel",
        "settings-tab-general",
        "nav-vault",
        "alias-save",
    ] {
        click(&mut rt, "alias-toggle");
        type_secret(&mut rt, "alias-token", "fictional");
        click(&mut rt, end);
        assert!(rt.program.integrations.aliases.token_input.is_empty());
        if end == "nav-vault" {
            click(&mut rt, "nav-settings");
        }
        if input::node(&rt, "alias-toggle").is_none() {
            click(&mut rt, "settings-tab-extras");
        }
        assert!(input::node(&rt, "alias-token").is_none());
    }
    click(&mut rt, "settings-tab-general");
    click(&mut rt, "settings-tab-extras");
    assert!(rt.program.integrations.aliases.configured);
    click(&mut rt, "alias-remove");
    assert!(rt.program.integrations.aliases.saved_token.is_empty());
}

fn ask_from_the_terminal(rt: &mut TestRt) {
    click(rt, "settings-tab-about");
    click(rt, "terminal-example");
}

#[test]
fn screens_terminal_empty_state() {
    let mut rt = make_runtime(Desktop::scene(false, true, "settings-extras"));
    assert!(rt.program.integrations.terminal.permissions.is_empty());
    assert!(input::node(&rt, "terminal-forget-all").is_none());
    ask_from_the_terminal(&mut rt);
    click(&mut rt, "approval-approve");
    click(&mut rt, "settings-tab-extras");
    assert!(input::node(&rt, "terminal-forget-all").is_some());
}

#[test]
fn screens_history_hover_covers_the_indent_only_on_the_active_row() {
    use latticeui::{raster::Canvas, style::value::Rgba};
    let sheet = Stylesheet::parse(concat!(
        ":root{--space-2:8px;--space-3:12px;--space-4:16px;--space-6:24px;--control-hover:red}
        .sidebar,.app-chrome,.view-header{display:none}
        .history-row,.history-group-header{display:flex;width:100%;padding:16px}
        .history-group-header:hover,.history-row:hover{background:red}
        .history-row-detail{flex:1}
        .history-row-actions button{width:32px;height:32px}",
        include_str!("../../design/pages.css")
    ));
    let mut rt = Application::new(Desktop::scene(false, true, "history")).into_runtime(
        stylist(sheet, 900., 600., false),
        latticeui::layout::FixedAdvance,
    );
    click(&mut rt, "history-group-0");
    let mut c = Canvas::new(900, 600, 1., Rgba::WHITE);
    rt.view_mut().draw(&mut c);
    let bounds = |id| {
        rt.view()
            .frame()
            .unwrap()
            .layout
            .get(input::node(&rt, id).unwrap())
            .unwrap()
            .border_box
    };
    let header = bounds("history-group-0");
    let row = bounds("history-preview-0");
    let x = header.x + 8.;
    let y = row.y + 10.;
    for (pointer, hovered) in [(y, true), (header.y + 10., false)] {
        rt.event(&Event::PointerMoved {
            x: x + 30.,
            y: pointer,
        });
        rt.view_mut().draw(&mut c);
        assert_eq!(c.pixel(x as usize, y as usize) == [255, 0, 0, 255], hovered);
    }
}

#[test]
fn screens_theme_pins_current_colour_and_resumes_system() {
    let style = stylist(Stylesheet::parse(""), 1120., 760., false);
    let mut window = Application::new(Desktop::scene(false, true, "settings"))
        .window(style, latticeui::text::SystemText::new());
    window.follow_system = true;
    window.system_theme_changed(false);
    let select = |window: &mut Window, id: &str| {
        let n = input::node(&window.runtime, id).unwrap();
        window.runtime.apply(vec![Action::Click(n)]);
        window.event(&Event::Focus(true));
    };
    select(&mut window, "theme-light");
    window.system_theme_changed(true);
    assert!(!window.runtime.program.dark);
    select(&mut window, "theme-system");
    assert!(window.runtime.program.dark);
    window.system_theme_changed(false);
    assert!(!window.runtime.program.dark);
}

#[test]
fn screens_unlock_uses_the_filled_field() {
    let sheet=Stylesheet::parse(concat!(
        ":root{--field-bg:green;--field-border:transparent;--surface-inset:white;--border-input:red}
        .unlock-card input:not([type=checkbox]){background:var(--field-bg);border:1px solid var(--field-border)}",
        include_str!("../../design/base.css")));
    let mut rt = Application::new(Desktop::scene(false, true, "locked")).into_runtime(
        stylist(sheet, 900., 600., false),
        latticeui::layout::FixedAdvance,
    );
    rt.view_mut().update().unwrap();
    let field = input::node(&rt, PASSWORD_ID).unwrap();
    let style = rt.view().frame().unwrap().styles.style(field).unwrap();
    assert_eq!(style.background_color.r, 0.);
    assert!(
        style
            .border_colors
            .iter()
            .all(|edge| edge.is_none_or(|color| color.a == 0.))
    );
}

fn vault_chord(rt: &mut TestRt, key: char) {
    crate::dispatch(
        rt,
        &Event::Key(KeyEvent {
            key: Key::Char(key),
            pressed: true,
            repeat: false,
            text: None,
            modifiers: Modifiers {
                ctrl: true,
                ..Default::default()
            },
        }),
    );
    rt.view_mut().update().unwrap();
}

#[test]
fn screens_login_shortcuts_respect_focus_and_open_the_requested_editor() {
    let mut rt = make_runtime(Desktop::overview(false, true, 4));
    let search = input::node(&rt, SEARCH_ID).unwrap();
    rt.view_mut().focus(Some(search), true);
    vault_chord(&mut rt, 'n');
    assert!(!rt.program.editing());
    rt.view_mut().focus(None, false);
    vault_chord(&mut rt, 'n');
    assert!(rt.program.editing());
    assert!(input::node(&rt, "login-create-alias").is_none());
    click(&mut rt, "editor-close");
    click(&mut rt, "account-0");
    vault_chord(&mut rt, 'e');
    assert!(rt.program.editing());
    type_into(&mut rt, "login-title", "Draft");
    vault_chord(&mut rt, 'n');
    let title = input::node(&rt, "login-title").unwrap();
    assert_eq!(
        rt.view().doc.element(title).unwrap().get_attr("value"),
        Some("Draft")
    );
}

#[test]
fn screens_alias_fills_only_an_empty_unsaved_login() {
    let mut model = Desktop::overview(false, true, 4);
    model.integrations.aliases.configured = true;
    model.integrations.aliases.fail_next_create = true;
    model.begin_edit(None);
    let mut rt = make_runtime(model);
    type_into(&mut rt, "login-title", "Studio");
    type_into(&mut rt, "login-email", "keep");
    assert!(input::node(&rt, "login-create-alias").is_none());
    type_into(&mut rt, "login-email", "");
    click(&mut rt, "login-create-alias");
    assert!(rt.program.integrations.aliases.created_aliases.is_empty());
    assert!(rt.program.editor_error());
    click(&mut rt, "login-create-alias");
    assert!(input::node(&rt, "login-create-alias").is_none());
    let name = input::node(&rt, "login-email").unwrap();
    assert_eq!(
        rt.view().doc.element(name).unwrap().get_attr("value"),
        Some("studio.101@alias.example")
    );
    assert!(rt.program.editing());
}

#[test]
fn screens_alias_replacement_requires_a_new_token() {
    let mut rt = make_runtime(Desktop::scene(false, true, "settings-extras"));
    click(&mut rt, "alias-toggle");
    type_secret(&mut rt, "alias-token", "fictional");
    click(&mut rt, "alias-save");
    click(&mut rt, "alias-replace");
    click(&mut rt, "alias-save");
    assert!(rt.program.integrations.aliases.error.is_some());
    type_secret(&mut rt, "alias-token", "other");
    click(&mut rt, "alias-cancel");
    assert!(rt.program.integrations.aliases.token_input.is_empty());
    assert_eq!(
        rt.program.integrations.aliases.saved_token.expose(),
        "fictional"
    );
    click(&mut rt, "alias-replace");
    type_secret(&mut rt, "alias-token", "other");
    click(&mut rt, "alias-save");
    assert_eq!(
        rt.program.integrations.aliases.saved_token.expose(),
        "other"
    );
}

#[test]
fn screens_terminal_example_requires_approval() {
    let mut rt = make_runtime(Desktop::scene(false, true, "settings-extras"));
    click(&mut rt, "terminal-enabled");
    click(&mut rt, "settings-tab-about");
    assert!(input::node(&rt, "terminal-example").is_none());
    click(&mut rt, "settings-tab-extras");
    click(&mut rt, "terminal-enabled");
    ask_from_the_terminal(&mut rt);
    click(&mut rt, "approval-decline");
    assert!(rt.program.integrations.terminal.permissions.is_empty());
    ask_from_the_terminal(&mut rt);
    click(&mut rt, "approval-approve");
    assert_eq!(rt.program.integrations.terminal.permissions.len(), 1);
    click(&mut rt, "settings-tab-extras");
    click(&mut rt, "terminal-forget-all");
    assert!(rt.program.integrations.terminal.permissions.is_empty());
}

#[test]
fn screens_settings_preserves_keyboard_focus_after_a_pointer_selection() {
    use latticeui::style::computed::BorderStyle;
    let style = stylist(
        Stylesheet::parse(concat!(
            ":root{--focus-ring:green}.sidebar,.app-chrome,.settings-panel,.view-header{display:none}.settings-sections{display:flex;flex-direction:column}button{width:160px;height:40px}svg{width:14px;height:14px}",
            include_str!("../../design/base.css"),
            include_str!("../../design/settings.css")
        )),
        1120.,
        760.,
        false,
    );
    let mut rt = Application::new(Desktop::scene(false, true, "settings"))
        .into_runtime(style, latticeui::layout::FixedAdvance);
    rt.view_mut().update().unwrap();
    let extras = input::node(&rt, "settings-tab-extras").unwrap();
    let b = rt.view().visible_bounds(extras).unwrap();
    crate::dispatch(
        &mut rt,
        &Event::PointerMoved {
            x: b.x + 40.,
            y: b.y + 12.,
        },
    );
    for pressed in [true, false] {
        crate::dispatch(
            &mut rt,
            &Event::PointerButton {
                button: latticeui::platform::Button::Left,
                pressed,
            },
        );
    }
    rt.view_mut().update().unwrap();
    assert_eq!(rt.program.workflows.settings_tab, SettingsTab::Extras);
    assert!(
        !rt.view()
            .doc
            .state(extras)
            .contains(latticeui::dom::State::FOCUS_VISIBLE)
    );
    send_key(&mut rt, Key::Down);
    let data = input::node(&rt, "settings-tab-data").unwrap();
    assert_eq!(rt.view().focused(), Some(data));
    assert!(
        rt.view()
            .doc
            .state(data)
            .contains(latticeui::dom::State::FOCUS_VISIBLE)
    );

    let ring = |id| {
        let styles = &rt.view().frame().unwrap().styles;
        styles.style(id).unwrap().outline_style
    };
    assert_eq!(ring(data), BorderStyle::Solid);
    assert_eq!(ring(extras), BorderStyle::None);
}

#[test]
fn screens_reselecting_pin_after_denial_focuses_without_submitting() {
    let (vault, _, _) = CapableVault::new();
    let (mut rt, _host) = make_monitored_runtime(Desktop::locked_records(false, vault));
    click(&mut rt, "unlock-method-pin");
    type_secret(&mut rt, "unlock-pin", "000000");
    click(&mut rt, "unlock-pin-submit");
    pump_worker(&mut rt);
    assert_eq!(rt.view().focused(), input::node(&rt, "unlock-pin"));
    type_secret(&mut rt, "unlock-pin", "246810");
    rt.view_mut().focus(None, false);
    click(&mut rt, "unlock-method-pin");
    assert_eq!(rt.view().focused(), input::node(&rt, "unlock-pin"));
    assert_eq!(rt.program.workflows.security_prefs.pin_attempts, 1);
    assert!(!rt.program.workflows.unlock_pin.is_empty());
    assert!(rt.program.page.is_none());
    click(&mut rt, "unlock-pin-submit");
    pump_worker(&mut rt);
    assert_eq!(rt.program.page, Some(Page::Vault));
}

#[test]
fn screens_review_system_startup_marks_system_when_light_already_matches() {
    for dark in [false, true] {
        let style = stylist(Stylesheet::parse(""), 1120., 760., dark);
        let mut window = Application::new(Desktop::scene(dark, true, "settings"))
            .window(style, SystemText::new());
        window.follow_system = true;
        window.runtime.program.follow_system = true;
        window.system_theme_changed(dark);
        window.runtime.view_mut().update().unwrap();
        let system = input::node(&window.runtime, "theme-system").unwrap();
        assert_eq!(
            window
                .runtime
                .view()
                .doc
                .element(system)
                .unwrap()
                .get_attr("aria-pressed"),
            Some("true")
        );
    }
}

#[test]
fn a_site_logo_is_one_picture_and_a_blank_or_broken_one_leaves_the_letters() {
    let red = [200, 40, 40, 255].repeat(96 * 48);
    let logo = crate::site_graphic(96, 48, &red).expect("a logo");
    let logo = &logo.drawing;
    let area = logo.view_box().rect();
    assert_eq!((area.width, area.height), (96., 48.));
    assert!(logo.shapes().is_empty());
    assert!(crate::site_graphic(96, 48, &[0; 96 * 48 * 4]).is_none());
    assert!(crate::site_graphic(96, 48, &red[4..]).is_none());
    assert!(crate::site_graphic(300, 1, &[255; 1200]).is_none());
}

#[test]
fn website_icons_distinguish_unsupported_vaults_from_sample_data() {
    let (vault, mut snap, state) = CapableVault::new();
    state.lock().unwrap().records.clear();
    snap.records.clear();
    let model = Desktop::with_records(false, snap, vault).unwrap();
    let (mut rt, _host) = make_monitored_runtime(model);
    click(&mut rt, "nav-settings");
    assert_eq!(rt.program.workflows.security_prefs.icon_cache_count, 0);
    for id in ["clear-icon-cache", "toggle-website-icons"] {
        assert!(input::node(&rt, id).is_none());
    }
    assert!(screen_text(&rt, "Unavailable for this vault."));
    click(&mut rt, "settings-tab-extras");
    assert!(input::node(&rt, "alias-token").is_none());
    assert!(input::node(&rt, "terminal-enabled").is_none());
    let alias = input::node(&rt, "alias-toggle").unwrap();
    let alias = rt.view().doc.element(alias).unwrap();
    assert!(alias.get_attr("disabled").is_some());
    let mut demo = make_runtime(Desktop::scene(false, true, "settings"));
    assert!(screen_text(&demo, "14 sample icons."));
    click(&mut demo, "clear-icon-cache");
    assert!(screen_text(&demo, "No sample icons."));
}

#[test]
fn screens_review_distinguishes_preferences_from_desktop_changes() {
    let mut rt = make_runtime(Desktop::scene(false, true, "settings"));
    assert!(screen_text(
        &rt,
        "Closing the window still quits the preview."
    ));
    assert!(screen_text(&rt, "The preview doesn't change your desktop."));
    click(&mut rt, "shell-toggle-tray");
    assert!(!rt.program.integrations.shell.tray_enabled);
    assert!(screen_text(&rt, "The preview doesn't register shortcuts."));
    click(&mut rt, "shell-edit-shortcut");
    type_into(&mut rt, "shell-shortcut-input", "Ctrl+Alt+Q");
    click(&mut rt, "shell-apply-shortcut");
    assert_eq!(alert(&rt).as_deref(), Some("Shortcut set to Ctrl+Alt+Q"));
}

#[test]
fn screens_review_repeat_terminal_requests_always_prompt() {
    let mut rt = make_runtime(Desktop::scene(false, true, "settings-extras"));
    for _ in 0..2 {
        ask_from_the_terminal(&mut rt);
        assert!(rt.program.integrations.terminal.pending_request.is_some());
        click(&mut rt, "approval-approve");
        assert_eq!(rt.program.integrations.terminal.permissions.len(), 1);
    }
    click(&mut rt, "settings-tab-extras");
    assert!(screen_text(&rt, "These never skip a prompt."));
    click(&mut rt, "terminal-forget-all");
    assert!(rt.program.integrations.terminal.permissions.is_empty());
    assert!(input::node(&rt, "terminal-forget-all").is_none());
    ask_from_the_terminal(&mut rt);
    assert!(rt.program.integrations.terminal.pending_request.is_some());
}

#[test]
fn the_opening_shows_one_door_with_one_key_in_it() {
    for dark in [false, true] {
        let rt = make_runtime(Desktop::scene(dark, true, "locked"));
        for layer in ["opening-panel", "door-key"] {
            assert_eq!(vault_nodes(&rt, layer).len(), 1, "{layer}");
        }
        assert!(vault_nodes(&rt, "door-opening").is_empty());
        let rt = make_runtime(Desktop::scene(dark, true, "list"));
        assert_eq!(vault_nodes(&rt, "door-opening").len(), 1);
    }
}

#[test]
fn menus_open_beside_their_control_without_moving_the_page() {
    let ways: [&[&str]; 7] = [
        &["filter"],
        &["select", "check-0", "move", "destination"],
        &["add-item", "add-login", "login-more", "login-matching"],
        &["add-item", "add-login", "login-folder"],
        &["nav-settings", "settings-picker"],
        &["nav-settings", "import-source"],
        &["add-item"],
    ];
    for (width, height) in [(1280., 800.), (1000., 720.), (820., 700.), (390., 800.)] {
        for way in ways {
            let compact = width <= 860.;
            if way.contains(&"settings-picker") && !compact {
                continue;
            }
            let empty = way == ["add-item"];
            let sheet = Stylesheet::parse(&crate::assets::styles());
            let style = stylist(sheet, width, height, false);
            let mut rt = if way.contains(&"import-source") {
                let (mut rt, ..) = sync::opened(backend::DesktopServices::default());
                rt.program.workflows.settings_tab = SettingsTab::Data;
                rt.program.compact_settings = compact;
                rt.view_mut().stylist = style;
                rt
            } else {
                let mut model = if empty {
                    Desktop::from_logins(false, Vec::new(), ["Personal", "Work"])
                } else {
                    Desktop::scene(false, width > 960., "list")
                };
                model.page = Some(Page::Vault);
                model.compact_settings = compact;
                Application::new(model).into_runtime(style, latticeui::layout::FixedAdvance)
            };
            let (last, steps) = way.split_last().unwrap();
            for id in steps {
                click(&mut rt, id);
            }
            rt.advance(Duration::from_secs(1));
            rt.view_mut().update().unwrap();
            let control = input::node(&rt, last).unwrap_or_else(|| panic!("{way:?} at {width}"));
            rt.view_mut().scroll_into_view(control);
            rt.view_mut().update().unwrap();
            let before = rt.view().visible_bounds(control).unwrap();
            let (x, y) = (before.x + before.width / 2., before.y + before.height / 2.);
            crate::dispatch(&mut rt, &Event::PointerMoved { x, y });
            for pressed in [true, false] {
                let button = latticeui::platform::Button::Left;
                crate::dispatch(&mut rt, &Event::PointerButton { button, pressed });
            }
            for _ in 0..12 {
                rt.advance(Duration::from_millis(25));
                rt.view_mut().update().unwrap();
            }
            let menus = vault_nodes(&rt, "choice-menu");
            assert_eq!(menus.len(), 1, "{way:?} at {width}");
            let after = rt.view().visible_bounds(control).unwrap();
            assert!(
                (before.x - after.x).abs() < 1. && (before.y - after.y).abs() < 1.,
                "{way:?} at {width} moved from {} to {}",
                before.y,
                after.y
            );
            let layout = &rt.view().frame().unwrap().layout;
            let menu = layout.get(menus[0]).unwrap().border_box;
            if empty {
                assert!(menu.width < 280., "{way:?} at {width}: {}", menu.width);
            } else {
                let beside = if *last == "filter" { 48. } else { 0. };
                assert!(
                    (before.width + beside - menu.width).abs() < 1.5,
                    "{way:?} at {width}: {} opens {}",
                    before.width,
                    menu.width
                );
            }
        }
    }
}

#[test]
fn a_saved_password_that_is_easy_to_guess_is_not_called_strong() {
    let mut desktop = Desktop::new(false);
    desktop.page = Some(Page::Vault);
    let mut rt = make_runtime(desktop);
    for (score, kinds, level) in [
        (3, vec!["compromised-pattern"], "Fair password"),
        (4, vec!["compromised-pattern"], "Fair password"),
        (1, vec!["compromised-pattern"], "Weak password"),
        (3, vec![], "Strong password"),
    ] {
        let login = &mut std::rc::Rc::make_mut(&mut rt.program.logins)[0];
        std::rc::Rc::make_mut(login).options = Some(Box::new(backend::LoginOptions {
            password_score: score,
            issue_kinds: kinds,
            ..Default::default()
        }));
        rt.program.list.selected = Some(0);
        rt.program.list.detail = true;
        rt.sender().send(Msg::Theme(false)).unwrap();
        rt.advance(Duration::ZERO);
        rt.view_mut().update().unwrap();
        let shown = vault_nodes(&rt, "password-strength");
        assert_eq!(shown.len(), 1);
        let label = rt.view().doc.element(shown[0]).unwrap();
        assert_eq!(label.get_attr("aria-label"), Some(level));
    }
}

#[test]
fn every_password_form_says_why_a_long_password_is_easy_to_guess() {
    let guessable = "Qwerty123456!-and-more";
    let reason = "It has a pattern attackers try first.";
    let mut setup = make_runtime(Desktop::setup(false));
    let mut editor = make_runtime(Desktop::scene(false, true, "list"));
    let mut checker = make_runtime(Desktop::scene(false, true, "tools-strength"));
    click(&mut editor, "add-item");
    click(&mut editor, "add-login");
    for (rt, field) in [
        (&mut setup, "setup-password"),
        (&mut editor, "login-password"),
        (&mut checker, "tools-check"),
    ] {
        type_secret(rt, field, "copper-tulip-harbour-lantern");
        assert!(!screen_text(rt, reason), "{field}");
        type_secret(rt, field, guessable);
        assert!(screen_text(rt, reason), "{field}");
    }
}

#[test]
fn a_login_that_needs_a_look_says_why() {
    let mut desktop = Desktop::new(false);
    desktop.page = Some(Page::Vault);
    let flagged: Vec<_> = (0..desktop.logins.len())
        .filter(|&key| desktop.logins[key].needs_work)
        .collect();
    assert!(!flagged.is_empty());
    assert_eq!(flagged.len(), desktop.findings());
    let mut rt = make_runtime(desktop);
    for key in flagged {
        rt.program.list.selected = Some(key);
        rt.program.list.detail = true;
        rt.sender().send(Msg::Theme(false)).unwrap();
        rt.advance(Duration::ZERO);
        rt.view_mut().update().unwrap();
        let tags = vault_nodes(&rt, "issue-chip");
        assert_eq!(tags.len(), 1);
        let doc = &rt.view().doc;
        let words: String = doc
            .descendants(tags[0])
            .into_iter()
            .filter_map(|node| doc.text(node))
            .collect();
        assert!(
            ["Weak", "Reused", "Possible", "Website"]
                .iter()
                .any(|start| words.starts_with(start)),
            "{words}"
        );
    }
    let options = |kinds: &[&'static str]| backend::LoginOptions {
        issue_kinds: kinds.to_vec(),
        ..Default::default()
    };
    let label = |kinds, breached| crate::findings::issue_label(Some(&options(kinds)), breached);
    assert_eq!(label(&["weak-password"], false), "Weak password");
    assert_eq!(label(&[], true), "Breached password");
    assert_eq!(
        label(&["weak-password", "url"], true),
        "Breached password and 2 more"
    );
    assert_eq!(label(&[], false), "Needs a look");
}

fn pending_password_copy() -> (TestRt, HostSession) {
    let (vault, snap, state) = CapableVault::new();
    state.lock().unwrap().require_presence = false;
    let model = Desktop::with_records(false, snap, vault).unwrap();
    let (mut rt, host) = make_monitored_runtime(model);
    click(&mut rt, "account-0");
    click(&mut rt, "copy-password");
    pump_worker(&mut rt);
    assert!(rt.program.workflows.release_armed);
    (rt, host)
}

#[test]
fn screens_system_theme_preserves_only_an_authorized_pending_copy() {
    for lock in [false, true] {
        let (mut rt, mut host) = pending_password_copy();
        rt.sender().send(Msg::Theme(true)).unwrap();
        rt.advance(Duration::ZERO);
        assert!(rt.program.dark);
        if lock {
            host.notify(HostState::Blocked);
            rt.advance(Duration::ZERO);
            assert!(rt.clipboard().is_empty());
            assert!(rt.program.copy.result(true).is_none());
        } else {
            assert!(matches!(
                rt.clipboard().as_slice(),
                [ClipboardRequest::Copy { sensitive: true, clear_after: Some(timeout), .. }]
                    if *timeout == Duration::from_secs(30)
            ));
            assert!(rt.program.copy.result(true).is_some());
        }
        rt.sender().send(Msg::Theme(false)).unwrap();
        rt.advance(Duration::ZERO);
        assert!(!rt.program.workflows.release_armed);
        assert!(rt.clipboard().is_empty());
    }
}

#[test]
fn a_background_answer_leaves_a_pending_copy_alone_and_a_lock_still_stops_it() {
    for lock in [false, true] {
        let (mut rt, mut host) = pending_password_copy();
        rt.program.store.peeking = Some(u64::MAX);
        let answer = worker::ReplyMessage(u64::MAX, Err(Failure::Conflict));
        rt.sender().send(Msg::Finished(answer)).unwrap();
        rt.advance(Duration::ZERO);
        assert!(rt.program.store.peeking.is_none());
        if lock {
            host.notify(HostState::Blocked);
            rt.advance(Duration::ZERO);
            assert!(rt.clipboard().is_empty());
        } else {
            assert!(matches!(
                rt.clipboard().as_slice(),
                [ClipboardRequest::Copy {
                    sensitive: true,
                    ..
                }]
            ));
            assert!(rt.program.copy.result(true).is_some());
        }
        assert!(!rt.program.workflows.release_armed);
        assert!(rt.clipboard().is_empty());
    }
}

#[test]
fn any_other_answer_still_cancels_a_pending_copy() {
    let (mut rt, _host) = pending_password_copy();
    let answer = worker::ReplyMessage(u64::MAX, Err(Failure::Conflict));
    rt.sender().send(Msg::Finished(answer)).unwrap();
    rt.advance(Duration::ZERO);
    assert!(rt.clipboard().is_empty());
    assert!(rt.program.copy.result(true).is_none());
}

#[test]
fn screens_user_theme_choice_still_cancels_pending_copy() {
    let (mut rt, _host) = pending_password_copy();
    click(&mut rt, "nav-settings");
    click(&mut rt, "theme-dark");
    assert!(rt.program.dark);
    assert!(rt.clipboard().is_empty());
    assert!(rt.program.copy.result(true).is_none());
}
mod account;
mod connected;
mod data;
mod home;
mod idle;
mod items;
mod motion;
mod pin;
mod shown;
mod sync;
mod typing;
mod vault_key;

#[test]
fn login_contact_fields_survive_reopening_the_editor() {
    let mut rt = make_runtime(Desktop::scene(false, true, "list"));
    click(&mut rt, "add-item");
    click(&mut rt, "add-login");
    type_into(&mut rt, "login-title", "Harbor");
    type_into(&mut rt, "login-email", "alex@harbor.example");
    click(&mut rt, "save-login");
    rt.advance(Duration::from_millis(40));
    click(&mut rt, "edit-login");
    let email = input::node(&rt, "login-email").unwrap();
    assert_eq!(
        rt.view().doc.element(email).unwrap().get_attr("value"),
        Some("alex@harbor.example")
    );
}
