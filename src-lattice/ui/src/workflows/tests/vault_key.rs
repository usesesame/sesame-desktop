use super::*;
use crate::backend::*;

#[derive(Default)]
pub(super) struct Held {
    pub desktop: DesktopServices,
    pub revision: u64,
    pub sent: Vec<&'static str>,
    pub refuse: Option<Failure>,
    pub provider: Option<Provider>,
    pub check: Option<ServerCheck>,
    pub report: Option<Report>,
    pub backups: Option<Vec<LocalBackup>>,
    pub verified: Option<BackupInfo>,
    pub history: Vec<SavedVersion>,
    pub trash: Vec<SavedVersion>,
    pub purged: Vec<(String, u64)>,
}

pub(super) struct KeyVault(pub Arc<Mutex<Held>>);

fn stamp(revision: u64) -> Stamp {
    Stamp { epoch: 3, revision }
}

impl RecordVault for KeyVault {
    fn import_file(
        &mut self,
        _: Stamp,
        source: usize,
        password: Secret,
        _: &dyn Fn() -> bool,
    ) -> Result<Arc<ImportPlan>, Failure> {
        if IMPORT_SOURCES[source].0 == KEEPASS_DATABASE {
            assert_eq!(password.expose(), "fictional password");
        }
        self.0.lock().unwrap().sent.push(IMPORT_SOURCES[source].0);
        Ok(Arc::new(ImportPlan {
            source: IMPORT_SOURCES[source].1,
            file: "fictional.csv".into(),
            codes: false,
            encrypted: IMPORT_SOURCES[source].0 == KEEPASS_DATABASE,
            from_keepass: IMPORT_SOURCES[source].0.starts_with("keepass"),
            supplied: 3,
            groups: vec![],
            left_out: 0,
            notes: vec![],
            counts: vec![("Logins", 3)],
            already_saved: 1,
            documents_already_saved: 0,
            total: 3,
            cancel: Box::new(|| {}),
        }))
    }
    fn capabilities(&self) -> VaultCapabilities {
        VaultCapabilities {
            secret_release: true,
            extended_records: true,
            create_notes: true,
            ..Default::default()
        }
    }
    fn services(&self) -> Result<Option<Services>, Failure> {
        let held = self.0.lock().unwrap();
        Ok(Some(Services {
            desktop: held.desktop.clone(),
            pending: None,
            terminal_requests: vec![],
            backups: held.backups.clone(),
            verified: held.verified.clone(),
            stamp: stamp(held.revision),
            history: held.history.clone(),
            trash: held.trash.clone(),
            excluded: vec![],
            alias_domain: String::new(),
            name_site: false,
            provider: held.provider,
            terminals: vec![],
        }))
    }
    fn change(
        &mut self,
        at: Stamp,
        change: Change,
        live: &dyn Fn() -> bool,
    ) -> Result<(), Failure> {
        let mut held = self.0.lock().unwrap();
        assert!(live() && at == stamp(held.revision));
        if let Some(refused) = held.refuse.take() {
            return Err(refused);
        }
        let kit = NewKit {
            kit: "AAAA-BBBB-CCCC-DDDD-EEEE-FFFF".into(),
            note: "Your old kit no longer opens this vault.".into(),
            warning: None,
        };
        let label = match change {
            Change::Key(KeyChange::Password {
                current,
                kit: old,
                next,
            }) => {
                assert!(current.is_empty() && old.expose() == "old-kit");
                assert!(next.expose() == "a fictional new password");
                held.desktop.new_kit = Some(kit);
                held.desktop.pin_enabled = Some(false);
                "password"
            }
            Change::Key(KeyChange::RequestKit(proof)) => {
                assert!(proof.expose() == "fictional");
                held.desktop.kit_request = Some(KitRequest {
                    requested: "23 Dec 2026, 14:05".into(),
                    ready_on: "26 Dec 2026, 14:05".into(),
                    ready: false,
                    time_confirmed: true,
                });
                "request"
            }
            Change::Key(KeyChange::IssueKit { proof, prune }) => {
                assert!(proof.expose() == "fictional" && !prune);
                held.desktop.kit_request = None;
                held.desktop.new_kit = Some(kit);
                "issue"
            }
            Change::Key(KeyChange::CancelRequest) => {
                held.desktop.kit_request = None;
                "cancel"
            }
            Change::Key(KeyChange::KitSaved) => {
                held.desktop.new_kit = None;
                held.desktop.kit_unsaved = false;
                "saved"
            }
            Change::Key(KeyChange::AskPassword(on, proof)) => {
                assert_eq!(on, proof.is_empty());
                held.desktop.asks_password = on;
                if on { "ask" } else { "stop" }
            }
            Change::CheckAccount => {
                held.sent.push("account");
                return Ok(());
            }
            Change::SaveAlias(provider, token, domain, _) => {
                assert_eq!(token.expose(), "a-new-token");
                assert_eq!(domain, "anonaddy.me");
                held.provider = Some(provider);
                "alias"
            }
            Change::Sync {
                action: SyncAction::AddDevice,
                ..
            } => "add",
            Change::Sync {
                action: SyncAction::AddOlderDevice,
                ..
            } => "add-older",
            Change::SyncNoticeSeen => {
                held.desktop.sync_unseen = false;
                "notice"
            }
            Change::BrowserStepSeen => {
                held.desktop.browser_unseen = false;
                "browser-step"
            }
            Change::Import { proof, .. } => {
                assert!(proof.expose() == "fictional");
                "import"
            }
            Change::Sync {
                action: SyncAction::Pair,
                proof,
                code,
                server,
                fingerprint,
                ..
            } => {
                let found = held.check.as_ref().unwrap().server.clone();
                assert_eq!(proof.expose(), "fictional");
                assert_eq!(code.expose(), "a-typed-code");
                assert_eq!(
                    (server, &fingerprint),
                    (found.address.clone(), &found.fingerprint)
                );
                held.desktop.sync = Some(SyncDetails {
                    linked: Some("Desk".into()),
                    server: Some(found),
                    ..Default::default()
                });
                "pair"
            }
            Change::KeepOlderVault => {
                held.desktop.rollback = None;
                "keep"
            }
            Change::Sync {
                action: SyncAction::Resolve,
                ..
            } => "resolve",
            Change::Sync {
                action: SyncAction::Create,
                ..
            } => "create",
            Change::Sync {
                action: SyncAction::RestoreCopy(_),
                target,
                ..
            } => {
                assert_eq!(target.as_deref(), Some("conflict"));
                "restore-copy"
            }
            Change::Sync {
                action: SyncAction::TurnOff,
                proof,
                ..
            } => {
                assert!(proof.expose() == "fictional");
                "off"
            }
            Change::Export(format, proof) => {
                assert_eq!(proof.expose(), "fictional");
                match format {
                    ExportFormat::Backup => "export-backup",
                    ExportFormat::Csv => "export-csv",
                    ExportFormat::Json => "export-json",
                }
            }
            Change::Restore(Version::History(id)) => {
                assert_eq!(id, "old");
                "restore-old"
            }
            Change::Restore(Version::Trash(id)) => {
                assert_eq!(id, "second");
                "restore-from-trash"
            }
            Change::Purge { shown, all, proof } => {
                assert!(proof.expose() == "fictional");
                held.purged = shown;
                if all { "empty-trash" } else { "purge" }
            }
            Change::VerifyBackup(file, secret) => {
                assert!(secret.expose() == "backup password");
                held.verified = Some(BackupInfo {
                    file,
                    logins: 12,
                    revision: 2,
                });
                "verify"
            }
            Change::RestoreBackup {
                file,
                proof,
                secret,
                allow_older,
            } => {
                assert!(held.verified.as_ref().unwrap().file == file);
                assert!(proof.expose() == "fictional" && secret.expose() == "backup password");
                if allow_older {
                    "restore"
                } else {
                    "restore-unasked"
                }
            }
            Change::SaveKit(kit, proof) => {
                assert!(kit.expose().len() == 29 && proof.expose() == "fictional");
                "file"
            }
            Change::CreateNote {
                locked,
                tags,
                proof,
                ..
            } => {
                assert!(!locked && tags == "boats" && proof.is_empty());
                "note"
            }
            _ => return Err(Failure::Unsupported),
        };
        held.sent.push(label);
        held.revision += 1;
        Ok(())
    }
    fn preview(
        &mut self,
        _: Stamp,
        _: Version,
        live: &dyn Fn() -> bool,
    ) -> Result<Preview, Failure> {
        assert!(live());
        Ok(Preview {
            title: "Harbor".into(),
            detail: "alex@example.test".into(),
        })
    }
    fn save(
        &mut self,
        _: Draft<String, String>,
        _: Option<Secret>,
        _: &dyn Fn() -> bool,
    ) -> Result<Record, Failure> {
        Err(Failure::Unsupported)
    }
    fn search(&mut self, _: &str) -> Result<Vec<String>, Failure> {
        Ok(vec![])
    }
    fn refresh(&mut self) -> Result<Snapshot, Failure> {
        Ok(Snapshot::default())
    }
    fn inspect_server(
        &mut self,
        input: String,
        live: &dyn Fn() -> bool,
    ) -> Result<ServerCheck, Failure> {
        let mut held = self.0.lock().unwrap();
        assert!(live() && input == "https://sync.example.test");
        held.sent.push("inspect");
        held.check
            .clone()
            .ok_or(Failure::Said("Sesame could not reach that server.".into()))
    }
    fn prepare_report(&mut self, _: Stamp, live: &dyn Fn() -> bool) -> Result<Report, Failure> {
        assert!(live());
        self.0.lock().unwrap().report.take().ok_or(Failure::Storage)
    }
    fn save_report(
        &mut self,
        _: Stamp,
        id: String,
        _: &dyn Fn() -> bool,
    ) -> Result<String, Failure> {
        assert_eq!(id, "report-1");
        self.0.lock().unwrap().sent.push("save-report");
        Ok("sesame-diagnostics.json".into())
    }
    fn send_report(
        &mut self,
        _: Stamp,
        id: String,
        _: &dyn Fn() -> bool,
    ) -> Result<ReportReceipt, Failure> {
        assert_eq!(id, "report-1");
        let mut held = self.0.lock().unwrap();
        if let Some(refused) = held.refuse.take() {
            return Err(refused);
        }
        held.sent.push("send-report");
        Ok(ReportReceipt {
            code: "SD-ABCDE-12345".into(),
            notes: vec!["Sesame keeps this report for 30 days.".into()],
            support: None,
        })
    }
    fn lock(&mut self) {}
}

