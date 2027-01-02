use super::*;
use backend::{Change, Preview, Provider, Services, Version};
use store::MutationKind;
use worker::{Outcome, Request, ResultData};

pub(super) const RESOLVED: &str =
    "Sesame kept the version you chose. Copies of both are in Sync settings.";
const IMPORTED: &str = "Sesame imported the selected items.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DocumentAction {
    Attach,
    Save(usize),
    Remove(usize),
}

#[derive(Clone, Debug)]
pub enum ServiceAction {
    SyncForm(backend::SyncAction),
    SyncServer(String),
    SyncCode(Secret),
    SyncLabel(String),
    SubmitSync(backend::SyncAction),
    AllowOlder(bool),
    KitSaved,
    CheckServer,
    CheckAccount,
    SkipPin,
    KeepSyncOff,
    SkipBrowser,
    KeepOlderVault,
    UpdateChecks(bool),
    RepairBrowser,
    RegisterBrowser(backend::BrowserFamily, bool),
    WebsiteIcons(Option<bool>),
    ConfigureHello(bool),
    SaveHello,
    PrepareScan,
    StartScan,
    StopScan,
    PairBrowser,
    StopPairing,
    ForgetBrowsers,
    ConfirmForgetBrowsers,
    File(usize, DocumentAction),
    Proof(Secret),
    ShowProof,
    ConfirmFile(usize),
    CopyCode(usize),
    ChooseAccount(bool),
    AddCode(Option<usize>),
    ManageCode(usize, bool),
    HistoryGroup(usize, bool),
    Preview(usize),
    Purge(Option<usize>),
    ConfirmPurge,
    ResolveBrowser(usize, bool),
    Cancel,
    Restore(usize),
    Site(String),
    Exclude,
    Allow(usize),
    Alias(Provider),
    AliasDomain(String),
    NameSite,
    Token(Secret),
    SaveAlias,
    RemoveAlias,
    Forget,
    Backup,
    Timeouts(u32, u32),
    OpenReport,
    OfferReport,
    SendReport,
    SaveReport,
    CopyReportCode,
    ClearDiagnostics,
    ConfirmDiagnostics,
    PickBackup,
    ChooseBackup(usize, bool),
    BackupSecret(Secret),
    AcceptRollback,
    ConfirmBackup,
    BeginExport(backend::ExportFormat),
    ConfirmExport,
    ChooseImport(usize),
    ToggleDuplicates,
    ConfirmImport,
    Activity(u32, bool),
    ClearActivity(bool),
    Retention(Option<u32>),
    ConfirmRetention,
    NoteLock(usize, bool),
    ConfirmNoteLock,
    Compare(usize),
    Pick(usize),
    ComparePicked,
    AllActivity,
    KeepLogin(usize),
    UseField(usize, usize),
    MergeLogins,
    ConfirmClear,
    Refresh,
}

const ACTIVITY_PAGE: u32 = 50;
pub(super) const MOST_COMPARED: usize = 16;

#[derive(Default)]
pub(super) struct State {
    pub data: Option<Services>,
    pub page_lifetime: Arc<()>,
    pub codes: Option<Vec<backend::CurrentCode>>,
    pub writing: bool,
    pub reading: Option<u64>,
    pub serial: u64,
    pub history_group: Option<usize>,
    pub history_collapsed: bool,
    pub selection: Option<usize>,
    pub purge: Option<Option<usize>>,
    pub preview: Option<Preview>,
    pub site: String,
    pub older_refused: bool,
    pub kit_saved: bool,
    pub provider: Option<Provider>,
    pub alias_domain: String,
    pub name_site: bool,
    pub token: Secret,
    pub proof: Secret,
    pub proof_shown: bool,
    pub confirm_scan: bool,
    pub confirm_icons: bool,
    pub hello_form: Option<bool>,
    pub sync_form: Option<backend::SyncAction>,
    pub sync_server: String,
    pub sync_code: Secret,
    pub sync_label: String,
    pub server_check: Option<backend::ServerCheck>,
    pub report: Option<super::report::Shown>,
    pub forget_browsers: bool,
    pub choose_account: bool,
    pub activity: Option<Arc<backend::ActivityPage>>,
    pub merge: Option<super::security::Merge>,
    pub picking: Option<(usize, Vec<bool>)>,
    pub ask_scan: bool,
    pub clear_activity: bool,
    pub retention: Option<u32>,
    pub note_lock: Option<(usize, bool)>,
    pub export: Option<backend::ExportFormat>,
    pub import_plan: Option<Arc<backend::ImportPlan>>,
    pub include_duplicates: bool,
    pub backup_secret: Secret,
    pub clearing_diagnostics: bool,
    pub backup: Option<(usize, bool)>,
    pub accept_rollback: bool,
    pub file: Option<(usize, DocumentAction)>,
    pub error: Option<std::borrow::Cow<'static, str>>,
    pub success: Option<std::borrow::Cow<'static, str>>,
}

