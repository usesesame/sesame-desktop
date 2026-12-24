use super::*;
use crate::backend::*;
struct Attached {
    events: std::sync::mpsc::Sender<&'static str>,
    fail_refresh: bool,
    pause: Option<mpsc::Receiver<()>>,
    revision: u64,
    pause_write: Option<mpsc::Receiver<()>>,
    expired: bool,
    create_notes: bool,
}
impl RecordVault for Attached {
    fn capabilities(&self) -> VaultCapabilities {
        VaultCapabilities {
            secret_release: true,
            extended_records: true,
            create_notes: self.create_notes,
            ..Default::default()
        }
    }
    fn codes(
        &mut self,
        stamp: Stamp,
        live: &dyn Fn() -> bool,
    ) -> Result<Vec<CurrentCode>, Failure> {
        assert!(live() && stamp.revision == self.revision);
        let _ = self.events.send("codes");
        Ok(vec![CurrentCode {
            id: "sample-login".into(),
            title: "Harbor".into(),
            site: "harbor.example".into(),
            value: "123456".into(),
            period: 30,
            expires_at: if self.expired {
                0
            } else {
                current_unix_secs() + 15
            },
        }])
    }
    fn services(&self) -> Result<Option<Services>, Failure> {
        Ok(Some(Services {
            desktop: DesktopServices {
                asks_password: true,
                ..Default::default()
            },
            pending: None,
            terminal_requests: vec![],
            backups: None,
            verified: None,
            stamp: Stamp {
                epoch: 3,
                revision: self.revision,
            },
            history: vec![SavedVersion {
                item_id: "sample-login".into(),
                kind: Some(RecordKind::Login),
                restored: false,
                deleted_at: None,
                version: Version::History("v1".into()),
                title: "Harbor".into(),
                when: "2026-12-20 15:23 UTC".into(),
                changed: "Name, website".into(),
            }],
            trash: vec![SavedVersion {
                item_id: "v2".into(),
                kind: Some(RecordKind::Login),
                restored: false,
                deleted_at: Some(1),
                version: Version::Trash("v2".into()),
                title: "Login".into(),
                when: "2026-12-20 15:23 UTC".into(),
                changed: String::new(),
            }],
            excluded: vec!["https://harbor.example".into()],
            alias_domain: String::new(),
            name_site: false,
            provider: Some(Provider::SimpleLogin),
            terminals: Vec::new(),
        }))
    }
    fn save(
        &mut self,
        _: Draft<String, String>,
        _: Option<latticeui::secret::Secret>,
        _: &dyn Fn() -> bool,
    ) -> Result<Record, Failure> {
        Err(Failure::Unsupported)
    }
    fn search(&mut self, _: &str) -> Result<Vec<String>, Failure> {
        Ok(vec![])
    }
    fn refresh(&mut self) -> Result<Snapshot, Failure> {
        if self.fail_refresh {
            Err(Failure::Storage)
        } else {
            Ok(Snapshot::default())
        }
    }
    fn preview(
        &mut self,
        stamp: Stamp,
        version: Version,
        live: &dyn Fn() -> bool,
    ) -> Result<Preview, Failure> {
        assert!(
            live() && stamp.revision == self.revision && version == Version::History("v1".into())
        );
        let _ = self.events.send("preview");
        if let Some(pause) = self.pause.take() {
            pause.recv_timeout(Duration::from_secs(3)).unwrap();
            return Err(Failure::Conflict);
        }
        Ok(Preview {
            title: "Harbor account".into(),
            detail: "alex@example.test".into(),
        })
    }
    fn change(
        &mut self,
        stamp: Stamp,
        change: Change,
        live: &dyn Fn() -> bool,
    ) -> Result<(), Failure> {
        assert!(live() && stamp.revision == self.revision);
        let label = match change {
            Change::Restore(Version::History(id)) if id == "v1" => "restore",
            Change::RemoveAlias => "remove",
            Change::BreachCheck(Some(proof)) if proof.expose() == "right" => "scan",
            Change::BreachCheck(_) => return Err(Failure::Denied),
            Change::CheckLogin(id, Some(proof))
                if id == "sample-login" && proof.expose() == "right" =>
            {
                let _ = self.events.send("check-login");
                return Ok(());
            }
            Change::CheckLogin(..) => return Err(Failure::Denied),
            Change::EnableWebsiteIcons(proof) if !proof.is_empty() => "enable-icons",
            Change::CreateNote {
                title, body, proof, ..
            } if self.create_notes
                && title == "Harbor"
                && !body.is_empty()
                && !proof.is_empty() =>
            {
                "created"
            }
            _ => return Err(Failure::Unsupported),
        };
        let _ = self.events.send(label);
        if let Some(pause) = self.pause_write.take() {
            pause.recv_timeout(Duration::from_secs(5)).unwrap();
        }
        self.revision += 1;
        Ok(())
    }
    fn activity(
        &mut self,
        stamp: Stamp,
        query: ActivityQuery,
        live: &dyn Fn() -> bool,
    ) -> Result<ActivityPage, Failure> {
        assert!(live() && stamp.revision == self.revision);
        let _ = self.events.send(match (&query.item, query.refused) {
            (Some(_), _) => "item-activity",
            (None, true) => "refused-activity",
            (None, false) => "activity",
        });
        let row = |seq, day: &str, refused| ActivityRow {
            seq,
            day: day.into(),
            date: "24 December".into(),
            time: "09:41".into(),
            before: "Copied the password of ".into(),
            title: "Harbor".into(),
            after: Some(" from quick access".into()),
            note: String::new(),
            refused,
            item: Some("sample-login".into()),
        };
        Ok(ActivityPage {
            since: Some("1 December 2026".into()),
            total: 7,
            rows: vec![
                row(3, "Today", false),
                row(2, "Today", true),
                row(1, "Yesterday", false),
            ],
            notice: None,
            retention_days: 90,
            query,
        })
    }
    fn compare(
        &mut self,
        _: Stamp,
        ids: Vec<String>,
        live: &dyn Fn() -> bool,
    ) -> Result<sesame_core::MergeComparison, Failure> {
        assert!(live());
        let _ = self.events.send(match ids.len() {
            2 => "compare-2",
            _ => "compare-3",
        });
        Ok(sesame_core::MergeComparison {
            entries: Vec::new(),
            fields: Vec::new(),
        })
    }
    fn create_alias(
        &mut self,
        stamp: Stamp,
        _site: Option<String>,
        live: &dyn Fn() -> bool,
    ) -> Result<String, Failure> {
        assert!(live() && stamp.revision == self.revision);
        let _ = self.events.send("alias");
        Ok("relay@example.test".into())
    }
    fn lock(&mut self) {}
}