pub(super) fn security() -> (TestRt, Arc<Mutex<Held>>) {
    security_with(DesktopServices::default())
}

fn security_with(desktop: DesktopServices) -> (TestRt, Arc<Mutex<Held>>) {
    let held = Arc::new(Mutex::new(Held {
        desktop,
        ..Default::default()
    }));
    let model = Desktop::with_records(false, Snapshot::default(), KeyVault(held.clone())).unwrap();
    let mut rt = make_runtime(model);
    click(&mut rt, "nav-settings");
    click(&mut rt, "settings-tab-security");
    (rt, held)
}

pub(super) fn sent(held: &Arc<Mutex<Held>>) -> Vec<&'static str> {
    std::mem::take(&mut held.lock().unwrap().sent)
}

pub(super) fn text(rt: &TestRt, id: &str) -> String {
    let doc = &rt.view().doc;
    doc.descendants(input::node(rt, id).unwrap())
        .into_iter()
        .filter_map(|node| doc.text(node))
        .collect()
}

fn disabled(rt: &TestRt, id: &str) -> bool {
    rt.view()
        .doc
        .element(input::node(rt, id).unwrap())
        .unwrap()
        .get_attr("disabled")
        .is_some()
}

#[test]
fn changing_the_password_checks_the_form_and_keeps_the_new_kit_on_screen() {
    let (mut rt, held) = security();
    click(&mut rt, "change-master-password");
    click(&mut rt, "key-submit");
    assert_eq!(text(&rt, "key-error"), "Enter your recovery kit.");
    type_into(&mut rt, "key-kit", "old-kit");
    type_into(&mut rt, "key-next", "short");
    click(&mut rt, "key-submit");
    assert_eq!(text(&rt, "key-error"), "Use at least 12 characters.");
    type_into(&mut rt, "key-next", "a fictional new password");
    type_into(&mut rt, "key-confirm", "a fictional new passwore");
    click(&mut rt, "key-submit");
    assert_eq!(text(&rt, "key-error"), "The new passwords do not match.");
    type_into(&mut rt, "key-confirm", "a fictional new password");
    held.lock().unwrap().refuse = Some(Failure::Said("That recovery kit is not correct.".into()));
    click(&mut rt, "key-submit");
    pump_worker(&mut rt);
    assert_eq!(text(&rt, "key-error"), "That recovery kit is not correct.");
    assert!(sent(&held).is_empty());
    rt.program.workflows.security_prefs.pin_enabled = true;
    rt.program.workflows.security_prefs.pin_offered = true;
    click(&mut rt, "key-submit");
    vault_chord(&mut rt, 'l');
    assert!(rt.program.page.is_some() && disabled(&rt, "key-submit"));
    pump_worker(&mut rt);
    assert_eq!(sent(&held), ["password"]);
    let prefs = &rt.program.workflows.security_prefs;
    assert!(!prefs.pin_enabled && !prefs.pin_offered);
    assert_eq!(
        text(&rt, "new-recovery-kit"),
        "AAAA-BBBB-CCCC-DDDD-EEEE-FFFF"
    );
    assert!(disabled(&rt, "key-done"));
    vault_chord(&mut rt, 'l');
    rt.advance(Duration::from_secs(120));
    rt.view_mut().update().unwrap();
    assert!(input::node(&rt, "new-recovery-kit").is_some());
    assert!(
        rt.program
            .shown_secrets()
            .contains(&crate::shown_secrets::Shown::NewKit)
    );
    click(&mut rt, "key-save-file");
    assert_eq!(text(&rt, "key-error"), "Enter your master password.");
    type_into(&mut rt, "key-file-proof", "fictional");
    click(&mut rt, "key-save-file");
    pump_worker(&mut rt);
    assert_eq!(sent(&held), ["file"]);
    assert!(input::node(&rt, "new-recovery-kit").is_some());
    click(&mut rt, "key-saved");
    click(&mut rt, "key-done");
    pump_worker(&mut rt);
    assert_eq!(sent(&held), ["saved"]);
    assert!(input::node(&rt, "new-recovery-kit").is_none());
    assert!(input::node(&rt, "key-submit").is_none());
}

