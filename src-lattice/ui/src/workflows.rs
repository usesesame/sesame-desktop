use super::*;
use crate::backend::{
    ActivityEntry, ActivityKind, AttachmentMeta, BackupRecord, CustomFieldMeta, FolderOp,
    HistoryVersion, ItemPayload, RecordKind, ReleaseKind, RetentionPolicy, SecretField, TotpEntry,
    UnlockMethod,
};
use crate::crypto_util::{
    ImportedLoginRow, PassphraseOptions, PasswordOptions, evaluate_strength, export_csv_rows,
    export_json_rows, generate_passphrase, generate_password, generate_recovery_kit, parse_import,
    totp_code,
};
use crate::toasts::Said;
use std::time::Duration;

pub const REVEAL_TIMEOUT: Duration = Duration::from_secs(30);
pub const MAX_PIN_ATTEMPTS: u8 = 5;
pub(crate) const MIN_PIN_DIGITS: usize = 4;
pub(crate) const MIN_SAVED_PIN_DIGITS: usize = 6;
pub(crate) const MAX_PIN_DIGITS: usize = 12;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SettingsTab {
    #[default]
    General,
    Security,
    Account,
    Sync,
    Browser,
    Extras,
    Data,
    About,
}

impl SettingsTab {
    pub const ALL: [SettingsTab; 8] = [
        Self::General,
        Self::Security,
        Self::Account,
        Self::Sync,
        Self::Browser,
        Self::Extras,
        Self::Data,
        Self::About,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::General => "settings-tab-general",
            Self::Security => "settings-tab-security",
            Self::Account => "settings-tab-account",
            Self::Sync => "settings-tab-sync",
            Self::Browser => "settings-tab-browser",
            Self::Extras => "settings-tab-extras",
            Self::Data => "settings-tab-data",
            Self::About => "settings-tab-about",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Security => "Lock and password",
            Self::Account => "Account",
            Self::Sync => "Sync",
            Self::Browser => "Browser",
            Self::Extras => "Aliases and terminal",
            Self::Data => "Data",
            Self::About => "About Sesame",
        }
    }

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|&t| t == self).unwrap_or(0)
    }

    pub fn next(self) -> Self {
        Self::ALL[(self.index() + 1) % Self::ALL.len()]
    }

    pub fn prev(self) -> Self {
        Self::ALL[(self.index() + Self::ALL.len() - 1) % Self::ALL.len()]
    }
}

#[derive(Clone, Copy)]
pub enum PinKey {
    Digit(u8),
    Erase,
}

impl std::fmt::Debug for PinKey {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("PinKey")
    }
}

#[derive(Clone, Debug)]
pub enum WorkflowMsg {
    ToggleFolderPanel,
    OpenTypedCreate(RecordKind),
    OpenTypedEdit(usize),
    TypedTitle(String),
    ItemField(crate::item_form::Edit),
    TypedPrimary(String),
    TypedSecondary(String),
    TypedExtra(String),
    TypedSecret(Secret),
    TypedProof(Secret),
    TypedToggleLocked,
    SaveTypedCreate,
    CancelTypedCreate,
    KeepTyping,

    RevealField(usize, SecretField),
    HideRevealed(u64),
    NoteText(u64, Secret),
    NotePassword(u64, Secret),
    SaveNote(u64),
    CopyField(usize, SecretField),
    PresenceProof(Secret),
    AutoType(usize),
    SubmitPresence,
    CancelPresence,
    ToggleNoteLock(usize),
    AddAttachment(usize, String, u64, String),
    RemoveAttachment(usize, String),

    FolderInput(String),
    CreateFolder,
    RenameFolder(String, String),
    DeleteFolder(String),
    KeepFolder,

    TotpSearch(String),
    TotpForm(bool),
    TotpIssuer(String),
    TotpAccount(String),
    TotpSecret(Secret),
    AddTotp,
    RemoveTotp(u64),
    CopyTotp(u64),
    TickTotp(u64),

    ToolsMode(Tool),
    ToolsCheck(Secret),
    ToolsPeek,
    ToolsSeparator(char),
    ToolsUse,
    ToolsSlide(usize),
    ToolsStep(usize),
    ToolsToggleLower,
    ToolsToggleUpper,
    ToolsToggleDigits,
    ToolsToggleSymbols,
    ToolsToggleAmbiguous,
    ToolsToggleCapitalize,
    ToolsToggleNumber,
    ToolsRegenerate,
    ToolsCopyGenerated,
    ToolsCopyRecent(usize),

    ActivityRetention(RetentionPolicy),
    ActivityClear,
    ActivityConfirm(bool),
    HistoryGroup(usize),
    TrashPreview(Option<usize>),

    HistoryPreview(usize),
    HistoryRestore(usize),

    TrashRestore(usize),
    TrashRequestPurge(usize),
    TrashConfirmPurge,
    TrashRequestEmpty,
    TrashConfirmEmpty,
    TrashCancelConfirm,

    BackupCreate,
    BackupFile,
    BackupVerify(String),
    BackupRequestRestore(String),
    BackupAcceptRollback,
    BackupConfirmRestore,
    BackupCancelRestore,

    SecurityStartScan,
    SecurityFinishScan(u64),
    SecurityCancelScan,
    SecurityMergeDuplicates(usize, usize),

    SelectSettingsTab(SettingsTab),
    PickSettings(PickerEvent),
    PickImport(PickerEvent),
    SetAutoLockMinutes(u32),
    SetClipboardSeconds(u32),
    ToggleWebsiteIcons,
    ClearWebsiteIconCache,
    ToggleScreenCapture,
    ToggleStrictPresence,

    ChangePassCurrent(Secret),
    ChangePassNext(Secret),
    ChangePassConfirm(Secret),
    SubmitChangePassword,

    AccessForm(Option<AccessForm>),
    DevicePassword(Secret),
    DevicePin(Secret),
    DeviceConfirmation(Secret),
    DeviceRecovery(Secret),
    SaveDevicePin,
    PinDraft(Secret),
    EnablePin,
    RemovePin,
    ExportRecoveryKit,
    ReplaceRecoveryKit,

    ImportInput(String),
    PreviewImport,
    CommitImport,
    CancelImport,
    ExportCsv,
    ExportJson,
    ExportDiagnostics,
    CopyExport(Exported),
    CloseExport(Exported),
    ClearDiagnostics,
    RequestDeleteVault,
    DeleteVaultProof(Secret),
    ConfirmDeleteVault,
    CancelDeleteVault,

    SelectUnlockMethod(UnlockMethod),
    UnlockPinInput(Secret),
    Peek,
    PinKey(PinKey),
    UnlockRecoveryInput(Secret),
    SubmitPinUnlock,
    SubmitRecoveryUnlock,
    SubmitWindowsHello,

    SetupCopyKit,
    SetupProof(Secret),
    SetupPassword(Secret),
    SetupConfirm(Secret),
    SetupSaveKit,
    SetupStart,
    SetupRestoreMode(bool),
    SetupRestore,
    SetupCreateVault,
    SetupInterruptRecovery,
    SetupResumeRecovery,
    SetupCompleteRecovery,

    Integration(crate::integrations::IntegrationMsg),
}

#[derive(Default)]
pub(super) struct RevealedSecret {
    pub(super) proof: Secret,
    pub(super) ask: bool,
    pub(super) dirty: bool,
    pub(super) error: Option<std::borrow::Cow<'static, str>>,
    expiry: u64,
    pub(super) serial: u64,
    pub(super) key: usize,
    pub(super) field: Option<SecretField>,
    pub(super) value: Secret,
    pub(super) timer: Option<latticeui::ui::TimerId>,
}

impl RevealedSecret {
    pub(super) fn arm(&mut self, cx: &mut Context<Msg>) -> bool {
        if let Some(old) = self.timer.take() {
            cx.cancel(old);
        }
        self.expiry = self.expiry.wrapping_add(1);
        let Ok(timer) = cx.after(
            REVEAL_TIMEOUT,
            Msg::Workflow(WorkflowMsg::HideRevealed(self.expiry)),
        ) else {
            self.clear(Some(cx));
            return false;
        };
        self.timer = Some(timer);
        true
    }
    pub(super) fn clear(&mut self, cx: Option<&mut Context<Msg>>) {
        if let Some(timer) = self.timer.take()
            && let Some(cx) = cx
        {
            cx.cancel(timer);
        }
        self.field = None;
        self.expiry = self.expiry.wrapping_add(1);
        self.proof.wipe();
        self.error = None;
        self.dirty = false;
        self.ask = false;
        self.value.wipe();
    }
}

#[derive(Default)]
pub(super) struct PresenceChallenge {
    pub(super) key: usize,
    pub(super) field: Option<SecretField>,
    pub(super) kind: Option<ReleaseKind>,
    pub(super) proof: Secret,
    pub(super) error: Option<std::borrow::Cow<'static, str>>,
}

impl PresenceChallenge {
    pub(super) fn clear(&mut self) {
        self.field = None;
        self.kind = None;
        self.proof.wipe();
        self.error = None;
    }

    pub(super) fn active(&self) -> bool {
        self.field.is_some()
    }
}

pub(super) struct TypedCreateForm {
    target: Option<String>,
    pub(super) saved_hidden: std::collections::BTreeSet<&'static str>,
    pub(super) inferred: bool,
    pub(super) split_expiry: bool,
    pub(super) asks_network: bool,
    pub(super) more: bool,
    pub(super) fields: backend::ItemDraft,
    stamp: Option<backend::Stamp>,
    pub(super) proof: Secret,
    pub(super) ask: bool,
    pub(super) dirty: bool,
    pub(super) discarding: bool,
    revision: u64,
    pub(super) editing: Option<usize>,
    pub(super) kind: RecordKind,
    pub(super) title: String,
    pub(super) primary: String,
    pub(super) secondary: String,
    pub(super) extra: String,
    saved_tags: String,
    pub(super) shown: std::collections::BTreeSet<crate::item_form::Hidden>,
    pub(super) secret: Secret,
    pub(super) locked: bool,
    pub(super) error: Option<std::borrow::Cow<'static, str>>,
}

impl TypedCreateForm {
    pub(super) fn new(kind: RecordKind) -> Self {
        let mut fields = backend::ItemDraft::default();
        if kind == RecordKind::CustomRecord {
            fields.custom.push(Default::default());
        }
        Self {
            fields,
            target: None,
            saved_hidden: Default::default(),
            inferred: true,
            split_expiry: false,
            asks_network: false,
            more: false,
            editing: None,
            revision: 0,
            stamp: None,
            proof: Secret::new(),
            ask: false,
            dirty: false,
            discarding: false,
            kind,
            title: String::new(),
            primary: String::new(),
            secondary: String::new(),
            extra: String::new(),
            saved_tags: String::new(),
            shown: Default::default(),
            secret: Secret::new(),
            locked: false,
            error: None,
        }
    }

    pub(super) fn for_edit(idx: usize, login: &Login) -> Self {
        let mut form = Self::new(login.kind);
        form.editing = Some(idx);
        form.revision = login.rev;
        form.title = login.title.clone();
        match &login.payload {
            ItemPayload::Login => {
                form.primary = login.site.clone();
                form.secondary = login.username.clone();
                form.extra = login.notes.clone();
            }
            ItemPayload::Identity {
                full_name,
                email,
                phone,
                ..
            } => {
                form.primary = full_name.clone();
                form.secondary = email.clone();
                form.extra = phone.clone();
            }
            ItemPayload::Card {
                holder,
                brand,
                expiry_month,
                ..
            } => {
                form.primary = holder.clone();
                form.secondary = brand.clone();
                form.extra = expiry_month.clone();
            }
            ItemPayload::Wifi { ssid, security, .. } => {
                form.primary = ssid.clone();
                form.secondary = security.clone();
                form.extra = login.notes.clone();
            }
            ItemPayload::SshKey {
                key_type,
                public_key,
                fingerprint,
                ..
            } => {
                form.primary = key_type.clone();
                form.secondary = public_key.clone();
                form.extra = fingerprint.clone();
            }
            ItemPayload::SoftwareLicense {
                product,
                registered_email,
                expiry,
                ..
            } => {
                form.primary = product.clone();
                form.secondary = registered_email.clone();
                form.extra = expiry.clone();
            }
            ItemPayload::CustomRecord { category, fields } => {
                form.primary = category.clone();
                if let Some(first) = fields.first() {
                    form.secondary = first.label.clone();
                    form.extra = first.value.clone();
                }
            }
            ItemPayload::SecureNote { locked, body } => {
                form.locked = *locked;
                form.extra = login.tags.join(", ");
                form.saved_tags.clone_from(&form.extra);
                if !*locked {
                    form.primary = body.clone();
                }
            }
            ItemPayload::Stored { id, fields, .. } => {
                form.target = Some(id.clone());
                form.load_stored(fields, &login.tags);
            }
            ItemPayload::Document {
                description,
                attachments,
            } => {
                form.primary = description.clone();
                if let Some(first) = attachments.first() {
                    form.secondary = first.file_name.clone();
                }
                form.extra = login.notes.clone();
            }
        }
        form
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Password,
    Passphrase,
    Strength,
}

impl Tool {
    pub(super) fn id(self) -> &'static str {
        match self {
            Self::Password => "tools-mode-password",
            Self::Passphrase => "tools-mode-passphrase",
            Self::Strength => "tools-mode-strength",
        }
    }
}

const RECENT_GENERATIONS: usize = 5;

pub(super) struct ToolsState {
    pub(super) mode: Tool,
    pub(super) checked: Secret,
    pub(super) peek: bool,
    pub(super) password_opts: PasswordOptions,
    pub(super) passphrase_opts: PassphraseOptions,
    pub(super) generated: Secret,
    pub(super) turn: u32,
    pub(super) sizing: bool,
    pub(super) slid: bool,
    pub(super) recent: std::collections::VecDeque<Secret>,
    pub(super) discarded: u64,
    pub(super) error: Option<&'static str>,
}

impl Default for ToolsState {
    fn default() -> Self {
        let password_opts = PasswordOptions::default();
        let generated = generate_password(password_opts).unwrap_or_default();
        Self {
            mode: Tool::Password,
            checked: Secret::new(),
            peek: false,
            password_opts,
            passphrase_opts: PassphraseOptions::default(),
            generated,
            turn: 0,
            sizing: false,
            slid: false,
            recent: Default::default(),
            discarded: 0,
            error: None,
        }
    }
}

impl ToolsState {
    fn resize(&mut self, size: usize) {
        if self.mode == Tool::Passphrase {
            self.passphrase_opts.words = size.clamp(4, crate::crypto_util::MAX_WORDS);
        } else {
            self.password_opts.length = size.clamp(8, 64);
        }
    }
}

pub(super) struct AuthenticatorState {
    pub(super) entries: Vec<TotpEntry>,
    pub(super) next_id: u64,
    pub(super) now_secs: u64,
    pub(super) totp_timer: Option<latticeui::ui::TimerId>,
    pub(super) adding: bool,
    pub(super) query: String,
    pub(super) issuer_input: String,
    pub(super) account_input: String,
    pub(super) secret_input: Secret,
    pub(super) error: Option<&'static str>,
}

#[cfg(test)]
thread_local! {
    pub(super) static HELD_CLOCK: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
}