fn attached_model(dark: bool, fail_refresh: bool) -> (Desktop, mpsc::Receiver<&'static str>) {
    let (events, rx) = mpsc::channel();
    (
        Desktop::with_records(
            dark,
            Snapshot::default(),
            Attached {
                events,
                fail_refresh,
                pause: None,
                pause_write: None,
                expired: false,
                create_notes: false,
                revision: 1,
            },
        )
        .unwrap(),
        rx,
    )
}

fn setup(fail_refresh: bool) -> (TestRt, mpsc::Receiver<&'static str>) {
    let (model, rx) = attached_model(false, fail_refresh);
    (make_runtime(model), rx)
}

pub(super) fn icon_prompt(dark: bool, wide: bool) -> Desktop {
    let (mut model, _) = attached_model(dark, false);
    model.wide = wide;
    model.page = Some(Page::Settings);
    model.workflows.settings_tab = SettingsTab::General;
    model.store.connected.confirm_icons = true;
    model
}
#[test]
fn stored_history_rejects_late_previews_and_repeated_restores() {
    let (mut rt, events) = setup(true);
    click(&mut rt, "nav-history");
    assert!(input::node(&rt, "history-restore-0").is_none());
    click(&mut rt, "history-preview-0");
    assert_eq!(
        events.recv_timeout(Duration::from_secs(3)).unwrap(),
        "preview"
    );
    click(&mut rt, "nav-trash");
    pump_worker(&mut rt);
    assert!(rt.program.store.connected.preview.is_none());
    assert!(input::node(&rt, "trash-restore-0").is_none());
    click(&mut rt, "nav-history");
    click(&mut rt, "history-preview-0");
    pump_worker(&mut rt);
    assert_eq!(events.try_recv(), Ok("preview"));
    let message = rt.program.store.connected.msg(ServiceAction::Restore(0));
    rt.sender().send(message).unwrap();
    pump_worker(&mut rt);
    assert!(events.try_recv().is_err());
    click(&mut rt, "history-restore-0");
    pump_worker(&mut rt);
    assert_eq!(events.try_recv(), Ok("restore"));
    assert!(rt.program.store.refresh_required);
    assert!(input::node(&rt, "service-refresh").is_some());
    assert!(input::node(&rt, "history-restore-0").is_none());
    click(&mut rt, "history-preview-0");
    pump_worker(&mut rt);
    assert!(events.try_recv().is_err());
    rt.sender().send(Msg::Lock).unwrap();
    rt.advance(Duration::ZERO);
    assert!(rt.program.store.connected.data.is_none());
}