#[test]
fn a_kit_request_shows_everywhere_until_it_is_cancelled() {
    let (mut rt, held) = security();
    click(&mut rt, "request-kit");
    type_into(&mut rt, "key-current", "fictional");
    click(&mut rt, "key-submit");
    pump_worker(&mut rt);
    assert_eq!(sent(&held), ["request"]);
    assert!(input::node(&rt, "key-submit").is_none());
    assert!(input::node(&rt, "issue-kit").is_none());
    click(&mut rt, "nav-trash");
    click(&mut rt, "review-kit-request");
    click(&mut rt, "cancel-kit-request");
    pump_worker(&mut rt);
    assert_eq!(sent(&held), ["cancel"]);
    assert!(input::node(&rt, "review-kit-request").is_none());
    assert!(input::node(&rt, "request-kit").is_some());
}

fn with_a_lost_kit() -> (TestRt, Arc<Mutex<Held>>) {
    let (mut rt, held) = security();
    held.lock().unwrap().desktop.kit_unsaved = true;
    click(&mut rt, "toggle-ask-password");
    pump_worker(&mut rt);
    assert_eq!(sent(&held), ["ask"]);
    click(&mut rt, "nav-vault");
    assert!(account::page(&rt).contains(LOST_KIT));
    (rt, held)
}

