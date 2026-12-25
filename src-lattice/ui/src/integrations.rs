use super::*;
use crate::crypto_util::generate_recovery_kit;

pub const DEFAULT_QUICK_ACCESS_SHORTCUT: &str = "Ctrl+Alt+S";

pub fn validate_custom_server_url(raw: &str) -> Result<String, &'static str> {
    if raw.chars().any(char::is_control) {
        return Err("Server URL cannot contain spaces or control characters.");
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Enter a custom server URL.");
    }
    if trimmed.chars().any(char::is_whitespace) {
        return Err("Server URL cannot contain spaces or control characters.");
    }
    let Some(rest) = trimmed.strip_prefix("https://") else {
        return Err("Custom server URL must start with https://.");
    };
    let host_part = rest.trim_end_matches('/');
    if host_part.is_empty() || host_part.contains(['/', '\\', '?', '#', '@']) {
        return Err(
            "Enter an origin URL such as https://vault.example without a path or credentials.",
        );
    }
    let mut host_port = host_part.split(':');
    let host = host_port.next().unwrap_or_default();
    if let Some(port) = host_port.next()
        && (port.is_empty()
            || host_port.next().is_some()
            || !port.chars().all(|c| c.is_ascii_digit())
            || port.parse::<u16>().ok().filter(|&p| p > 0).is_none())
    {
        return Err("Enter a valid server port.");
    }
    if host.is_empty()
        || host.starts_with('.')
        || host.ends_with('.')
        || host.contains("..")
        || (!host.contains('.') && host != "localhost")
    {
        return Err("Enter a valid server hostname.");
    }
    Ok(format!("https://{host_part}"))
}

pub fn validate_external_url(raw: &str) -> Result<String, &'static str> {
    if raw.chars().any(char::is_control) {
        return Err("External URL cannot contain spaces or control characters.");
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("No link destination provided.");
    }
    if trimmed.chars().any(char::is_whitespace) {
        return Err("External URL cannot contain spaces or control characters.");
    }
    let rest = if let Some(r) = trimmed.strip_prefix("https://") {
        r
    } else if let Some(r) = trimmed.strip_prefix("http://") {
        r
    } else {
        return Err("Only http:// and https:// links can be opened.");
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if host.is_empty() || host.contains(['@', '\\']) {
        return Err("Link must point to a valid host without embedded credentials.");
    }
    Ok(trimmed.to_owned())
}

pub fn normalize_site_url(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if let Some(idx) = trimmed.find(':') {
        let prefix = &trimmed[..idx];
        let rest = &trimmed[idx + 1..];
        let has_scheme_chars = !prefix.is_empty()
            && !prefix.contains('.')
            && prefix
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-'));
        let looks_like_port = !rest.starts_with("//")
            && rest
                .split(['/', '?', '#'])
                .next()
                .is_some_and(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()));
        if has_scheme_chars && !looks_like_port {
            return trimmed.to_owned();
        }
    }
    format!("https://{trimmed}")
}

pub fn validate_quick_access_shortcut(raw: &str) -> Result<String, &'static str> {
    if raw.chars().any(char::is_control) {
        return Err("Enter a shortcut such as Ctrl+Alt+S.");
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Enter a shortcut such as Ctrl+Alt+S.");
    }
    let parts: Vec<&str> = trimmed
        .split('+')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect();
    if parts.len() < 2 {
        return Err("Shortcut requires at least one modifier and one key.");
    }
    let mut mods = Vec::new();
    let mut key: Option<String> = None;
    for part in parts {
        match part.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => {
                if !mods.contains(&"Ctrl") {
                    mods.push("Ctrl");
                }
            }
            "alt" | "option" => {
                if !mods.contains(&"Alt") {
                    mods.push("Alt");
                }
            }
            "shift" => {
                if !mods.contains(&"Shift") {
                    mods.push("Shift");
                }
            }
            "super" | "cmd" | "meta" | "win" => {
                if !mods.contains(&"Super") {
                    mods.push("Super");
                }
            }
            other => {
                if key.is_some() {
                    return Err("Shortcut may contain only one main key.");
                }
                if (other.chars().count() == 1 && other.chars().all(|c| c.is_ascii_alphanumeric()))
                    || matches!(
                        other,
                        "f1" | "f2"
                            | "f3"
                            | "f4"
                            | "f5"
                            | "f6"
                            | "f7"
                            | "f8"
                            | "f9"
                            | "f10"
                            | "f11"
                            | "f12"
                    )
                {
                    key = Some(other.to_ascii_uppercase());
                } else {
                    return Err("Unsupported key in shortcut.");
                }
            }
        }
    }
    let Some(main_key) = key else {
        return Err("Shortcut requires a non-modifier key.");
    };
    if mods.is_empty() {
        return Err("Shortcut requires at least one modifier key.");
    }
    let normalized = format!("{}+{main_key}", mods.join("+"));
    if latticeui::platform::shell::parse_shortcut(&normalized).is_err() {
        return Err("Shortcut requires Ctrl, Alt, or Super with a letter, digit, or function key.");
    }
    if matches!(
        normalized.as_str(),
        "Ctrl+C"
            | "Ctrl+V"
            | "Ctrl+X"
            | "Ctrl+L"
            | "Ctrl+K"
            | "Ctrl+J"
            | "Ctrl+N"
            | "Ctrl+E"
            | "Ctrl+F"
            | "Super+N"
            | "Super+E"
            | "Super+F"
            | "Ctrl+T"
            | "Ctrl+Q"
            | "Super+L"
            | "Super+K"
            | "Super+J"
            | "Alt+F4"
    ) {
        return Err("That shortcut conflicts with a system or Sesame command.");
    }
    Ok(normalized)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrowserApprovalKind {
    LoginFill,
    IdentityFill,
    CardFill,
    TotpFill,
    SaveLogin,
    ChangeLogin,
    CreateLogin,
    Unlock,
}