#[test]
fn attached_alias_only_fills_a_pending_empty_login() {
    let (mut rt, events) = setup(false);
    click(&mut rt, "add-login");
    type_into(&mut rt, "login-username", "harbor");
    click(&mut rt, "login-create-alias");
    click(&mut rt, "login-create-alias");
    pump_worker(&mut rt);
    assert_eq!(events.try_recv(), Ok("alias"));
    assert!(events.try_recv().is_err());
    assert!(input::node(&rt, "login-create-alias").is_none());
    let user = input::node(&rt, "login-username").unwrap();
    assert_eq!(
        rt.view().doc.element(user).unwrap().get_attr("value"),
        Some("harbor")
    );
    let email = input::node(&rt, "login-email").unwrap();
    assert_eq!(
        rt.view().doc.element(email).unwrap().get_attr("value"),
        Some("relay@example.test")
    );
    let (mut rt, _) = setup(false);
    click(&mut rt, "add-login");
    click(&mut rt, "login-create-alias");
    rt.sender().send(Msg::Lock).unwrap();
    pump_worker(&mut rt);
    assert!(!rt.program.editing());
    assert!(rt.program.store.connected.data.is_none());
}

#[test]
fn attached_settings_forget_unsaved_tokens_on_cancel_navigation_and_lock() {
    let (mut rt, _) = setup(false);
    rt.program.store.connected.data.as_mut().unwrap().provider = None;
    click(&mut rt, "nav-settings");
    for leave in [
        "alias-cancel",
        "settings-tab-browser",
        "nav-history",
        "nav-lock",
    ] {
        if rt.program.page() != Some(Page::Settings) {
            click(&mut rt, "nav-settings")
        }
        click(&mut rt, "settings-tab-extras");
        click(&mut rt, "alias-simplelogin");
        type_secret(&mut rt, "alias-token", "fictional");
        assert!(!rt.program.store.connected.token.is_empty());
        if leave == "nav-lock" {
            rt.sender().send(Msg::Lock).unwrap();
            rt.advance(Duration::ZERO);
        } else {
            click(&mut rt, leave);
        }
        assert!(rt.program.store.connected.token.is_empty());
        assert!(rt.program.store.connected.provider.is_none());
    }
}

#[test]
fn current_codes_require_an_active_page_and_unexpired_click() {
    let (mut rt, events) = setup(false);
    assert!(events.try_recv().is_err());
    click(&mut rt, "nav-authenticator");
    pump_worker(&mut rt);
    assert_eq!(events.try_recv(), Ok("codes"));
    assert_eq!(vault_nodes(&rt, "code-countdown").len(), 1);
    let request = rt.program.store.connected.msg(ServiceAction::CopyCode(0));
    rt.sender().send(request).unwrap();
    rt.advance(Duration::ZERO);
    assert!(rt.clipboard().is_empty());
    click(&mut rt, "totp-copy-0");
    assert!(
        matches!(rt.clipboard().as_slice(),[ClipboardRequest::Copy{text,sensitive:true,clear_after:Some(ttl)}] if text.expose()=="123456" && *ttl<=Duration::from_secs(15))
    );
    let result = rt.program.copy.result(false).unwrap();
    rt.sender().send(result).unwrap();
    rt.advance(Duration::ZERO);
    rt.view_mut().update().unwrap();
    assert!(input::node(&rt, "utility-copy-feedback").is_some());
    assert!(screen_text(&rt, "Couldn't copy. Try again."));
    click(&mut rt, "totp-copy-0");
    rt.clipboard();
    rt.sender()
        .send(rt.program.copy.result(true).unwrap())
        .unwrap();
    rt.advance(Duration::ZERO);
    rt.view_mut().update().unwrap();
    assert!(screen_text(&rt, "Authenticator code copied"));
    rt.program.store.connected.codes.as_mut().unwrap()[0].expires_at = 0;
    click(&mut rt, "totp-copy-0");
    assert!(rt.clipboard().is_empty());
    rt.advance(Duration::from_secs(1));
    pump_worker(&mut rt);
    assert_eq!(events.try_recv(), Ok("codes"));
    click(&mut rt, "nav-history");
    assert!(rt.program.store.connected.codes.is_none());
    click(&mut rt, "nav-authenticator");
    click(&mut rt, "nav-vault");
    pump_worker(&mut rt);
    assert!(rt.program.store.connected.codes.is_none());
}