const LOST_KIT: &str = "Did you save your new recovery kit? Your old one no longer works.";

#[test]
fn a_lost_kit_leads_to_a_request_for_another() {
    let (mut rt, held) = with_a_lost_kit();
    click(&mut rt, "replace-kit");
    type_into(&mut rt, "key-current", "fictional");
    click(&mut rt, "key-submit");
    pump_worker(&mut rt);
    assert_eq!(sent(&held), ["request"]);
    click(&mut rt, "nav-vault");
    assert!(!account::page(&rt).contains(LOST_KIT));
    click(&mut rt, "review-kit-request");
    click(&mut rt, "cancel-kit-request");
    pump_worker(&mut rt);
    click(&mut rt, "nav-vault");
    assert!(account::page(&rt).contains(LOST_KIT));
}

#[test]
fn a_kit_that_was_saved_after_all_clears_the_notice() {
    let (mut rt, held) = with_a_lost_kit();
    held.lock().unwrap().refuse = Some(Failure::Storage);
    click(&mut rt, "kit-kept");
    pump_worker(&mut rt);
    assert!(account::page(&rt).contains(LOST_KIT));
    assert!(account::page(&rt).contains("Sesame couldn't finish this. Try again."));
    click(&mut rt, "kit-kept");
    pump_worker(&mut rt);
    assert_eq!(sent(&held), ["saved"]);
    assert!(!account::page(&rt).contains(LOST_KIT));
    assert!(!account::page(&rt).contains("Sesame couldn't finish this."));
}