impl State {
    pub fn reset(&mut self, data: Option<Services>) {
        *self = Self {
            data,
            serial: self.serial.wrapping_add(1),
            ..Self::default()
        };
    }
    pub fn leave(&mut self) {
        let data = self.data.take();
        self.reset(data);
    }
    fn keeps_open(&self) -> bool {
        self.report.is_some()
            || self.provider.is_some()
            || (self.sync_form == Some(backend::SyncAction::Pair) && self.server_check.is_none())
    }
    pub fn code_error(&self) -> Option<&str> {
        use backend::SyncAction::{Join, Link};
        let waiting = self.sync_code.is_empty() && matches!(self.sync_form, Some(Join | Link));
        self.error.as_deref().filter(|_| waiting)
    }
    pub fn pairing_ready(&self) -> bool {
        !self.sync_server.trim().is_empty()
            && (super::account::carries_code(&self.sync_server) || !self.sync_code.is_empty())
    }
    pub fn msg(&self, action: ServiceAction) -> Msg {
        Msg::Service(self.serial, action)
    }
    pub fn button(&self, id: &str, label: &str, class: &str, action: ServiceAction) -> El<Msg> {
        el("button")
            .id(id)
            .attr("type", "button")
            .attr_if("disabled", "", self.writing)
            .class(class)
            .text(label)
            .on_click(self.msg(action))
    }
    pub fn row_button(&self, id: &str, label: &str, title: &str, action: ServiceAction) -> El<Msg> {
        self.button(id, label, "secondary-button settings-manage", action)
            .attr("aria-label", title)
    }
    pub fn proof_field(&self, id: &str, label: &str) -> El<Msg> {
        self.proof_box(id, label, None)
    }
    pub fn proof_submits(&self, id: &str, label: &str, action: ServiceAction) -> El<Msg> {
        self.proof_box(id, label, Some(self.msg(action)))
    }
    fn proof_box(&self, id: &str, label: &str, submit: Option<Msg>) -> El<Msg> {
        let shown = self.proof_shown;
        let toggle = if shown {
            "Hide password"
        } else {
            "Show password"
        };
        el("div")
            .class("workflow-field")
            .child(el("label").attr("for", id).text(label))
            .child(
                el("div")
                    .class("secret-box")
                    .child(shell::enters(self.proof_input(id, label), submit))
                    .child(
                        self.button(
                            &format!("{id}-show"),
                            "",
                            "icon-button",
                            ServiceAction::ShowProof,
                        )
                        .attr_if("disabled", "", self.writing || self.proof.is_empty())
                        .attr("aria-label", toggle)
                        .attr("title", toggle)
                        .attr("aria-pressed", &shown.to_string())
                        .child(icon(
                            if shown { "eye-off" } else { "eye" },
                            18,
                            1.8,
                        )),
                    ),
            )
    }
    fn proof_input(&self, id: &str, label: &str) -> El<Msg> {
        let serial = self.serial;
        el("input")
            .id(id)
            .class("proof-input")
            .attr("type", if self.proof_shown { "text" } else { "password" })
            .attr("aria-label", label)
            .attr_if("disabled", "", self.writing)
            .secret_value(&self.proof)
            .on_secret_input(move |s| Msg::Service(serial, ServiceAction::Proof(s)))
    }

    pub fn news(&self, blocked: bool) -> Option<El<Msg>> {
        (self.writing || self.success.is_some() || blocked)
            .then(|| self.status(blocked).key("news"))
    }

    pub fn status(&self, blocked: bool) -> El<Msg> {
        let mut status = el("div").class("service-status").attr("role", "status");
        if self.writing {
            let message = match self.sync_form {
                Some(
                    backend::SyncAction::Join
                    | backend::SyncAction::AddDevice
                    | backend::SyncAction::AddOlderDevice,
                ) => "Waiting for your other device. Lock Sesame to stop pairing.",
                Some(_) => "Contacting the server…",
                None if self.report.as_ref().is_some_and(|report| report.sending) => {
                    "Sending the report…"
                }
                _ => {
                    return status
                        .class("sr-only")
                        .child(el("p").text("Saving changes…"));
                }
            };
            return status.child(el("p").class("workflow-notice").text(message));
        }
        if let Some(message) = &self.success {
            status = status.child(
                el("p")
                    .id("service-success")
                    .class("workflow-notice")
                    .text(vault_text(message)),
            );
        }
        if blocked && self.error.is_none() {
            status = status.child(self.button(
                "service-refresh",
                "Refresh vault",
                "secondary-button",
                ServiceAction::Refresh,
            ));
        }
        status
    }
}

impl Desktop {
    pub(super) fn load_activity(&mut self, cx: &mut Context<Msg>) {
        if self.page == Some(Page::Activity) && self.store.connected.data.is_some() {
            self.service_action(
                self.store.connected.serial,
                ServiceAction::Activity(0, false),
                cx,
            );
        }
    }