fn paused_preview() -> (TestRt, mpsc::Sender<()>, mpsc::Receiver<&'static str>) {
    let (events, rx) = mpsc::channel();
    let (go, pause) = mpsc::channel();
    let mut rt = make_runtime(
        Desktop::with_records(
            false,
            Snapshot::default(),
            Attached {
                events,
                fail_refresh: false,
                revision: 1,
                pause: Some(pause),
                pause_write: None,
                expired: false,
                create_notes: false,
            },
        )
        .unwrap(),
    );
    click(&mut rt, "nav-history");
    click(&mut rt, "history-preview-0");
    assert_eq!(rx.recv_timeout(Duration::from_secs(3)).unwrap(), "preview");
    (rt, go, rx)
}

#[test]
fn leaving_authenticator_revokes_a_queued_read_before_host_access() {
    let (mut rt, go, events) = paused_preview();
    click(&mut rt, "nav-authenticator");
    assert!(rt.program.store.connected.reading.is_some());
    click(&mut rt, "nav-history");
    go.send(()).unwrap();
    pump_worker(&mut rt);
    assert!(events.try_recv().is_err());
    assert!(rt.program.store.connected.codes.is_none());
}

#[test]
fn a_history_conflict_can_refresh_before_previewing_again() {
    let (mut rt, go, _) = paused_preview();
    go.send(()).unwrap();
    pump_worker(&mut rt);
    assert!(input::node(&rt, "service-error").is_some());
    click(&mut rt, "service-refresh");
    pump_worker(&mut rt);
    assert!(input::node(&rt, "service-error").is_none());
    click(&mut rt, "history-preview-0");
    pump_worker(&mut rt);
    assert!(input::node(&rt, "history-restore-0").is_some());
}

fn paused_restore() -> (TestRt, mpsc::Sender<()>, mpsc::Receiver<&'static str>) {
    let (events, rx) = mpsc::channel();
    let (go, pause) = mpsc::channel();
    let snap = Snapshot {
        folders: vec![],
        records: vec![Record {
            id: "r1".into(),
            row: Row {
                has_password: false,
                favourite: false,
                revision: 1,
                fields: Fields {
                    name: "Harbor".into(),
                    ..Default::default()
                },
            },
        }],
    };
    let mut rt = make_runtime(
        Desktop::with_records(
            false,
            snap,
            Attached {
                events,
                fail_refresh: false,
                revision: 1,
                pause: None,
                pause_write: Some(pause),
                expired: false,
                create_notes: false,
            },
        )
        .unwrap(),
    );
    click(&mut rt, "nav-history");
    click(&mut rt, "history-preview-0");
    pump_worker(&mut rt);
    assert_eq!(rx.try_recv(), Ok("preview"));
    click(&mut rt, "history-restore-0");
    assert_eq!(rx.recv_timeout(Duration::from_secs(3)).unwrap(), "restore");
    (rt, go, rx)
}

#[test]
fn submitted_restore_cannot_be_cancelled() {
    let (mut rt, go, _) = paused_restore();
    let cancel = input::node(&rt, "preview-cancel").unwrap();
    assert!(
        rt.view()
            .doc
            .element(cancel)
            .unwrap()
            .get_attr("disabled")
            .is_some()
    );
    assert!(screen_text(&rt, "Saving changes…"));
    rt.apply(vec![Action::Click(cancel)]);
    rt.advance(Duration::ZERO);
    go.send(()).unwrap();
    pump_worker(&mut rt);
    assert!(screen_text(&rt, "Sesame restored this item."));
}

#[test]
fn stale_editor_cannot_request_an_alias_after_a_restore() {
    let (mut rt, go, rx) = paused_restore();
    click(&mut rt, "nav-vault");
    click(&mut rt, "account-0");
    click(&mut rt, "edit-login");
    assert!(input::node(&rt, "login-create-alias").is_some());
    go.send(()).unwrap();
    pump_worker(&mut rt);
    if input::node(&rt, "login-create-alias").is_some() {
        click(&mut rt, "login-create-alias");
    }
    pump_worker(&mut rt);
    assert!(rx.try_recv().is_err());
    assert!(input::node(&rt, "login-create-alias").is_none());
}

#[test]
fn expired_worker_reply_does_not_install_codes() {
    let (events, rx) = mpsc::channel();
    let mut rt = make_runtime(
        Desktop::with_records(
            false,
            Snapshot::default(),
            Attached {
                events,
                fail_refresh: false,
                revision: 1,
                pause: None,
                pause_write: None,
                expired: true,
                create_notes: false,
            },
        )
        .unwrap(),
    );
    click(&mut rt, "nav-authenticator");
    pump_worker(&mut rt);
    assert_eq!(rx.try_recv(), Ok("codes"));
    assert!(rt.program.store.connected.codes.is_none());
    assert!(input::node(&rt, "totp-copy-0").is_none());
}