impl BrowserApprovalKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::LoginFill => "Login fill",
            Self::IdentityFill => "Identity fill",
            Self::CardFill => "Card fill",
            Self::TotpFill => "Authenticator code fill",
            Self::SaveLogin => "Save new login",
            Self::ChangeLogin => "Update saved login",
            Self::CreateLogin => "Create login",
            Self::Unlock => "Unlock for browser",
        }
    }

    pub fn question(self, site: &str) -> String {
        match self {
            Self::LoginFill | Self::IdentityFill | Self::CardFill => format!("Fill {site}?"),
            Self::TotpFill => format!("Fill a one-time code on {site}?"),
            Self::SaveLogin => "Save this login?".into(),
            Self::ChangeLogin => "Update this login?".into(),
            Self::CreateLogin => format!("Create a login for {site}?"),
            Self::Unlock => format!("Unlock Sesame for {site}?"),
        }
    }

    pub fn action(self) -> &'static str {
        match self {
            Self::LoginFill => "Fill login",
            Self::IdentityFill => "Fill identity",
            Self::CardFill => "Fill card",
            Self::TotpFill => "Fill code",
            Self::SaveLogin => "Save login",
            Self::ChangeLogin => "Update login",
            Self::CreateLogin => "Create login",
            Self::Unlock => "Unlock",
        }
    }

    pub fn record(self) -> backend::RecordKind {
        match self {
            Self::IdentityFill => backend::RecordKind::Identity,
            Self::CardFill => backend::RecordKind::Card,
            _ => backend::RecordKind::Login,
        }
    }

    pub fn supports_never_save(self) -> bool {
        matches!(self, Self::SaveLogin | Self::CreateLogin)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApprovalDecision {
    Approve,
    Decline,
    NeverSave,
}

#[derive(Clone, Debug)]
pub struct PendingBrowserApproval {
    pub id: u64,
    pub kind: BrowserApprovalKind,
    pub origin: String,
    pub summary: String,
}

#[derive(Clone, Debug)]
pub struct PendingBrowserChange {
    pub id: u64,
    pub origin: String,
    pub title: String,
    pub detail: String,
}

#[derive(Clone, Debug)]
pub struct SyncDevice {
    pub id: String,
    pub name: String,
    pub key_version: u32,
    pub current: bool,
}

#[derive(Clone, Debug)]
pub struct ConflictBackup {
    pub id: String,
    pub created_at: String,
    pub summary: String,
    pub restored: bool,
}

#[derive(Default)]
pub enum KeyRotationStage {
    #[default]
    Idle,
    Prepared {
        new_kit: Secret,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ForkChoice {
    KeepLocal,
    UseRemote,
}

#[derive(Clone, Debug)]
pub struct PendingTerminalRequest {
    pub id: u64,
    pub command: String,
    pub item_label: String,
}

#[derive(Clone, Debug)]
pub struct TerminalPermission {
    pub id: String,
    pub label: String,
    pub scope: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateStatus {
    UnsupportedOnLinux,
    Idle,
    Checking,
    UpToDate,
    Available {
        version: String,
        receipt_verified: bool,
    },
    Cancelled,
}

#[derive(Clone, Debug)]
pub enum IntegrationMsg {
    AccountLinkDefault,
    AccountCustomInput(String),
    AccountInspectCustom,
    AccountLinkCustom,
    AccountDisconnect,

    SyncEnable,
    SyncNow,
    SyncDisable,
    SyncRequestReset,
    SyncConfirmReset,
    SyncCancelReset,
    SyncGeneratePairing,
    SyncCancelPairing,
    SyncJoinCodeInput(Secret),
    SyncApprovePairing,
    SyncRemoveDevice(String),
    SyncPrepareKeyRotation,
    SyncConfirmKeyRotation,
    SyncCancelKeyRotation,
    SyncUpgradeDeviceKey(String),
    SyncCheckFork,
    SyncResolveFork(ForkChoice),
    SyncRestoreConflictBackup(String),

    BrowserRepair,
    BrowserTogglePair,
    BrowserNeverSaveInput(String),
    BrowserAddNeverSave,
    BrowserRemoveNeverSave(String),
    BrowserRequestApproval(BrowserApprovalKind, String, String),
    BrowserResolveApproval(u64, ApprovalDecision),
    BrowserKeepPendingChange(u64),
    BrowserGoBackPendingChange(u64),
    BrowserDiscardPendingChange(u64),

    AliasSetup(bool),
    AliasProvider(String),
    AliasEndpoint(String),
    AliasToken(Secret),
    AliasSave,
    AliasRemove,
    AliasDraftLabel(String),
    AliasCreate,

    TerminalOptions,
    TerminalToggle,
    TerminalClipboardSecs(u32),
    TerminalEnqueue(String, String),
    TerminalResolve(u64, bool),
    TerminalRevokePermission(String),
    TerminalForgetAll,

    ShellToggleTray,
    ShellToggleAutostart,
    ShellToggleMinimized,
    ShellEditShortcut(bool),
    ShellShortcutInput(String),
    ShellApplyShortcut,

    UpdateCheck,
    UpdateCancel,
    OpenExternalUrl(String),
}

#[derive(Default)]
pub(super) struct AccountState {
    pub(super) linked: bool,
    pub(super) account_label: Option<String>,
    pub(super) server_url: String,
    pub(super) custom_server_input: String,
    pub(super) inspected_server: Option<String>,
    pub(super) is_custom_server: bool,
    pub(super) notice: Option<String>,
    pub(super) error: Option<&'static str>,
}

pub(super) struct SyncState {
    pub(super) server_offers_sync: bool,
    pub(super) enabled: bool,
    pub(super) last_sync: Option<String>,
    pub(super) sync_count: u64,
    pub(super) reset_confirm: bool,
    pub(super) devices: Vec<SyncDevice>,
    pub(super) next_device_id: u64,
    pub(super) pairing_code: Option<Secret>,
    pub(super) join_code_input: Secret,
    pub(super) key_rotation: KeyRotationStage,
    pub(super) fork_detected: bool,
    pub(super) fork_local_summary: String,
    pub(super) fork_remote_summary: String,
    pub(super) conflict_backups: Vec<ConflictBackup>,
    pub(super) notice: Option<String>,
    pub(super) error: Option<&'static str>,
}

impl Default for SyncState {
    fn default() -> Self {
        Self {
            server_offers_sync: true,
            enabled: false,
            last_sync: None,
            sync_count: 0,
            reset_confirm: false,
            devices: vec![
                SyncDevice {
                    id: "dev-local".into(),
                    name: "This desktop".into(),
                    key_version: 2,
                    current: true,
                },
                SyncDevice {
                    id: "dev-laptop".into(),
                    name: "Work laptop".into(),
                    key_version: 1,
                    current: false,
                },
            ],
            next_device_id: 3,
            pairing_code: None,
            join_code_input: Secret::new(),
            key_rotation: KeyRotationStage::Idle,
            fork_detected: false,
            fork_local_summary: String::new(),
            fork_remote_summary: String::new(),
            conflict_backups: Vec::new(),
            notice: None,
            error: None,
        }
    }
}

pub(super) struct BrowserState {
    pub(super) installed: bool,
    pub(super) paired: bool,
    pub(super) paired_browser: Option<String>,
    pub(super) never_save_sites: Vec<String>,
    pub(super) never_save_input: String,
    pub(super) pending_approval: Option<PendingBrowserApproval>,
    pub(super) pending_changes: Vec<PendingBrowserChange>,
    pub(super) resolved_count: u64,
    pub(super) next_id: u64,
    pub(super) notice: Option<String>,
    pub(super) error: Option<&'static str>,
}

impl Default for BrowserState {
    fn default() -> Self {
        Self {
            installed: true,
            paired: false,
            paired_browser: None,
            never_save_sites: vec!["https://intranet.example".into()],
            never_save_input: String::new(),
            pending_approval: None,
            pending_changes: vec![PendingBrowserChange {
                id: 1,
                origin: "https://harbor.example".into(),
                title: "Harbor Bank".into(),
                detail: "Updated username from alex@old.test to alex@home.test".into(),
            }],
            resolved_count: 0,
            next_id: 2,
            notice: None,
            error: None,
        }
    }
}

pub(super) struct AliasState {
    pub(super) editing: bool,
    pub(super) provider: String,
    pub(super) endpoint: String,
    pub(super) token_input: Secret,
    pub(super) saved_token: Secret,
    pub(super) configured: bool,
    pub(super) draft_label: String,
    pub(super) fail_next_create: bool,
    pub(super) created_aliases: Vec<String>,
    pub(super) notice: Option<String>,
    pub(super) error: Option<&'static str>,
}

impl AliasState {
    fn close_form(&mut self) {
        self.editing = false;
        self.token_input.wipe();
        self.draft_label.clear();
        self.error = None;
        self.notice = None;
        if !self.configured {
            *self = Self::default();
        }
    }

    pub(super) fn create(&mut self, label: &str) -> Result<String, &'static str> {
        if !self.configured {
            return Err("Save email alias settings before creating an alias.");
        }
        if label.trim().is_empty() {
            return Err("Enter a label for the new alias.");
        }
        if std::mem::take(&mut self.fail_next_create) {
            return Err("Alias service unreachable. Draft preserved for retry.");
        }
        let slug = label
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .take(16)
            .collect::<String>()
            .to_ascii_lowercase();
        let alias = format!(
            "{}.{}@alias.example",
            if slug.is_empty() { "item" } else { &slug },
            self.created_aliases.len() + 101
        );
        self.created_aliases.insert(0, alias.clone());
        Ok(alias)
    }
}

impl Default for AliasState {
    fn default() -> Self {
        Self {
            editing: false,
            provider: "SimpleLogin".into(),
            endpoint: "https://app.simplelogin.io".into(),
            token_input: Secret::new(),
            saved_token: Secret::new(),
            configured: false,
            draft_label: String::new(),
            fail_next_create: false,
            created_aliases: Vec::new(),
            notice: None,
            error: None,
        }
    }
}

pub(super) struct TerminalState {
    pub(super) options: bool,
    pub(super) enabled: bool,
    pub(super) clipboard_clear_secs: u32,
    pub(super) pending_request: Option<PendingTerminalRequest>,
    pub(super) permissions: Vec<TerminalPermission>,
    pub(super) next_id: u64,
    pub(super) notice: Option<String>,
}

impl Default for TerminalState {
    fn default() -> Self {
        Self {
            enabled: true,
            options: false,
            clipboard_clear_secs: 30,
            pending_request: None,
            permissions: Vec::new(),
            next_id: 1,
            notice: None,
        }
    }
}

pub(super) struct ShellPrefs {
    pub(super) tray_enabled: bool,
    pub(super) registration_pending: bool,
    pub(super) autostart_enabled: bool,
    pub(super) start_minimized: bool,
    pub(super) quick_access_shortcut: String,
    pub(super) shortcut_editing: bool,
    pub(super) restoring_shortcut: bool,
    pub(super) shortcut_input: String,
    pub(super) shortcut_error: Option<&'static str>,
    pub(super) notice: Option<String>,
}

impl Default for ShellPrefs {
    fn default() -> Self {
        Self {
            tray_enabled: true,
            registration_pending: false,
            autostart_enabled: false,
            start_minimized: false,
            quick_access_shortcut: DEFAULT_QUICK_ACCESS_SHORTCUT.into(),
            shortcut_editing: false,
            restoring_shortcut: false,
            shortcut_input: DEFAULT_QUICK_ACCESS_SHORTCUT.into(),
            shortcut_error: None,
            notice: None,
        }
    }
}

pub(super) struct AboutState {
    pub(super) checking: Option<Arc<()>>,
    pub(super) progress: Option<crate::approval::UpdateProgress>,
    pub(super) confirmed: Option<String>,
    pub(super) update_message: Option<String>,
    pub(super) available: Option<String>,
    pub(super) updates_supported: bool,
    pub(super) update_status: UpdateStatus,
    pub(super) last_opened_url: Option<String>,
    pub(super) link_error: Option<&'static str>,
}

impl Default for AboutState {
    fn default() -> Self {
        let updates_supported = !cfg!(target_os = "linux");
        Self {
            updates_supported,
            checking: None,
            progress: None,
            confirmed: None,
            update_message: None,
            available: None,
            update_status: if updates_supported {
                UpdateStatus::Idle
            } else {
                UpdateStatus::UnsupportedOnLinux
            },
            last_opened_url: None,
            link_error: None,
        }
    }
}

impl AboutState {
    pub(super) fn waits_for(&self, token: &std::sync::Weak<()>) -> bool {
        self.checking
            .as_ref()
            .is_some_and(|current| std::sync::Weak::ptr_eq(&Arc::downgrade(current), token))
    }
}

#[derive(Default)]
pub(super) struct Integrations {
    pub(super) account: AccountState,
    pub(super) sync: SyncState,
    pub(super) browser: BrowserState,
    pub(super) aliases: AliasState,
    pub(super) terminal: TerminalState,
    pub(super) shell: ShellPrefs,
    pub(super) about: AboutState,
}

impl Integrations {
    pub(super) fn attached() -> Self {
        let mut s = Self::default();
        s.sync.server_offers_sync = false;
        s.sync.devices.clear();
        s.sync.next_device_id = 1;
        s.browser.installed = false;
        s.browser.paired = false;
        s.browser.paired_browser = None;
        s.browser.never_save_sites.clear();
        s.browser.pending_changes.clear();
        s.terminal.enabled = false;
        s.terminal.permissions.clear();
        s
    }

    pub(super) fn has_active_approval(&self) -> bool {
        self.browser.pending_approval.is_some() || self.terminal.pending_request.is_some()
    }

    pub(super) fn close_settings_forms(&mut self) {
        self.terminal.options = false;
        self.aliases.close_form();
        self.shell.shortcut_editing = false;
        self.shell
            .shortcut_input
            .clone_from(&self.shell.quick_access_shortcut);
        self.shell.shortcut_error = None;
        self.shell.notice = None;
    }

    pub(super) fn wipe_transient(&mut self) {
        self.about.checking = None;
        self.about.progress = None;
        self.about.update_message = None;
        self.close_settings_forms();
        self.browser.pending_approval = None;
        self.terminal.pending_request = None;
        self.aliases = AliasState::default();
        if let Some(mut code) = self.sync.pairing_code.take() {
            code.wipe();
        }
        self.sync.join_code_input.wipe();
        self.sync.reset_confirm = false;
        if let KeyRotationStage::Prepared { mut new_kit } =
            std::mem::take(&mut self.sync.key_rotation)
        {
            new_kit.wipe();
        }
    }

    pub(super) fn retire_all(&mut self) {
        self.wipe_transient();
        self.browser.pending_changes.clear();
        self.browser.never_save_input.clear();
        self.terminal.permissions.clear();
        self.account.custom_server_input.clear();
        self.account.inspected_server = None;
        self.about.last_opened_url = None;
        self.about.link_error = None;
    }
}

impl Desktop {
    pub(super) fn handle_integration(&mut self, msg: IntegrationMsg, cx: &mut Context<Msg>) {
        if self.store.backed_by_vault() {
            match msg {
                IntegrationMsg::AccountLinkDefault
                | IntegrationMsg::AccountInspectCustom
                | IntegrationMsg::AccountLinkCustom
                | IntegrationMsg::AccountDisconnect => {
                    self.integrations.account.error =
                        Some("Account transport is not connected to this vault yet.");
                    return;
                }
                IntegrationMsg::SyncEnable
                | IntegrationMsg::SyncNow
                | IntegrationMsg::SyncDisable
                | IntegrationMsg::SyncRequestReset
                | IntegrationMsg::SyncConfirmReset
                | IntegrationMsg::SyncCancelReset
                | IntegrationMsg::SyncGeneratePairing
                | IntegrationMsg::SyncCancelPairing
                | IntegrationMsg::SyncApprovePairing
                | IntegrationMsg::SyncRemoveDevice(_)
                | IntegrationMsg::SyncPrepareKeyRotation
                | IntegrationMsg::SyncConfirmKeyRotation
                | IntegrationMsg::SyncCancelKeyRotation
                | IntegrationMsg::SyncUpgradeDeviceKey(_)
                | IntegrationMsg::SyncCheckFork
                | IntegrationMsg::SyncResolveFork(_)
                | IntegrationMsg::SyncRestoreConflictBackup(_) => {
                    self.integrations.sync.error =
                        Some("Sync transport is not connected to this vault yet.");
                    return;
                }
                IntegrationMsg::BrowserRepair
                | IntegrationMsg::BrowserTogglePair
                | IntegrationMsg::BrowserAddNeverSave
                | IntegrationMsg::BrowserRemoveNeverSave(_)
                | IntegrationMsg::BrowserRequestApproval(..)
                | IntegrationMsg::BrowserResolveApproval(..)
                | IntegrationMsg::BrowserKeepPendingChange(_)
                | IntegrationMsg::BrowserGoBackPendingChange(_)
                | IntegrationMsg::BrowserDiscardPendingChange(_) => {
                    self.integrations.browser.error =
                        Some("Browser host transport is not connected to this vault yet.");
                    return;
                }
                IntegrationMsg::AliasSetup(_)
                | IntegrationMsg::AliasToken(_)
                | IntegrationMsg::AliasSave
                | IntegrationMsg::AliasRemove
                | IntegrationMsg::AliasCreate => {
                    self.integrations.aliases.error =
                        Some("Email alias transport is not connected to this vault yet.");
                    return;
                }
                IntegrationMsg::TerminalOptions
                | IntegrationMsg::TerminalToggle
                | IntegrationMsg::TerminalClipboardSecs(_)
                | IntegrationMsg::TerminalEnqueue(..)
                | IntegrationMsg::TerminalResolve(..)
                | IntegrationMsg::TerminalRevokePermission(_)
                | IntegrationMsg::TerminalForgetAll => {
                    self.integrations.terminal.notice = Some(
                        "Terminal approval transport is not connected to this vault yet.".into(),
                    );
                    return;
                }
                IntegrationMsg::ShellToggleTray
                | IntegrationMsg::ShellToggleAutostart
                | IntegrationMsg::ShellToggleMinimized
                | IntegrationMsg::ShellEditShortcut(_)
                | IntegrationMsg::ShellApplyShortcut
                    if self.shell_host.as_ref().is_none_or(|host| {
                        let caps = host.capabilities();
                        !(caps.autostart || caps.system_tray || caps.global_shortcuts)
                    }) =>
                {
                    self.integrations.shell.shortcut_error =
                        Some("Desktop shell integration is not connected to this vault yet.");
                    return;
                }
                IntegrationMsg::OpenExternalUrl(_) if self.shell_host.is_none() => {
                    self.integrations.about.link_error =
                        Some("Desktop browser launch is not connected to this vault yet.");
                    return;
                }
                IntegrationMsg::UpdateCheck => {
                    if self.page != Some(Page::Settings)
                        || self.workflows.settings_tab != SettingsTab::About
                        || self.store.mutation_blocked()
                    {
                        return;
                    }
                    let about = &mut self.integrations.about;
                    if about.checking.is_some() {
                        return;
                    }
                    let Some(data) = self.store.connected.data.as_ref() else {
                        return;
                    };
                    let token = Arc::new(());
                    if self
                        .quick_host
                        .as_ref()
                        .and_then(|b| b.upgrade())
                        .is_some_and(|host| {
                            host.check_updates(data.stamp.epoch, Arc::downgrade(&token))
                        })
                    {
                        about.update_message = None;
                        about.checking = Some(token);
                    } else {
                        about.update_message =
                            Some("Sesame could not start the update check.".into());
                    }
                    return;
                }
                IntegrationMsg::UpdateCancel => {
                    self.integrations.about.checking = None;
                    self.integrations.about.progress = None;
                    self.integrations.about.update_message = Some("Update check cancelled.".into());
                    return;
                }
                _ => {}
            }
        }
        match msg {
            IntegrationMsg::AccountLinkDefault => {
                self.integrations.account.linked = true;
                self.integrations.account.is_custom_server = false;
                self.integrations.account.server_url = "https://sesame.local".into();
                self.integrations.account.account_label = Some("alex@example.test".into());
                self.integrations.account.error = None;
                self.integrations.account.notice =
                    Some("Preview: linked sample Sesame account.".into());
            }
            IntegrationMsg::AccountCustomInput(v) => {
                self.integrations.account.custom_server_input = v;
                self.integrations.account.inspected_server = None;
                self.integrations.account.error = None;
            }
            IntegrationMsg::AccountInspectCustom => {
                match validate_custom_server_url(&self.integrations.account.custom_server_input) {
                    Ok(origin) => {
                        self.integrations.account.inspected_server = Some(origin.clone());
                        self.integrations.account.error = None;
                        self.integrations.account.notice = Some(format!(
                            "Preview: validated server URL format for {origin}."
                        ));
                    }
                    Err(err) => {
                        self.integrations.account.inspected_server = None;
                        self.integrations.account.error = Some(err);
                    }
                }
            }
            IntegrationMsg::AccountLinkCustom => {
                match validate_custom_server_url(&self.integrations.account.custom_server_input) {
                    Ok(origin) => {
                        self.integrations.account.linked = true;
                        self.integrations.account.is_custom_server = true;
                        self.integrations.account.server_url = origin.clone();
                        self.integrations.account.account_label =
                            Some(format!("Custom server at {origin}"));
                        self.integrations.account.inspected_server = Some(origin.clone());
                        self.integrations.account.error = None;
                        self.integrations.account.notice =
                            Some(format!("Preview: linked custom server {origin}."));
                    }
                    Err(err) => {
                        self.integrations.account.error = Some(err);
                    }
                }
            }
            IntegrationMsg::AccountDisconnect => {
                self.integrations.account.linked = false;
                self.integrations.account.is_custom_server = false;
                self.integrations.account.account_label = None;
                self.integrations.account.server_url.clear();
                self.integrations.account.inspected_server = None;
                self.integrations.account.error = None;
                self.integrations.account.notice =
                    Some("Disconnected. Local vault remains available offline.".into());
                self.integrations.sync.enabled = false;
                self.integrations.sync.reset_confirm = false;
                if let Some(mut code) = self.integrations.sync.pairing_code.take() {
                    code.wipe();
                }
                self.integrations.sync.join_code_input.wipe();
                if let KeyRotationStage::Prepared { mut new_kit } =
                    std::mem::take(&mut self.integrations.sync.key_rotation)
                {
                    new_kit.wipe();
                }
            }
            IntegrationMsg::SyncEnable => {
                if !self.integrations.sync.server_offers_sync {
                    self.integrations.sync.error =
                        Some("Sync is not offered by the connected server.");
                    return;
                }
                self.integrations.sync.enabled = true;
                self.integrations.sync.sync_count += 1;
                self.integrations.sync.last_sync = Some("Just now".into());
                self.integrations.sync.error = None;
                self.integrations.sync.notice = Some("Preview: Sync enabled.".into());
            }
            IntegrationMsg::SyncNow => {
                if !self.integrations.sync.enabled {
                    self.integrations.sync.error = Some("Enable Sync before syncing now.");
                    return;
                }
                if self.integrations.sync.fork_detected {
                    self.integrations.sync.error =
                        Some("Resolve the Sync conflict before uploading changes.");
                    return;
                }
                self.integrations.sync.sync_count += 1;
                self.integrations.sync.last_sync = Some("Just now".into());
                self.integrations.sync.error = None;
                self.integrations.sync.notice = Some("Preview: local sync run finished.".into());
            }
            IntegrationMsg::SyncDisable => {
                self.integrations.sync.enabled = false;
                self.integrations.sync.reset_confirm = false;
                self.integrations.sync.error = None;
                self.integrations.sync.notice =
                    Some("Sync paused on this device. Local records kept.".into());
            }
            IntegrationMsg::SyncRequestReset => {
                self.integrations.sync.reset_confirm = true;
                self.integrations.sync.error = None;
            }
            IntegrationMsg::SyncCancelReset => {
                self.integrations.sync.reset_confirm = false;
            }
            IntegrationMsg::SyncConfirmReset => {
                if !self.integrations.sync.reset_confirm {
                    return;
                }
                self.integrations.sync.reset_confirm = false;
                self.integrations.sync.enabled = false;
                self.integrations.sync.sync_count = 0;
                self.integrations.sync.last_sync = None;
                self.integrations.sync.fork_detected = false;
                self.integrations.sync.devices.retain(|d| d.current);
                if let Some(mut code) = self.integrations.sync.pairing_code.take() {
                    code.wipe();
                }
                self.integrations.sync.join_code_input.wipe();
                if let KeyRotationStage::Prepared { mut new_kit } =
                    std::mem::take(&mut self.integrations.sync.key_rotation)
                {
                    new_kit.wipe();
                }
                self.integrations.sync.error = None;
                self.integrations.sync.notice = Some("Preview: Sync state reset.".into());
            }
            IntegrationMsg::SyncGeneratePairing => {
                if let Ok(code) = generate_recovery_kit() {
                    let short = code.expose().chars().take(19).collect::<String>();
                    let mut pairing = Secret::with_capacity(short.len());
                    pairing.push_str(&short);
                    self.integrations.sync.pairing_code = Some(pairing);
                    self.integrations.sync.error = None;
                    self.integrations.sync.notice =
                        Some("Pairing code ready. Confirm on the second device.".into());
                }
            }
            IntegrationMsg::SyncCancelPairing => {
                if let Some(mut code) = self.integrations.sync.pairing_code.take() {
                    code.wipe();
                }
                self.integrations.sync.join_code_input.wipe();
                self.integrations.sync.error = None;
                self.integrations.sync.notice = Some("Device pairing cancelled.".into());
            }
            IntegrationMsg::SyncJoinCodeInput(v) => {
                self.integrations.sync.join_code_input = v;
                self.integrations.sync.error = None;
            }
            IntegrationMsg::SyncApprovePairing => {
                let code = self.integrations.sync.join_code_input.expose().trim();
                if code.len() < 8 {
                    self.integrations.sync.error = Some("Enter a valid device pairing code.");
                    return;
                }
                let next_idx = self.integrations.sync.next_device_id;
                self.integrations.sync.next_device_id =
                    self.integrations.sync.next_device_id.saturating_add(1);
                self.integrations.sync.devices.push(SyncDevice {
                    id: format!("dev-{next_idx}"),
                    name: format!("Paired device {next_idx}"),
                    key_version: 2,
                    current: false,
                });
                self.integrations.sync.join_code_input.wipe();
                if let Some(mut code_sec) = self.integrations.sync.pairing_code.take() {
                    code_sec.wipe();
                }
                self.integrations.sync.error = None;
                self.integrations.sync.notice = Some("Preview: paired device approved.".into());
            }
            IntegrationMsg::SyncRemoveDevice(id) => {
                let before = self.integrations.sync.devices.len();
                self.integrations
                    .sync
                    .devices
                    .retain(|d| d.current || d.id != id);
                if self.integrations.sync.devices.len() < before {
                    self.integrations.sync.notice = Some("Removed paired device.".into());
                }
            }
            IntegrationMsg::SyncPrepareKeyRotation => {
                if let Ok(new_kit) = generate_recovery_kit() {
                    self.integrations.sync.key_rotation = KeyRotationStage::Prepared { new_kit };
                    self.integrations.sync.error = None;
                    self.integrations.sync.notice =
                        Some("Save and confirm the new recovery kit to finish rotation.".into());
                }
            }
            IntegrationMsg::SyncConfirmKeyRotation => {
                let stage = std::mem::take(&mut self.integrations.sync.key_rotation);
                if let KeyRotationStage::Prepared { new_kit } = stage {
                    self.workflows.security_prefs.recovery_kit = new_kit;
                    self.workflows.security_prefs.recovery_exported = true;
                    for dev in &mut self.integrations.sync.devices {
                        dev.key_version = dev.key_version.saturating_add(1);
                    }
                    self.integrations.sync.notice = Some(
                        "Preview: simulated vault key rotation and updated preview recovery kit."
                            .into(),
                    );
                }
            }
            IntegrationMsg::SyncCancelKeyRotation => {
                if let KeyRotationStage::Prepared { mut new_kit } =
                    std::mem::take(&mut self.integrations.sync.key_rotation)
                {
                    new_kit.wipe();
                    self.integrations.sync.notice = Some("Vault key rotation cancelled.".into());
                }
            }
            IntegrationMsg::SyncUpgradeDeviceKey(id) => {
                if let Some(dev) = self
                    .integrations
                    .sync
                    .devices
                    .iter_mut()
                    .find(|d| d.id == id)
                {
                    dev.key_version = dev.key_version.max(2);
                    self.integrations.sync.notice =
                        Some(format!("Upgraded device key for {}.", dev.name));
                }
            }
            IntegrationMsg::SyncCheckFork => {
                self.integrations.sync.fork_detected = true;
                self.integrations.sync.fork_local_summary =
                    format!("Local vault: {} items", self.entry_count());
                self.integrations.sync.fork_remote_summary =
                    "Remote vault: diverging revision detected".into();
                self.integrations.sync.error = None;
                self.integrations.sync.notice =
                    Some("Fork detected. Compare local and remote before resolving.".into());
            }
            IntegrationMsg::SyncResolveFork(choice) => {
                if !self.integrations.sync.fork_detected {
                    return;
                }
                let backup_id = format!(
                    "conflict-backup-{}",
                    self.integrations.sync.conflict_backups.len() + 1
                );
                let label = match choice {
                    ForkChoice::KeepLocal => "Kept local vault; archived remote branch",
                    ForkChoice::UseRemote => "Accepted remote vault; archived local branch",
                };
                self.integrations.sync.conflict_backups.insert(
                    0,
                    ConflictBackup {
                        id: backup_id,
                        created_at: "Just now".into(),
                        summary: label.into(),
                        restored: false,
                    },
                );
                self.integrations.sync.fork_detected = false;
                self.integrations.sync.last_sync = Some("Just now".into());
                self.integrations.sync.error = None;
                self.integrations.sync.notice = Some(format!("{label}."));
            }
            IntegrationMsg::SyncRestoreConflictBackup(id) => {
                if let Some(backup) = self
                    .integrations
                    .sync
                    .conflict_backups
                    .iter_mut()
                    .find(|b| b.id == id)
                {
                    backup.restored = true;
                    self.integrations.sync.notice =
                        Some(format!("Restored conflict backup {}.", backup.id));
                }
            }
            IntegrationMsg::BrowserRepair => {
                self.integrations.browser.installed = true;
                self.integrations.browser.error = None;
                self.integrations.browser.notice =
                    Some("Preview: browser native host state marked ready.".into());
            }
            IntegrationMsg::BrowserTogglePair => {
                if self.integrations.browser.paired {
                    self.integrations.browser.paired = false;
                    self.integrations.browser.paired_browser = None;
                    self.integrations.browser.pending_approval = None;
                    self.integrations.browser.notice = Some("Browser extension unpaired.".into());
                } else {
                    self.integrations.browser.paired = true;
                    self.integrations.browser.paired_browser = Some("Chromium extension".into());
                    self.integrations.browser.notice = Some("Browser extension paired.".into());
                }
            }
            IntegrationMsg::BrowserNeverSaveInput(v) => {
                self.integrations.browser.never_save_input = v;
                self.integrations.browser.error = None;
            }
            IntegrationMsg::BrowserAddNeverSave => {
                match validate_external_url(&self.integrations.browser.never_save_input) {
                    Ok(origin) => {
                        if !self
                            .integrations
                            .browser
                            .never_save_sites
                            .iter()
                            .any(|s| s.eq_ignore_ascii_case(&origin))
                        {
                            self.integrations.browser.never_save_sites.push(origin);
                        }
                        self.integrations.browser.never_save_input.clear();
                        self.integrations.browser.error = None;
                        self.integrations.browser.notice = Some("Added never-save site.".into());
                    }
                    Err(err) => {
                        self.integrations.browser.error = Some(err);
                    }
                }
            }
            IntegrationMsg::BrowserRemoveNeverSave(origin) => {
                self.integrations
                    .browser
                    .never_save_sites
                    .retain(|s| s != &origin);
                self.integrations.browser.notice = Some("Removed never-save site.".into());
            }
            IntegrationMsg::BrowserRequestApproval(kind, origin, summary) => {
                let Ok(origin) = validate_external_url(&origin) else {
                    self.integrations.browser.error =
                        Some("Rejected browser request with an invalid origin.");
                    return;
                };
                self.workflows.revealed.clear(Some(cx));
                let id = self.integrations.browser.next_id;
                self.integrations.browser.next_id += 1;
                self.integrations.browser.pending_approval = Some(PendingBrowserApproval {
                    id,
                    kind,
                    origin,
                    summary,
                });
            }
            IntegrationMsg::BrowserResolveApproval(id, decision) => {
                let Some(pending) = self.integrations.browser.pending_approval.take() else {
                    return;
                };
                if pending.id != id {
                    self.integrations.browser.pending_approval = Some(pending);
                    return;
                }
                self.integrations.browser.resolved_count += 1;
                match decision {
                    ApprovalDecision::Approve => {
                        self.integrations.browser.notice = Some(format!(
                            "Approved {} for {}.",
                            pending.kind.label(),
                            pending.origin
                        ));
                    }
                    ApprovalDecision::Decline => {
                        self.integrations.browser.notice = Some(format!(
                            "Declined {} for {}.",
                            pending.kind.label(),
                            pending.origin
                        ));
                    }
                    ApprovalDecision::NeverSave => {
                        if pending.kind.supports_never_save() {
                            if !self
                                .integrations
                                .browser
                                .never_save_sites
                                .iter()
                                .any(|s| s.eq_ignore_ascii_case(&pending.origin))
                            {
                                self.integrations
                                    .browser
                                    .never_save_sites
                                    .push(pending.origin.clone());
                            }
                            self.integrations.browser.notice =
                                Some(format!("Added {} to never-save sites.", pending.origin));
                        } else {
                            self.integrations.browser.notice = Some(format!(
                                "Declined {} for {}.",
                                pending.kind.label(),
                                pending.origin
                            ));
                        }
                    }
                }
            }
            IntegrationMsg::BrowserKeepPendingChange(id) => {
                self.integrations
                    .browser
                    .pending_changes
                    .retain(|c| c.id != id);
                self.integrations.browser.notice = Some("Kept browser update.".into());
            }
            IntegrationMsg::BrowserGoBackPendingChange(id) => {
                self.integrations
                    .browser
                    .pending_changes
                    .retain(|c| c.id != id);
                self.integrations.browser.notice = Some("Reverted to previous login.".into());
            }
            IntegrationMsg::BrowserDiscardPendingChange(id) => {
                self.integrations
                    .browser
                    .pending_changes
                    .retain(|c| c.id != id);
                self.integrations.browser.notice = Some("Discarded pending browser change.".into());
            }
            IntegrationMsg::AliasSetup(editing) => {
                let aliases = &mut self.integrations.aliases;
                aliases.close_form();
                aliases.editing = editing;
                cx.focus(if editing {
                    "alias-token"
                } else if aliases.configured {
                    "alias-replace"
                } else {
                    "alias-toggle"
                });
            }
            IntegrationMsg::AliasProvider(v) => {
                self.integrations.aliases.provider = v;
                self.integrations.aliases.error = None;
            }
            IntegrationMsg::AliasEndpoint(v) => {
                self.integrations.aliases.endpoint = v;
                self.integrations.aliases.error = None;
            }
            IntegrationMsg::AliasToken(v) => {
                if !self.integrations.aliases.editing {
                    return;
                }
                self.integrations.aliases.token_input = v;
                self.integrations.aliases.error = None;
            }
            IntegrationMsg::AliasSave => {
                let endpoint = match validate_custom_server_url(&self.integrations.aliases.endpoint)
                {
                    Ok(origin) => origin,
                    Err(err) => {
                        self.integrations.aliases.error = Some(err);
                        return;
                    }
                };
                if !self.integrations.aliases.editing {
                    return;
                }
                if self.integrations.aliases.token_input.is_empty() {
                    self.integrations.aliases.error = Some("Enter an API token.");
                    return;
                }
                self.integrations.aliases.endpoint = endpoint;
                self.integrations.aliases.saved_token =
                    std::mem::take(&mut self.integrations.aliases.token_input);
                self.integrations.aliases.configured = true;
                self.integrations.aliases.editing = false;
                cx.focus("alias-replace");
                self.integrations.aliases.error = None;
                self.integrations.aliases.notice = Some("Email alias settings saved.".into());
            }
            IntegrationMsg::AliasRemove => {
                self.integrations.aliases = AliasState::default();
                cx.focus("alias-toggle");
                self.integrations.aliases.notice = Some("Email alias settings removed.".into());
            }
            IntegrationMsg::AliasDraftLabel(v) => {
                self.integrations.aliases.draft_label = v;
                self.integrations.aliases.error = None;
            }
            IntegrationMsg::AliasCreate => {
                let state = &mut self.integrations.aliases;
                let label = state.draft_label.clone();
                let alias = match state.create(&label) {
                    Ok(alias) => alias,
                    Err(message) => {
                        state.error = Some(message);
                        return;
                    }
                };
                self.integrations.aliases.draft_label.clear();
                self.integrations.aliases.error = None;
                self.integrations.aliases.notice = Some(format!("Created alias {alias}."));
            }
            IntegrationMsg::TerminalOptions => {
                self.integrations.terminal.options = !self.integrations.terminal.options
            }
            IntegrationMsg::TerminalToggle => {
                self.integrations.terminal.enabled = !self.integrations.terminal.enabled;
                if !self.integrations.terminal.enabled {
                    self.integrations.terminal.pending_request = None;
                }
            }
            IntegrationMsg::TerminalClipboardSecs(secs) => {
                self.integrations.terminal.clipboard_clear_secs = secs.clamp(10, 120);
            }
            IntegrationMsg::TerminalEnqueue(command, item_label) => {
                if !self.integrations.terminal.enabled {
                    return;
                }
                self.workflows.revealed.clear(Some(cx));
                let id = self.integrations.terminal.next_id;
                self.integrations.terminal.next_id += 1;
                self.integrations.terminal.pending_request = Some(PendingTerminalRequest {
                    id,
                    command,
                    item_label,
                });
            }
            IntegrationMsg::TerminalResolve(id, approve) => {
                let Some(req) = self.integrations.terminal.pending_request.take() else {
                    return;
                };
                if req.id != id {
                    self.integrations.terminal.pending_request = Some(req);
                    return;
                }
                if approve {
                    let scope = format!("Approved for {}", req.item_label);
                    self.integrations
                        .terminal
                        .permissions
                        .retain(|p| p.label != req.command || p.scope != scope);
                    self.integrations.terminal.permissions.insert(
                        0,
                        TerminalPermission {
                            id: format!("perm-{}", id + 10),
                            label: req.command.clone(),
                            scope,
                        },
                    );
                    self.integrations.terminal.notice =
                        Some(format!("Approved terminal request for {}.", req.item_label));
                } else {
                    self.integrations.terminal.notice =
                        Some(format!("Denied terminal request for {}.", req.item_label));
                }
            }
            IntegrationMsg::TerminalRevokePermission(id) => {
                self.integrations
                    .terminal
                    .permissions
                    .retain(|p| p.id != id);
                self.integrations.terminal.notice = Some("Removed the sample approval.".into());
            }
            IntegrationMsg::TerminalForgetAll => {
                self.integrations.terminal.permissions.clear();
                self.integrations.terminal.notice = Some("Removed all sample approvals.".into());
            }
            IntegrationMsg::ShellToggleTray => {
                if let Some(host) = self.shell_host.as_mut() {
                    let prefs = &mut self.integrations.shell;
                    if prefs.registration_pending {
                        return;
                    }
                    prefs.notice = None;
                    if host.set_tray(!prefs.tray_enabled).is_err() {
                        prefs.shortcut_error = Some("Sesame could not change the tray icon.");
                    } else {
                        prefs.registration_pending = true;
                        prefs.shortcut_error = None;
                    }
                    return;
                }
                self.integrations.shell.tray_enabled = !self.integrations.shell.tray_enabled;
                self.integrations.shell.notice = Some(if self.integrations.shell.tray_enabled {
                    "The preview tray setting is on.".into()
                } else {
                    "The preview tray setting is off.".into()
                });
            }
            IntegrationMsg::ShellToggleAutostart => {
                let next_enabled = !self.integrations.shell.autostart_enabled;
                let minimized = self.integrations.shell.start_minimized;
                if let Some(host) = self.shell_host.as_mut() {
                    match host.set_autostart(next_enabled, minimized) {
                        Ok(()) => {
                            self.integrations.shell.autostart_enabled = next_enabled;
                            self.integrations.shell.shortcut_error = None;
                            self.integrations.shell.notice = Some(if next_enabled {
                                "Autostart at sign-in enabled.".into()
                            } else {
                                "Autostart at sign-in disabled.".into()
                            });
                        }
                        Err(_) => {
                            self.integrations.shell.shortcut_error =
                                Some("Could not update desktop autostart entry.");
                        }
                    }
                } else {
                    self.integrations.shell.autostart_enabled = next_enabled;
                }
            }
            IntegrationMsg::ShellToggleMinimized => {
                let next_min = !self.integrations.shell.start_minimized;
                let enabled = self.integrations.shell.autostart_enabled;
                if let Some(host) = self.shell_host.as_mut()
                    && enabled
                {
                    match host.set_autostart(true, next_min) {
                        Ok(()) => {
                            self.integrations.shell.start_minimized = next_min;
                            self.integrations.shell.shortcut_error = None;
                        }
                        Err(_) => {
                            self.integrations.shell.shortcut_error =
                                Some("Could not update minimized startup entry.");
                        }
                    }
                } else {
                    self.integrations.shell.start_minimized = next_min;
                }
            }
            IntegrationMsg::ShellEditShortcut(edit) => {
                let shell = &mut self.integrations.shell;
                shell.shortcut_editing = edit;
                shell
                    .shortcut_input
                    .clone_from(&shell.quick_access_shortcut);
                shell.shortcut_error = None;
                shell.notice = None;
                cx.focus(if edit {
                    "shell-shortcut-input"
                } else {
                    "shell-edit-shortcut"
                });
            }
            IntegrationMsg::ShellShortcutInput(v) => {
                self.integrations.shell.shortcut_input = v;
                self.integrations.shell.shortcut_error = None;
            }
            IntegrationMsg::ShellApplyShortcut => {
                if self.integrations.shell.registration_pending {
                    return;
                }
                match validate_quick_access_shortcut(&self.integrations.shell.shortcut_input) {
                    Ok(shortcut) => {
                        if let Some(host) = self.shell_host.as_mut()
                            && host.apply_quick_access_shortcut(&shortcut).is_err()
                        {
                            self.integrations.shell.shortcut_error =
                                Some("Desktop shell rejected the Quick Access shortcut.");
                            return;
                        }
                        if self
                            .shell_host
                            .as_ref()
                            .is_some_and(|host| host.registers_in_background())
                        {
                            self.integrations.shell.registration_pending = true;
                            self.integrations.shell.shortcut_editing = false;
                            self.integrations.shell.notice =
                                Some("Waiting for your desktop to register the shortcut.".into());
                            cx.focus("shell-edit-shortcut");
                            return;
                        }
                        self.integrations.shell.shortcut_editing = false;
                        cx.focus("shell-edit-shortcut");
                        self.integrations.shell.quick_access_shortcut = shortcut.clone();
                        self.integrations.shell.shortcut_input = shortcut.clone();
                        self.integrations.shell.shortcut_error = None;
                        self.integrations.shell.notice = Some(if self.shell_host.is_some() {
                            format!("The preferred shortcut is {shortcut}.")
                        } else {
                            format!("The preview shortcut is {shortcut}.")
                        });
                    }
                    Err(err) => {
                        self.integrations.shell.shortcut_error = Some(err);
                    }
                }
            }
            IntegrationMsg::UpdateCheck => {
                if !self.integrations.about.updates_supported {
                    self.integrations.about.update_status = UpdateStatus::UnsupportedOnLinux;
                    return;
                }
                self.integrations.about.update_status = UpdateStatus::UpToDate;
            }
            IntegrationMsg::UpdateCancel => {
                if self.integrations.about.updates_supported {
                    self.integrations.about.update_status = UpdateStatus::Cancelled;
                }
            }
            IntegrationMsg::OpenExternalUrl(raw) => match validate_external_url(&raw) {
                Ok(url) => {
                    if latticeui::platform::shell::validate_external_url(
                        &url,
                        latticeui::platform::shell::UrlPolicy::Web,
                    )
                    .is_err()
                    {
                        self.integrations.about.link_error =
                            Some("Link was rejected by the desktop URL policy.");
                        return;
                    }
                    if let Some(host) = self.shell_host.as_mut()
                        && host.open_external_url(&url).is_err()
                    {
                        self.integrations.about.link_error =
                            Some("Desktop browser could not open the link.");
                        return;
                    }
                    self.integrations.about.last_opened_url = Some(url);
                    self.integrations.about.link_error = None;
                }
                Err(err) => {
                    self.integrations.about.link_error = Some(err);
                }
            },
        }
    }
}

#[cfg(test)]
mod tests;