pub(super) fn current_unix_secs() -> u64 {
    #[cfg(test)]
    if let Some(held) = HELD_CLOCK.get() {
        return held;
    }
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

impl AuthenticatorState {
    fn close_form(&mut self) {
        self.adding = false;
        self.issuer_input.clear();
        self.account_input.clear();
        self.secret_input.wipe();
        self.error = None;
    }
}

pub(super) fn totp_tick(cx: &mut Context<Msg>, next: u64) -> Option<latticeui::ui::TimerId> {
    cx.after(
        Duration::from_secs(1),
        Msg::Workflow(WorkflowMsg::TickTotp(next)),
    )
    .ok()
}

impl Default for AuthenticatorState {
    fn default() -> Self {
        let mut s1 = Secret::with_capacity(32);
        s1.push_str("JBSWY3DPEHPK3PXP");
        let mut s2 = Secret::with_capacity(32);
        s2.push_str("GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ");
        Self {
            entries: vec![
                TotpEntry {
                    id: 1,
                    issuer: "GitHub".into(),
                    account: "alex-example".into(),
                    secret_b32: s1,
                    period: 30,
                    digits: 6,
                },
                TotpEntry {
                    id: 2,
                    issuer: "Harbor Bank".into(),
                    account: "alex@home.test".into(),
                    secret_b32: s2,
                    period: 30,
                    digits: 6,
                },
            ],
            next_id: 3,
            now_secs: current_unix_secs(),
            totp_timer: None,
            adding: false,
            query: String::new(),
            issuer_input: String::new(),
            account_input: String::new(),
            secret_input: Secret::new(),
            error: None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum ScanStatus {
    #[default]
    Idle,
    Scanning(u64),
    Complete,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum SetupStage {
    #[default]
    NotNeeded,
    Welcome,
    CreatePassword,
    RecoveryKit,
    RecoveryInterrupted,
    Complete,
}

#[derive(Default)]
pub(super) struct SetupState {
    pub(super) restoring: bool,
    pub(super) kit_saved: bool,
    pub(super) stage: SetupStage,
    pub(super) password: Secret,
    pub(super) confirm: Secret,
    pub(super) recovery_kit: Secret,
    pub(super) error: Option<std::borrow::Cow<'static, str>>,
}

impl SetupState {
    pub(super) fn wipe_inputs(&mut self) {
        self.password.wipe();
        self.confirm.wipe();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccessForm {
    Password,
    Pin,
}

#[derive(Default)]
pub(super) struct DeviceFields {
    pub(super) password: Secret,
    pub(super) pin: Secret,
    pub(super) confirm: Secret,
    pub(super) recovery: Secret,
    pub(super) error: Option<std::borrow::Cow<'static, str>>,
    pub(super) notice: Option<&'static str>,
}

impl DeviceFields {
    fn wipe_typed(&mut self) {
        for typed in [
            &mut self.password,
            &mut self.pin,
            &mut self.confirm,
            &mut self.recovery,
        ] {
            typed.wipe();
        }
    }
}

pub(super) struct SecurityPrefs {
    pub(super) form: Option<AccessForm>,
    pub(super) device: DeviceFields,
    pub(super) auto_lock_minutes: u32,
    pub(super) clipboard_seconds: u32,
    pub(super) website_icons: bool,
    pub(super) icon_cache_count: usize,
    pub(super) screen_capture_allowed: bool,
    pub(super) strict_presence: bool,
    pub(super) pin_enabled: bool,
    pub(super) pin_offered: bool,
    pub(super) password_first: bool,
    pub(super) pin_in_doubt: bool,
    pub(super) stored_pin: Secret,
    pub(super) pin_attempts: u8,
    pub(super) windows_hello_available: bool,
    pub(super) recovery_kit: Secret,
    pub(super) recovery_exported: bool,
    pub(super) change_current: Secret,
    pub(super) change_next: Secret,
    pub(super) change_confirm: Secret,
    pub(super) pin_draft: Secret,
    pub(super) notice: Option<String>,
    pub(super) error: Option<&'static str>,
}

impl SecurityPrefs {
    pub(super) fn usual_unlock(&self) -> UnlockMethod {
        if self.pin_offered
            && !self.password_first
            && !self.pin_in_doubt
            && self.pin_attempts < MAX_PIN_ATTEMPTS
        {
            UnlockMethod::Pin
        } else {
            UnlockMethod::Password
        }
    }

    pub(super) fn set_pin_enabled(&mut self, enabled: bool) {
        self.pin_enabled = enabled;
        self.pin_offered = enabled;
        self.pin_in_doubt = false;
    }
}

impl Default for SecurityPrefs {
    fn default() -> Self {
        let kit = generate_recovery_kit().unwrap_or_default();
        Self {
            form: None,
            device: DeviceFields::default(),
            auto_lock_minutes: 5,
            clipboard_seconds: 30,
            website_icons: true,
            icon_cache_count: 14,
            screen_capture_allowed: false,
            strict_presence: false,
            pin_enabled: false,
            pin_offered: false,
            password_first: false,
            pin_in_doubt: false,
            stored_pin: Secret::new(),
            pin_attempts: 0,
            windows_hello_available: false,
            recovery_kit: kit,
            recovery_exported: false,
            change_current: Secret::new(),
            change_next: Secret::new(),
            change_confirm: Secret::new(),
            pin_draft: Secret::new(),
            notice: None,
            error: None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Exported {
    Json,
    Csv,
    Diagnostics,
}

#[derive(Default)]
pub(super) struct DataState {
    pub(super) import_input: String,
    pub(super) import_preview: Option<Vec<ImportedLoginRow>>,
    pub(super) import_error: Option<&'static str>,
    pub(super) last_export: Option<String>,
    pub(super) exported_csv: bool,
    pub(super) exported_count: usize,
    pub(super) export_shown: bool,
    pub(super) diagnostics_shown: bool,
    pub(super) diagnostics_count: usize,
    pub(super) diagnostics_export: Option<String>,
    pub(super) delete_confirm: bool,
    pub(super) delete_proof: Secret,
    pub(super) delete_error: Option<&'static str>,
    pub(super) vault_deleted: bool,
    pub(super) notice: Option<String>,
}

impl DataState {
    pub(super) fn shows(&self, which: Exported) -> bool {
        match which {
            Exported::Diagnostics => self.diagnostics_shown,
            _ => self.export_shown,
        }
    }

    pub(super) fn exported(&self, which: Exported) -> Option<&str> {
        match which {
            Exported::Diagnostics => self.diagnostics_export.as_deref(),
            _ => self
                .last_export
                .as_deref()
                .filter(|_| self.exported_csv == (which == Exported::Csv)),
        }
    }
}

pub(super) struct BackupSnapshot {
    pub(super) logins: Vec<Rc<Login>>,
    pub(super) passwords: std::collections::HashMap<usize, Secret>,
    pub(super) field_secrets: std::collections::HashMap<(usize, u8), Secret>,
    pub(super) checksum: u64,
}

fn compute_backup_checksum(
    logins: &[Rc<Login>],
    passwords: &std::collections::HashMap<usize, Secret>,
    secrets: &std::collections::HashMap<(usize, u8), Secret>,
) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    let mut mix = |bytes: &[u8]| {
        for &b in bytes {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(0x100000001b3);
        }
        hash ^= 0xff;
        hash = hash.wrapping_mul(0x100000001b3);
    };
    mix(&(logins.len() as u64).to_le_bytes());
    for login in logins {
        mix(&[u8::from(login.deleted), u8::from(login.favourite)]);
        mix(login.kind.id().as_bytes());
        mix(login.title.as_bytes());
        mix(login.username.as_bytes());
        mix(login.site.as_bytes());
        mix(login.notes.as_bytes());
        if let Some(folder) = &login.folder {
            mix(folder.label().as_bytes());
        }
        for tag in &login.tags {
            mix(tag.as_bytes());
        }
    }
    let mut pw_keys: Vec<usize> = passwords.keys().copied().collect();
    pw_keys.sort_unstable();
    for key in pw_keys {
        mix(&(key as u64).to_le_bytes());
        if let Some(sec) = passwords.get(&key) {
            mix(sec.expose().as_bytes());
        }
    }
    let mut keys: Vec<(usize, u8)> = secrets.keys().copied().collect();
    keys.sort_unstable();
    for key in keys {
        mix(&(key.0 as u64).to_le_bytes());
        mix(&[key.1]);
        if let Some(sec) = secrets.get(&key) {
            mix(sec.expose().as_bytes());
        }
    }
    hash
}

pub(super) struct Workflows {
    pub(super) folder_panel_open: bool,
    pub(super) typed_create: Option<TypedCreateForm>,
    pub(super) revealed: RevealedSecret,
    pub(super) presence: PresenceChallenge,
    pub(super) folder_input: String,
    pub(super) folder_notice: Option<String>,
    pub(super) folder_removing: Option<String>,
    pub(super) custom_folders: Vec<&'static str>,
    pub(super) auth: AuthenticatorState,
    pub(super) tools: ToolsState,
    pub(super) activity: Vec<ActivityEntry>,
    pub(super) next_activity_id: u64,
    pub(super) retention: RetentionPolicy,
    pub(super) history: Vec<HistoryVersion>,
    pub(super) clearing: bool,
    pub(super) history_group: Option<usize>,
    pub(super) trash_preview: Option<(usize, u64)>,
    pub(super) history_preview: Option<usize>,
    pub(super) history_notice: Option<String>,
    pub(super) trash_confirm_purge: Option<(usize, u64)>,
    pub(super) trash_confirm_empty: Option<Vec<(usize, u64)>>,
    pub(super) backups: Vec<BackupRecord>,
    pub(super) backup_snapshots: std::collections::HashMap<String, BackupSnapshot>,
    pub(super) backup_restore_id: Option<String>,
    pub(super) backup_rollback_accepted: bool,
    pub(super) backup_notice: Option<String>,
    pub(super) scan_status: ScanStatus,
    pub(super) scan_serial: u64,
    pub(super) scan_timer: Option<latticeui::ui::TimerId>,
    pub(super) security_notice: Option<String>,
    pub(super) settings_tab: SettingsTab,
    pub(super) settings_picker: Picker<SettingsTab>,
    pub(super) import_picker: Picker<usize>,
    pub(super) import_source: Option<usize>,
    pub(super) security_prefs: SecurityPrefs,
    pub(super) vault_key: vault_key::VaultKey,
    pub(super) data: DataState,
    pub(super) unlock_method: UnlockMethod,
    pub(super) unlock_pin: Secret,
    pub(super) pin_presses: usize,
    pub(super) unlock_recovery: Secret,
    pub(super) setup: SetupState,
    pub(super) release_armed: bool,
    pub(super) field_secrets: std::collections::HashMap<(usize, u8), Secret>,
}

impl Default for Workflows {
    fn default() -> Self {
        Self {
            folder_panel_open: false,
            typed_create: None,
            revealed: RevealedSecret::default(),
            presence: PresenceChallenge::default(),
            folder_input: String::new(),
            folder_notice: None,
            folder_removing: None,
            custom_folders: Vec::new(),
            auth: AuthenticatorState::default(),
            tools: ToolsState::default(),
            activity: vec![
                ActivityEntry {
                    id: 1,
                    kind: ActivityKind::VaultUnlocked,
                    target: "Local vault".into(),
                    outcome: "Succeeded".into(),
                    when: "Just now".into(),
                },
                ActivityEntry {
                    id: 2,
                    kind: ActivityKind::PasswordCopied,
                    target: "Figma".into(),
                    outcome: "Cleared after 30 s".into(),
                    when: "2 min ago".into(),
                },
            ],
            next_activity_id: 3,
            retention: RetentionPolicy::Days30,
            history: vec![HistoryVersion {
                record_index: 0,
                revision: 0,
                title: "Figma".into(),
                username: "alex-old@studio.test".into(),
                site: "figma.com".into(),
                notes: "Previous workspace account details.".into(),
                timestamp: "18 Dec, 14:20".into(),
            }],
            clearing: false,
            history_group: None,
            trash_preview: None,
            history_preview: None,
            history_notice: None,
            trash_confirm_purge: None,
            trash_confirm_empty: None,
            backups: Vec::new(),
            backup_snapshots: std::collections::HashMap::new(),
            backup_restore_id: None,
            backup_rollback_accepted: false,
            backup_notice: None,
            scan_status: ScanStatus::Idle,
            scan_serial: 0,
            scan_timer: None,
            security_notice: None,
            settings_tab: SettingsTab::General,
            settings_picker: Picker::new(
                "settings-picker",
                "Settings section",
                SettingsTab::ALL.map(|tab| Choice::new(tab, tab.label())),
            ),
            import_picker: Picker::new(
                "import-source",
                "Import format",
                backend::IMPORT_SOURCES
                    .iter()
                    .enumerate()
                    .map(|(index, (_, label))| Choice::new(index, *label)),
            ),
            import_source: None,
            security_prefs: SecurityPrefs::default(),
            vault_key: Default::default(),
            data: DataState {
                diagnostics_count: 7,
                ..DataState::default()
            },
            unlock_method: UnlockMethod::Password,
            unlock_pin: Secret::new(),
            pin_presses: 0,
            unlock_recovery: Secret::new(),
            setup: SetupState::default(),
            release_armed: false,
            field_secrets: std::collections::HashMap::new(),
        }
    }
}

impl Workflows {
    pub(super) fn attach_vault(&mut self) {
        self.security_prefs.website_icons = false;
        self.security_prefs.icon_cache_count = 0;
        self.security_prefs.recovery_kit.wipe();
        self.auth.entries.clear();
        self.activity.clear();
        self.history.clear();
    }

    pub(super) fn log_activity(&mut self, kind: ActivityKind, target: &str, outcome: &str) {
        if self.retention == RetentionPolicy::Off {
            return;
        }
        let id = self.next_activity_id;
        self.next_activity_id += 1;
        self.activity.insert(
            0,
            ActivityEntry {
                id,
                kind,
                target: vault_text(target),
                outcome: outcome.to_owned(),
                when: "Just now".into(),
            },
        );
        self.activity.truncate(200);
    }

    fn forget_access_drafts(&mut self) {
        self.security_prefs.change_current.wipe();
        self.security_prefs.change_next.wipe();
        self.security_prefs.change_confirm.wipe();
        self.security_prefs.pin_draft.wipe();
        self.security_prefs.device.wipe_typed();
    }

    pub(super) fn clear_settings_inputs(&mut self) {
        self.import_picker.dismiss();
        self.import_source = None;
        self.security_prefs.form = None;
        self.forget_access_drafts();
        self.vault_key.leave();
        self.security_prefs.error = None;
        self.data.delete_confirm = false;
        self.data.delete_proof.wipe();
        self.data.delete_error = None;
        self.data.last_export = None;
        self.data.export_shown = false;
        self.data.diagnostics_export = None;
        self.data.diagnostics_shown = false;
    }

    pub(super) fn leave_page(&mut self) {
        self.tools.checked.wipe();
        self.tools.peek = false;
        self.settings_picker.dismiss();
        self.auth.close_form();
        self.auth.query.clear();
        self.clearing = false;
        self.history_preview = None;
        self.history_group = None;
        self.history_notice = None;
        self.trash_preview = None;
        self.trash_confirm_purge = None;
        self.trash_confirm_empty = None;
        self.backup_restore_id = None;
        self.backup_rollback_accepted = false;
        self.backup_notice = None;
    }

    pub(super) fn remember_login(&mut self, record_index: usize, login: &Login, timestamp: &str) {
        self.history.insert(
            0,
            HistoryVersion {
                record_index,
                revision: login.rev,
                title: login.title.clone(),
                username: login.username.clone(),
                site: login.site.clone(),
                notes: login.notes.clone(),
                timestamp: timestamp.into(),
            },
        );
    }

    pub(super) fn wipe_secrets(&mut self, mut cx: Option<&mut Context<Msg>>) {
        self.revealed.clear(cx.as_deref_mut());
        if let Some(timer) = self.scan_timer.take()
            && let Some(cx) = cx.as_deref_mut()
        {
            cx.cancel(timer);
        }
        if let Some(timer) = self.auth.totp_timer.take()
            && let Some(cx) = cx
        {
            cx.cancel(timer);
        }
        self.presence.clear();
        self.vault_key = Default::default();
        self.release_armed = false;
        self.folder_panel_open = false;
        self.folder_removing = None;
        self.typed_create = None;
        self.leave_page();
        self.tools.generated.wipe();
        self.tools.recent.clear();
        self.tools.sizing = false;
        self.tools.error = None;
        self.clear_settings_inputs();
        self.security_prefs.device = Default::default();
        self.data.import_preview = None;
        self.data.import_input.clear();
        self.data.last_export = None;
        self.data.diagnostics_export = None;
        self.unlock_method = self.security_prefs.usual_unlock();
        self.unlock_pin.wipe();
        self.unlock_recovery.wipe();
        self.setup.wipe_inputs();
        if !matches!(
            self.setup.stage,
            SetupStage::RecoveryKit | SetupStage::RecoveryInterrupted
        ) {
            self.setup.recovery_kit.wipe();
        }
        self.scan_status = ScanStatus::Idle;
    }

    pub(super) fn retire_all(&mut self) {
        self.wipe_secrets(None);
        for (_, mut secret) in self.field_secrets.drain() {
            secret.wipe();
        }
        for mut entry in self.auth.entries.drain(..) {
            entry.secret_b32.wipe();
        }
        self.auth.issuer_input.clear();
        self.auth.account_input.clear();
        self.folder_input.clear();
        self.activity.clear();
        let creating = matches!(
            self.setup.stage,
            SetupStage::Welcome | SetupStage::CreatePassword
        );
        self.setup = SetupState::default();
        if creating {
            self.setup.stage = SetupStage::CreatePassword;
        }
        self.security_prefs.recovery_kit.wipe();
        self.security_prefs.stored_pin.wipe();
        self.security_prefs.pin_enabled = false;
        self.history.clear();
        self.backups.clear();
        for (_, mut snap) in self.backup_snapshots.drain() {
            for (_, mut secret) in snap.passwords.drain() {
                secret.wipe();
            }
            for (_, mut secret) in snap.field_secrets.drain() {
                secret.wipe();
            }
        }
    }

    pub(super) fn secret_field_key(field: SecretField) -> u8 {
        match field {
            SecretField::Username => 1,
            SecretField::Website => 2,
            SecretField::Password => 3,
            SecretField::CardNumber => 4,
            SecretField::CardCvv => 5,
            SecretField::WifiPassphrase => 6,
            SecretField::SshPrivateKey => 7,
            SecretField::SshPassphrase => 8,
            SecretField::LicenseKey => 9,
            SecretField::SecureNoteBody => 10,
            SecretField::BackupCodes => 11,
            SecretField::CustomField(idx) => 100u8.saturating_add((idx.min(100)) as u8),
            SecretField::Imported(_) => 12,
        }
    }
}

pub(super) struct SampleFindings {
    pub(super) weak: Vec<usize>,
    pub(super) reused: Vec<usize>,
    pub(super) missing: Vec<usize>,
    pub(super) duplicates: Vec<Vec<usize>>,
}

impl SampleFindings {
    pub(super) fn issues(&self, key: usize) -> Vec<&'static str> {
        [
            ("weak-password", self.weak.contains(&key)),
            ("reused-password", self.reused.contains(&key)),
            (
                "duplicate",
                self.duplicates.iter().any(|group| group.contains(&key)),
            ),
            ("url", self.missing.contains(&key)),
        ]
        .into_iter()
        .filter_map(|(kind, found)| found.then_some(kind))
        .collect()
    }
}

impl Desktop {
    pub fn setup(dark: bool) -> Self {
        let mut p = Self::from_logins(dark, Vec::new(), ["Personal", "Work"]);
        p.page = None;
        p.workflows.setup.stage = SetupStage::CreatePassword;
        p
    }

    pub fn is_setup_active(&self) -> bool {
        matches!(
            self.workflows.setup.stage,
            SetupStage::Welcome
                | SetupStage::CreatePassword
                | SetupStage::RecoveryKit
                | SetupStage::RecoveryInterrupted
        )
    }

    pub fn has_revealed_secret(&self) -> bool {
        self.workflows.revealed.field.is_some()
    }

    pub fn revealed_secret_for(&self, key: usize, field: SecretField) -> Option<&str> {
        (self.workflows.revealed.key == key && self.workflows.revealed.field == Some(field))
            .then(|| self.workflows.revealed.value.expose())
    }

    pub fn activity_entries(&self) -> &[ActivityEntry] {
        &self.workflows.activity
    }

    pub fn totp_count(&self) -> usize {
        self.workflows.auth.entries.len()
    }

    pub(super) fn backup_needs_confirmation(&self, backup: &backend::BackupRecord) -> bool {
        backup.older_than_current
            || self
                .workflows
                .backup_snapshots
                .get(&backup.id)
                .is_some_and(|snapshot| {
                    self.logins.len() != snapshot.logins.len()
                        || self
                            .logins
                            .iter()
                            .zip(&snapshot.logins)
                            .any(|(now, then)| !Rc::ptr_eq(now, then))
                        || self.passwords != snapshot.passwords
                        || self.workflows.field_secrets != snapshot.field_secrets
                })
    }

    pub fn backup_count(&self) -> usize {
        self.workflows.backups.len()
    }

    pub fn duplicate_login_groups(&self) -> Vec<Vec<usize>> {
        let mut groups: std::collections::BTreeMap<(String, String), Vec<usize>> =
            std::collections::BTreeMap::new();
        for (i, login) in self.logins.iter().enumerate() {
            if login.deleted || login.kind != RecordKind::Login || login.site.is_empty() {
                continue;
            }
            let key = (
                login.site.to_ascii_lowercase(),
                login.username_lower.clone(),
            );
            groups.entry(key).or_default().push(i);
        }
        groups
            .into_values()
            .filter(|members| members.len() > 1)
            .collect()
    }

    fn deleted_item(&self, index: usize) -> Option<(usize, u64)> {
        self.logins
            .get(index)
            .filter(|l| l.deleted && !l.title.is_empty())
            .map(|l| (index, l.rev))
    }

    fn deleted_items(&self) -> Vec<(usize, u64)> {
        (0..self.logins.len())
            .filter_map(|i| self.deleted_item(i))
            .collect()
    }

    fn purge_items(&mut self, targets: &[(usize, u64)]) {
        if self.store.backed_by_vault() || self.page != Some(Page::Trash) {
            return;
        }
        let logins = Rc::make_mut(&mut self.logins);
        let mut removed = std::collections::HashSet::new();
        for &(i, revision) in targets {
            logins[i] = Rc::new(Login {
                deleted: true,
                rev: revision.saturating_add(1),
                ..Default::default()
            });
            self.passwords.remove(&i);
            removed.insert(i);
        }
        self.workflows
            .history
            .retain(|version| !removed.contains(&version.record_index));
        self.workflows.field_secrets.retain(|(index, _), secret| {
            if removed.contains(index) {
                secret.wipe();
                false
            } else {
                true
            }
        });
        self.recompute_findings();
    }

    pub(super) fn handle_workflow(&mut self, msg: WorkflowMsg, cx: &mut Context<Msg>) {
        match msg {
            WorkflowMsg::ToggleFolderPanel => {
                if self.store.allows_folders() && self.bulk.is_none() && !self.list.pinned_list {
                    self.workflows.folder_panel_open = !self.workflows.folder_panel_open;
                    self.workflows.folder_removing = None;
                    self.workflows.folder_notice = None;
                    self.items.stop_filing();
                    cx.focus(if self.workflows.folder_panel_open {
                        "folder-name-input"
                    } else {
                        "filter"
                    });
                }
            }
            WorkflowMsg::OpenTypedCreate(kind) => {
                if self.bulk.is_some() {
                    return;
                }
                if kind == RecordKind::Login && !self.store.backed_by_vault() {
                    self.workflows.typed_create = None;
                    self.list.menu = None;
                    self.begin_edit(None);
                    return;
                }
                let mut form = TypedCreateForm::new(kind);
                if self.store.backed_by_vault() {
                    if kind == RecordKind::Login
                        || !self.store.can_create(kind)
                        || self.workflows.typed_create.is_some()
                        || self.store.mutation_blocked()
                        || self.page != Some(Page::Vault)
                    {
                        return;
                    }
                    form.stamp = self.store.connected.data.as_ref().map(|data| data.stamp);
                }
                self.list.menu = None;
                self.workflows.typed_create = Some(form);
            }
            WorkflowMsg::OpenTypedEdit(idx) => {
                if let Some(login) = self.logins.get(idx).filter(|l| !l.deleted)
                    && (!self.store.backed_by_vault()
                        || (self.page == Some(Page::Vault)
                            && self.bulk.is_none()
                            && !self.store.mutation_blocked()
                            && self.list.detail
                            && self.list.selected == Some(idx)
                            && (login.kind == RecordKind::SecureNote
                                || (matches!(login.payload, ItemPayload::Stored { .. })
                                    && self.store.can_add_items()))))
                {
                    let mut form = TypedCreateForm::for_edit(idx, login);
                    if form.target.is_some() {
                        let Some(data) = self
                            .store
                            .connected
                            .data
                            .as_ref()
                            .filter(|data| data.stamp.revision == login.rev)
                        else {
                            return;
                        };
                        form.stamp = Some(data.stamp);
                    }
                    self.workflows.typed_create = Some(form);
                }
            }
            WorkflowMsg::TypedTitle(_)
            | WorkflowMsg::TypedSecret(_)
            | WorkflowMsg::TypedProof(_)
            | WorkflowMsg::CancelTypedCreate
            | WorkflowMsg::SaveTypedCreate
                if self.store.saving_note_form() => {}
            WorkflowMsg::TypedTitle(v) => {
                if let Some(form) = &mut self.workflows.typed_create {
                    form.title = v;
                    form.dirty = true;
                    form.error = None;
                }
            }
            WorkflowMsg::ItemField(edit) => {
                if !self.store.saving_note_form()
                    && let Some(form) = self.workflows.typed_create.as_mut()
                    && form.stamp.is_some()
                {
                    form.dirty |= !matches!(
                        edit,
                        crate::item_form::Edit::Show(_) | crate::item_form::Edit::More
                    );
                    form.update_item(edit, cx);
                }
            }
            WorkflowMsg::TypedPrimary(v) => {
                if let Some(form) = &mut self.workflows.typed_create {
                    form.primary = v;
                    form.dirty = true;
                    form.error = None;
                }
            }
            WorkflowMsg::TypedSecondary(v) => {
                if let Some(form) = &mut self.workflows.typed_create {
                    form.secondary = v;
                    form.dirty = true;
                    form.error = None;
                }
            }
            WorkflowMsg::TypedExtra(v) => {
                if let Some(form) = &mut self.workflows.typed_create {
                    form.extra = v;
                    form.dirty = true;
                    form.error = None;
                }
            }
            WorkflowMsg::TypedProof(v) => {
                if let Some(form) = self
                    .workflows
                    .typed_create
                    .as_mut()
                    .filter(|form| form.stamp.is_some())
                {
                    form.proof = v;
                    form.error = None;
                }
            }
            WorkflowMsg::TypedSecret(v) => {
                if let Some(form) = &mut self.workflows.typed_create {
                    form.secret = v;
                    form.dirty = true;
                    form.error = None;
                }
            }
            WorkflowMsg::TypedToggleLocked => {
                if let Some(form) = &mut self.workflows.typed_create
                    && form.editing.is_none()
                {
                    form.locked = !form.locked;
                    form.dirty = true;
                }
            }
            WorkflowMsg::CancelTypedCreate => {
                if let Some(form) = self
                    .workflows
                    .typed_create
                    .as_mut()
                    .filter(|form| form.dirty && !form.discarding)
                {
                    form.discarding = true;
                    cx.focus("typed-keep");
                } else {
                    self.workflows.typed_create = None;
                }
            }
            WorkflowMsg::KeepTyping => {
                if let Some(form) = self.workflows.typed_create.as_mut() {
                    form.discarding = false;
                    cx.focus("typed-cancel");
                }
            }
            WorkflowMsg::SaveTypedCreate => {
                let Some(mut form) = self.workflows.typed_create.take() else {
                    return;
                };
                let title = form.title.trim().to_owned();
                if self.store.backed_by_vault() {
                    if let Some(stamp) = form.stamp {
                        let stale = match (form.editing, &form.target) {
                            (None, None) => false,
                            (Some(index), Some(target)) => self.list.selected != Some(index)
                                || !self.list.detail || self.logins.get(index).is_none_or(|row| {
                                    row.deleted || row.rev != form.revision || row.kind != form.kind ||
                                    !matches!(&row.payload, ItemPayload::Stored {id,..} if id == target)
                                }),
                            _ => true,
                        };
                        form.error = if stale
                            || !self.store.can_create(form.kind)
                            || self
                                .store
                                .connected
                                .data
                                .as_ref()
                                .is_none_or(|data| data.stamp != stamp)
                        {
                            Some("Your vault changed. Close this form and start again.".into())
                        } else if title.is_empty()
                            || title.chars().count() > 160
                            || title.chars().any(char::is_control)
                        {
                            Some("Enter a title with 1 to 160 characters on one line.".into())
                        } else if form.kind != RecordKind::SecureNote {
                            if let Err(message) = form.fields.validate(form.kind) {
                                Some(message.into())
                            } else if (form.ask || self.store.asks_password())
                                && form.proof.is_empty()
                            {
                                form.ask = true;
                                cx.focus("typed-proof");
                                Some("Enter your master password to save this item.".into())
                            } else {
                                form.ask |= !form.proof.is_empty();
                                let change = backend::Change::SaveItem {
                                    target: form.target.clone(),
                                    kind: form.kind,
                                    title,
                                    fields: form.fields.clone(),
                                    proof: std::mem::take(&mut form.proof),
                                };
                                self.store
                                    .submit_mutation(
                                        worker::Request::Change(stamp, change),
                                        store::MutationKind::SaveItem,
                                        cx,
                                    )
                                    .err()
                                    .map(|_| {
                                        "Sesame is busy. Try again after the vault refreshes."
                                            .into()
                                    })
                            }
                        } else if form.secret.expose().trim().is_empty()
                            || form.secret.expose().chars().count() > 20_000
                        {
                            Some("Enter a note with 1 to 20,000 characters.".into())
                        } else if (form.ask || self.store.asks_password()) && form.proof.is_empty()
                        {
                            form.ask = true;
                            cx.focus("typed-proof");
                            Some("Enter your master password to save this note.".into())
                        } else {
                            form.ask |= !form.proof.is_empty();
                            let change = backend::Change::CreateNote {
                                title,
                                body: form.secret.clone(),
                                locked: form.locked,
                                tags: form.extra.clone(),
                                proof: std::mem::take(&mut form.proof),
                            };
                            self.store
                                .submit_mutation(
                                    worker::Request::Change(stamp, change),
                                    store::MutationKind::SaveItem,
                                    cx,
                                )
                                .err()
                                .map(|_| {
                                    "Sesame is busy. Try again after the vault refreshes.".into()
                                })
                        };
                        self.workflows.typed_create = Some(form);
                        return;
                    }
                    let Some(key) = form.editing.filter(|_| form.kind == RecordKind::SecureNote)
                    else {
                        return;
                    };
                    let tags = (form.extra != form.saved_tags).then(|| {
                        backend::Fields::<String> {
                            tags: form.extra.clone(),
                            ..Default::default()
                        }
                        .tags()
                    });
                    form.error = if title.is_empty()
                        || title.chars().any(char::is_control)
                        || title.chars().count() > 160
                    {
                        Some("Enter a title with 1 to 160 characters on one line.".into())
                    } else if tags.iter().flatten().any(|tag| tag.chars().count() > 100) {
                        Some("Keep each tag under 101 characters.".into())
                    } else if self
                        .store
                        .rename_note(key, form.revision, backend::NoteDetails { title, tags }, cx)
                        .is_err()
                    {
                        Some("Sesame is busy. Try again after the vault refreshes.".into())
                    } else {
                        None
                    };
                    self.workflows.typed_create = Some(form);
                    return;
                }
                if title.is_empty() {
                    form.error = Some("Enter a name for this item.".into());
                    self.workflows.typed_create = Some(form);
                    return;
                }
                if form.kind == RecordKind::SecureNote
                    && form.locked
                    && form.editing.is_none()
                    && form.secret.is_empty()
                {
                    form.error = Some("Enter text for the locked note.".into());
                    self.workflows.typed_create = Some(form);
                    return;
                }
                let editing = form.editing.filter(|&i| i < self.logins.len());
                let idx = editing.unwrap_or(self.logins.len());
                let has_new_secret = !form.secret.is_empty();
                let had_secret = |field: SecretField| {
                    editing.is_some()
                        && self
                            .workflows
                            .field_secrets
                            .contains_key(&(idx, Workflows::secret_field_key(field)))
                };
                let (payload, secret_field) = match form.kind {
                    RecordKind::Login => (ItemPayload::Login, SecretField::Password),
                    RecordKind::Identity => {
                        let (address, company) = editing
                            .and_then(|i| match &self.logins[i].payload {
                                ItemPayload::Identity {
                                    address, company, ..
                                } => Some((address.clone(), company.clone())),
                                _ => None,
                            })
                            .unwrap_or_default();
                        (
                            ItemPayload::Identity {
                                full_name: form.primary.trim().to_owned(),
                                email: form.secondary.trim().to_owned(),
                                phone: form.extra.trim().to_owned(),
                                address,
                                company,
                            },
                            SecretField::Password,
                        )
                    }
                    RecordKind::Card => {
                        let digits: String = form
                            .secret
                            .expose()
                            .chars()
                            .filter(|c| c.is_ascii_digit())
                            .collect();
                        let (existing_last4, existing_year) = editing
                            .and_then(|i| match &self.logins[i].payload {
                                ItemPayload::Card {
                                    last4, expiry_year, ..
                                } => Some((last4.clone(), expiry_year.clone())),
                                _ => None,
                            })
                            .unwrap_or_default();
                        let last4 = if digits.is_empty() {
                            existing_last4
                        } else {
                            digits
                                .chars()
                                .rev()
                                .take(4)
                                .collect::<String>()
                                .chars()
                                .rev()
                                .collect()
                        };
                        (
                            ItemPayload::Card {
                                holder: form.primary.trim().to_owned(),
                                brand: if form.secondary.trim().is_empty() {
                                    "Card".into()
                                } else {
                                    form.secondary.trim().to_owned()
                                },
                                last4,
                                expiry_month: form.extra.trim().to_owned(),
                                expiry_year: existing_year,
                                has_number: has_new_secret || had_secret(SecretField::CardNumber),
                                has_cvv: had_secret(SecretField::CardCvv),
                            },
                            SecretField::CardNumber,
                        )
                    }
                    RecordKind::Wifi => (
                        ItemPayload::Wifi {
                            ssid: form.primary.trim().to_owned(),
                            security: if form.secondary.trim().is_empty() {
                                "WPA3".into()
                            } else {
                                form.secondary.trim().to_owned()
                            },
                            has_passphrase: has_new_secret
                                || had_secret(SecretField::WifiPassphrase),
                        },
                        SecretField::WifiPassphrase,
                    ),
                    RecordKind::SshKey => (
                        ItemPayload::SshKey {
                            key_type: if form.primary.trim().is_empty() {
                                "Ed25519".into()
                            } else {
                                form.primary.trim().to_owned()
                            },
                            public_key: form.secondary.trim().to_owned(),
                            fingerprint: form.extra.trim().to_owned(),
                            has_private_key: has_new_secret
                                || had_secret(SecretField::SshPrivateKey),
                            has_passphrase: had_secret(SecretField::SshPassphrase),
                        },
                        SecretField::SshPrivateKey,
                    ),
                    RecordKind::SoftwareLicense => (
                        ItemPayload::SoftwareLicense {
                            product: form.primary.trim().to_owned(),
                            registered_email: form.secondary.trim().to_owned(),
                            expiry: form.extra.trim().to_owned(),
                            has_license_key: has_new_secret || had_secret(SecretField::LicenseKey),
                        },
                        SecretField::LicenseKey,
                    ),
                    RecordKind::CustomRecord => {
                        let extra_fields: Vec<CustomFieldMeta> = editing
                            .and_then(|i| match &self.logins[i].payload {
                                ItemPayload::CustomRecord { fields, .. } if fields.len() > 1 => {
                                    Some(fields[1..].to_vec())
                                }
                                _ => None,
                            })
                            .unwrap_or_default();
                        let mut fields = if form.secondary.trim().is_empty() {
                            Vec::new()
                        } else {
                            vec![CustomFieldMeta {
                                label: form.secondary.trim().to_owned(),
                                value: form.extra.trim().to_owned(),
                                sensitive: has_new_secret
                                    || had_secret(SecretField::CustomField(0)),
                            }]
                        };
                        fields.extend(extra_fields);
                        (
                            ItemPayload::CustomRecord {
                                category: if form.primary.trim().is_empty() {
                                    "General".into()
                                } else {
                                    form.primary.trim().to_owned()
                                },
                                fields,
                            },
                            SecretField::CustomField(0),
                        )
                    }
                    RecordKind::SecureNote => {
                        let locked = editing
                            .and_then(|i| match &self.logins[i].payload {
                                ItemPayload::SecureNote { locked, .. } => Some(*locked),
                                _ => None,
                            })
                            .unwrap_or(form.locked);
                        (
                            ItemPayload::SecureNote {
                                locked,
                                body: if locked {
                                    String::new()
                                } else {
                                    form.primary.trim().to_owned()
                                },
                            },
                            SecretField::SecureNoteBody,
                        )
                    }
                    RecordKind::Document => {
                        let existing_attachments =
                            editing.and_then(|i| match &self.logins[i].payload {
                                ItemPayload::Document { attachments, .. } => {
                                    Some(attachments.clone())
                                }
                                _ => None,
                            });
                        let attachments = if let Some(list) = existing_attachments {
                            list
                        } else if form.secondary.trim().is_empty() {
                            Vec::new()
                        } else {
                            vec![AttachmentMeta {
                                id: format!("att-{idx}-1"),
                                file_name: form.secondary.trim().to_owned(),
                                size_bytes: 2048,
                                mime: "application/octet-stream".into(),
                            }]
                        };
                        (
                            ItemPayload::Document {
                                description: form.primary.trim().to_owned(),
                                attachments,
                            },
                            SecretField::Password,
                        )
                    }
                };
                if has_new_secret {
                    self.workflows.field_secrets.insert(
                        (idx, Workflows::secret_field_key(secret_field)),
                        form.secret,
                    );
                }
                let initials: String = title
                    .split_whitespace()
                    .take(2)
                    .filter_map(|w| w.chars().next())
                    .collect::<String>()
                    .to_uppercase();
                let subtitle = match &payload {
                    ItemPayload::Identity { email, .. } => email.clone(),
                    ItemPayload::Card { brand, last4, .. } => format!("{brand} •••• {last4}"),
                    ItemPayload::Wifi { ssid, .. } => ssid.clone(),
                    ItemPayload::SshKey { key_type, .. } => key_type.clone(),
                    ItemPayload::SoftwareLicense { product, .. } => product.clone(),
                    ItemPayload::CustomRecord { category, .. } => category.clone(),
                    ItemPayload::SecureNote { locked, .. } => {
                        if *locked {
                            "Locked note".into()
                        } else {
                            "Secure note".into()
                        }
                    }
                    ItemPayload::Document { attachments, .. } => {
                        format!("{} attachments", attachments.len())
                    }
                    ItemPayload::Stored { .. } => return,
                    ItemPayload::Login => form.secondary.trim().to_owned(),
                };
                let edited_notes = matches!(
                    form.kind,
                    RecordKind::Login | RecordKind::Wifi | RecordKind::Document
                )
                .then(|| form.extra.trim().to_owned());
                if let Some(edit_idx) = editing {
                    let slot = &mut Rc::make_mut(&mut self.logins)[edit_idx];
                    let login = Rc::make_mut(slot);
                    login.payload = payload;
                    login.title_lower = title.to_lowercase();
                    login.title = title;
                    login.username_lower = subtitle.to_lowercase();
                    login.username = subtitle;
                    if let Some(notes) = edited_notes {
                        login.notes = notes;
                    }
                    login.initials = if initials.is_empty() {
                        "?".into()
                    } else {
                        initials
                    };
                    login.rev += 1;
                } else {
                    let login = Login {
                        kind: form.kind,
                        payload,
                        title_lower: title.to_lowercase(),
                        title,
                        username_lower: subtitle.to_lowercase(),
                        username: subtitle,
                        notes: edited_notes.unwrap_or_default(),
                        initials: if initials.is_empty() {
                            "?".into()
                        } else {
                            initials
                        },
                        has_password: form.kind == RecordKind::Login && has_new_secret,
                        ..Default::default()
                    };
                    Rc::make_mut(&mut self.logins).push(Rc::new(login));
                }
                self.list.open(idx);
                self.recompute_findings();
                self.refresh_shown();
                self.tell_item(idx, if editing.is_some() { "saved" } else { "added" });
            }
            WorkflowMsg::RevealField(i, field) => {
                if self.page != Some(Page::Vault)
                    || !self.list.detail
                    || self.list.selected != Some(i)
                {
                    return;
                }
                if self.workflows.revealed.key == i && self.workflows.revealed.field == Some(field)
                {
                    self.workflows.revealed.clear(Some(cx));
                    return;
                }
                if self.store.backed_by_vault() {
                    if !self.store.allows_secret_release() {
                        return;
                    }
                    self.request_attached_release(i, field, ReleaseKind::Reveal, None, cx);
                    return;
                }
                if self.workflows.security_prefs.strict_presence && field.is_sensitive() {
                    self.workflows.presence.key = i;
                    self.workflows.presence.field = Some(field);
                    self.workflows.presence.kind = Some(ReleaseKind::Reveal);
                    self.workflows.presence.proof.wipe();
                    self.workflows.presence.error = None;
                    cx.focus("presence-proof");
                    return;
                }
                if let Some(secret) = self.local_secret_for(i, field) {
                    self.install_revealed(i, field, secret, cx);
                }
            }
            WorkflowMsg::NoteText(serial, _)
            | WorkflowMsg::NotePassword(serial, _)
            | WorkflowMsg::SaveNote(serial) => {
                let shown = &mut self.workflows.revealed;
                let key = shown.key;
                if !self.store.backed_by_vault()
                    || self.store.saving_text()
                    || shown.serial != serial
                    || shown.field != Some(SecretField::SecureNoteBody)
                    || self.page != Some(Page::Vault)
                    || !self.list.detail
                    || self.list.selected != Some(key)
                {
                    return;
                }
                let Some(login) = self
                    .logins
                    .get(key)
                    .filter(|login| login.kind == RecordKind::SecureNote && !login.deleted)
                else {
                    return;
                };
                if !shown.arm(cx) {
                    return;
                }
                shown.error = None;
                match msg {
                    WorkflowMsg::NoteText(_, text) => {
                        shown.value = text;
                        shown.dirty = true;
                    }
                    WorkflowMsg::NotePassword(_, proof) => shown.proof = proof,
                    _ => {
                        if !shown.dirty {
                            return;
                        }
                        if shown.value.expose().chars().count() > 20_000 {
                            shown.error = Some("Use 20,000 characters or fewer.".into());
                            return;
                        }
                        if (shown.ask || self.store.asks_password()) && shown.proof.is_empty() {
                            shown.ask = true;
                            shown.error =
                                Some("Enter your master password to save this note.".into());
                            cx.focus("note-password");
                            return;
                        }
                        shown.ask |= !shown.proof.is_empty();
                        let proof = std::mem::take(&mut shown.proof);
                        if self
                            .store
                            .submit_mutation(
                                worker::Request::ReplaceNote(
                                    key,
                                    login.rev,
                                    shown.value.clone(),
                                    proof,
                                ),
                                store::MutationKind::NoteText(serial),
                                cx,
                            )
                            .is_err()
                        {
                            shown.error = Some("The vault is busy. Try again.".into());
                        }
                    }
                }
            }
            WorkflowMsg::HideRevealed(expiry) => {
                let shown = &self.workflows.revealed;
                if shown.expiry == expiry && !shown.dirty {
                    self.retire_release(cx);
                }
            }
            WorkflowMsg::CopyField(i, field) => {
                if self.page != Some(Page::Vault)
                    || !self.list.detail
                    || self.list.selected != Some(i)
                {
                    return;
                }
                if self.store.backed_by_vault() {
                    if !self.store.allows_secret_release() {
                        return;
                    }
                    self.request_attached_release(i, field, ReleaseKind::Copy, None, cx);
                    return;
                }
                if self.workflows.security_prefs.strict_presence && field.is_sensitive() {
                    self.workflows.presence.key = i;
                    self.workflows.presence.field = Some(field);
                    self.workflows.presence.kind = Some(ReleaseKind::Copy);
                    self.workflows.presence.proof.wipe();
                    self.workflows.presence.error = None;
                    cx.focus("presence-proof");
                    return;
                }
                if let Some(secret) = self.local_secret_for(i, field) {
                    self.deliver_clipboard_release(i, field, secret, cx);
                }
            }
            WorkflowMsg::PresenceProof(proof) => {
                self.workflows.presence.proof = proof;
                self.workflows.presence.error = None;
            }
            WorkflowMsg::CancelPresence => {
                self.retire_release(cx);
            }
            WorkflowMsg::AutoType(key) => {
                if !cfg!(windows)
                    || !self.approval.focused
                    || !self.store.backed_by_vault()
                    || !self.store.allows_secret_release()
                    || self.store.mutation_blocked()
                    || self.page != Some(Page::Vault)
                    || !self.list.detail
                    || self.list.selected != Some(key)
                    || self.logins.get(key).is_none_or(|item| {
                        item.deleted || item.kind != RecordKind::Login || !item.has_password
                    })
                {
                    return;
                }
                self.retire_release(cx);
                let prompt = &mut self.workflows.presence;
                prompt.key = key;
                prompt.field = Some(SecretField::Password);
                prompt.kind = Some(ReleaseKind::AutoType);
                cx.focus("presence-proof");
            }
            WorkflowMsg::SubmitPresence => {
                if self.workflows.presence.proof.is_empty() {
                    self.workflows.presence.error =
                        Some("Enter your master password to continue.".into());
                    return;
                }
                let Some(field) = self.workflows.presence.field else {
                    return;
                };
                let Some(kind) = self.workflows.presence.kind else {
                    return;
                };
                let key = self.workflows.presence.key;
                if kind == ReleaseKind::AutoType {
                    if !cfg!(windows)
                        || !self.approval.focused
                        || self.store.typing.is_some()
                        || self.store.mutation_blocked()
                        || self.list.selected != Some(key)
                        || !self.list.detail
                        || self.page != Some(Page::Vault)
                    {
                        return;
                    }
                    let ticket = self.store.ticket();
                    let delay = Duration::from_secs(4);
                    let due = std::time::Instant::now() + delay;
                    if cx
                        .after(Duration::from_secs(1), Msg::TypeAfter(ticket))
                        .is_ok()
                    {
                        self.store.typing = Some((ticket, key, due, Arc::new(())));
                        cx.focus("presence-cancel");
                    } else {
                        self.retire_release(cx)
                    }
                    return;
                }
                let proof = std::mem::take(&mut self.workflows.presence.proof);
                self.workflows.presence.clear();
                if self.store.backed_by_vault() {
                    self.request_attached_release(key, field, kind, Some(proof), cx);
                } else if let Some(secret) = self.local_secret_for(key, field) {
                    match kind {
                        ReleaseKind::Reveal => self.install_revealed(key, field, secret, cx),
                        ReleaseKind::Copy => self.deliver_clipboard_release(key, field, secret, cx),
                        ReleaseKind::AutoType => {}
                    }
                }
            }
            WorkflowMsg::ToggleNoteLock(i) => {
                if self.store.backed_by_vault() {
                    return;
                }
                let already_revealed = self
                    .revealed_secret_for(i, SecretField::SecureNoteBody)
                    .is_some();
                if let Some(slot) = Rc::make_mut(&mut self.logins).get_mut(i) {
                    let login = Rc::make_mut(slot);
                    if let ItemPayload::SecureNote { locked, body } = &mut login.payload {
                        if *locked {
                            if !already_revealed {
                                self.store.notice =
                                    Some("Reveal the locked note before removing its lock.");
                                return;
                            }
                            *locked = false;
                            if let Some(mut secret) = self.workflows.field_secrets.remove(&(
                                i,
                                Workflows::secret_field_key(SecretField::SecureNoteBody),
                            )) {
                                *body = secret.expose().to_owned();
                                secret.wipe();
                            }
                            self.workflows.revealed.clear(Some(cx));
                        } else {
                            let mut s = Secret::with_capacity(body.len());
                            s.push_str(body);
                            body.clear();
                            *locked = true;
                            self.workflows.field_secrets.insert(
                                (i, Workflows::secret_field_key(SecretField::SecureNoteBody)),
                                s,
                            );
                            self.workflows.revealed.clear(Some(cx));
                        }
                        login.rev += 1;
                    }
                }
            }
            WorkflowMsg::AddAttachment(i, file_name, size_bytes, mime) => {
                let name = file_name.trim();
                if name.is_empty() || name.contains(['/', '\\']) || name.contains("..") {
                    return;
                }
                if let Some(slot) = Rc::make_mut(&mut self.logins).get_mut(i) {
                    let login = Rc::make_mut(slot);
                    if let ItemPayload::Document { attachments, .. } = &mut login.payload {
                        let mut next = attachments.len() + 1;
                        while attachments
                            .iter()
                            .any(|a| a.id == format!("att-{i}-{next}"))
                        {
                            next += 1;
                        }
                        let id = format!("att-{i}-{next}");
                        attachments.push(AttachmentMeta {
                            id,
                            file_name: name.to_owned(),
                            size_bytes,
                            mime,
                        });
                        login.rev += 1;
                    }
                }
            }
            WorkflowMsg::RemoveAttachment(i, attachment_id) => {
                if let Some(slot) = Rc::make_mut(&mut self.logins).get_mut(i) {
                    let login = Rc::make_mut(slot);
                    if let ItemPayload::Document { attachments, .. } = &mut login.payload {
                        attachments.retain(|a| a.id != attachment_id);
                        login.rev += 1;
                    }
                }
            }
            WorkflowMsg::FolderInput(name) => {
                self.workflows.folder_input = name;
                self.workflows.folder_notice = None;
            }
            WorkflowMsg::CreateFolder => {
                let name = self.workflows.folder_input.trim().to_owned();
                if !backend::Folder::valid_name(&name) {
                    self.workflows.folder_notice = Some("Choose a different folder name.".into());
                    return;
                }
                self.workflows.folder_input.clear();
                if self.store.backed_by_vault() {
                    if self.store.allows_folders() {
                        self.items.naming = Some(name.clone());
                        let said = Said::about(&vault_text(&name), "folder created");
                        if self.store.submit_folder(FolderOp::Create(name), cx).is_ok() {
                            self.toasts.promise(said);
                        }
                    }
                } else if self
                    .destinations()
                    .iter()
                    .any(|folder| folder.eq_ignore_ascii_case(&name))
                {
                    self.workflows.folder_notice =
                        Some("You already have a folder with that name.".into());
                } else {
                    self.toasts
                        .tell(Said::about(&vault_text(&name), "folder created"));
                    self.workflows.custom_folders.push(name.leak());
                    self.workflows.folder_panel_open = false;
                    cx.focus("filter");
                }
            }
            WorkflowMsg::RenameFolder(id, next_name) => {
                let name = next_name.trim().to_owned();
                if !backend::Folder::valid_name(&name) {
                    self.workflows.folder_notice = Some("Choose a different folder name.".into());
                    return;
                }
                self.workflows.folder_input.clear();
                if self.store.backed_by_vault() && self.store.allows_folders() {
                    let said = Said::new(format!("Folder renamed to {}", vault_text(&name)));
                    if self
                        .store
                        .submit_folder(FolderOp::Rename { id, name }, cx)
                        .is_ok()
                    {
                        self.toasts.promise(said);
                    }
                }
            }
            WorkflowMsg::DeleteFolder(id)
                if self.workflows.folder_removing.as_ref() != Some(&id) =>
            {
                self.workflows.folder_removing = Some(id);
                self.workflows.folder_notice = None;
                cx.focus("keep-folder");
            }
            WorkflowMsg::KeepFolder => {
                self.workflows.folder_removing = None;
                cx.focus("delete-folder");
            }
            WorkflowMsg::DeleteFolder(id) => {
                self.workflows.folder_removing = None;
                if self.store.backed_by_vault()
                    && self.store.allows_folders()
                    && self.store.submit_folder(FolderOp::Delete(id), cx).is_ok()
                {
                    self.toasts.promise(Said::new("Folder deleted"));
                }
            }
            WorkflowMsg::TotpSearch(value) => self.workflows.auth.query = value,
            WorkflowMsg::TotpForm(show) => {
                self.workflows.auth.close_form();
                self.workflows.auth.adding = show;
                cx.focus(if show {
                    "totp-issuer"
                } else {
                    "totp-show-form"
                });
            }
            WorkflowMsg::TotpIssuer(_)
            | WorkflowMsg::TotpAccount(_)
            | WorkflowMsg::TotpSecret(_)
            | WorkflowMsg::AddTotp
                if !self.workflows.auth.adding => {}
            WorkflowMsg::TotpIssuer(v) => {
                self.workflows.auth.issuer_input = v;
                self.workflows.auth.error = None;
            }
            WorkflowMsg::TotpAccount(v) => {
                self.workflows.auth.account_input = v;
                self.workflows.auth.error = None;
            }
            WorkflowMsg::TotpSecret(v) => {
                self.workflows.auth.secret_input = v;
                self.workflows.auth.error = None;
            }
            WorkflowMsg::AddTotp => {
                let issuer = self.workflows.auth.issuer_input.trim().to_owned();
                let account = self.workflows.auth.account_input.trim().to_owned();
                if issuer.is_empty() {
                    self.workflows.auth.error = Some("Enter an issuer name.");
                    return;
                }
                if let Err(err) = totp_code(
                    self.workflows.auth.secret_input.expose(),
                    self.workflows.auth.now_secs,
                    30,
                    6,
                ) {
                    self.workflows.auth.error = Some(err);
                    return;
                }
                let secret_b32 = std::mem::take(&mut self.workflows.auth.secret_input);
                let id = self.workflows.auth.next_id;
                self.workflows.auth.next_id += 1;
                self.workflows.auth.entries.push(TotpEntry {
                    id,
                    issuer,
                    account,
                    secret_b32,
                    period: 30,
                    digits: 6,
                });
                self.workflows.auth.query.clear();
                self.workflows.auth.close_form();
                cx.focus("totp-show-form");
            }
            WorkflowMsg::RemoveTotp(id) => {
                self.workflows.auth.entries.retain(|e| e.id != id);
            }
            WorkflowMsg::CopyTotp(id) => {
                if !self.store.allows_secret_release() {
                    return;
                }
                let Some(entry) = self.workflows.auth.entries.iter().find(|e| e.id == id) else {
                    return;
                };
                if let Ok((code, _)) = totp_code(
                    entry.secret_b32.expose(),
                    self.workflows.auth.now_secs,
                    entry.period,
                    entry.digits,
                ) {
                    let mut secret = Secret::with_capacity(code.len());
                    secret.push_str(&code);
                    let issuer = entry.issuer.clone();
                    let clear_after = Duration::from_secs(u64::from(
                        self.workflows.security_prefs.clipboard_seconds,
                    ));
                    self.workflows.release_armed = true;
                    cx.copy_secret(&secret, Some(clear_after));
                    self.copy.begin_totp(issuer, id.to_string());
                    self.copy.clears_after(clear_after.as_secs());
                }
            }
            WorkflowMsg::TickTotp(unix_secs) => {
                self.workflows.auth.totp_timer = None;
                self.workflows.auth.now_secs = unix_secs;
                if self.wants_codes() {
                    self.sync_totp_timer(cx);
                }
            }
            WorkflowMsg::ToolsMode(mode) => {
                if self.workflows.tools.mode != mode {
                    self.workflows.tools.checked.wipe();
                    self.workflows.tools.peek = false;
                    self.workflows.tools.mode = mode;
                    if mode != Tool::Strength {
                        self.regenerate_tool_secret();
                    }
                }
                cx.focus(mode.id());
            }
            WorkflowMsg::ToolsPeek => {
                let tools = &mut self.workflows.tools;
                tools.peek = !tools.peek
                    && self.page == Some(Page::Tools)
                    && tools.mode == Tool::Strength
                    && !tools.checked.is_empty();
            }
            WorkflowMsg::ToolsCheck(value) => {
                if self.page == Some(Page::Tools) && self.workflows.tools.mode == Tool::Strength {
                    if value.is_empty() {
                        self.workflows.tools.peek = false;
                        cx.focus("tools-check");
                    }
                    self.workflows.tools.checked = value;
                }
            }
            WorkflowMsg::ToolsSeparator(separator) => {
                if self.workflows.tools.mode == Tool::Passphrase
                    && matches!(separator, '-' | '.' | '_' | ' ')
                {
                    self.workflows.tools.passphrase_opts.separator = separator;
                    self.regenerate_tool_secret();
                }
            }
            WorkflowMsg::ToolsUse => {
                if self.page == Some(Page::Tools)
                    && self.workflows.tools.mode != Tool::Strength
                    && !self.workflows.tools.generated.is_empty()
                    && !self.editor.active()
                    && self.bulk.is_none()
                {
                    self.store.connected.leave();
                    self.workflows.leave_page();
                    self.page = Some(Page::Vault);
                    self.begin_generated_login();
                    cx.focus("login-title");
                }
            }
            WorkflowMsg::ToolsSlide(size) => {
                self.workflows.tools.resize(size);
                self.regenerate_tool_secret();
                self.workflows.tools.sizing = true;
                self.workflows.tools.slid = true;
            }
            WorkflowMsg::ToolsStep(size) => {
                self.workflows.tools.resize(size);
                self.regenerate_tool_secret();
            }
            WorkflowMsg::ToolsToggleLower => {
                self.workflows.tools.password_opts.lowercase =
                    !self.workflows.tools.password_opts.lowercase;
                self.regenerate_tool_secret();
            }
            WorkflowMsg::ToolsToggleUpper => {
                self.workflows.tools.password_opts.uppercase =
                    !self.workflows.tools.password_opts.uppercase;
                self.regenerate_tool_secret();
            }
            WorkflowMsg::ToolsToggleDigits => {
                self.workflows.tools.password_opts.digits =
                    !self.workflows.tools.password_opts.digits;
                self.regenerate_tool_secret();
            }
            WorkflowMsg::ToolsToggleSymbols => {
                self.workflows.tools.password_opts.symbols =
                    !self.workflows.tools.password_opts.symbols;
                self.regenerate_tool_secret();
            }
            WorkflowMsg::ToolsToggleAmbiguous => {
                self.workflows.tools.password_opts.exclude_ambiguous =
                    !self.workflows.tools.password_opts.exclude_ambiguous;
                self.regenerate_tool_secret();
            }
            WorkflowMsg::ToolsToggleCapitalize => {
                self.workflows.tools.passphrase_opts.capitalize =
                    !self.workflows.tools.passphrase_opts.capitalize;
                self.regenerate_tool_secret();
            }
            WorkflowMsg::ToolsToggleNumber => {
                self.workflows.tools.passphrase_opts.include_number =
                    !self.workflows.tools.passphrase_opts.include_number;
                self.regenerate_tool_secret();
            }
            WorkflowMsg::ToolsRegenerate => {
                self.regenerate_tool_secret();
            }
            WorkflowMsg::ToolsCopyGenerated | WorkflowMsg::ToolsCopyRecent(_) => {
                let value = match msg {
                    WorkflowMsg::ToolsCopyRecent(index) => self.workflows.tools.recent.get(index),
                    _ => Some(&self.workflows.tools.generated),
                };
                if self.page != Some(Page::Tools)
                    || self.workflows.tools.mode == Tool::Strength
                    || !self.store.allows_secret_release()
                {
                    return;
                }
                if let Some(value) = value.filter(|value| !value.is_empty()) {
                    let clear_after = Duration::from_secs(u64::from(
                        self.workflows.security_prefs.clipboard_seconds,
                    ));
                    self.workflows.release_armed = true;
                    cx.copy_secret(value, Some(clear_after));
                    self.copy
                        .begin(if self.workflows.tools.mode == Tool::Passphrase {
                            "Passphrase copied"
                        } else {
                            "Password copied"
                        });
                    self.copy.clears_after(clear_after.as_secs());
                }
            }
            WorkflowMsg::ActivityRetention(policy) => {
                self.workflows.retention = policy;
            }
            WorkflowMsg::ActivityClear => {
                self.workflows.clearing = true;
                cx.focus("activity-cancel");
            }
            WorkflowMsg::ActivityConfirm(clear) => {
                if std::mem::take(&mut self.workflows.clearing) && clear {
                    self.workflows.activity.clear();
                } else {
                    cx.focus("activity-clear");
                }
            }
            WorkflowMsg::HistoryGroup(i) => {
                self.workflows.history_group =
                    (self.workflows.history_group != Some(i)).then_some(i);
                self.workflows.history_preview = None;
                self.workflows.history_notice = None;
            }
            WorkflowMsg::HistoryPreview(idx) => {
                if !self
                    .workflows
                    .history
                    .get(idx)
                    .is_some_and(|ver| Some(ver.record_index) == self.workflows.history_group)
                {
                    return;
                }
                self.workflows.history_preview =
                    (self.workflows.history_preview != Some(idx)).then_some(idx);
                self.workflows.history_notice = None;
            }
            WorkflowMsg::HistoryRestore(idx) => {
                if self.workflows.history_preview != Some(idx) {
                    return;
                }
                if self.store.backed_by_vault() {
                    self.workflows.history_notice =
                        Some("History restore is not connected to this vault yet.".into());
                    return;
                }
                let Some(ver) = self.workflows.history.get(idx).cloned() else {
                    return;
                };
                if let Some(slot) = Rc::make_mut(&mut self.logins)
                    .get_mut(ver.record_index)
                    .filter(|l| !l.deleted && l.kind == RecordKind::Login)
                {
                    let login = Rc::make_mut(slot);
                    self.workflows
                        .remember_login(ver.record_index, login, "Before restore");
                    if login.has_password {
                        self.passwords
                            .entry(ver.record_index)
                            .or_insert_with(|| program::demo_password(login));
                    }
                    login.replace_details(ver.title, ver.site, ver.username, ver.notes);
                    login.changed = u32::MAX;
                    login.rev += 1;
                    self.recompute_findings();
                    self.workflows.history_preview = None;
                    self.tell("Earlier version restored");
                    self.refresh_shown();
                } else {
                    self.workflows.history_notice =
                        Some("Target item no longer exists. Current vault unchanged.".into());
                }
            }
            WorkflowMsg::TrashPreview(i) => {
                self.workflows.trash_preview = i.and_then(|index| self.deleted_item(index));
                self.workflows.trash_confirm_purge = None;
                self.workflows.trash_confirm_empty = None;
            }
            WorkflowMsg::TrashRestore(i) => {
                if self.workflows.trash_confirm_purge.is_some()
                    || !self
                        .workflows
                        .trash_preview
                        .is_some_and(|target| self.deleted_item(i) == Some(target))
                {
                    return;
                }
                self.workflows.trash_preview = None;
                if self.store.backed_by_vault() {
                    self.store.notice = Some("Trash restore is not connected to this vault yet.");
                    return;
                }
                if let Some(slot) = Rc::make_mut(&mut self.logins).get_mut(i)
                    && slot.deleted
                    && !slot.title.is_empty()
                {
                    let login = Rc::make_mut(slot);
                    login.deleted = false;
                    login.rev += 1;
                    self.recompute_findings();
                    self.refresh_shown();
                    self.tell_item(i, "restored");
                }
            }
            WorkflowMsg::TrashRequestPurge(i) => {
                if self.store.backed_by_vault() {
                    return;
                }
                self.workflows.trash_confirm_empty = None;
                self.workflows.trash_confirm_purge = self.deleted_item(i);
                if self.workflows.trash_preview != self.workflows.trash_confirm_purge {
                    self.workflows.trash_preview = None;
                }
                cx.focus("trash-cancel-purge");
            }
            WorkflowMsg::TrashConfirmPurge => {
                self.workflows.trash_preview = None;
                if let Some((i, revision)) = self.workflows.trash_confirm_purge.take()
                    && self.deleted_item(i) == Some((i, revision))
                {
                    self.purge_items(&[(i, revision)]);
                }
            }
            WorkflowMsg::TrashRequestEmpty => {
                if self.store.backed_by_vault() {
                    return;
                }
                self.workflows.trash_confirm_purge = None;
                self.workflows.trash_preview = None;
                self.workflows.trash_confirm_empty = Some(self.deleted_items());
                cx.focus("trash-cancel-empty");
            }
            WorkflowMsg::TrashConfirmEmpty => {
                if let Some(expected) = self.workflows.trash_confirm_empty.take()
                    && expected == self.deleted_items()
                {
                    self.purge_items(&expected);
                }
            }
            WorkflowMsg::TrashCancelConfirm => {
                self.workflows.trash_confirm_purge = None;
                self.workflows.trash_confirm_empty = None;
            }
            WorkflowMsg::BackupCreate => {
                if self.store.backed_by_vault() {
                    self.workflows.backup_notice =
                        Some("Backup creation is not connected to this vault yet.".into());
                    return;
                }
                let id = format!("backup-{}", self.workflows.backups.len() + 1);
                let count = self.entry_count();
                let logins_copy: Vec<Rc<Login>> = self.logins.iter().cloned().collect();
                let passwords_copy: std::collections::HashMap<usize, Secret> = self
                    .passwords
                    .iter()
                    .map(|(&k, v)| (k, v.clone()))
                    .collect();
                let secrets_copy: std::collections::HashMap<(usize, u8), Secret> = self
                    .workflows
                    .field_secrets
                    .iter()
                    .map(|(&k, v)| (k, v.clone()))
                    .collect();
                let checksum =
                    compute_backup_checksum(&logins_copy, &passwords_copy, &secrets_copy);
                self.workflows.backup_snapshots.insert(
                    id.clone(),
                    BackupSnapshot {
                        logins: logins_copy,
                        passwords: passwords_copy,
                        field_secrets: secrets_copy,
                        checksum,
                    },
                );
                for existing in &mut self.workflows.backups {
                    existing.older_than_current = true;
                }
                self.workflows.backups.insert(
                    0,
                    BackupRecord {
                        id: id.clone(),
                        created_at: "Just now".into(),
                        item_count: count,
                        verified: true,
                        older_than_current: false,
                    },
                );
                self.tell("Backup made and verified");
                self.workflows
                    .log_activity(ActivityKind::BackupCreated, &id, "Verified");
            }
            WorkflowMsg::BackupFile => {
                self.workflows.backup_notice = Some("The demo doesn't open or save files.".into());
            }
            WorkflowMsg::BackupVerify(id) => {
                let valid = self
                    .workflows
                    .backup_snapshots
                    .get(&id)
                    .is_some_and(|snap| {
                        compute_backup_checksum(&snap.logins, &snap.passwords, &snap.field_secrets)
                            == snap.checksum
                    });
                if let Some(b) = self.workflows.backups.iter_mut().find(|b| b.id == id) {
                    b.verified = valid;
                    self.workflows.backup_notice = None;
                    if valid {
                        self.tell("This backup is intact");
                    } else {
                        self.workflows.backup_notice = Some("This backup is damaged.".into());
                    }
                }
            }
            WorkflowMsg::BackupRequestRestore(id) => {
                self.workflows.backup_restore_id = Some(id);
                cx.focus("backup-cancel-restore");
                self.workflows.backup_rollback_accepted = false;
                self.workflows.backup_notice = None;
            }
            WorkflowMsg::BackupAcceptRollback => {
                self.workflows.backup_rollback_accepted = !self.workflows.backup_rollback_accepted;
            }
            WorkflowMsg::BackupConfirmRestore => {
                if self.store.backed_by_vault() {
                    self.workflows.backup_notice =
                        Some("Backup restore is not connected to this vault yet.".into());
                    return;
                }
                let Some(id) = self.workflows.backup_restore_id.clone() else {
                    return;
                };
                let Some(backup) = self.workflows.backups.iter().find(|b| b.id == id) else {
                    return;
                };
                if self.backup_needs_confirmation(backup)
                    && !self.workflows.backup_rollback_accepted
                {
                    self.workflows.backup_notice =
                        Some("Accept losing newer changes first.".into());
                    return;
                }
                let Some(snap) = self.workflows.backup_snapshots.get(&id) else {
                    self.workflows.backup_notice =
                        Some("This backup is no longer available.".into());
                    self.workflows.backup_restore_id = None;
                    self.workflows.backup_rollback_accepted = false;
                    return;
                };
                if compute_backup_checksum(&snap.logins, &snap.passwords, &snap.field_secrets)
                    != snap.checksum
                {
                    self.workflows.backup_notice =
                        Some("This backup is damaged. Nothing changed.".into());
                    return;
                }
                let restored_logins: Vec<Rc<Login>> = snap.logins.to_vec();
                let restored_passwords: std::collections::HashMap<usize, Secret> = snap
                    .passwords
                    .iter()
                    .map(|(&k, v)| (k, v.clone()))
                    .collect();
                let restored_secrets: std::collections::HashMap<(usize, u8), Secret> = snap
                    .field_secrets
                    .iter()
                    .map(|(&k, v)| (k, v.clone()))
                    .collect();
                self.list.forget_recent();
                self.workflows.history.clear();
                self.logins = Rc::new(restored_logins);
                self.passwords = restored_passwords;
                self.workflows.field_secrets = restored_secrets;
                self.list.selected = None;
                self.list.detail = false;
                self.recompute_findings();
                self.refresh_shown();
                self.workflows.backup_restore_id = None;
                self.workflows.backup_rollback_accepted = false;
                self.workflows.backup_notice = None;
                self.tell("Backup restored");
                self.workflows
                    .log_activity(ActivityKind::BackupRestored, &id, "Restored");
            }
            WorkflowMsg::BackupCancelRestore => {
                self.workflows.backup_restore_id = None;
                self.workflows.backup_rollback_accepted = false;
            }
            WorkflowMsg::SecurityStartScan => {
                if self.store.backed_by_vault()
                    || matches!(self.workflows.scan_status, ScanStatus::Scanning(_))
                {
                    return;
                }
                self.workflows.scan_serial += 1;
                let serial = self.workflows.scan_serial;
                self.workflows.scan_status = ScanStatus::Scanning(serial);
                self.workflows.security_notice = None;
                if let Ok(timer) = cx.after(
                    Duration::from_millis(80),
                    Msg::Workflow(WorkflowMsg::SecurityFinishScan(serial)),
                ) {
                    self.workflows.scan_timer = Some(timer);
                }
            }
            WorkflowMsg::SecurityFinishScan(serial) => {
                if self.workflows.scan_status == ScanStatus::Scanning(serial) {
                    self.workflows.scan_status = ScanStatus::Complete;
                    self.workflows.scan_timer = None;
                    self.workflows.security_notice = None;
                }
            }
            WorkflowMsg::SecurityCancelScan => {
                if let Some(timer) = self.workflows.scan_timer.take() {
                    cx.cancel(timer);
                }
                self.workflows.scan_status = ScanStatus::Idle;
                self.workflows.security_notice = None;
                self.tell("Breach check cancelled");
            }
            WorkflowMsg::SecurityMergeDuplicates(keep, drop_idx) => {
                if self.store.backed_by_vault() || keep == drop_idx {
                    if self.store.backed_by_vault() {
                        self.workflows.security_notice =
                            Some("Duplicate merge is not connected to this vault yet.".into());
                    }
                    return;
                }
                let logins = Rc::make_mut(&mut self.logins);
                if keep >= logins.len()
                    || drop_idx >= logins.len()
                    || logins[keep].deleted
                    || logins[drop_idx].deleted
                {
                    return;
                }
                let other_notes = logins[drop_idx].notes.clone();
                let other_tags = logins[drop_idx].tags.clone();
                {
                    let target = Rc::make_mut(&mut logins[keep]);
                    if !other_notes.is_empty() && !target.notes.contains(&other_notes) {
                        if !target.notes.is_empty() {
                            target.notes.push('\n');
                        }
                        target.notes.push_str(&other_notes);
                    }
                    for tag in other_tags {
                        if !target.tags.iter().any(|t| t == &tag) {
                            target.tags.push(tag);
                        }
                    }
                    target.rev += 1;
                }
                {
                    let removed = Rc::make_mut(&mut logins[drop_idx]);
                    removed.deleted = true;
                    removed.rev += 1;
                }
                self.recompute_findings();
                self.refresh_shown();
                self.workflows.security_notice = None;
                self.tell("Duplicate logins merged");
            }
            WorkflowMsg::PickSettings(event) => {
                if self.compact_settings
                    && self.page == Some(Page::Settings)
                    && let Some(tab) = self.workflows.settings_picker.update(event, cx)
                {
                    self.handle_workflow(WorkflowMsg::SelectSettingsTab(tab), cx);
                }
            }
            WorkflowMsg::PickImport(event) => {
                if let Some(index) = self.workflows.import_picker.update(event, cx) {
                    self.workflows.import_source = Some(index);
                    self.store.connected.proof = Secret::new();
                }
            }
            WorkflowMsg::SelectSettingsTab(tab) => {
                if tab != self.workflows.settings_tab {
                    self.leave_settings();
                    self.store.connected.leave();
                }
                self.workflows.settings_tab = tab;
                if tab == SettingsTab::Sync {
                    self.sync_soon();
                }
                if self.compact_settings {
                    cx.focus("settings-picker");
                } else if !self.pointer_action {
                    cx.focus(tab.id());
                }
            }
            WorkflowMsg::SetAutoLockMinutes(mins) if self.store.connected.data.is_some() => {
                self.service_action(
                    self.store.connected.serial,
                    ServiceAction::Timeouts(mins, self.workflows.security_prefs.clipboard_seconds),
                    cx,
                );
            }
            WorkflowMsg::SetClipboardSeconds(secs) if self.store.connected.data.is_some() => {
                self.service_action(
                    self.store.connected.serial,
                    ServiceAction::Timeouts(self.workflows.security_prefs.auto_lock_minutes, secs),
                    cx,
                );
            }
            WorkflowMsg::SetAutoLockMinutes(mins) => {
                self.workflows.security_prefs.auto_lock_minutes = mins.clamp(1, 60);
            }
            WorkflowMsg::SetClipboardSeconds(secs) => {
                self.workflows.security_prefs.clipboard_seconds = secs.clamp(10, 120);
            }
            WorkflowMsg::ToggleWebsiteIcons => {
                self.workflows.security_prefs.website_icons =
                    !self.workflows.security_prefs.website_icons;
                self.apply_icons();
            }
            WorkflowMsg::ClearWebsiteIconCache => {
                self.workflows.security_prefs.icon_cache_count = 0;
            }
            WorkflowMsg::ToggleStrictPresence | WorkflowMsg::ToggleScreenCapture
                if self.store.connected.data.is_some() => {}
            WorkflowMsg::ToggleScreenCapture => {
                self.workflows.security_prefs.screen_capture_allowed =
                    !self.workflows.security_prefs.screen_capture_allowed;
            }
            WorkflowMsg::ToggleStrictPresence => {
                self.workflows.security_prefs.strict_presence =
                    !self.workflows.security_prefs.strict_presence;
            }
            WorkflowMsg::ChangePassCurrent(_)
            | WorkflowMsg::ChangePassNext(_)
            | WorkflowMsg::ChangePassConfirm(_)
            | WorkflowMsg::SubmitChangePassword
                if self.store.backed_by_vault() => {}
            WorkflowMsg::ChangePassCurrent(v) => {
                self.workflows.security_prefs.change_current = v;
                self.workflows.security_prefs.error = None;
            }
            WorkflowMsg::ChangePassNext(v) => {
                self.workflows.security_prefs.change_next = v;
                self.workflows.security_prefs.error = None;
            }
            WorkflowMsg::ChangePassConfirm(v) => {
                self.workflows.security_prefs.change_confirm = v;
                self.workflows.security_prefs.error = None;
            }
            WorkflowMsg::SubmitChangePassword => {
                let prefs = &mut self.workflows.security_prefs;
                if prefs.change_current.is_empty() {
                    prefs.error = Some("Enter your current master password.");
                    return;
                }
                if prefs.change_next.expose().chars().count() < 12 {
                    prefs.error = Some("New master password must be at least 12 characters.");
                    return;
                }
                if prefs.change_next != prefs.change_confirm {
                    prefs.error = Some("New master passwords do not match.");
                    return;
                }
                prefs.change_current.wipe();
                prefs.change_next.wipe();
                prefs.change_confirm.wipe();
                prefs.form = None;
                prefs.error = None;
                cx.focus("open-change-password");
                prefs.notice = Some("Master password updated.".into());
            }
            WorkflowMsg::AccessForm(form) => self.show_access_form(form, cx),
            WorkflowMsg::DevicePassword(_)
            | WorkflowMsg::DevicePin(_)
            | WorkflowMsg::DeviceConfirmation(_)
            | WorkflowMsg::DeviceRecovery(_)
            | WorkflowMsg::SaveDevicePin => self.device_pin_action(msg, cx),
            WorkflowMsg::ExportRecoveryKit | WorkflowMsg::ReplaceRecoveryKit
                if self.store.backed_by_vault() => {}
            WorkflowMsg::PinDraft(_) | WorkflowMsg::EnablePin | WorkflowMsg::RemovePin
                if self.store.backed_by_vault() => {}
            WorkflowMsg::PinDraft(v) => {
                self.workflows.security_prefs.pin_draft = v;
                self.workflows.security_prefs.error = None;
            }
            WorkflowMsg::EnablePin => {
                let raw = self.workflows.security_prefs.pin_draft.expose();
                if raw.len() < 4 || raw.len() > 12 || !raw.bytes().all(|b| b.is_ascii_digit()) {
                    self.workflows.security_prefs.error =
                        Some("PIN must be 4 to 12 numeric digits.");
                    return;
                }
                self.workflows.security_prefs.stored_pin =
                    std::mem::take(&mut self.workflows.security_prefs.pin_draft);
                self.workflows.security_prefs.pin_enabled = true;
                self.workflows.security_prefs.pin_attempts = 0;
                self.workflows.security_prefs.error = None;
                self.workflows.security_prefs.notice = Some("PIN unlock enabled.".into());
                self.workflows.security_prefs.form = None;
                cx.focus("open-pin");
            }
            WorkflowMsg::RemovePin => {
                self.workflows.security_prefs.stored_pin.wipe();
                self.workflows.security_prefs.pin_draft.wipe();
                self.workflows.security_prefs.pin_enabled = false;
                self.workflows.security_prefs.pin_attempts = 0;
                self.workflows.security_prefs.notice = Some("PIN unlock removed.".into());
            }
            WorkflowMsg::ExportRecoveryKit => {
                self.workflows.security_prefs.recovery_exported = true;
                self.workflows.security_prefs.notice = Some("Recovery kit ready to save.".into());
            }
            WorkflowMsg::ReplaceRecoveryKit => {
                if let Ok(kit) = generate_recovery_kit() {
                    self.workflows.security_prefs.recovery_kit = kit;
                    self.workflows.security_prefs.recovery_exported = false;
                    self.workflows.security_prefs.notice = Some(
                        "Generated a replacement recovery kit. The previous kit is invalid.".into(),
                    );
                }
            }
            WorkflowMsg::ImportInput(raw) => {
                self.workflows.data.import_preview = None;
                self.workflows.data.import_input = raw;
                self.workflows.data.import_error = None;
            }
            WorkflowMsg::PreviewImport => match parse_import(&self.workflows.data.import_input) {
                Ok(rows) => {
                    self.workflows.data.import_preview = Some(rows);
                    self.workflows.data.import_error = None;
                }
                Err(err) => {
                    self.workflows.data.import_preview = None;
                    self.workflows.data.import_error = Some(err);
                }
            },
            WorkflowMsg::CommitImport => {
                if self.store.backed_by_vault() {
                    self.workflows.data.import_preview = None;
                    self.workflows.data.import_error =
                        Some("Import commit is not connected to this vault yet.");
                    return;
                }
                let Some(rows) = self.workflows.data.import_preview.take() else {
                    return;
                };
                let added = rows.len();
                let logins = Rc::make_mut(&mut self.logins);
                for row in rows {
                    let initials: String = row
                        .name
                        .split_whitespace()
                        .take(2)
                        .filter_map(|w| w.chars().next())
                        .collect::<String>()
                        .to_uppercase();
                    logins.push(Rc::new(Login {
                        title_lower: row.name.to_lowercase(),
                        title: row.name,
                        site: row.website,
                        username_lower: row.username.to_lowercase(),
                        username: row.username,
                        notes: row.notes,
                        tags: row.tags,
                        initials: if initials.is_empty() {
                            "?".into()
                        } else {
                            initials
                        },
                        ..Default::default()
                    }));
                }
                self.workflows.data.import_input.clear();
                self.workflows.data.notice = Some(format!("Imported {added} items."));
                self.refresh_shown();
            }
            WorkflowMsg::CancelImport => {
                self.workflows.data.import_preview = None;
                self.workflows.data.import_error = None;
            }
            WorkflowMsg::ExportCsv => {
                let rows = self.collect_export_rows();
                self.workflows.data.last_export = Some(export_csv_rows(&rows));
                self.workflows.data.exported_csv = true;
                self.workflows.data.exported_count = rows.len();
                self.workflows.data.export_shown = true;
            }
            WorkflowMsg::ExportJson => {
                let rows = self.collect_export_rows();
                self.workflows.data.last_export = Some(export_json_rows(&rows));
                self.workflows.data.exported_csv = false;
                self.workflows.data.exported_count = rows.len();
                self.workflows.data.export_shown = true;
            }
            WorkflowMsg::ExportDiagnostics => {
                self.workflows.data.diagnostics_export = Some(format!(
                    "{{\n  \"events\": {},\n  \"redacted\": true\n}}\n",
                    self.workflows.data.diagnostics_count
                ));
                self.workflows.data.diagnostics_shown = true;
            }
            WorkflowMsg::CopyExport(which) => {
                if let Some(text) = self.workflows.data.exported(which) {
                    let text = Secret::from(text);
                    self.copy_for_a_while(&text, "Export copied", cx);
                    self.copy.from(details::CopiedFrom::Export(which));
                }
            }
            WorkflowMsg::CloseExport(which) => {
                let data = &mut self.workflows.data;
                cx.focus(match which {
                    Exported::Json => "export-json",
                    Exported::Csv => "export-csv",
                    Exported::Diagnostics => "diagnostics-export",
                });
                if which == Exported::Diagnostics {
                    data.diagnostics_shown = false;
                } else {
                    data.export_shown = false;
                }
            }
            WorkflowMsg::ClearDiagnostics => {
                self.workflows.data.diagnostics_count = 0;
                self.workflows.data.diagnostics_export = None;
                self.workflows.data.notice = Some("Diagnostics cleared.".into());
            }
            WorkflowMsg::RequestDeleteVault => {
                self.workflows.data.delete_confirm = true;
                self.workflows.data.delete_error = None;
                cx.focus("delete-vault-proof");
            }
            WorkflowMsg::DeleteVaultProof(v) => {
                self.workflows.data.delete_proof = v;
                self.workflows.data.delete_error = None;
            }
            WorkflowMsg::CancelDeleteVault => {
                self.workflows.data.delete_confirm = false;
                self.workflows.data.delete_proof.wipe();
                self.workflows.data.delete_error = None;
            }
            WorkflowMsg::ConfirmDeleteVault => {
                if !self.workflows.data.delete_confirm {
                    return;
                }
                if self.workflows.data.delete_proof.is_empty() {
                    self.workflows.data.delete_error =
                        Some("Enter your master password to confirm local vault deletion.");
                    return;
                }
                let proof = std::mem::take(&mut self.workflows.data.delete_proof);
                self.workflows.data.delete_confirm = false;
                if self.store.backed_by_vault() {
                    if !self.store.allows_lifecycle() {
                        self.workflows.data.delete_error =
                            Some("Local vault deletion is not available for this vault.");
                        return;
                    }
                    match self.store.submit_delete_vault(proof, cx) {
                        Ok(()) => {
                            self.workflows.data.delete_error = None;
                        }
                        Err(backend::Failure::Busy) => {
                            self.workflows.data.delete_error =
                                Some("Another vault change is in progress. Try again.");
                        }
                        Err(_) => {
                            self.workflows.data.delete_error =
                                Some("Couldn't delete the local vault. Try again.");
                        }
                    }
                } else {
                    self.workflows.data.vault_deleted = true;
                    self.logins = Rc::new(Vec::new());
                    self.lock(cx);
                }
            }
            WorkflowMsg::SelectUnlockMethod(method) => {
                if method == UnlockMethod::Pin
                    && self.workflows.security_prefs.pin_attempts >= MAX_PIN_ATTEMPTS
                {
                    self.workflows.unlock_method = UnlockMethod::Password;
                    self.unlock.error =
                        Some("Too many PIN attempts. Enter your master password.".into());
                    return;
                }
                if method != self.workflows.unlock_method {
                    self.unlock.password.wipe();
                    self.workflows.unlock_pin.wipe();
                    self.workflows.unlock_recovery.wipe();
                    self.workflows.unlock_method = method;
                    self.unlock.error = None;
                    if method == UnlockMethod::Pin {
                        self.unlock.note = None;
                    }
                }
                cx.focus(self.unlock_target());
            }
            WorkflowMsg::Peek => {
                self.unlock.peek = !self.unlock.peek && self.page.is_none();
            }
            WorkflowMsg::UnlockPinInput(typed) => {
                let mut pin = Secret::with_capacity(MAX_PIN_DIGITS);
                let digits = typed.expose().chars().filter(char::is_ascii_digit);
                digits
                    .take(MAX_PIN_DIGITS)
                    .for_each(|digit| pin.push(digit));
                self.workflows.unlock_pin = pin;
                self.unlock.error = None;
            }
            WorkflowMsg::PinKey(key) => {
                if self.page.is_some() || self.workflows.unlock_method != UnlockMethod::Pin {
                    return;
                }
                let pin = &mut self.workflows.unlock_pin;
                match key {
                    PinKey::Digit(digit) if digit < 10 && pin.len() < MAX_PIN_DIGITS => {
                        pin.push(char::from(b'0' + digit));
                    }
                    PinKey::Digit(_) => {}
                    PinKey::Erase => pin.truncate(pin.len().saturating_sub(1)),
                }
                self.workflows.pin_presses += 1;
                self.unlock.error = None;
                cx.focus("unlock-pin");
            }
            WorkflowMsg::UnlockRecoveryInput(kit) => {
                self.workflows.unlock_recovery = kit;
                self.unlock.error = None;
            }
            WorkflowMsg::SubmitPinUnlock => {
                if self.page.is_some() {
                    return;
                }
                if self.workflows.security_prefs.pin_attempts >= MAX_PIN_ATTEMPTS {
                    self.workflows.unlock_method = UnlockMethod::Password;
                    self.workflows.unlock_pin.wipe();
                    self.unlock.error =
                        Some("Too many PIN attempts. Enter your master password.".into());
                    return;
                }
                if self.workflows.unlock_pin.is_empty() {
                    self.unlock.error = Some("Enter your PIN.".into());
                    return;
                }
                let least = self.pin_length();
                if self.workflows.unlock_pin.len() < least {
                    self.unlock.error = Some(format!("Enter at least {least} digits.").into());
                    cx.focus("unlock-pin");
                    return;
                }
                if self.store.backed_by_vault() {
                    if !self.store.requires_password {
                        self.workflows.unlock_pin.wipe();
                        self.unlock.error = Some("Use Reopen for this test vault.".into());
                        return;
                    }
                    let pin = std::mem::take(&mut self.workflows.unlock_pin);
                    self.submit_pin_unlock(pin, cx);
                    return;
                }
                if !self.workflows.security_prefs.pin_enabled {
                    self.unlock.error = Some("PIN unlock is not enabled for this vault.".into());
                    self.workflows.unlock_pin.wipe();
                    return;
                }
                if self.workflows.unlock_pin == self.workflows.security_prefs.stored_pin {
                    self.workflows.security_prefs.pin_attempts = 0;
                    self.workflows.unlock_pin.wipe();
                    self.enter_vault(cx);
                } else {
                    self.workflows.unlock_pin.wipe();
                    self.workflows.security_prefs.pin_attempts =
                        self.workflows.security_prefs.pin_attempts.saturating_add(1);
                    if self.workflows.security_prefs.pin_attempts >= MAX_PIN_ATTEMPTS {
                        self.workflows.unlock_method = UnlockMethod::Password;
                        self.unlock.error =
                            Some("Too many PIN attempts. Enter your master password.".into());
                    } else {
                        self.unlock.error = Some("Incorrect PIN. Try again.".into());
                    }
                    cx.focus(self.unlock_target());
                }
            }
            WorkflowMsg::SubmitRecoveryUnlock => {
                if self.page.is_some() {
                    return;
                }
                if self.workflows.unlock_recovery.is_empty() {
                    self.unlock.error = Some("Enter your recovery kit.".into());
                    return;
                }
                if self.store.backed_by_vault() {
                    if !self.store.requires_password {
                        self.workflows.unlock_recovery.wipe();
                        self.unlock.error = Some("Use Reopen for this test vault.".into());
                        return;
                    }
                    let kit = std::mem::take(&mut self.workflows.unlock_recovery);
                    self.submit_recovery_unlock(kit, cx);
                    return;
                }
                if self.workflows.unlock_recovery == self.workflows.security_prefs.recovery_kit {
                    self.workflows.unlock_recovery.wipe();
                    self.enter_vault(cx);
                } else {
                    self.workflows.unlock_recovery.wipe();
                    self.unlock.error = Some("That recovery kit is invalid or obsolete.".into());
                    cx.focus("unlock-recovery");
                }
            }
            WorkflowMsg::SubmitWindowsHello => {
                if self.page.is_some() {
                    return;
                }
                if self.store.backed_by_vault() {
                    if !self.store.requires_password {
                        self.unlock.error = Some("Use Reopen for this test vault.".into());
                        return;
                    }
                    self.submit_hello_unlock(cx);
                    return;
                }
                if !self.workflows.security_prefs.windows_hello_available {
                    self.unlock.error =
                        Some("Windows Hello is unavailable. Use your master password.".into());
                    return;
                }
                self.enter_vault(cx);
            }
            WorkflowMsg::SetupCopyKit => {
                if self.can_copy_setup_kit() {
                    let seconds = self.workflows.security_prefs.clipboard_seconds;
                    self.workflows.release_armed = true;
                    cx.copy_secret(
                        &self.workflows.setup.recovery_kit,
                        Some(Duration::from_secs(u64::from(seconds))),
                    );
                    self.copy.begin("Recovery kit copied");
                }
            }
            WorkflowMsg::SetupProof(proof) => {
                if self.store.has_sign_in()
                    && self.workflows.setup.stage == SetupStage::RecoveryInterrupted
                {
                    self.workflows.setup.confirm = proof;
                    self.workflows.setup.error = None;
                }
            }
            WorkflowMsg::SetupPassword(v) => {
                self.workflows.setup.password = v;
                self.workflows.setup.error = None;
            }
            WorkflowMsg::SetupConfirm(v) => {
                self.workflows.setup.confirm = v;
                self.workflows.setup.error = None;
            }
            WorkflowMsg::SetupSaveKit => {
                if !self.can_copy_setup_kit() {
                    return;
                }
                let setup = &mut self.workflows.setup;
                if setup.password.is_empty() {
                    cx.focus("kit-save-proof");
                    return;
                }
                let password = std::mem::take(&mut setup.password);
                let kit = setup.recovery_kit.clone();
                self.submit_setup(backend::SetupRequest::SaveKit(kit, password), cx);
            }
            WorkflowMsg::SetupStart => {
                if self.workflows.setup.stage == SetupStage::Welcome {
                    self.workflows.setup.stage = SetupStage::CreatePassword;
                    cx.focus("setup-password");
                }
            }
            WorkflowMsg::SetupRestoreMode(restoring) => {
                if !self.store.backed_by_vault()
                    || !matches!(
                        self.workflows.setup.stage,
                        SetupStage::Welcome | SetupStage::CreatePassword
                    )
                {
                    return;
                }
                self.workflows.setup = SetupState {
                    stage: SetupStage::CreatePassword,
                    restoring,
                    ..Default::default()
                };
                cx.focus("setup-password");
            }
            WorkflowMsg::SetupRestore => {
                if !self.store.backed_by_vault()
                    || !self.workflows.setup.restoring
                    || self.workflows.setup.stage != SetupStage::CreatePassword
                {
                    return;
                }
                let secret = std::mem::take(&mut self.workflows.setup.password);
                if secret.is_empty() {
                    cx.focus("setup-password");
                    return;
                }
                self.submit_setup(backend::SetupRequest::RestoreNew(secret), cx);
            }
            WorkflowMsg::SetupCreateVault => {
                if self.workflows.setup.stage != SetupStage::CreatePassword
                    || self.workflows.setup.restoring
                {
                    return;
                }
                let pwd = self.workflows.setup.password.expose();
                if pwd.chars().count() < 12 {
                    self.workflows.setup.error =
                        Some("Master password must be at least 12 characters.".into());
                    return;
                }
                if self.workflows.setup.password != self.workflows.setup.confirm {
                    self.workflows.setup.error = Some("Passwords do not match.".into());
                    return;
                }
                if self.store.backed_by_vault() {
                    let password = std::mem::take(&mut self.workflows.setup.password);
                    self.submit_setup(backend::SetupRequest::Create(password), cx);
                    return;
                }
                let Ok(kit) = generate_recovery_kit() else {
                    self.workflows.setup.error = Some("Could not generate a recovery kit.".into());
                    return;
                };
                self.workflows.setup.wipe_inputs();
                self.workflows.setup.recovery_kit = kit.clone();
                self.workflows.security_prefs.recovery_kit = kit;
                self.workflows.setup.stage = SetupStage::RecoveryKit;
                self.workflows.setup.error = None;
            }
            WorkflowMsg::SetupInterruptRecovery if self.store.backed_by_vault() => self.lock(cx),
            WorkflowMsg::SetupResumeRecovery if self.store.backed_by_vault() => {
                if self.workflows.setup.stage == SetupStage::RecoveryInterrupted {
                    self.submit_setup(backend::SetupRequest::ReplaceKit, cx);
                }
            }
            WorkflowMsg::SetupCompleteRecovery if self.store.backed_by_vault() => {
                let setup = &mut self.workflows.setup;
                match setup.stage {
                    SetupStage::RecoveryKit => {
                        setup.recovery_kit.wipe();
                        setup.wipe_inputs();
                        setup.stage = SetupStage::RecoveryInterrupted;
                        cx.focus("setup-proof");
                    }
                    SetupStage::RecoveryInterrupted => {
                        if setup.confirm.is_empty() {
                            setup.error = Some("Enter your saved recovery kit.".into());
                            return;
                        }
                        let proof = std::mem::take(&mut setup.confirm);
                        self.submit_setup(backend::SetupRequest::Confirm(proof), cx);
                    }
                    _ => {}
                }
            }
            WorkflowMsg::SetupInterruptRecovery => {
                if self.workflows.setup.stage == SetupStage::RecoveryKit {
                    self.workflows.setup.stage = SetupStage::RecoveryInterrupted;
                }
            }
            WorkflowMsg::SetupResumeRecovery => {
                if self.workflows.setup.stage == SetupStage::RecoveryInterrupted {
                    self.workflows.setup.stage = SetupStage::RecoveryKit;
                }
            }
            WorkflowMsg::SetupCompleteRecovery => {
                if self.workflows.setup.stage == SetupStage::RecoveryKit {
                    self.workflows.setup.recovery_kit.wipe();
                    self.workflows.setup.stage = SetupStage::Complete;
                    self.workflows.security_prefs.recovery_exported = true;
                    self.enter_vault(cx);
                }
            }
            WorkflowMsg::Integration(msg) => self.handle_integration(msg, cx),
        }
    }

    pub(super) fn leave_settings(&mut self) {
        if self.page == Some(Page::Settings) && self.workflows.settings_tab == SettingsTab::Security
        {
            self.workflows.security_prefs.device = Default::default();
        }
        self.workflows.clear_settings_inputs();
        self.integrations.close_settings_forms();
    }

    fn show_access_form(&mut self, form: Option<AccessForm>, cx: &mut Context<Msg>) {
        if self.store.pin_busy()
            || self.page != Some(Page::Settings)
            || self.workflows.settings_tab != SettingsTab::Security
        {
            return;
        }
        let device = self.store.has_sign_in();
        let closed = self.workflows.security_prefs.form;
        self.workflows.forget_access_drafts();
        let prefs = &mut self.workflows.security_prefs;
        prefs.device = Default::default();
        prefs.form = form;
        prefs.error = None;
        prefs.notice = None;
        cx.focus(match (form, closed) {
            (Some(AccessForm::Password), _) => "change-pass-current",
            (Some(AccessForm::Pin), _) if device => "device-password",
            (Some(AccessForm::Pin), _) => "settings-pin-input",
            (None, Some(AccessForm::Pin)) => "open-pin",
            (None, _) => "open-change-password",
        });
    }

    fn device_pin_action(&mut self, msg: WorkflowMsg, cx: &mut Context<Msg>) {
        if !self.store.has_sign_in()
            || self.store.pin_busy()
            || self.page != Some(Page::Settings)
            || self.workflows.settings_tab != SettingsTab::Security
        {
            return;
        }
        let enabled = self.workflows.security_prefs.pin_enabled;
        let fields = &mut self.workflows.security_prefs.device;
        fields.error = None;
        fields.notice = None;
        match msg {
            WorkflowMsg::DevicePassword(v) => fields.password = v,
            WorkflowMsg::DevicePin(v) if !enabled => fields.pin = v,
            WorkflowMsg::DeviceConfirmation(v) if !enabled => fields.confirm = v,
            WorkflowMsg::DeviceRecovery(v) if enabled => fields.recovery = v,
            WorkflowMsg::SaveDevicePin => {
                if fields.password.is_empty() {
                    fields.error = Some("Enter your master password.".into());
                    return;
                }
                let change = if enabled {
                    if fields.recovery.is_empty() {
                        fields.error = Some("Enter your recovery kit to remove the PIN.".into());
                        return;
                    }
                    backend::PinChange::Remove {
                        password: std::mem::take(&mut fields.password),
                        kit: std::mem::take(&mut fields.recovery),
                    }
                } else {
                    if fields.pin.is_empty() || fields.pin != fields.confirm {
                        fields.error = Some("Enter the same PIN twice.".into());
                        return;
                    }
                    backend::PinChange::Set {
                        password: std::mem::take(&mut fields.password),
                        pin: std::mem::take(&mut fields.pin),
                    }
                };
                *fields = Default::default();
                if self.store.change_pin(change, cx).is_err() {
                    fields.error = Some("The vault is busy. Try again.".into());
                }
            }
            _ => {}
        }
    }

    pub(super) fn finish_pin_change(&mut self, result: worker::Outcome, cx: &mut Context<Msg>) {
        use backend::PinOutcome;
        let prefs = &mut self.workflows.security_prefs;
        prefs.device = Default::default();
        match result {
            Ok(worker::ResultData::Pin(outcome, refreshed)) => {
                prefs.form = None;
                prefs.set_pin_enabled(matches!(outcome, PinOutcome::Enabled));
                prefs.password_first = false;
                prefs.pin_attempts = 0;
                prefs.device.notice = match outcome {
                    PinOutcome::Enabled => None,
                    PinOutcome::Removed {
                        key_changed: false, ..
                    } => Some(
                        "PIN removed. Copies saved while the PIN was enabled still open with it.",
                    ),
                    PinOutcome::Removed {
                        backups_remaining: Some(0),
                        ..
                    } => Some("PIN removed. Your master password and recovery kit still work."),
                    PinOutcome::Removed { .. } => {
                        Some("PIN removed. Older backups may still open with the old PIN.")
                    }
                };
                if prefs.pin_enabled {
                    self.toasts.tell(Said::new("PIN saved"));
                }
                match refreshed {
                    Ok(rows) => self.apply_snapshot(std::sync::Arc::unwrap_or_clone(rows), cx),
                    Err(_) => self.refresh_failed(cx),
                }
            }
            Err(backend::Failure::Denied) => {
                prefs.device.error = Some(
                    if prefs.pin_enabled {
                        "Check your master password and recovery kit."
                    } else {
                        "Check your master password and try again."
                    }
                    .into(),
                )
            }
            Err(backend::Failure::Said(reason)) => {
                prefs.device.error = Some(reason.to_string().into())
            }
            _ => {
                prefs.device.error = Some(
                    "Sesame could not save the PIN change. Lock and reopen your vault to check it."
                        .into(),
                )
            }
        }
    }

    pub(super) fn regenerate_tool_secret(&mut self) {
        self.workflows.tools.slid = false;
        let res = if self.workflows.tools.mode == Tool::Passphrase {
            generate_passphrase(self.workflows.tools.passphrase_opts)
        } else {
            generate_password(self.workflows.tools.password_opts)
        };
        match res {
            Ok(secret) => {
                let tools = &mut self.workflows.tools;
                tools.turn = tools.turn.wrapping_add(1);
                let last = std::mem::replace(&mut tools.generated, secret);
                if tools.sizing {
                    tools.discarded += 1;
                } else if !last.is_empty() {
                    tools.recent.push_front(last);
                    if tools.recent.len() > RECENT_GENERATIONS {
                        tools.recent.truncate(RECENT_GENERATIONS);
                        tools.discarded += 1;
                    }
                }
                tools.error = None;
            }
            Err(err) => {
                let tools = &mut self.workflows.tools;
                tools.generated.wipe();
                tools.discarded += 1;
                tools.error = Some(err);
            }
        }
    }

    pub(super) fn local_secret_for(&self, i: usize, field: SecretField) -> Option<Secret> {
        let login = self.logins.get(i).filter(|l| !l.deleted)?;
        match field {
            SecretField::Username if !login.username.is_empty() => {
                let mut s = Secret::with_capacity(login.username.len());
                s.push_str(&login.username);
                Some(s)
            }
            SecretField::Website if !login.site.is_empty() => {
                let mut s = Secret::with_capacity(login.site.len());
                s.push_str(&login.site);
                Some(s)
            }
            SecretField::CustomField(index) if login.kind == RecordKind::Login => {
                let field = login.options.as_ref()?.custom.get(index)?;
                (field.hidden && !field.value.is_empty()).then(|| field.value.clone())
            }
            SecretField::Password if login.has_password => {
                if let Some(secret) = self.passwords.get(&i) {
                    (!secret.is_empty()).then(|| secret.clone())
                } else {
                    Some(program::demo_password(login))
                }
            }
            other => self
                .workflows
                .field_secrets
                .get(&(i, Workflows::secret_field_key(other)))
                .cloned(),
        }
    }

    pub(super) fn can_copy_setup_kit(&self) -> bool {
        self.store.has_sign_in()
            && self.store.allows_secret_release()
            && self.workflows.setup.stage == SetupStage::RecoveryKit
            && !self.workflows.setup.recovery_kit.is_empty()
    }

    pub(super) fn install_revealed(
        &mut self,
        key: usize,
        field: SecretField,
        secret: Secret,
        cx: &mut Context<Msg>,
    ) {
        let shown = &mut self.workflows.revealed;
        if field == SecretField::SecureNoteBody && self.store.backed_by_vault() {
            if shown.timer.is_none() {
                return;
            }
        } else {
            shown.clear(Some(cx));
            if !shown.arm(cx) {
                return;
            }
        }
        shown.serial = shown.serial.wrapping_add(1);
        shown.key = key;
        shown.field = Some(field);
        shown.value = secret;
        if let Some(login) = self.logins.get(key) {
            let title = login.title.clone();
            self.workflows
                .log_activity(ActivityKind::PasswordRevealed, &title, field.label());
        }
    }

    pub(super) fn deliver_clipboard_release(
        &mut self,
        key: usize,
        field: SecretField,
        secret: Secret,
        cx: &mut Context<Msg>,
    ) {
        if secret.is_empty() {
            return;
        }
        self.workflows.release_armed = true;
        if field.is_sensitive() {
            let clear_after =
                Duration::from_secs(u64::from(self.workflows.security_prefs.clipboard_seconds));
            cx.copy_secret(&secret, Some(clear_after));
        } else {
            cx.copy_text(secret.expose());
        }
        let label = match field {
            SecretField::Username => "Username copied",
            SecretField::Website => "Website copied",
            SecretField::Password => "Password copied",
            _ => "Field copied",
        };
        self.copy
            .begin_from(label, details::CopiedFrom::Secret(key, field));
        if field.is_sensitive() {
            self.copy
                .clears_after(self.workflows.security_prefs.clipboard_seconds.into());
        }
        self.copy.used = Some((key, backend::UseKind::Field));
        if let Some(login) = self.logins.get(key) {
            let title = login.title.clone();
            let kind = if field == SecretField::Password {
                ActivityKind::PasswordCopied
            } else {
                ActivityKind::FieldCopied
            };
            self.copy.record_on_success(kind, title, field.label());
        }
    }

    pub(super) fn collect_export_rows(&self) -> Vec<ImportedLoginRow> {
        self.logins
            .iter()
            .filter(|l| !l.deleted)
            .map(|l| ImportedLoginRow {
                name: l.title.clone(),
                website: l.site.clone(),
                username: l.username.clone(),
                notes: l.notes.clone(),
                folder: l.folder.as_ref().map(|f| f.label().to_owned()),
                tags: l.tags.clone(),
            })
            .collect()
    }

    pub(super) fn sync_totp_timer(&mut self, cx: &mut Context<Msg>) {
        if let Some(timer) = self.workflows.auth.totp_timer.take() {
            cx.cancel(timer);
        }
        if self.wants_codes() && self.store.connected.data.is_some() {
            let now = current_unix_secs();
            self.workflows.auth.now_secs = now;
            self.load_codes(now, cx);
            self.workflows.auth.totp_timer = totp_tick(cx, now.saturating_add(1));
        } else if self.page == Some(Page::Authenticator) && !self.store.backed_by_vault() {
            self.workflows.auth.now_secs = self.workflows.auth.now_secs.max(current_unix_secs());
            let next = self.workflows.auth.now_secs.saturating_add(1);
            self.workflows.auth.totp_timer = totp_tick(cx, next);
        }
    }

    pub(super) fn password_audit(&self) -> (Vec<usize>, Vec<Vec<usize>>) {
        let mut weak = Vec::new();
        let mut by_password: std::collections::BTreeMap<[u8; 20], Vec<usize>> =
            std::collections::BTreeMap::new();
        for (i, login) in self.logins.iter().enumerate() {
            if login.deleted || login.kind != RecordKind::Login {
                continue;
            }
            let live_secret = self
                .passwords
                .get(&i)
                .filter(|s| !s.is_empty())
                .or_else(|| {
                    self.workflows
                        .field_secrets
                        .get(&(i, Workflows::secret_field_key(SecretField::Password)))
                        .filter(|s| !s.is_empty())
                });
            let is_weak = match live_secret {
                Some(sec) => {
                    let (level, _) = evaluate_strength(sec.expose());
                    matches!(
                        level,
                        crate::crypto_util::StrengthLevel::Weak
                            | crate::crypto_util::StrengthLevel::Fair
                    )
                }
                None => login
                    .options
                    .as_ref()
                    .map_or(login.needs_work, |options| options.password_score < 2),
            };
            if is_weak {
                weak.push(i);
            }
            if let Some(sec) = live_secret {
                let digest = crate::crypto_util::sha1(sec.expose().as_bytes());
                by_password.entry(digest).or_default().push(i);
            }
        }
        let reused = by_password
            .into_values()
            .filter(|group| group.len() > 1)
            .collect();
        (weak, reused)
    }

    pub(super) fn sample_findings(&self) -> SampleFindings {
        let (weak, reused) = self.password_audit();
        SampleFindings {
            weak,
            reused: reused.into_iter().flatten().collect(),
            missing: self
                .logins
                .iter()
                .enumerate()
                .filter(|(_, l)| !l.deleted && l.kind == RecordKind::Login && l.site.is_empty())
                .map(|(i, _)| i)
                .collect(),
            duplicates: self.duplicate_login_groups(),
        }
    }

    pub(super) fn recompute_findings(&mut self) {
        if self.store.backed_by_vault() {
            self.findings_count = 0;
            let breached = self.breached_logins();
            for (key, login) in Rc::make_mut(&mut self.logins)
                .iter_mut()
                .enumerate()
                .filter(|(_, row)| !row.deleted && row.kind == RecordKind::Login)
            {
                let Some(options) = login.options.as_ref() else {
                    continue;
                };
                let flag = findings::needs_a_look(&options.issue_kinds) || breached.contains(&key);
                let score = options.password_score;
                self.findings_count += usize::from(flag);
                if login.needs_work != flag || login.score != score {
                    let row = Rc::make_mut(login);
                    row.needs_work = flag;
                    row.score = score;
                }
            }
            return;
        }
        let found = self.sample_findings();
        self.findings_count = 0;
        for (key, login) in Rc::make_mut(&mut self.logins)
            .iter_mut()
            .enumerate()
            .filter(|(_, row)| !row.deleted && row.kind == RecordKind::Login)
        {
            let issues = found.issues(key);
            let flag = findings::needs_a_look(&issues);
            self.findings_count += usize::from(flag);
            let known = login.options.as_ref().map(|options| &options.issue_kinds);
            if login.needs_work != flag || known.is_some_and(|known| *known != issues) {
                let row = Rc::make_mut(login);
                row.needs_work = flag;
                if let Some(options) = &mut row.options {
                    options.issue_kinds = issues;
                }
            }
        }
    }

    pub(super) fn strength_label_for(&self, text: &str) -> (&'static str, u8) {
        let (lvl, score) = evaluate_strength(text);
        (lvl.label(), score)
    }
}

#[cfg(test)]
pub(crate) mod tests;