#[test]
fn login_editor_preserves_the_chosen_name_and_protects_unsaved_secrets() {
    let (mut rt, events) = setup(false);
    click(&mut rt, "add-login");
    type_into(&mut rt, "login-url", "https://www.harbor.example");
    let title = input::node(&rt, "login-title").unwrap();
    assert_eq!(
        rt.view().doc.element(title).unwrap().get_attr("value"),
        Some("Harbor")
    );
    type_into(&mut rt, "login-title", "My boats");
    type_into(&mut rt, "login-url", "https://dock.example");
    let title = input::node(&rt, "login-title").unwrap();
    assert_eq!(
        rt.view().doc.element(title).unwrap().get_attr("value"),
        Some("My boats")
    );
    click(&mut rt, "login-generator-options");
    click(&mut rt, "login-longer");
    click(&mut rt, "login-reveal");
    let field = input::node(&rt, "login-password").unwrap();
    assert_eq!(
        rt.view().doc.element(field).unwrap().get_attr("type"),
        Some("text")
    );
    assert!(
        rt.view()
            .doc
            .element(field)
            .unwrap()
            .get_attr("value")
            .unwrap_or_default()
            .is_empty()
    );
    rt.advance(Duration::from_secs(31));
    rt.view_mut().update().unwrap();
    let field = input::node(&rt, "login-password").unwrap();
    assert_eq!(
        rt.view().doc.element(field).unwrap().get_attr("type"),
        Some("password")
    );
    type_into(&mut rt, "login-backup-codes", "fictional");
    click(&mut rt, "login-no-recovery");
    assert!(rt.program.editor_error());
    assert!(input::node(&rt, "login-backup-codes").is_some());
    type_into(&mut rt, "login-backup-codes", "");
    click(&mut rt, "login-no-recovery");
    assert!(input::node(&rt, "login-backup-codes").is_none());
    click(&mut rt, "login-add-field");
    click(&mut rt, "save-login");
    assert!(rt.program.editor_error());
    click(&mut rt, "extra-remove-0");
    click(&mut rt, "save-login");
    assert!(input::node(&rt, "confirm-password").is_some());
    click(&mut rt, "cancel-confirm");
    click(&mut rt, "cancel-login");
    click(&mut rt, "discard");
    assert!(!rt.program.editing());
    assert!(events.try_recv().is_err());
}

#[test]
fn note_creation_is_optional_and_a_committed_save_is_not_replayed_when_refresh_fails() {
    let (rt, _) = setup(false);
    assert!(input::node(&rt, "add-item").is_none());
    let (events, rx) = mpsc::channel();
    let (resume, pause) = mpsc::channel();
    let mut rt = make_runtime(
        Desktop::with_records(
            false,
            Snapshot::default(),
            Attached {
                events,
                fail_refresh: true,
                pause: None,
                revision: 1,
                pause_write: Some(pause),
                expired: false,
                create_notes: true,
            },
        )
        .unwrap(),
    );
    click(&mut rt, "add-item");
    click(&mut rt, "add-secure-note");
    type_into(&mut rt, "typed-title", "Harbor");
    type_into(&mut rt, "typed-note", "Fictional note");
    type_into(&mut rt, "typed-proof", "fictional");
    click(&mut rt, "typed-save");
    assert_eq!(rx.recv_timeout(Duration::from_secs(3)), Ok("created"));
    for id in ["typed-save", "typed-cancel"] {
        let control = input::node(&rt, id).unwrap();
        assert!(
            rt.view()
                .doc
                .element(control)
                .unwrap()
                .get_attr("disabled")
                .is_some()
        );
        click(&mut rt, id);
    }
    assert!(rt.program.workflows.typed_create.is_some());
    resume.send(()).unwrap();
    pump_worker(&mut rt);
    assert!(rt.program.workflows.typed_create.is_none());
    assert!(rt.program.store.refresh_required);
    assert!(rx.try_recv().is_err());
}

#[test]
fn connected_icons_require_confirmation_and_cancel_forgets_the_password() {
    let (mut rt, events) = setup(false);
    click(&mut rt, "nav-settings");
    click(&mut rt, "toggle-website-icons");
    type_into(&mut rt, "icons-proof", "fictional");
    click(&mut rt, "icons-cancel");
    assert!(rt.program.store.connected.proof.is_empty());
    click(&mut rt, "toggle-website-icons");
    click(&mut rt, "icons-enable");
    assert!(events.try_recv().is_err());
    type_into(&mut rt, "icons-proof", "fictional");
    click(&mut rt, "icons-enable");
    pump_worker(&mut rt);
    assert_eq!(events.try_recv(), Ok("enable-icons"));
    assert!(rt.program.store.connected.proof.is_empty());
}