    pub(super) fn service_action(
        &mut self,
        serial: u64,
        action: ServiceAction,
        cx: &mut Context<Msg>,
    ) {
        use ServiceAction::*;
        let recording_use = self.store.noting_use().is_some();
        if self.store.mutation_blocked()
            && !matches!(action, Cancel | Refresh)
            && !(recording_use && matches!(action, CopyCode(_)))
        {
            return;
        }
        let release = self.store.allows_secret_release();
        let manage_codes = self.page == Some(Page::Authenticator)
            && self.store.allows_login_options()
            && release
            && !self.editor.active()
            && self.bulk.is_none();
        let s = &mut self.store.connected;
        let Some(data) = s.data.as_ref().filter(|_| serial == s.serial) else {
            return;
        };
        if s.writing {
            return;
        }
        if !matches!(action, Proof(_) | ShowProof) {
            s.proof_shown = false;
        }
        if matches!(action, Refresh) {
            self.refresh_vault(cx);
            return;
        }
        let stamp = data.stamp;
        let settings = self.page == Some(Page::Settings);
        let importing = settings && self.workflows.settings_tab == SettingsTab::Data && release;
        let exporting = |format| {
            importing
                || (release
                    && self.page == Some(Page::Backups)
                    && format == backend::ExportFormat::Backup)
        };
        let sync = settings
            && matches!(
                self.workflows.settings_tab,
                SettingsTab::Account | SettingsTab::Sync
            );
        let browser = settings && self.workflows.settings_tab == SettingsTab::Browser;
        let extras = settings && self.workflows.settings_tab == SettingsTab::Extras;
        let version = |i: usize| -> Option<Version> {
            match self.page {
                Some(Page::History) => data.history.get(i),
                Some(Page::Trash) => data.trash.get(i),
                _ => None,
            }
            .map(|v| v.version.clone())
        };
        s.error = None;
        s.success = None;
        let (request, success) = match action {
            KeepOlderVault if data.desktop.rollback.is_some() => {
                (Request::Change(stamp, Change::KeepOlderVault), "")
            }
            UpdateChecks(enabled)
                if settings
                    && self.workflows.settings_tab == SettingsTab::About
                    && data.desktop.update_checks == Some(!enabled) =>
            {
                (Request::Change(stamp, Change::UpdateChecks(enabled)), "")
            }
            SyncForm(action) if sync && data.desktop.sync.is_some() => {
                s.leave();
                s.sync_form = Some(action);
                s.sync_label = "My desktop".into();
                cx.focus(match action {
                    backend::SyncAction::Link | backend::SyncAction::Join => "sync-code",
                    backend::SyncAction::Pair => "sync-address",
                    backend::SyncAction::Create => "sync-label",
                    _ => "sync-proof",
                });
                return;
            }
            AllowOlder(allowed) if sync && s.older_refused => {
                s.sync_form = Some(if allowed {
                    backend::SyncAction::AddOlderDevice
                } else {
                    backend::SyncAction::AddDevice
                });
                return;
            }
            KitSaved if sync && s.sync_form == Some(backend::SyncAction::Create) => {
                s.kit_saved = !s.kit_saved;
                return;
            }
            SyncServer(value) if sync && s.sync_form == Some(backend::SyncAction::Pair) => {
                s.sync_server = value;
                s.server_check = None;
                return;
            }
            CheckServer
                if sync
                    && s.sync_form == Some(backend::SyncAction::Pair)
                    && s.server_check.is_none()
                    && s.pairing_ready() =>
            {
                (
                    Request::CheckServer(
                        s.sync_server.trim().to_owned(),
                        Arc::downgrade(&s.page_lifetime),
                    ),
                    "",
                )
            }
            SkipPin => {
                self.store.new_vault = false;
                return;
            }
            KeepSyncOff if data.desktop.sync_unseen => {
                (Request::Change(stamp, Change::SyncNoticeSeen), "")
            }
            SkipBrowser if data.desktop.browser_unseen => {
                (Request::Change(stamp, Change::BrowserStepSeen), "")
            }
            CheckAccount if sync => {
                self.store.account.stale();
                return;
            }
            SyncCode(value)
                if sync
                    && matches!(
                        s.sync_form,
                        Some(
                            backend::SyncAction::Link
                                | backend::SyncAction::Pair
                                | backend::SyncAction::Join
                        )
                    ) =>
            {
                s.sync_code = value;
                return;
            }
            SyncLabel(value)
                if sync
                    && matches!(
                        s.sync_form,
                        Some(backend::SyncAction::Create | backend::SyncAction::Join)
                    ) =>
            {
                s.sync_label = value;
                return;
            }
            SubmitSync(action) if sync && data.desktop.sync.is_some() => {
                use backend::SyncAction::*;
                if !matches!(action, Run | Devices | Resolve | ListCopies) {
                    if s.sync_form != Some(action) {
                        return;
                    }
                    if action == Create && !s.kit_saved {
                        cx.focus("sync-kit-saved");
                        return;
                    }
                    if s.proof.is_empty() {
                        cx.focus("sync-proof");
                        return;
                    }
                } else if s.sync_form.is_some() {
                    return;
                }
                if action == Join
                    && s.sync_code.is_empty()
                    && !data.desktop.sync.as_ref().is_some_and(|i| i.resume_join)
                {
                    s.error = Some("Enter the code shown on your other device.".into());
                    return;
                }
                if action == Link && s.sync_code.is_empty() {
                    s.error = Some("Enter the one-time code from your account.".into());
                    return;
                }
                if action == Pair && (s.server_check.is_none() || !s.pairing_ready()) {
                    return;
                }
                if matches!(action, Link | Pair | Unlink) {
                    self.store.account = Default::default();
                }
                (
                    Request::Change(
                        stamp,
                        Change::Sync {
                            action,
                            target: data
                                .desktop
                                .sync
                                .as_ref()
                                .and_then(|details| action.target(details))
                                .map(str::to_owned),
                            proof: std::mem::take(&mut s.proof),
                            code: std::mem::take(&mut s.sync_code),
                            server: s.sync_server.clone(),
                            fingerprint: s
                                .server_check
                                .as_ref()
                                .map(|found| found.server.fingerprint.clone())
                                .unwrap_or_default(),
                            label: s.sync_label.clone(),
                        },
                    ),
                    match action {
                        Link => "This desktop is linked.",
                        Pair => "This desktop is paired with your server.",
                        Unlink => "This desktop is disconnected.",
                        Create => "Sesame set up Sync.",
                        Leave => "This device left Sync.",
                        Join => "This device joined Sync.",
                        AddDevice | AddOlderDevice => "Sesame approved the device.",
                        RemoveDevice(_) => "Sesame removed the device and changed the vault key.",
                        RotateKey => "The vault now uses your new key.",
                        UpgradeKey => "This device now uses the newer device key.",
                        TakeKey => "Sesame saved the new vault key on this device.",
                        RecheckHistory => "Check the device histories again before syncing.",
                        StopJoining => "Sesame cleared the local pairing.",
                        ResetRemote => {
                            "Sesame deleted the server copy. Your local vault is unchanged."
                        }
                        RestoreCopy(_) => "Sesame restored the selected Sync copy.",
                        TurnOff => "Sync is off on this device. Your local vault is unchanged.",
                        Resolve => RESOLVED,
                        Run | Devices | ListCopies => "",
                    },
                )
            }
            RepairBrowser
                if browser
                    && data.desktop.pairing.is_none()
                    && data
                        .desktop
                        .browser_problem
                        .as_ref()
                        .is_some_and(backend::BrowserProblem::can_repair) =>
            {
                (
                    Request::Change(stamp, Change::RepairBrowser),
                    "Sesame repaired the browser connection.",
                )
            }
            RegisterBrowser(family, enabled)
                if browser && data.desktop.browser_ready && data.desktop.pairing.is_none() =>
            {
                let expected = if enabled {
                    backend::Registration::Available
                } else {
                    backend::Registration::Registered
                };
                if !data.desktop.registrations.contains(&(family, expected)) {
                    return;
                }
                (
                    Request::Change(stamp, Change::RegisterBrowser(family, enabled)),
                    if enabled {
                        "The browser can now find Sesame. Pair it to use this vault."
                    } else {
                        "Sesame removed the browser registration."
                    },
                )
            }
            PairBrowser
                if browser && data.desktop.browser_ready && data.desktop.pairing.is_none() =>
            {
                (
                    Request::Change(stamp, Change::StartPairing),
                    "Pairing is open for two minutes.",
                )
            }
            StopPairing if browser => {
                let Some(cancel) = data.desktop.pairing.clone() else {
                    return;
                };
                (
                    Request::Change(stamp, Change::CancelPairing(cancel)),
                    "Pairing closed.",
                )
            }
            ForgetBrowsers if browser => {
                s.leave();
                s.forget_browsers = true;
                cx.focus("forget-browser-proof");
                return;
            }
            ConfirmForgetBrowsers if browser && s.forget_browsers => {
                if s.proof.is_empty() {
                    cx.focus("forget-browser-proof");
                    return;
                }
                (
                    Request::Change(stamp, Change::ForgetBrowsers(std::mem::take(&mut s.proof))),
                    "Sesame disconnected all browsers.",
                )
            }
            WebsiteIcons(value)
                if settings && self.workflows.settings_tab == SettingsTab::General =>
            {
                let change = if value == Some(true) {
                    if data.desktop.icons.enabled {
                        return;
                    }
                    if !s.confirm_icons {
                        s.leave();
                        s.confirm_icons = true;
                        cx.focus("icons-proof");
                        return;
                    }
                    if s.proof.is_empty() {
                        cx.focus("icons-proof");
                        return;
                    }
                    Change::EnableWebsiteIcons(std::mem::take(&mut s.proof))
                } else {
                    Change::StopWebsiteIcons {
                        clear: value.is_none(),
                    }
                };
                (
                    Request::Change(stamp, change),
                    if value.is_none() {
                        "Sesame cleared the icon cache. Icons load again after your next unlock."
                    } else {
                        ""
                    },
                )
            }
            ConfigureHello(enabled)
                if settings
                    && self.workflows.settings_tab == SettingsTab::Security
                    && data.desktop.hello_enabled == Some(!enabled) =>
            {
                s.leave();
                s.hello_form = Some(enabled);
                cx.focus("hello-password");
                return;
            }
            Timeouts(minutes, seconds)
                if settings
                    && self.workflows.settings_tab == SettingsTab::Security
                    && data.desktop.timeouts.is_some() =>
            {
                (
                    Request::Change(stamp, Change::SaveTimeouts(minutes, seconds)),
                    "Sesame saved your timeouts on this device.",
                )
            }
            SaveHello if settings && self.workflows.settings_tab == SettingsTab::Security => {
                let Some(enabled) = s
                    .hello_form
                    .filter(|enabled| data.desktop.hello_enabled == Some(!*enabled))
                else {
                    return;
                };
                if s.proof.is_empty() {
                    cx.focus("hello-password");
                    return;
                }
                (
                    Request::Change(
                        stamp,
                        Change::SetHello(enabled, std::mem::take(&mut s.proof)),
                    ),
                    if enabled {
                        "Windows Hello is on."
                    } else {
                        "Windows Hello is off."
                    },
                )
            }
            PrepareScan if self.page == Some(Page::Security) && !data.desktop.breach.running => {
                if data.desktop.asks_password {
                    s.leave();
                    s.confirm_scan = true;
                    cx.focus("scan-password");
                    return;
                }
                s.ask_scan = true;
                (Request::Change(stamp, Change::BreachCheck(None)), "")
            }
            StartScan
                if self.page == Some(Page::Security)
                    && s.confirm_scan
                    && !data.desktop.breach.running =>
            {
                if s.proof.is_empty() {
                    cx.focus("scan-password");
                    return;
                }
                (
                    Request::Change(
                        stamp,
                        Change::BreachCheck(Some(std::mem::take(&mut s.proof))),
                    ),
                    "",
                )
            }
            StopScan if self.page == Some(Page::Security) && data.desktop.breach.running => {
                (Request::Change(stamp, Change::StopBreachCheck), "")
            }
            AllActivity if self.page == Some(Page::Activity) => {
                self.store.activity_item = None;
                self.load_activity(cx);
                return;
            }
            Proof(value) => {
                s.proof_shown &= !value.is_empty();
                s.proof = value;
                return;
            }
            ShowProof => {
                s.proof_shown = !s.proof_shown && !s.proof.is_empty();
                return;
            }
            File(i, action)
                if self.page == Some(Page::Vault)
                    && self.list.detail
                    && self.list.selected == Some(i) =>
            {
                s.leave();
                let Some(row) = self
                    .logins
                    .get(i)
                    .filter(|r| !r.deleted && r.rev == stamp.revision)
                else {
                    return;
                };
                let backend::ItemPayload::Stored {
                    kind: backend::RecordKind::Document,
                    attachments,
                    ..
                } = &row.payload
                else {
                    return;
                };
                if let DocumentAction::Save(n) | DocumentAction::Remove(n) = action
                    && n >= attachments.len()
                {
                    return;
                }
                s.file = Some((i, action));
                cx.focus("file-proof");
                return;
            }
            ConfirmFile(i)
                if self.page == Some(Page::Vault)
                    && self.list.detail
                    && self.list.selected == Some(i)
                    && release =>
            {
                let Some((selected, action)) = s.file else {
                    return;
                };
                let Some(row) = self
                    .logins
                    .get(i)
                    .filter(|row| !row.deleted && row.rev == stamp.revision && i == selected)
                else {
                    return;
                };
                let backend::ItemPayload::Stored {
                    id,
                    kind: backend::RecordKind::Document,
                    attachments,
                    ..
                } = &row.payload
                else {
                    return;
                };
                let (action, notice) = match action {
                    DocumentAction::Attach => (backend::FileChange::Attach, "File attached."),
                    DocumentAction::Save(n) => {
                        let Some(file) = attachments.get(n) else {
                            return;
                        };
                        (backend::FileChange::Save(file.id.clone()), "File saved.")
                    }
                    DocumentAction::Remove(n) => {
                        let Some(file) = attachments.get(n) else {
                            return;
                        };
                        (
                            backend::FileChange::Remove(file.id.clone()),
                            "Attachment removed.",
                        )
                    }
                };
                if s.proof.is_empty() {
                    cx.focus("file-proof");
                    return;
                }
                let proof = std::mem::take(&mut s.proof);
                (
                    Request::Change(
                        stamp,
                        Change::Document {
                            id: id.clone(),
                            action,
                            proof,
                        },
                    ),
                    notice,
                )
            }
            ChooseAccount(open) if manage_codes => {
                s.choose_account = open;
                return;
            }
            AddCode(key) if manage_codes && s.choose_account => {
                if let Some(i) = key
                    && !self.logins.get(i).is_some_and(|row| {
                        !row.deleted
                            && row.kind == backend::RecordKind::Login
                            && row.rev == stamp.revision
                            && row.options.as_ref().is_some_and(|o| !o.has_totp)
                    })
                {
                    return;
                }
                self.edit_code(key, false, cx);
                return;
            }
            ManageCode(index, remove) if manage_codes => {
                let Some(entry) = s.codes.as_ref().and_then(|codes| codes.get(index)) else {
                    return;
                };
                let Some(key) = self.logins.iter().position(|row| {
                    !row.deleted
                        && row.rev == stamp.revision
                        && row.kind == backend::RecordKind::Login
                        && row
                            .options
                            .as_ref()
                            .is_some_and(|o| o.has_totp && o.record_id == entry.id)
                }) else {
                    return;
                };
                self.edit_code(Some(key), remove, cx);
                return;
            }
            CopyCode(i) if self.page == Some(Page::Authenticator) => {
                let now = workflows::current_unix_secs();
                if let Some(code) = s.codes.as_ref().and_then(|codes| codes.get(i))
                    && code.expires_at > now
                    && code.expires_at - now <= code.period
                    && release
                {
                    let seconds = (code.expires_at - now)
                        .min(self.workflows.security_prefs.clipboard_seconds.into());
                    cx.copy_secret(&code.value, Some(std::time::Duration::from_secs(seconds)));
                    self.copy.begin_totp(code.title.clone(), code.id.clone());
                    self.copy.clears_after(seconds);
                    self.copy.used = data
                        .desktop
                        .row_keys
                        .get(code.id.as_str())
                        .map(|&key| (key, backend::UseKind::Code));
                }
                return;
            }
            Cancel => {
                let group = s.history_group;
                let collapsed = s.history_collapsed;
                s.leave();
                s.history_group = group;
                s.history_collapsed = collapsed;
                return;
            }
            HistoryGroup(i, open)
                if self.page == Some(Page::History) && data.history.get(i).is_some() =>
            {
                let item = &data.history[i].item_id;
                let versions = data.history.iter().filter(|row| row.item_id == *item);
                let alone = versions.count() == 1;
                s.leave();
                s.history_group = open.then_some(i);
                s.history_collapsed = !open;
                if open && alone {
                    let serial = s.serial;
                    self.service_action(serial, Preview(i), cx);
                }
                return;
            }
            Purge(index) if self.page == Some(Page::Trash) && !data.trash.is_empty() && release => {
                if index.is_some() && (index != s.selection || s.preview.is_none()) {
                    return;
                }
                s.leave();
                s.purge = Some(index);
                cx.focus("purge-proof");
                return;
            }
            ConfirmPurge if self.page == Some(Page::Trash) && release => {
                let Some(index) = s.purge else { return };
                let shown = data
                    .trash
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| index.is_none_or(|key| key == *i))
                    .filter_map(|(_, v)| match &v.version {
                        Version::Trash(id) => Some((id.clone(), v.deleted_at?)),
                        _ => None,
                    })
                    .collect::<Vec<_>>();
                if shown.is_empty() || (index.is_none() && shown.len() != data.trash.len()) {
                    return;
                }
                if s.proof.is_empty() {
                    cx.focus("purge-proof");
                    return;
                }
                (
                    Request::Change(
                        stamp,
                        Change::Purge {
                            shown,
                            all: index.is_none(),
                            proof: std::mem::take(&mut s.proof),
                        },
                    ),
                    "Sesame permanently deleted the selected items.",
                )
            }
            Preview(i) => {
                let Some(v) = version(i) else { return };
                s.selection = Some(i);
                s.preview = None;
                (
                    Request::Preview(stamp, v, Arc::downgrade(&s.page_lifetime)),
                    "",
                )
            }
            Restore(i)
                if s.preview.is_some()
                    && s.selection == Some(i)
                    && (self.page == Some(Page::Trash)
                        || data.history.get(i).is_some_and(|row| !row.removed)) =>
            {
                let Some(v) = version(i) else { return };
                (
                    Request::Change(stamp, Change::Restore(v)),
                    "Sesame restored this item.",
                )
            }
            Activity(offset, refused) if self.page == Some(Page::Activity) && !s.clear_activity => {
                let query = backend::ActivityQuery {
                    offset,
                    limit: ACTIVITY_PAGE,
                    refused,
                    item: self.store.activity_item.clone(),
                };
                (
                    Request::Activity(stamp, query, Arc::downgrade(&s.page_lifetime)),
                    "",
                )
            }
            Retention(choice)
                if self.page == Some(Page::Activity)
                    && s.activity.is_some()
                    && !s.clear_activity =>
            {
                s.retention = choice.filter(|v| [30, 90, 180, 365].contains(v));
                s.proof = Secret::new();
                s.serial = s.serial.wrapping_add(1);
                if s.retention.is_some_and(|days| {
                    s.activity
                        .as_ref()
                        .is_some_and(|log| days < log.retention_days)
                }) {
                    cx.focus("retention-proof")
                }
                return;
            }
            ConfirmRetention if self.page == Some(Page::Activity) => {
                let (Some(days), Some(log)) = (s.retention, s.activity.as_ref()) else {
                    return;
                };
                if days == log.retention_days {
                    return;
                }
                if days < log.retention_days && s.proof.is_empty() {
                    cx.focus("retention-proof");
                    return;
                }
                (
                    Request::Change(
                        stamp,
                        Change::SetRetention(days, std::mem::take(&mut s.proof)),
                    ),
                    "Sesame saved the activity setting.",
                )
            }
            NoteLock(key, locked)
                if self.page == Some(Page::Vault)
                    && self.list.detail
                    && self.list.selected == Some(key)
                    && !self.workflows.revealed.dirty
                    && !self.workflows.presence.active() =>
            {
                if !self.logins.get(key).is_some_and(|r|matches!(&r.payload,backend::ItemPayload::SecureNote{locked:prior,..} if *prior!=locked)){return}
                s.leave();
                s.note_lock = Some((key, locked));
                if !locked {
                    cx.focus("unlock-note-proof")
                }
                return;
            }
            ConfirmNoteLock
                if self.page == Some(Page::Vault)
                    && self.list.detail
                    && !self.workflows.revealed.dirty =>
            {
                let Some((key, locked)) = s.note_lock else {
                    return;
                };
                if self.list.selected != Some(key) {
                    return;
                }
                if !locked && s.proof.is_empty() {
                    cx.focus("unlock-note-proof");
                    return;
                }
                let Some((id, _)) = data.desktop.row_keys.iter().find(|(_, idx)| **idx == key)
                else {
                    return;
                };
                (
                    Request::Change(
                        stamp,
                        Change::NoteLock(id.to_string(), locked, std::mem::take(&mut s.proof)),
                    ),
                    "Sesame saved the note lock setting.",
                )
            }
            Compare(group) if self.page == Some(Page::Security) => {
                let Some(logins) = data.desktop.duplicates.get(group) else {
                    return;
                };
                if logins.len() > 2 {
                    let picked = (0..logins.len()).map(|i| i < MOST_COMPARED).collect();
                    s.leave();
                    s.picking = Some((group, picked));
                    cx.focus("pick-login-0");
                    return;
                }
                let ids = logins.iter().map(|login| login.id.clone()).collect();
                (
                    Request::Compare(stamp, ids, Arc::downgrade(&s.page_lifetime)),
                    "",
                )
            }
            Pick(index) if self.page == Some(Page::Security) => {
                if let Some((_, picked)) = s.picking.as_mut() {
                    let full = picked.iter().filter(|on| **on).count() >= MOST_COMPARED;
                    if let Some(on) = picked.get_mut(index).filter(|on| **on || !full) {
                        *on = !*on;
                    }
                }
                return;
            }
            ComparePicked if self.page == Some(Page::Security) => {
                let Some((logins, picked)) = s.picking.as_ref().and_then(|(group, picked)| {
                    Some((data.desktop.duplicates.get(*group)?, picked))
                }) else {
                    return;
                };
                let ids: Vec<_> = logins
                    .iter()
                    .zip(picked)
                    .filter(|(_, on)| **on)
                    .map(|(login, _)| login.id.clone())
                    .collect();
                if ids.len() < 2 {
                    return;
                }
                (
                    Request::Compare(stamp, ids, Arc::downgrade(&s.page_lifetime)),
                    "",
                )
            }
            KeepLogin(index) if self.page == Some(Page::Security) => {
                if let Some(merge) = s.merge.as_mut() {
                    merge.keep(index);
                    s.proof = Secret::new();
                }
                return;
            }
            UseField(field, entry) if self.page == Some(Page::Security) => {
                if let Some(merge) = s.merge.as_mut() {
                    merge.choose(field, entry);
                    s.proof = Secret::new();
                }
                return;
            }
            MergeLogins if self.page == Some(Page::Security) => {
                let Some(merge) = s.merge.as_ref() else {
                    return;
                };
                if s.proof.is_empty() {
                    cx.focus("merge-proof");
                    return;
                }
                let Some(request) = merge.request() else {
                    s.error = Some("Choose which login to use for each field.".into());
                    return;
                };
                (
                    Request::Change(
                        stamp,
                        Change::MergeLogins(Box::new(request), std::mem::take(&mut s.proof)),
                    ),
                    "Sesame merged the selected logins.",
                )
            }
            ClearActivity(confirm) if self.page == Some(Page::Activity) && s.activity.is_some() => {
                s.clear_activity = confirm;
                s.proof = Secret::new();
                s.serial = s.serial.wrapping_add(1);
                if confirm {
                    cx.focus("activity-proof");
                }
                return;
            }
            ConfirmClear if self.page == Some(Page::Activity) && s.clear_activity => {
                if s.proof.is_empty() {
                    cx.focus("activity-proof");
                    return;
                }
                (
                    Request::Change(stamp, Change::ClearActivity(std::mem::take(&mut s.proof))),
                    "Sesame cleared the activity on this device.",
                )
            }
            BeginExport(format) if exporting(format) && s.import_plan.is_none() => {
                s.leave();
                s.export = Some(format);
                cx.focus("export-proof");
                return;
            }
            ConfirmExport if s.export.is_some_and(exporting) => {
                let Some(format) = s.export else { return };
                if s.proof.is_empty() {
                    cx.focus("export-proof");
                    return;
                }
                (
                    Request::Change(stamp, Change::Export(format, std::mem::take(&mut s.proof))),
                    "Sesame saved the export.",
                )
            }
            ChooseImport(index)
                if importing
                    && s.export.is_none()
                    && s.import_plan.is_none()
                    && index < backend::IMPORT_SOURCES.len() =>
            {
                if backend::IMPORT_SOURCES[index].0 == backend::KEEPASS_DATABASE
                    && s.proof.is_empty()
                {
                    cx.focus("import-database-password");
                    return;
                }
                (
                    Request::ImportFile(
                        stamp,
                        index,
                        std::mem::take(&mut s.proof),
                        Arc::downgrade(&s.page_lifetime),
                    ),
                    "",
                )
            }
            ToggleDuplicates if importing && s.import_plan.is_some() => {
                s.include_duplicates = !s.include_duplicates;
                return;
            }
            ConfirmImport if importing => {
                if s.proof.is_empty() {
                    cx.focus("import-proof");
                    return;
                }
                let Some(plan) = s.import_plan.clone() else {
                    return;
                };
                if plan.total == 0 {
                    return;
                }
                (
                    Request::Change(
                        stamp,
                        Change::Import {
                            plan,
                            proof: std::mem::take(&mut s.proof),
                            include_duplicates: s.include_duplicates,
                        },
                    ),
                    IMPORTED,
                )
            }
            ResolveBrowser(i, undo) if browser || self.page == Some(Page::Vault) => {
                let Some(offer) = data.pending.as_ref().and_then(|rows| rows.get(i)).cloned()
                else {
                    return;
                };
                if undo && !offer.can_undo() {
                    return;
                }
                let done = match (undo, offer.new_login) {
                    (false, _) => pending_changes::KEPT,
                    (true, true) => pending_changes::TRASHED,
                    (true, false) => pending_changes::RETURNED,
                };
                (
                    Request::Change(stamp, Change::ResolveBrowser { offer, undo }),
                    done,
                )
            }
            Site(value) if browser => {
                s.site = value;
                return;
            }
            Exclude if browser && !s.site.trim().is_empty() => (
                Request::Change(stamp, Change::Exclude(s.site.trim().into())),
                "Sesame will skip this website.",
            ),
            Allow(i) if browser => {
                let Some(site) = data.excluded.get(i) else {
                    return;
                };
                (
                    Request::Change(stamp, Change::Allow(site.clone())),
                    "Sesame can offer to save this website again.",
                )
            }
            AliasDomain(value) if extras && s.provider == Some(Provider::Addy) => {
                s.alias_domain = value;
                return;
            }
            NameSite if extras && s.provider.is_some() => {
                s.name_site = !s.name_site;
                return;
            }
            Alias(provider) if extras => {
                let domain = if data.alias_domain.is_empty() && provider == Provider::Addy {
                    "anonaddy.me".into()
                } else {
                    data.alias_domain.clone()
                };
                let enabled = data.name_site;
                s.leave();
                s.alias_domain = domain;
                s.name_site = enabled;
                s.provider = Some(provider);
                return;
            }
            Token(token) if extras && s.provider.is_some() => {
                s.token = token;
                return;
            }
            SaveAlias if extras => {
                let Some(provider) = s.provider else { return };
                if s.token.is_empty() && data.provider != Some(provider) {
                    cx.focus("alias-token");
                    return;
                }
                if provider == Provider::Addy && s.alias_domain.trim().is_empty() {
                    cx.focus("alias-domain");
                    return;
                }
                (
                    Request::Change(
                        stamp,
                        Change::SaveAlias(
                            provider,
                            std::mem::take(&mut s.token),
                            s.alias_domain.clone(),
                            s.name_site,
                        ),
                    ),
                    "Sesame saved the alias settings in your vault.",
                )
            }
            RemoveAlias if extras && data.provider.is_some() => (
                Request::Change(stamp, Change::RemoveAlias),
                "Sesame removed the alias settings.",
            ),
            Forget
                if extras && (!data.terminals.is_empty() || !data.terminal_requests.is_empty()) =>
            {
                (
                    Request::Change(stamp, Change::ForgetTerminals),
                    "Sesame forgot all terminal permissions.",
                )
            }
            ClearDiagnostics if settings && self.workflows.settings_tab == SettingsTab::Data => {
                s.leave();
                s.clearing_diagnostics = true;
                return;
            }
            ConfirmDiagnostics
                if settings
                    && self.workflows.settings_tab == SettingsTab::Data
                    && s.clearing_diagnostics =>
            {
                (
                    Request::Change(stamp, Change::ClearDiagnostics),
                    "Sesame cleared the diagnostic log.",
                )
            }
            OpenReport
                if settings
                    && self.workflows.settings_tab == SettingsTab::Data
                    && s.report.is_none()
                    && !s.clearing_diagnostics =>
            {
                (
                    Request::PrepareReport(stamp, Arc::downgrade(&s.page_lifetime)),
                    "",
                )
            }
            OfferReport => {
                if let Some(report) = s.report.as_mut() {
                    report.offered = true;
                    cx.focus("report-send");
                }
                return;
            }
            SendReport => {
                let Some(report) = s.report.as_mut().filter(|report| report.sends()) else {
                    return;
                };
                report.sending = true;
                (Request::SendReport(stamp, report.held.id.clone()), "")
            }
            SaveReport => {
                let Some(report) = s.report.as_ref().filter(|report| report.receipt.is_none())
                else {
                    return;
                };
                (Request::SaveReport(stamp, report.held.id.clone()), "")
            }
            CopyReportCode => {
                let code = s
                    .report
                    .as_ref()
                    .and_then(|report| report.receipt.as_ref())
                    .map(|receipt| Secret::from(receipt.code.as_str()));
                if let Some(code) = code {
                    self.copy_for_a_while(&code, "Report code copied", cx);
                }
                return;
            }
            PickBackup if self.page == Some(Page::Backups) && s.backup.is_none() => (
                Request::Change(stamp, Change::PickBackup),
                "Verify the selected backup within two minutes.",
            ),
            ChooseBackup(i, restore) if self.page == Some(Page::Backups) => {
                let Some(file) = data.backups.as_ref().and_then(|files| files.get(i)) else {
                    return;
                };
                if restore && !data.verified.as_ref().is_some_and(|v| v.file == *file) {
                    return;
                }
                s.leave();
                s.backup = Some((i, restore));
                cx.focus("backup-secret");
                return;
            }
            BackupSecret(value) if s.backup.is_some() => {
                s.backup_secret = value;
                return;
            }
            AcceptRollback
                if self.page == Some(Page::Backups) && matches!(s.backup, Some((_, true))) =>
            {
                s.accept_rollback = !s.accept_rollback;
                return;
            }
            ConfirmBackup if self.page == Some(Page::Backups) => {
                let Some((i, restore)) = s.backup else { return };
                let Some(file) = data
                    .backups
                    .as_ref()
                    .and_then(|files| files.get(i))
                    .cloned()
                else {
                    return;
                };
                if s.backup_secret.is_empty() {
                    cx.focus("backup-secret");
                    return;
                }
                if restore {
                    let Some(v) = data.verified.as_ref().filter(|v| v.file == file) else {
                        return;
                    };
                    if v.revision < stamp.revision && !s.accept_rollback {
                        return;
                    }
                    if s.proof.is_empty() {
                        cx.focus("backup-proof");
                        return;
                    }
                    (
                        Request::Change(
                            stamp,
                            Change::RestoreBackup {
                                file,
                                proof: std::mem::take(&mut s.proof),
                                secret: std::mem::take(&mut s.backup_secret),
                                allow_older: s.accept_rollback,
                            },
                        ),
                        "",
                    )
                } else {
                    (
                        Request::Change(
                            stamp,
                            Change::VerifyBackup(file, std::mem::take(&mut s.backup_secret)),
                        ),
                        "The backup opened successfully.",
                    )
                }
            }
            Backup if self.page == Some(Page::Backups) => {
                (Request::Change(stamp, Change::Backup), "Backup saved.")
            }
            _ => return,
        };
        s.writing = matches!(
            &request,
            Request::Change(..)
                | Request::ImportFile(..)
                | Request::CheckServer(..)
                | Request::PrepareReport(..)
                | Request::SaveReport(..)
                | Request::SendReport(..)
        );
        s.serial = s.serial.wrapping_add(1);
        let kind = MutationKind::Service(s.serial, success);
        if self.store.submit_mutation(request, kind, cx).is_err() {
            self.store.connected.writing = false;
            self.store.connected.error =
                Some("Sesame is busy. Refresh the vault and try again.".into());
        }
    }

    pub(super) fn finish_service(
        &mut self,
        serial: u64,
        message: &'static str,
        result: Outcome,
        cx: &mut Context<Msg>,
    ) {
        let current = serial == self.store.connected.serial;
        match result {
            Ok(ResultData::BackupRestored { said, pin }) => {
                self.lock(cx);
                self.workflows.unlock_method = backend::UnlockMethod::Password;
                self.workflows.security_prefs.pin_offered = pin;
                self.unlock.note = Some(said.map_or("Backup restored.".into(), Into::into));
            }
            Ok(ResultData::Changed(updated, said)) => {
                match updated {
                    Ok(rows) => self.apply_snapshot(Arc::unwrap_or_clone(rows), cx),
                    Err(_) => {
                        self.store.connected.leave();
                        self.refresh_failed(cx);
                        self.store.connected.error =
                            Some("Sesame saved the change. Refresh the vault to see it.".into());
                        return;
                    }
                }
                if current && message == IMPORTED {
                    self.update(Msg::Navigate(Page::Vault), cx);
                    self.tell(said.unwrap_or_else(|| message.into()));
                } else if current {
                    self.store.connected.success = said
                        .map(Into::into)
                        .or((!message.is_empty()).then_some(message.into()));
                    if [
                        RESOLVED,
                        pending_changes::KEPT,
                        pending_changes::RETURNED,
                        pending_changes::TRASHED,
                    ]
                    .contains(&message)
                        && self.page != Some(Page::Settings)
                    {
                        self.tell(message);
                    }
                }
            }
            Ok(ResultData::Activity(page)) if current => {
                self.store.connected.activity = Some(page);
            }
            Ok(ResultData::Comparison(comparison)) if current => {
                self.store.connected.leave();
                self.store.connected.merge = Some(super::security::Merge::new(comparison));
                cx.focus("keep-login-0");
            }
            Ok(ResultData::ImportPlan(plan)) if current => {
                self.store.connected.import_plan = Some(plan);
                self.store.connected.writing = false;
                cx.focus("import-proof");
            }
            Ok(ResultData::Server(found)) if current => {
                self.store.connected.writing = false;
                self.store.connected.server_check = Some(found);
                cx.focus("sync-proof");
            }
            Ok(ResultData::Report(held)) if current => {
                self.store.connected.writing = false;
                self.store.connected.report = Some(super::report::Shown::new(held));
                cx.focus("report-text");
            }
            Ok(ResultData::ReportSaved(name)) if current => {
                self.store.connected.writing = false;
                self.store.connected.success =
                    Some(format!("Sesame saved the report as {name}.").into());
            }
            Ok(ResultData::ReportSent(receipt)) if current => {
                self.store.connected.writing = false;
                if let Some(report) = self.store.connected.report.as_mut() {
                    report.sending = false;
                    report.receipt = Some(receipt);
                    cx.focus("report-copy");
                }
            }
            Ok(ResultData::Preview(preview)) if current => {
                self.store.connected.preview = Some(preview);
            }
            Err(backend::Failure::RefreshRequired) => {
                self.store.connected.leave();
                self.refresh_vault(cx);
            }
            Err(failure)
                if current
                    && !matches!(failure, backend::Failure::Conflict)
                    && self.store.connected.keeps_open() =>
            {
                let s = &mut self.store.connected;
                s.writing = false;
                if let Some(report) = s.report.as_mut() {
                    report.sending = false;
                }
                s.error = match failure {
                    backend::Failure::Cancelled => None,
                    backend::Failure::Said(reason) => Some(reason.to_string().into()),
                    backend::Failure::InvalidFile => {
                        Some("Choose a new .json file outside this vault folder.".into())
                    }
                    _ => Some("Sesame couldn't do that. Try again.".into()),
                };
            }
            Err(backend::Failure::Cancelled) if current => self.store.connected.leave(),
            _ if current => {
                let exporting = self.store.connected.export.is_some();
                let adding = self.store.connected.sync_form == Some(backend::SyncAction::AddDevice);
                let scanning = self.page == Some(Page::Security)
                    && (self.store.connected.confirm_scan || self.store.connected.ask_scan);
                self.store.connected.leave();
                if scanning && matches!(result, Err(backend::Failure::Denied)) {
                    self.store.connected.confirm_scan = true;
                    cx.focus("scan-password");
                }
                if message == RESOLVED && self.page != Some(Page::Settings) {
                    self.open_sync_settings(cx);
                }
                if let Err(backend::Failure::Said(reason)) = &result {
                    self.store.connected.error = Some(reason.to_string().into());
                    if adding && reason.contains("older key exchange") {
                        self.store.connected.older_refused = true;
                        self.store.connected.sync_form = Some(backend::SyncAction::AddDevice);
                    }
                    return;
                }
                let message = match result {
                    Err(backend::Failure::Denied)
                        if self.page == Some(Page::Backups) && !exporting =>
                    {
                        "Check the backup password or recovery kit and your current master password."
                    }
                    Err(backend::Failure::Conflict)
                        if self.page == Some(Page::Backups) && !exporting =>
                    {
                        "Choose a backup of this vault and verify it again before restoring."
                    }
                    Err(backend::Failure::InvalidFile)
                        if self.page == Some(Page::Backups) && !exporting =>
                    {
                        "Choose an encrypted .sesame backup outside this vault folder."
                    }
                    Err(backend::Failure::InvalidFile) if exporting => {
                        "Choose a new file name outside your vault folder and keep the suggested extension."
                    }
                    Err(backend::Failure::InvalidFile) if self.page == Some(Page::Settings) => {
                        "Choose a matching export file outside the vault folder."
                    }
                    Err(backend::Failure::InvalidFile) => {
                        "Choose a regular file outside your vault folder, up to 5 MB."
                    }
                    Err(backend::Failure::Denied) => "Check your master password and try again.",
                    Err(backend::Failure::InvalidSite) => {
                        "Enter a valid website address, including https://."
                    }
                    Err(backend::Failure::Conflict) => {
                        "This item changed. Refresh the vault and try again."
                    }
                    Err(backend::Failure::Busy) => "Wait one minute between backups.",
                    _ => "Sesame couldn't complete this request. Check the details and try again.",
                };
                self.store.connected.error = Some(message.into());
            }
            _ => {}
        }
    }
}