#[test]
fn the_lock_shortcut_waits_while_a_requested_kit_is_made() {
    let (mut rt, held) = security_with(DesktopServices {
        kit_request: Some(KitRequest {
            requested: "23 Dec 2026, 14:05".into(),
            ready_on: "26 Dec 2026, 14:05".into(),
            ready: true,
            time_confirmed: true,
        }),
        ..Default::default()
    });
    click(&mut rt, "issue-kit");
    type_into(&mut rt, "key-current", "fictional");
    click(&mut rt, "key-submit");
    vault_chord(&mut rt, 'l');
    assert!(rt.program.page.is_some() && disabled(&rt, "key-submit"));
    pump_worker(&mut rt);
    assert_eq!(sent(&held), ["issue"]);
    assert_eq!(
        text(&rt, "new-recovery-kit"),
        "AAAA-BBBB-CCCC-DDDD-EEEE-FFFF"
    );
}

#[test]
fn asking_for_the_password_turns_on_at_once_and_off_with_proof() {
    let (mut rt, held) = security();
    click(&mut rt, "toggle-ask-password");
    pump_worker(&mut rt);
    assert_eq!(sent(&held), ["ask"]);
    click(&mut rt, "toggle-ask-password");
    click(&mut rt, "key-submit");
    assert_eq!(text(&rt, "key-error"), "Enter your master password.");
    type_into(&mut rt, "key-current", "fictional");
    click(&mut rt, "key-cancel");
    assert!(rt.program.workflows.vault_key.current.is_empty());
    assert!(sent(&held).is_empty());
    click(&mut rt, "toggle-ask-password");
    type_into(&mut rt, "key-current", "fictional");
    click(&mut rt, "key-submit");
    pump_worker(&mut rt);
    assert_eq!(sent(&held), ["stop"]);
}

#[test]
fn an_unsaved_note_asks_before_it_closes_and_saves_without_a_password() {
    let (mut rt, held) = security();
    click(&mut rt, "nav-vault");
    click(&mut rt, "add-item");
    click(&mut rt, "add-secure-note");
    click(&mut rt, "typed-cancel");
    assert!(rt.program.workflows.typed_create.is_none());
    click(&mut rt, "add-item");
    click(&mut rt, "add-secure-note");
    assert!(input::node(&rt, "typed-proof").is_none());
    type_into(&mut rt, "typed-title", "Harbor");
    type_into(&mut rt, "typed-note", "Fictional note");
    type_into(&mut rt, "typed-tags", "boats");
    click(&mut rt, "typed-cancel");
    assert!(input::node(&rt, "typed-discard").is_some());
    click(&mut rt, "typed-keep");
    assert_eq!(rt.view().focused(), input::node(&rt, "typed-cancel"));
    held.lock().unwrap().refuse = Some(Failure::Denied);
    click(&mut rt, "typed-save");
    pump_worker(&mut rt);
    assert!(input::node(&rt, "typed-proof").is_some());
    click(&mut rt, "typed-cancel");
    click(&mut rt, "typed-discard");
    assert!(rt.program.workflows.typed_create.is_none());
    click(&mut rt, "add-item");
    click(&mut rt, "add-secure-note");
    type_into(&mut rt, "typed-title", "Harbor");
    type_into(&mut rt, "typed-note", "Fictional note");
    type_into(&mut rt, "typed-tags", "boats");
    click(&mut rt, "typed-save");
    pump_worker(&mut rt);
    assert_eq!(sent(&held), ["note"]);
    assert!(rt.program.workflows.typed_create.is_none());
}

#[test]
fn the_pin_setting_follows_the_vault() {
    let (mut rt, held) = security();
    let prefs = &mut rt.program.workflows.security_prefs;
    prefs.pin_enabled = true;
    prefs.pin_offered = true;
    let refresh = |rt: &mut TestRt| {
        rt.sender()
            .send(Msg::Live(crate::approval::Event::Refresh))
            .unwrap();
        pump_worker(rt);
    };
    refresh(&mut rt);
    let prefs = &rt.program.workflows.security_prefs;
    assert!(prefs.pin_enabled && prefs.pin_offered);
    for enabled in [false, true] {
        held.lock().unwrap().desktop.pin_enabled = Some(enabled);
        refresh(&mut rt);
        let prefs = &rt.program.workflows.security_prefs;
        assert_eq!((prefs.pin_enabled, prefs.pin_offered), (enabled, enabled));
    }
}