#[test]
fn an_import_shows_what_is_left_out_before_saving() {
    let (mut rt, _) = setup(false);
    rt.program.store.connected.data.as_mut().unwrap().trash[0].deleted_at =
        Some(current_unix_secs() - 28 * 86_400 - 60);
    click(&mut rt, "empty-import");
    assert_eq!(rt.program.page(), Some(Page::Settings));
    assert_eq!(rt.program.workflows.settings_tab, SettingsTab::Data);
    rt.program.store.connected.import_plan = Some(Arc::new(ImportPlan {
        source: "Aegis JSON",
        file: "codes.json".into(),
        codes: true,
        supplied: 3,
        left_out: 1,
        groups: vec![ImportGroup {
            label: "Not supported yet",
            count: 1,
            reasons: vec![("Steam Guard codes", 1)],
        }],
        notes: vec!["Sesame will leave out 1 code.".into()],
        counts: vec![("Logins", 2), ("Cards", 0)],
        duplicates: 0,
        total: 2,
        cancel: Box::new(|| {}),
    }));
    rt.sender()
        .send(Msg::Service(u64::MAX, ServiceAction::Cancel))
        .unwrap();
    rt.advance(Duration::ZERO);
    rt.view_mut().update().unwrap();
    for text in [
        "codes.json",
        "What happens to each code in this file",
        "Steam Guard codes",
        "Sesame will leave out 1 code.",
    ] {
        assert!(screen_text(&rt, text), "{text}");
    }
    assert!(!screen_text(&rt, "Cards"));
    click(&mut rt, "nav-trash");
    assert!(screen_text(&rt, "Deleted items stay here for 30 days."));
    assert!(screen_text(&rt, "2026-12-20 15:23 UTC · 2 days left"));
}

#[test]
fn unlocking_offers_a_pin_only_when_one_is_set_and_names_the_restored_copy() {
    let (mut rt, _) = setup(false);
    rt.program.store.requires_password = true;
    rt.sender().send(Msg::Lock).unwrap();
    rt.advance(Duration::ZERO);
    rt.view_mut().update().unwrap();
    assert!(input::node(&rt, "unlock-method-pin").is_none());
    rt.program.workflows.security_prefs.pin_offered = true;
    rt.program.unlock.restored = Some("Sesame kept the previous vault as copy.sesame.".into());
    rt.sender().send(Msg::Password("x".into())).unwrap();
    rt.advance(Duration::ZERO);
    rt.view_mut().update().unwrap();
    assert!(input::node(&rt, "unlock-method-pin").is_some());
    assert!(input::node(&rt, "restore-result").is_some());
}

#[test]
fn codes_can_be_searched_and_imported_with_a_real_vault() {
    let (mut rt, _) = setup(false);
    click(&mut rt, "nav-authenticator");
    pump_worker(&mut rt);
    assert!(input::node(&rt, "totp-copy-0").is_some());
    type_into(&mut rt, "totp-search", "nothing like it");
    assert!(input::node(&rt, "totp-copy-0").is_none());
    assert!(input::node(&rt, "totp-no-results").is_some());
    type_into(&mut rt, "totp-search", "HARBOR");
    assert!(input::node(&rt, "totp-copy-0").is_some());
    rt.program.store.connected.codes = Some(Vec::new());
    rt.sender()
        .send(Msg::Service(u64::MAX, ServiceAction::Cancel))
        .unwrap();
    rt.advance(Duration::ZERO);
    rt.view_mut().update().unwrap();
    click(&mut rt, "codes-import");
    assert_eq!(rt.program.workflows.settings_tab, SettingsTab::Data);
}

#[test]
fn a_generated_password_starts_a_login_and_earlier_ones_stay_until_lock() {
    let (mut rt, _) = setup(false);
    click(&mut rt, "nav-tools");
    let first = rt.program.workflows.tools.generated.clone();
    click(&mut rt, "tools-regenerate");
    assert!(rt.program.workflows.tools.recent[0].expose() == first.expose());
    for _ in 0..9 {
        click(&mut rt, "tools-regenerate");
    }
    assert_eq!(rt.program.workflows.tools.recent.len(), 5);
    let wanted = rt.program.workflows.tools.recent[4].clone();
    click(&mut rt, "tools-recent-4");
    assert!(matches!(
        rt.clipboard().as_slice(),
        [ClipboardRequest::Copy { text, sensitive: true, clear_after: Some(_) }]
            if text.expose() == wanted.expose()
    ));
    let generated = rt.program.workflows.tools.generated.clone();
    click(&mut rt, "tools-use");
    assert!(rt.program.editing());
    let field = input::node(&rt, "login-password").unwrap();
    assert!(
        rt.view()
            .doc
            .element(field)
            .unwrap()
            .secret
            .as_ref()
            .is_some_and(|value| value.expose() == generated.expose())
    );
    rt.sender().send(Msg::Lock).unwrap();
    rt.advance(Duration::ZERO);
    assert!(rt.program.workflows.tools.recent.is_empty());
}

