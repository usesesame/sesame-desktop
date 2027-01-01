use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    pub revision: u64,
    pub epoch: u64,
}

#[derive(Clone, PartialEq, Eq)]
pub enum Version {
    History(String),
    Trash(String),
}

#[derive(Clone)]
pub struct SavedVersion {
    pub item_id: String,
    pub kind: Option<RecordKind>,
    pub restored: bool,
    pub removed: bool,
    pub in_trash: bool,
    pub deleted_at: Option<u64>,
    pub version: Version,
    pub title: String,
    pub changed: String,
    pub when: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Provider {
    #[default]
    SimpleLogin,
    Addy,
}

#[derive(Clone, PartialEq, Eq)]
pub struct LocalBackup {
    pub external: bool,
    pub name: String,
    pub bytes: u64,
    pub modified: u128,
    pub when: String,
}

#[derive(Clone)]
pub struct BackupInfo {
    pub file: LocalBackup,
    pub revision: u64,
    pub logins: usize,
}

#[derive(Clone, PartialEq, Eq)]
pub struct BrowserChange {
    pub id: String,
    pub title: String,
    pub host: String,
    pub new_login: bool,
    pub can_revert: bool,
    pub superseded: bool,
    pub item_id: String,
    pub username: String,
    pub not_filled: bool,
    pub days_left: Option<u32>,
    pub urgent: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncAction {
    Link,
    Pair,
    Unlink,
    Create,
    Run,
    Devices,
    Leave,
    Join,
    AddDevice,
    AddOlderDevice,
    Resolve,
    TurnOff,
    RemoveDevice(u64),
    RotateKey,
    UpgradeKey,
    TakeKey,
    RecheckHistory,
    StopJoining,
    ResetRemote,
    ListCopies,
    RestoreCopy(usize),
}

impl SyncAction {
    pub fn target(self, details: &SyncDetails) -> Option<&str> {
        match self {
            Self::RemoveDevice(index) => details
                .devices
                .iter()
                .find(|row| row.index == index)
                .map(|row| row.id.as_str()),
            Self::RestoreCopy(index) => details
                .copies
                .as_ref()?
                .get(index)
                .filter(|copy| copy.restorable)
                .map(|copy| copy.name.as_str()),
            _ => None,
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct SyncDevice {
    pub id: String,
    pub label: String,
    pub index: u64,
    pub local: bool,
    pub approved: bool,
    pub upgraded: bool,
}

#[derive(Clone, PartialEq, Eq)]
pub struct SyncCopy {
    pub name: String,
    pub description: String,
    pub restorable: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncTone {
    Fine,
    Busy,
    Trouble,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncHeadline {
    pub label: String,
    pub tone: SyncTone,
    pub needs_attention: bool,
}

impl SyncHeadline {
    pub(crate) fn words(&self) -> &str {
        self.label
            .split_once(" · ")
            .map_or(self.label.as_str(), |(_, words)| words)
    }
}

#[derive(Clone, Default)]
pub struct SyncDetails {
    pub linked: Option<String>,
    pub server: Option<OwnServer>,
    pub enrolled: bool,
    pub holds_records: bool,
    pub resume_join: bool,
    pub conflict: Option<i64>,
    pub pairing: bool,
    pub revision: u64,
    pub unsynced: bool,
    pub headline: Option<SyncHeadline>,
    pub problem: Option<String>,
    pub forget: Option<&'static str>,
    pub older_keys: bool,
    pub checks: Vec<String>,
    pub devices: Vec<SyncDevice>,
    pub copies: Option<Vec<SyncCopy>>,
    pub needs_key: bool,
    pub fork: bool,
    pub verified_devices: bool,
    pub rollback: Option<(u64, u64)>,
}

impl std::fmt::Debug for SyncDetails {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SyncDetails")
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OwnServer {
    pub address: String,
    pub name: String,
    pub fingerprint: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerCheck {
    pub server: OwnServer,
    pub fingerprint_in_link: bool,
    pub plain_http: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AccountHealth {
    #[default]
    Good,
    Waiting,
    Trouble,
    Ended,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanAction {
    pub label: &'static str,
    pub url: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct PlanLine {
    pub title: String,
    pub detail: String,
    pub action: Option<PlanAction>,
    pub payment_due: bool,
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct AccountView {
    pub health: AccountHealth,
    pub label: &'static str,
    pub detail: String,
    pub device: String,
    pub name: Option<String>,
    pub plan: Option<PlanLine>,
    pub sync_off: bool,
}

impl std::fmt::Debug for AccountView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("AccountView")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReportLink {
    Account,
    Anonymous,
    OwnServer,
    Unknown,
}

pub struct Report {
    pub id: String,
    pub text: std::sync::Arc<str>,
    pub left_out: u64,
    pub link: ReportLink,
    pub can_send: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReportReceipt {
    pub code: String,
    pub notes: Vec<String>,
    pub support: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrowserFamily {
    #[cfg(target_os = "linux")]
    Chromium,
    #[cfg(target_os = "linux")]
    Brave,
    #[cfg(target_os = "linux")]
    Vivaldi,
    #[cfg(target_os = "linux")]
    Helium,
    Firefox,
    Chrome,
    Edge,
}
impl BrowserFamily {
    pub fn name(self) -> &'static str {
        match self {
            #[cfg(target_os = "linux")]
            Self::Chromium => "Chromium",
            #[cfg(target_os = "linux")]
            Self::Brave => "Brave",
            #[cfg(target_os = "linux")]
            Self::Vivaldi => "Vivaldi",
            #[cfg(target_os = "linux")]
            Self::Helium => "Helium",
            Self::Chrome => "Google Chrome",
            Self::Firefox => "Firefox",
            Self::Edge => "Microsoft Edge",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Registration {
    Available,
    Registered,
    Occupied,
}

#[derive(Clone, Default)]
pub struct BreachSummary {
    pub running: bool,
    pub finished: bool,
    pub message: String,
    pub findings: Vec<(String, u32)>,
}
impl std::fmt::Debug for BreachSummary {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("BreachSummary")
    }
}

#[derive(Clone, Default)]
pub struct SiteIcons {
    pub generation: u64,
    pub enabled: bool,
    pub loading: bool,
    pub count: usize,
    pub bytes: u64,
    pub images: crate::SiteImages,
}
impl std::fmt::Debug for SiteIcons {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SiteIcons")
    }
}

#[derive(Clone)]
pub struct NewKit {
    pub kit: Secret,
    pub note: String,
    pub warning: Option<String>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct KitRequest {
    pub requested: String,
    pub ready_on: String,
    pub ready: bool,
    pub time_confirmed: bool,
}

pub enum KeyChange {
    Password {
        current: Secret,
        kit: Secret,
        next: Secret,
    },
    RequestKit(Secret),
    CancelRequest,
    IssueKit {
        proof: Secret,
        prune: bool,
    },
    KitSaved,
    AskPassword(bool, Secret),
    AllowCapture(bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UseKind {
    Field,
    Code,
    Website,
}

#[derive(Clone, PartialEq, Eq)]
pub struct ImportedField {
    pub label: String,
    pub value: String,
    pub secret: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardEnds {
    Expired,
    Soon,
}

#[derive(Clone)]
pub struct DuplicateLogin {
    pub id: String,
    pub title: String,
    pub site: String,
    pub username: String,
    pub reason: &'static str,
}

#[derive(Clone, Default)]
pub struct ItemExtra {
    pub card: Option<CardEnds>,
    pub used: u32,
    pub changed: u32,
    pub imported: Vec<ImportedField>,
}

#[derive(Clone, Default)]
pub struct BackupHealth {
    pub exported: Option<(u64, String)>,
    pub verified: Option<(u64, String)>,
}

#[derive(Clone, Default)]
pub struct DesktopServices {
    pub extras: std::collections::HashMap<String, ItemExtra>,
    pub rollback: Option<(u64, u64)>,
    pub update_checks: Option<bool>,
    pub new_kit: Option<NewKit>,
    pub kit_unsaved: bool,
    pub kit_request: Option<KitRequest>,
    pub asks_password: bool,
    pub screen_capture: Option<bool>,
    pub timeouts: Option<(u32, u32)>,
    pub diagnostics: Option<usize>,
    pub backup_health: Option<BackupHealth>,
    pub duplicates: Vec<Vec<DuplicateLogin>>,
    pub two_factor: Vec<String>,
    pub two_factor_total: usize,
    pub row_keys: std::collections::HashMap<std::sync::Arc<str>, usize>,
    pub icons: SiteIcons,
    pub sync: Option<SyncDetails>,
    pub browser_ready: bool,
    pub browser_paired: bool,
    pub browser_unseen: bool,
    pub browser_problem: Option<BrowserProblem>,
    pub breach: BreachSummary,
    pub hello_enabled: Option<bool>,
    pub pin_enabled: Option<bool>,
    pub registrations: Vec<(BrowserFamily, Registration)>,
    pub pairing: Option<String>,
    pub pairing_expires: Option<std::time::Instant>,
    pub cli_ready: bool,
    pub sync_unseen: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BrowserProblem {
    HelperMissing,
    ServedElsewhere,
    Stopped,
    Files,
    Registration(Vec<BrowserFamily>),
}

impl BrowserProblem {
    pub fn can_repair(&self) -> bool {
        matches!(self, Self::Files | Self::Registration(_))
    }
}

#[derive(Clone)]
pub struct Services {
    pub desktop: DesktopServices,
    pub pending: Option<Vec<BrowserChange>>,
    pub terminal_requests: Vec<String>,
    pub backups: Option<Vec<LocalBackup>>,
    pub verified: Option<BackupInfo>,
    pub stamp: Stamp,
    pub history: Vec<SavedVersion>,
    pub trash: Vec<SavedVersion>,
    pub excluded: Vec<String>,
    pub provider: Option<Provider>,
    pub alias_domain: String,
    pub name_site: bool,
    pub terminals: Vec<String>,
}

#[derive(Clone)]
pub struct Preview {
    pub title: String,
    pub detail: String,
}

pub enum FileChange {
    Attach,
    Save(String),
    Remove(String),
}

pub use sesame_core::imports::KEEPASS_DATABASE;

pub const IMPORT_SOURCES: &[(&str, &str)] = &[
    ("bitwarden-json", "Bitwarden JSON"),
    ("bitwarden-csv", "Bitwarden CSV"),
    ("onepassword-csv", "1Password CSV"),
    ("apple-csv", "Apple Passwords CSV"),
    ("chrome-csv", "Chrome CSV"),
    ("firefox-csv", "Firefox CSV"),
    ("edge-csv", "Edge CSV"),
    ("brave-csv", "Brave CSV"),
    ("google-csv", "Google CSV"),
    (KEEPASS_DATABASE, "KeePassXC"),
    ("keepass-csv", "KeePass CSV"),
    ("proton-pass-csv", "Proton Pass CSV"),
    ("lastpass-csv", "LastPass CSV"),
    ("dashlane-csv", "Dashlane CSV"),
    ("keeper-csv", "Keeper CSV"),
    ("nordpass-csv", "NordPass CSV"),
    ("aegis-json", "Aegis JSON"),
    ("2fas-json", "2FAS JSON"),
    ("otpauth-txt", "Authenticator links TXT"),
];

pub struct ImportGroup {
    pub label: &'static str,
    pub count: usize,
    pub reasons: Vec<(&'static str, usize)>,
}

pub struct ImportPlan {
    pub source: &'static str,
    pub file: String,
    pub codes: bool,
    pub encrypted: bool,
    pub from_keepass: bool,
    pub supplied: usize,
    pub groups: Vec<ImportGroup>,
    pub left_out: usize,
    pub notes: Vec<String>,
    pub counts: Vec<(&'static str, usize)>,
    pub already_saved: usize,
    pub documents_already_saved: usize,
    pub total: usize,
    pub cancel: Box<dyn Fn() + Send + Sync>,
}
impl Drop for ImportPlan {
    fn drop(&mut self) {
        (self.cancel)()
    }
}

pub struct ActivityRow {
    pub seq: u64,
    pub day: String,
    pub date: String,
    pub time: String,
    pub before: String,
    pub title: String,
    pub after: Option<String>,
    pub note: String,
    pub refused: bool,
    pub item: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ActivityQuery {
    pub offset: u32,
    pub limit: u32,
    pub refused: bool,
    pub item: Option<String>,
}

pub struct ActivityPage {
    pub query: ActivityQuery,
    pub since: Option<String>,
    pub total: u32,
    pub rows: Vec<ActivityRow>,
    pub notice: Option<String>,
    pub retention_days: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportFormat {
    Backup,
    Csv,
    Json,
}

pub enum Change {
    RecordUse(String, UseKind),
    RestoreItems(Vec<String>),
    NoRecoveryOptions(String),
    SaveTimeouts(u32, u32),
    KeepOlderVault,
    UpdateChecks(bool),
    DeleteLocalVault(Secret),
    SaveKit(Secret, Secret),
    Key(KeyChange),
    Sync {
        action: SyncAction,
        target: Option<String>,
        proof: Secret,
        code: Secret,
        server: String,
        fingerprint: String,
        label: String,
    },
    EnableWebsiteIcons(Secret),
    StopWebsiteIcons {
        clear: bool,
    },
    BreachCheck(Option<Secret>),
    StopBreachCheck,
    CheckLogin(String, Option<Secret>),
    SetHello(bool, Secret),
    RepairBrowser,
    RegisterBrowser(BrowserFamily, bool),
    StartPairing,
    CancelPairing(String),
    ForgetBrowsers(Secret),
    Export(ExportFormat, Secret),
    SetRetention(u32, Secret),
    NoteLock(String, bool, Secret),
    MergeLogins(Box<sesame_core::MergeDuplicateLoginsRequest>, Secret),
    ClearActivity(Secret),
    ResolveBrowser {
        offer: BrowserChange,
        undo: bool,
    },
    Purge {
        shown: Vec<(String, u64)>,
        all: bool,
        proof: Secret,
    },
    Import {
        plan: std::sync::Arc<ImportPlan>,
        proof: Secret,
        include_duplicates: bool,
    },
    Document {
        id: String,
        action: FileChange,
        proof: Secret,
    },
    SaveItem {
        target: Option<String>,
        kind: super::RecordKind,
        title: String,
        fields: super::ItemDraft,
        proof: Secret,
    },
    CreateNote {
        title: String,
        body: Secret,
        locked: bool,
        tags: String,
        proof: Secret,
    },
    Restore(Version),
    Exclude(String),
    Allow(String),
    SaveAlias(Provider, Secret, String, bool),
    RemoveAlias,
    ForgetTerminals,
    Backup,
    ClearDiagnostics,
    CheckAccount,
    SyncNoticeSeen,
    BrowserStepSeen,
    PickBackup,
    VerifyBackup(LocalBackup, Secret),
    RestoreBackup {
        file: LocalBackup,
        proof: Secret,
        secret: Secret,
        allow_older: bool,
    },
}

#[derive(Clone)]
pub struct CurrentCode {
    pub id: String,
    pub title: String,
    pub site: String,
    pub value: Secret,
    pub period: u64,
    pub expires_at: u64,
}