#[test]
fn the_list_width_follows_the_arrow_keys_and_is_remembered() {
    let saved = std::rc::Rc::new(std::cell::Cell::new(0));
    let seen = saved.clone();
    let (model, _rx) = attached_model(false, false);
    let mut model = model.remembering(
        crate::remembered::Remembered {
            list_width: 412,
            ..Default::default()
        },
        move |choice| seen.set(choice.list_width),
    );
    assert_eq!(model.list_width, 412);
    model.update(Msg::ListWidth(428), &mut Context::default());
    assert_eq!((model.list_width, saved.get()), (428, 428));
    model.update(Msg::ListWidth(9000), &mut Context::default());
    assert_eq!((model.list_width, saved.get()), (460, 460));
}

fn saved_logins(rt: &mut TestRt, count: usize) {
    let rows = (0..count).map(|index| {
        std::rc::Rc::new(Login {
            title: format!("Harbor {index}"),
            initials: "H".into(),
            site: "harbor.example".into(),
            has_password: true,
            kind: RecordKind::Login,
            options: Some(Box::new(LoginOptions {
                issue_kinds: vec!["old-password"],
                ..Default::default()
            })),
            ..Default::default()
        })
    });
    rt.program.logins = std::rc::Rc::new(rows.collect());
    let data = rt.program.store.connected.data.as_mut().unwrap();
    data.desktop.row_keys = (0..count)
        .map(|index| match index {
            0 => ("sample-login".into(), 0),
            _ => (format!("login-{index}").into(), index),
        })
        .collect();
    rt.program.refresh_shown();
    redraw(rt);
}

fn redraw(rt: &mut TestRt) {
    rt.sender()
        .send(Msg::Service(u64::MAX, ServiceAction::Cancel))
        .unwrap();
    rt.advance(Duration::ZERO);
    rt.view_mut().update().unwrap();
}

#[test]
fn an_item_shows_its_activity_and_opens_the_full_list() {
    let (mut rt, events) = setup(false);
    saved_logins(&mut rt, 2);
    click(&mut rt, "account-0");
    pump_worker(&mut rt);
    assert_eq!(events.try_recv(), Ok("item-activity"));
    assert!(events.try_recv().is_err());
    assert!(screen_text(&rt, "24 December at 09:41"));
    rt.sender()
        .send(Msg::Live(crate::approval::Event::ActivityChanged))
        .unwrap();
    pump_worker(&mut rt);
    assert_eq!(events.try_recv(), Ok("item-activity"));
    click(&mut rt, "item-activity-all");
    pump_worker(&mut rt);
    assert_eq!(events.try_recv(), Ok("item-activity"));
    assert!(screen_text(&rt, "Since 1 December 2026"));
    assert!(screen_text(&rt, "Today") && screen_text(&rt, "Yesterday"));
    assert!(input::node(&rt, "activity-all-items").is_some());
    click(&mut rt, "activity-all-items");
    pump_worker(&mut rt);
    assert_eq!(events.try_recv(), Ok("activity"));
    assert!(input::node(&rt, "activity-all-items").is_none());
    rt.sender()
        .send(Msg::Live(crate::approval::Event::ActivityChanged))
        .unwrap();
    pump_worker(&mut rt);
    assert_eq!(events.try_recv(), Ok("activity"));
    click(&mut rt, "activity-clear-log");
    rt.sender()
        .send(Msg::Live(crate::approval::Event::ActivityChanged))
        .unwrap();
    pump_worker(&mut rt);
    assert!(events.try_recv().is_err());
    assert!(input::node(&rt, "activity-proof").is_some());
    rt.sender().send(Msg::Lock).unwrap();
    rt.advance(Duration::ZERO);
    assert!(rt.program.store.item_log.is_none() && rt.program.store.activity_item.is_none());
}

#[test]
fn one_login_can_be_checked_and_a_changed_password_drops_the_answer() {
    use crate::approval::Event;
    let (mut rt, events) = setup(false);
    saved_logins(&mut rt, 1);
    click(&mut rt, "account-0");
    pump_worker(&mut rt);
    while events.try_recv().is_ok() {}
    click(&mut rt, "check-breach");
    click(&mut rt, "check-login");
    pump_worker(&mut rt);
    assert!(events.try_recv().is_err());
    type_into(&mut rt, "check-password", "wrong");
    click(&mut rt, "check-login");
    pump_worker(&mut rt);
    assert!(events.try_recv().is_err());
    assert!(screen_text(
        &rt,
        "Check your master password and try again."
    ));
    type_into(&mut rt, "check-password", "right");
    click(&mut rt, "check-login");
    pump_worker(&mut rt);
    assert_eq!(events.try_recv(), Ok("check-login"));
    let answer = |epoch, id: &str, found| Msg::Live(Event::LoginChecked(epoch, id.into(), found));
    rt.sender().send(answer(3, "login-1", Some(0))).unwrap();
    rt.advance(Duration::ZERO);
    rt.view_mut().update().unwrap();
    assert!(screen_text(&rt, "Checking…"));
    rt.sender()
        .send(answer(3, "sample-login", Some(12)))
        .unwrap();
    rt.advance(Duration::ZERO);
    rt.view_mut().update().unwrap();
    assert!(screen_text(
        &rt,
        "Found in known breaches 12 times. Replace this password."
    ));
    let logins = std::rc::Rc::make_mut(&mut rt.program.logins);
    std::rc::Rc::make_mut(&mut logins[0]).changed = 9;
    redraw(&mut rt);
    assert!(input::node(&rt, "check-breach").is_some());
    assert!(!screen_text(
        &rt,
        "Found in known breaches 12 times. Replace this password."
    ));

    click(&mut rt, "check-breach");
    type_into(&mut rt, "check-password", "right");
    click(&mut rt, "check-login");
    pump_worker(&mut rt);
    rt.sender()
        .send(answer(2, "sample-login", Some(0)))
        .unwrap();
    rt.advance(Duration::ZERO);
    rt.view_mut().update().unwrap();
    assert!(!screen_text(&rt, "Not found in known breaches."));
    assert!(screen_text(
        &rt,
        "The vault changed during the check. Try again."
    ));
}

#[test]
fn security_opens_breached_logins_shortens_long_lists_and_merges_a_choice() {
    let (mut rt, events) = setup(false);
    saved_logins(&mut rt, 7);
    let data = rt.program.store.connected.data.as_mut().unwrap();
    data.desktop.good_logins = 2;
    data.desktop.breach = BreachSummary {
        finished: true,
        message: "2 passwords appear in known breaches. Replace these first.".into(),
        findings: vec![("login-3".into(), 4), ("gone".into(), 1)],
        ..Default::default()
    };
    data.desktop.extras = [(
        "login-2".to_owned(),
        ItemExtra {
            card: Some(CardEnds::Expired),
            ..Default::default()
        },
    )]
    .into();
    let logins = (0..3)
        .map(|index| DuplicateLogin {
            id: format!("login-{index}"),
            title: format!("Harbor {index}"),
            site: "harbor.example".into(),
            username: "alex".into(),
            reason: "",
        })
        .collect();
    data.desktop.duplicates = vec![logins];
    for login in std::rc::Rc::make_mut(&mut rt.program.logins).iter_mut() {
        let login = std::rc::Rc::make_mut(login);
        login.options = Some(Box::new(LoginOptions {
            issue_kinds: vec!["old-password", "duplicate"],
            ..Default::default()
        }));
    }
    click(&mut rt, "nav-security");
    assert!(screen_text(&rt, "2 of 7 in good shape"));
    assert!(screen_text(&rt, "Expired cards"));
    assert!(screen_text(&rt, "Show all 7"));
    click(&mut rt, "show-old-passwords");
    assert!(screen_text(&rt, "Show fewer"));

    click(&mut rt, "compare-0");
    assert!(events.try_recv().is_err());
    click(&mut rt, "pick-login-1");
    click(&mut rt, "compare-picked");
    pump_worker(&mut rt);
    assert_eq!(events.try_recv(), Ok("compare-2"));
    assert!(rt.program.store.connected.merge.is_some());
    click(&mut rt, "cancel-merge");

    click(&mut rt, "breach-prepare");
    type_into(&mut rt, "scan-password", "wrong");
    click(&mut rt, "breach-start");
    pump_worker(&mut rt);
    assert!(events.try_recv().is_err());
    assert!(input::node(&rt, "scan-password").is_some());
    rt.program
        .store
        .connected
        .data
        .as_mut()
        .unwrap()
        .desktop
        .asks_password = false;
    click(&mut rt, "scan-back");
    click(&mut rt, "breach-prepare");
    pump_worker(&mut rt);
    assert!(input::node(&rt, "scan-password").is_some());
    type_into(&mut rt, "scan-password", "right");
    click(&mut rt, "breach-start");
    pump_worker(&mut rt);
    assert_eq!(events.try_recv(), Ok("scan"));
}
