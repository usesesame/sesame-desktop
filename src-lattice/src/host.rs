use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use latticeui::secret::Secret;
use latticeui::ui::ResetSender;
use sesame_app::application::breach_scan::BreachScanState;
use sesame_app::application::browser_fill::ApprovalKind;
use sesame_app::application::browser_fill_broker::{BrowserFillState, NativePrompt};
use sesame_app::application::records::{login_card_in_state, vault_snapshot_in_state};
use sesame_app::application::sync::SyncStore;
use sesame_app::application::terminal_allowances::TerminalAllowances;
use sesame_app::application::{self, DesktopEffects};
use sesame_app::release::ReleasePresence;
use sesame_app::sync::coordinator::ManualRun;
use sesame_app::vault::recovery_health::{self, RecoveryHealth};
use sesame_app::vault::throttle::{PersistedPinThrottle, PinAttemptGuard};
use sesame_app::vault::{
    ClosedVault, LoginCard, LoginInput, UnlockedVault, VaultResult, VaultSnapshot, VaultState,
    normalise_url,
};
use sesame_core::release_record::EntryKind;
use sesame_core::storage;
use sesame_native_ui::backend::{
    BulkMutation, Change, Draft, Failure, Fields, Folder, FolderOp, LoginOptions, Password,
    Preview, Record, RecordVault, ReleaseKind, Row, SecretField, Services, Snapshot, Stamp,
    VaultCapabilities, Version, WebsiteMatch,
};
use time::OffsetDateTime;
use zeroize::Zeroizing;

use crate::paths::AppPaths;
use crate::services::unproven;

pub struct HostCore {
    pub(crate) bridge: crate::live::DesktopBridge,
    pub(crate) pairings: application::browser_pairing::Pairings,
    pub(crate) cli: application::cli_broker::CliApprovalState,
    pub(crate) rollback: Mutex<Option<crate::rollback::RollbackNotice>>,
    pub(crate) devices: Mutex<Option<crate::syncing::Membership>>,
    pub(crate) sync_copies: Mutex<Option<(Stamp, Vec<sesame_native_ui::backend::SyncCopy>)>>,
    pub(crate) new_kit: Mutex<Option<crate::vault_key::HeldKit>>,
    pub(crate) said: Mutex<Option<String>>,
    pub(crate) kit_clock: crate::vault_key::KitClock,
    pub(crate) reports: sesame_app::diagnostics::DiagnosticReportState,
    pub(crate) coordinator: sesame_app::sync::coordinator::Coordinator,
    pub(crate) background: crate::syncing::background::Background,
    paths: AppPaths,
    pub state: VaultState,
    writers: Mutex<()>,
    pub(crate) preferences: Mutex<sesame_app::carried_preferences::CarriedPreferences>,
    pub presence: ReleasePresence,
    pub terminal: TerminalAllowances,
    pub(crate) icons: crate::website_icons::Icons,
    pub scan: BreachScanState,
    pub(crate) last_scan: Mutex<Option<Arc<crate::breach::LastScan>>>,
    pub(crate) unwatched_screen: std::sync::atomic::AtomicBool,
    pub approvals: BrowserFillState,
    reset: Mutex<Option<Window>>,
    opener: Mutex<Option<Window>>,
}

type Window = Arc<ResetSender<sesame_native_ui::Msg>>;

thread_local! {
    static ASKED_BY: RefCell<Option<Option<Window>>> = const { RefCell::new(None) };
}

fn answering<T>(window: Option<Window>, work: impl FnOnce() -> T) -> T {
    struct Restore(Option<Option<Window>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            ASKED_BY.replace(self.0.take());
        }
    }
    let _restore = Restore(ASKED_BY.replace(Some(window)));
    work()
}

#[cfg(feature = "test-bridge")]
pub fn without_a_window<T>(work: impl FnOnce() -> T) -> T {
    answering(None, work)
}

impl HostCore {
    pub fn new(paths: AppPaths) -> Arc<Self> {
        let presence = ReleasePresence::default();
        presence.set_strict_secret_presence(
            sesame_app::desktop_settings::require_password_for_secrets_at(
                &paths.desktop_settings_path(),
            ),
        );
        let slot = application::approval_slot::ApprovalSlot::default();
        let state = VaultState::default();
        crate::activity::load_retention(&state, paths.data_dir());
        let preferences = crate::preferences::load(paths.data_dir());
        let cli = application::cli_broker::CliApprovalState::sharing(slot.clone());
        cli.set_clear_after_seconds(u64::from(preferences.clipboard_clear_seconds));
        Arc::new(Self {
            bridge: Default::default(),
            pairings: Default::default(),
            cli,
            rollback: Default::default(),
            devices: Default::default(),
            sync_copies: Default::default(),
            new_kit: Default::default(),
            said: Default::default(),
            kit_clock: Default::default(),
            reports: Default::default(),
            coordinator: sesame_app::sync::coordinator::Coordinator::new(),
            background: Default::default(),
            preferences: Mutex::new(preferences),
            paths,
            state,
            writers: Mutex::new(()),
            presence,
            terminal: TerminalAllowances::default(),
            icons: Default::default(),
            scan: BreachScanState::default(),
            last_scan: Mutex::new(None),
            unwatched_screen: Default::default(),
            approvals: BrowserFillState::sharing(slot),
            reset: Mutex::new(None),
            opener: Mutex::new(None),
        })
    }

    pub fn write_session<T>(
        &self,
        live: &dyn Fn() -> bool,
        operation: impl FnOnce(&Self) -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        let _writer = self.writers.lock().map_err(|_| Failure::Storage)?;
        let window = self.asking_window();
        if !live() {
            return Err(Failure::Conflict);
        }
        answering(window, || {
            let result = operation(self);
            if !live() {
                application::lifecycle::lock_and_notify(&self.state, self)
                    .map_err(|_| Failure::Storage)?;
                return Err(Failure::Conflict);
            }
            result
        })
    }

    fn asking_window(&self) -> Option<Window> {
        let window = self.window_to_tell();
        let closed =
            self.state.session.lock().is_ok_and(|open| open.is_none()) && !self.state.has_closed();
        if let Ok(mut opener) = self.opener.lock()
            && (closed || opener.is_none())
        {
            opener.clone_from(&window);
        }
        window
    }

    fn window_to_tell(&self) -> Option<Window> {
        ASKED_BY
            .with_borrow(Clone::clone)
            .unwrap_or_else(|| self.reset.lock().ok().and_then(|guard| guard.clone()))
    }

    pub fn paths(&self) -> &AppPaths {
        &self.paths
    }

    pub fn bind_reset_sender(&self, sender: ResetSender<sesame_native_ui::Msg>) {
        if let Ok(mut guard) = self.reset.lock() {
            *guard = Some(Arc::new(sender));
        }
    }

    pub fn revoke_access(&self) {
        self.stop_releases();
        self.cli.cancel_pending();
    }

    pub(crate) fn wipe_what_is_open_now(self: &Arc<Self>) -> impl FnOnce() + Send + 'static {
        let generation = self.state.lock_generation();
        let core = self.clone();
        move || {
            let _ = core.state.lock_opened_until(generation);
        }
    }

    fn lock_beside_the_worker(self: &Arc<Self>) {
        let _ = std::thread::Builder::new()
            .name("vault-lock".into())
            .spawn(self.wipe_what_is_open_now());
    }

    fn stop_releases(&self) {
        self.revoke_presence();
        self.withdraw_prompts();
        self.forget_terminal_allowances();
        self.icons.stop();
        self.cancel_breach_scan();
    }

    fn withdraw_prompts(&self) {
        let _ = application::sync_pairing::cancel_pairing();
        self.approvals.cancel_pending();
        self.bridge.revoke();
    }
}

impl DesktopEffects for HostCore {
    fn vault_path(&self) -> VaultResult<PathBuf> {
        Ok(self.paths.vault_path())
    }

    fn report_key_page_fallback(&self, vault: &UnlockedVault) {
        if vault.key_uses_page_fallback() {
            self.record_event("vault_open", "key_page_fallback")
        }
    }

    fn observe_unlock(&self, snapshot: &VaultSnapshot) {
        if let Ok(mut notice) = self.rollback.lock() {
            *notice = snapshot.vault_id.as_deref().and_then(|id| {
                crate::rollback::observe(self.paths.data_dir(), id, snapshot.revision)
            });
        }
    }

    fn claim_idle_sync_store(&self) -> Option<(SyncStore, ManualRun)> {
        Some((self.sync_store()?, self.coordinator.begin_manual()?))
    }

    fn sync_store(&self) -> Option<SyncStore> {
        Some(SyncStore::new(self.paths.data_dir().to_path_buf()))
    }

    fn observe_lock(&self) {
        self.icons.stop();
        self.drop_new_kit();
        if let Ok(mut copies) = self.sync_copies.lock() {
            *copies = None;
        }
        if let Ok(mut cache) = self.devices.lock() {
            *cache = None;
        }
        if let Ok(mut notice) = self.rollback.lock() {
            *notice = None;
        }
        self.withdraw_prompts();
    }

    fn remember_closed(&self, closed: &ClosedVault) {
        let _ = crate::rollback::observe(self.paths.data_dir(), &closed.vault_id, closed.revision);
    }

    fn clear_armed_clipboard(&self) -> VaultResult<()> {
        Ok(())
    }

    fn copy_secret(&self, value: Zeroizing<String>, clear_after: Option<u64>) -> VaultResult<u64> {
        self.bridge.copy(&value, clear_after.unwrap_or_default())
    }

    fn revoke_presence(&self) {
        self.presence.revoke();
    }

    fn forget_terminal_allowances(&self) {
        self.terminal.forget_all();
    }

    fn cancel_breach_scan(&self) {
        self.scan.cancel();
        self.forget_scan_of_a_closed_vault();
    }

    fn emit_vault_locked(&self) -> Result<(), ()> {
        self.forget_last_scan();
        self.cli.cancel_pending();
        if let Some(sender) = self.window_to_tell() {
            let _ = sender.send(sesame_native_ui::Msg::Lock);
        }
        Ok(())
    }

    fn record_recovery_export(&self, vault_id: &str, revision: u64) {
        let path = self.paths.recovery_health_path();
        let current = recovery_health::read_recovery_health_at(&path)
            .ok()
            .flatten()
            .unwrap_or_default();
        let updated =
            recovery_health::record_export(current, vault_id, revision, OffsetDateTime::now_utc());
        let _ = recovery_health::write_recovery_health_at(&path, &updated);
    }

    fn record_recovery_verification(&self, vault_id: &str, revision: u64) {
        let path = self.paths.recovery_health_path();
        let current = recovery_health::read_recovery_health_at(&path)
            .ok()
            .flatten()
            .unwrap_or_default();
        if let Some(updated) = recovery_health::record_verification(
            current,
            vault_id,
            revision,
            OffsetDateTime::now_utc(),
        ) {
            let _ = recovery_health::write_recovery_health_at(&path, &updated);
        }
    }

    fn recovery_health(&self, current_vault_id: Option<&str>) -> VaultResult<RecoveryHealth> {
        let path = self.paths.recovery_health_path();
        match recovery_health::read_recovery_health_at(&path)? {
            Some(health) => {
                if current_vault_id.is_some_and(|id| id != health.vault_id) {
                    Ok(RecoveryHealth {
                        vault_id: current_vault_id.unwrap_or_default().into(),
                        ..Default::default()
                    })
                } else {
                    Ok(health)
                }
            }
            None => Ok(RecoveryHealth {
                vault_id: current_vault_id.unwrap_or_default().into(),
                ..Default::default()
            }),
        }
    }

    fn reset_rollback_after_restore(&self, id: Option<&str>, revision: u64) {
        if let Some(id) = id {
            let _ = self.reset_rollback_record(id, revision);
        }
    }

    fn cancel_pending_approvals(&self) {
        self.withdraw_prompts();
        self.cli.cancel_pending();
    }

    fn report_backup_io_error(&self) {
        self.record_event("backup", "io_error")
    }

    fn read_pin_throttle_state(&self) -> VaultResult<Option<PersistedPinThrottle>> {
        storage::read_pin_throttle_state_at(&self.paths.pin_throttle_path())
    }

    fn write_pin_throttle_state(&self, guard: &PinAttemptGuard) -> VaultResult<()> {
        storage::write_pin_throttle_state_at(&self.paths.pin_throttle_path(), guard)
    }

    fn clear_pin_throttle_state(&self) -> VaultResult<()> {
        storage::clear_pin_throttle_state_at(&self.paths.pin_throttle_path())
    }

    fn recovery_replacement_path(&self) -> VaultResult<PathBuf> {
        application::recovery_replacement::request_path(&self.paths.vault_path())
    }

    fn discard_recovery_replacement(&self) {
        if let Ok(path) = self.recovery_replacement_path() {
            let _ = application::recovery_replacement::remove_request(&path);
        }
    }

    fn reset_rollback_record(&self, id: &str, revision: u64) -> VaultResult<()> {
        crate::rollback::reset(self.paths.data_dir(), id, revision)?;
        if let Ok(mut notice) = self.rollback.lock() {
            *notice = None;
        }
        Ok(())
    }

    fn record_browser_host_registration(&self, code: &'static str) {
        if sesame_app::diagnostics::allowed_browser_host_code(code) {
            self.record_event("browser_host", code)
        }
    }

    fn confirm_natively(&self, prompt: &NativePrompt, wanted: &dyn Fn() -> bool) -> bool {
        self.bridge
            .ask(
                &prompt.title,
                prompt.message.clone(),
                vec![prompt.action.clone()],
                false,
                wanted,
            )
            .is_some()
            && wanted()
    }

    fn emit_browser_approval_cancelled(&self, _: ApprovalKind, _: &str, _: &'static str) {}

    fn emit_breach_scan_progress(&self, checked: usize, total: usize) {
        self.bridge
            .send(sesame_native_ui::approval::Event::ScanProgress(
                self.state.session_epoch(),
                checked,
                total,
            ));
    }

    fn emit_breach_scan_finished(&self) {}
}

pub struct LatticeVaultHost {
    import: Option<crate::imports::Pending>,
    verified: Option<crate::backups::Verified>,
    picked: Option<crate::backups::Selection>,
    previewed: Option<(Stamp, Version)>,
    core: Arc<HostCore>,
}

impl LatticeVaultHost {
    pub fn new(core: Arc<HostCore>) -> Self {
        Self {
            core,
            previewed: None,
            import: None,
            verified: None,
            picked: None,
        }
    }

    pub fn core(&self) -> &Arc<HostCore> {
        &self.core
    }

    fn authenticate(
        &self,
        live: &dyn Fn() -> bool,
        open: impl FnOnce(&HostCore) -> Result<VaultSnapshot, Failure>,
    ) -> Result<Snapshot, Failure> {
        let core = self.core.as_ref();
        let _writer = core.writers.lock().map_err(|_| Failure::Storage)?;
        let window = core.asking_window();
        if !live() {
            return Err(Failure::Conflict);
        }
        answering(window, || {
            let snapshot = open(core)?;
            let result = Self::snapshot(&core.state, snapshot).and_then(|records| {
                if live() {
                    Ok(records)
                } else {
                    Err(Failure::Conflict)
                }
            });
            if result.is_err() {
                application::lifecycle::lock_and_notify(&core.state, core)
                    .map_err(|_| Failure::Storage)?;
            }
            result
        })
    }

    fn record(
        state: &VaultState,
        folders: &[sesame_core::Folder],
        entry: &sesame_core::VaultEntrySummary,
        revision: u64,
    ) -> Result<Record, Failure> {
        let id = &entry.id;
        let card = login_card_in_state(state, id).map_err(|_| Failure::Conflict)?;
        let has_recovery_details = card.backup_code_count > 0
            || [&card.recovery_email, &card.recovery_phone]
                .into_iter()
                .flatten()
                .any(|value| !value.trim().is_empty());
        let mut seen = std::collections::HashSet::new();
        let typed_addresses = card
            .editor_addresses
            .into_iter()
            .flatten()
            .filter(|value| !value.trim().is_empty() && seen.insert(normalise_url(value)))
            .collect();
        Ok(Record {
            id: card.id,
            row: Row {
                revision,
                favourite: card.favourite,
                has_password: card.has_password,
                fields: Fields {
                    options: Some(Box::new(LoginOptions {
                        record_id: entry.id.clone(),
                        typed_addresses,
                        issue_kinds: entry.issue_kinds.clone(),
                        password_score: entry.password_score,
                        custom: card
                            .custom_fields
                            .into_iter()
                            .enumerate()
                            .map(|(index, field)| {
                                let hidden = field.kind == "secret";
                                sesame_native_ui::backend::LoginField {
                                    label: field.label.clone(),
                                    value: if hidden {
                                        Secret::new()
                                    } else {
                                        field.value.as_str().into()
                                    },
                                    hidden,
                                    kept_from: (hidden
                                        && card.secret_fields.contains(&format!("field:{index}")))
                                    .then_some(index),
                                }
                            })
                            .collect(),
                        passkeys: card
                            .passkeys
                            .into_iter()
                            .map(|passkey| sesame_native_ui::backend::LoginPasskey {
                                site: passkey.rp_id,
                                username: passkey.username,
                                created: crate::account::day(passkey.created_at),
                            })
                            .collect(),
                        has_totp: card.has_totp,
                        backup_code_count: card.backup_code_count,
                        recovery_not_applicable: card.recovery_not_applicable
                            && !has_recovery_details,
                        email: card.email,
                        websites: card.urls.into_iter().skip(1).collect::<Vec<_>>().join("\n"),
                        recovery_email: card.recovery_email.unwrap_or_default(),
                        recovery_phone: card.recovery_phone.unwrap_or_default(),
                        matching: match card.match_rule {
                            sesame_core::MatchRule::Exact => WebsiteMatch::Exact,
                            sesame_core::MatchRule::Site => WebsiteMatch::Site,
                            sesame_core::MatchRule::Never => WebsiteMatch::Never,
                        },
                    })),
                    name: card.title,
                    website: card.url,
                    username: card.username,
                    folder: card
                        .folder_id
                        .filter(|id| folders.iter().any(|folder| folder.id == *id)),
                    tags: card.tags.join(", "),
                    notes: card.notes.unwrap_or_default(),
                },
            },
        })
    }

    fn require_complete(state: &VaultState) -> Result<(), Failure> {
        if !state
            .session
            .lock()
            .map_err(|_| Failure::Storage)?
            .as_ref()
            .is_some_and(|session| session.setup_complete)
        {
            return Err(Failure::Denied);
        }
        Ok(())
    }

    fn snapshot(state: &VaultState, snapshot: VaultSnapshot) -> Result<Snapshot, Failure> {
        Self::require_complete(state)?;
        Ok(Snapshot {
            folders: snapshot
                .folders
                .iter()
                .map(|folder| Folder::from_stored(folder.id.clone(), folder.name.clone()))
                .collect(),
            records: snapshot
                .entries
                .iter()
                .map(|entry| Self::record(state, &snapshot.folders, entry, snapshot.revision))
                .collect::<Result<_, _>>()?,
        })
    }

    fn login_input_from_card(
        card: LoginCard,
        fields: Fields<String>,
        replacing_urls: bool,
        folder_listed: bool,
    ) -> Result<LoginInput, Failure> {
        let extra_urls: Vec<String> = card.urls.into_iter().skip(1).collect();
        if !replacing_urls
            && !extra_urls.is_empty()
            && (fields.website.is_empty() || extra_urls.contains(&normalise_url(&fields.website)))
        {
            return Err(Failure::Unsupported);
        }
        let tags = fields.tags();
        Ok(LoginInput {
            id: Some(card.id),
            title: fields.name,
            url: fields.website,
            urls: extra_urls,
            tags,
            username: fields.username,
            email: card.email,
            password: String::new(),
            folder: if fields.folder.is_none() && !folder_listed {
                card.folder
            } else {
                String::new()
            },
            folder_id: fields.folder,
            totp: None,
            backup_codes: Vec::new(),
            keep_backup_codes: true,
            recovery_email: card.recovery_email.unwrap_or_default(),
            recovery_phone: card.recovery_phone.unwrap_or_default(),
            recovery_not_applicable: card.recovery_not_applicable,
            notes: fields.notes,
            match_rule: None,
            custom_fields: None,
            kept_secrets: None,
        })
    }

    fn edit_login(
        &self,
        draft: Draft<String, String>,
        proof: Option<Secret>,
        live: &dyn Fn() -> bool,
    ) -> Result<Record, Failure> {
        let state = &self.core.state;
        if !live() {
            return Err(Failure::Conflict);
        }
        Self::require_complete(state)?;
        let current = vault_snapshot_in_state(state).map_err(|_| Failure::Denied)?;
        if draft
            .fields
            .folder
            .as_ref()
            .is_some_and(|id| !current.folders.iter().any(|folder| folder.id == *id))
        {
            return Err(Failure::Conflict);
        }

        let mut draft = draft;
        let options = draft.fields.options.take();
        let mut saved_codes = 0;
        let mut saved_fields = Vec::new();
        let mut input = if let Some((id, expected)) = draft.target {
            if current.revision != expected || !current.entries.iter().any(|entry| entry.id == id) {
                return Err(Failure::Conflict);
            }
            let card = login_card_in_state(state, &id).map_err(|_| Failure::Conflict)?;
            saved_codes = card.backup_code_count;
            saved_fields = card.secret_fields.clone();
            let folder_listed = card
                .folder_id
                .as_ref()
                .is_some_and(|id| current.folders.iter().any(|folder| folder.id == *id));
            Self::login_input_from_card(card, draft.fields, options.is_some(), folder_listed)?
        } else {
            let tags = draft.fields.tags();
            LoginInput {
                id: None,
                title: draft.fields.name,
                url: draft.fields.website,
                urls: Vec::new(),
                tags,
                username: draft.fields.username,
                email: String::new(),
                password: String::new(),
                folder: String::new(),
                folder_id: draft.fields.folder,
                totp: None,
                backup_codes: Vec::new(),
                keep_backup_codes: true,
                recovery_email: String::new(),
                recovery_phone: String::new(),
                recovery_not_applicable: false,
                notes: draft.fields.notes,
                match_rule: None,
                custom_fields: None,
                kept_secrets: None,
            }
        };

        if let Some(options) = options {
            let urls: Vec<_> = options
                .websites
                .lines()
                .map(str::trim)
                .filter(|url| !url.is_empty())
                .map(normalise_url)
                .collect();
            let mut seen = std::collections::HashSet::from([normalise_url(&input.url)]);
            if !urls.is_empty()
                && (input.url.is_empty() || urls.iter().any(|url| !seen.insert(url.clone())))
            {
                return Err(Failure::InvalidSite);
            }
            input.urls = urls;
            input.email = options.email;
            input.recovery_email = options.recovery_email;
            input.recovery_phone = options.recovery_phone;
            if options.recovery_not_applicable
                && (!input.recovery_email.is_empty()
                    || !input.recovery_phone.is_empty()
                    || !draft.changes.backup_codes.is_empty()
                    || (saved_codes > 0 && !draft.changes.remove_backup_codes))
            {
                return Err(Failure::InvalidCodes);
            }
            input.recovery_not_applicable = options.recovery_not_applicable;
            input.match_rule = Some(match options.matching {
                WebsiteMatch::Exact => sesame_core::MatchRule::Exact,
                WebsiteMatch::Site => sesame_core::MatchRule::Site,
                WebsiteMatch::Never => sesame_core::MatchRule::Never,
            });
        }
        let replace = match (input.id.is_none(), draft.password) {
            (true, Password::Create(secret)) => (!secret.is_empty()).then_some(secret),
            (false, Password::Unchanged) => None,
            (false, Password::Replace(secret)) if !secret.is_empty() => Some(secret),
            _ => return Err(Failure::Denied),
        };
        self.core.accept_proof(proof)?;
        if replace.is_some() || draft.changes.requires_proof() {
            application::release::check_secret_read_presence(state, &self.core.presence)
                .map_err(crate::services::refused)?;
        }
        if let Some(fields) = draft.changes.custom {
            let mut custom = Vec::with_capacity(fields.len());
            let mut kept = Vec::new();
            for (index, field) in fields.into_iter().enumerate() {
                let mut value = String::new();
                if field.hidden
                    && let Some(from) = field.saved_value()
                {
                    let Some(source) = saved_fields
                        .iter()
                        .position(|key| key == &format!("field:{from}"))
                    else {
                        return Err(Failure::Conflict);
                    };
                    saved_fields.swap_remove(source);
                    kept.push(format!("field:{index}<-{from}"));
                } else {
                    value = field.value.expose().to_owned();
                }
                custom.push(sesame_core::CustomFieldEntry {
                    label: field.label,
                    value,
                    kind: if field.hidden { "secret" } else { "text" }.into(),
                });
            }
            input.custom_fields = Some(custom);
            input.kept_secrets = Some(kept);
        }
        if let Some(value) = draft.changes.totp {
            let trimmed = value.expose().trim();
            if !value.is_empty() && trimmed.is_empty() {
                return Err(Failure::InvalidTotp);
            }
            input.totp = Some(trimmed.to_owned());
        }
        input.keep_backup_codes = !draft.changes.remove_backup_codes;
        if !draft.changes.backup_codes.is_empty() {
            input.backup_codes = draft
                .changes
                .backup_codes
                .expose()
                .split([',', '\n'])
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect();
            if input.backup_codes.is_empty() {
                return Err(Failure::InvalidCodes);
            }
        }

        if !live() {
            return Err(Failure::Conflict);
        }
        if let Some(secret) = replace {
            input.password = secret.expose().to_owned();
        }
        let saved = application::logins::save_login_in_state(state, &self.core.presence, input)
            .map_err(|error| match error.as_str() {
                "The 2FA secret is not valid. Paste a base32 secret or an otpauth:// link." => {
                    Failure::InvalidTotp
                }
                "There are too many backup codes, or one is too long." => Failure::InvalidCodes,
                "Each website address must use http or https." => Failure::InvalidSite,
                sesame_app::release::PRESENCE_REQUIRED => Failure::Denied,
                "Enter a valid http or https website address." => Failure::InvalidSite,
                _ => crate::services::refused(error),
            })?;
        let entry = saved
            .snapshot
            .entries
            .iter()
            .find(|row| row.id == saved.id)
            .ok_or(Failure::Conflict)?;
        Self::record(
            state,
            &saved.snapshot.folders,
            entry,
            saved.snapshot.revision,
        )
    }
}

impl RecordVault for LatticeVaultHost {
    fn codes(
        &mut self,
        stamp: Stamp,
        live: &dyn Fn() -> bool,
    ) -> Result<Vec<sesame_native_ui::backend::CurrentCode>, Failure> {
        self.core.write_session(live, |core| core.codes(stamp))
    }
    fn create_alias(
        &mut self,
        stamp: Stamp,
        site: Option<String>,
        live: &dyn Fn() -> bool,
    ) -> Result<String, Failure> {
        self.core.write_session(live, |core| {
            core.alias_with(stamp, site, live, |request| async move {
                sesame_app::network::email_alias::create_alias(&request).await
            })
        })
    }
    fn services(&self) -> Result<Option<Services>, Failure> {
        self.core.write_session(&|| true, |core| {
            self.core.resume_icons();
            self.core.confirm_kit_time();
            let mut data = core.services()?;
            if let Some(file) = self
                .picked
                .as_ref()
                .and_then(|s| s.current(data.stamp))
                .or_else(|| self.verified.as_ref().and_then(|v| v.external(data.stamp)))
            {
                data.backups.get_or_insert_with(Vec::new).insert(0, file);
            }
            if let Some(saved) = &self.verified
                && saved.current(&data)
            {
                data.verified = Some(saved.info.clone());
            }
            Ok(Some(data))
        })
    }
    fn activity(
        &mut self,
        stamp: Stamp,
        query: sesame_native_ui::backend::ActivityQuery,
        live: &dyn Fn() -> bool,
    ) -> Result<sesame_native_ui::backend::ActivityPage, Failure> {
        self.core
            .write_session(live, |core| core.activity_page(stamp, query))
    }
    fn inspect_server(
        &mut self,
        input: String,
        live: &dyn Fn() -> bool,
    ) -> Result<sesame_native_ui::backend::ServerCheck, Failure> {
        self.core.inspect_own_server(&input, live)
    }
    fn prepare_report(
        &mut self,
        stamp: Stamp,
        live: &dyn Fn() -> bool,
    ) -> Result<sesame_native_ui::backend::Report, Failure> {
        self.core.prepare_report(stamp, live)
    }
    fn save_report(
        &mut self,
        stamp: Stamp,
        id: String,
        live: &dyn Fn() -> bool,
    ) -> Result<String, Failure> {
        self.core.save_report(stamp, &id, live)
    }
    fn send_report(
        &mut self,
        stamp: Stamp,
        id: String,
        live: &dyn Fn() -> bool,
    ) -> Result<sesame_native_ui::backend::ReportReceipt, Failure> {
        self.core.send_report(stamp, &id, live)
    }
    fn compare(
        &mut self,
        stamp: Stamp,
        ids: Vec<String>,
        live: &dyn Fn() -> bool,
    ) -> Result<sesame_core::MergeComparison, Failure> {
        self.core.write_session(live, |core| {
            if core.current()?.0 != stamp {
                return Err(Failure::Conflict);
            }
            application::logins::merge_comparison_in_state(&core.state, ids)
                .map_err(crate::services::told)
        })
    }
    fn import_file(
        &mut self,
        stamp: Stamp,
        source: usize,
        password: Secret,
        live: &dyn Fn() -> bool,
    ) -> Result<Arc<sesame_native_ui::backend::ImportPlan>, Failure> {
        let (pending, plan) = crate::imports::choose(&self.core, stamp, source, &password, live)?;
        self.import = Some(pending);
        Ok(plan)
    }
    fn preview(
        &mut self,
        stamp: Stamp,
        version: Version,
        live: &dyn Fn() -> bool,
    ) -> Result<Preview, Failure> {
        self.previewed = None;
        let item = self
            .core
            .write_session(live, |core| core.preview(stamp, &version))?;
        self.previewed = Some((stamp, version));
        Ok(item)
    }
    fn change(
        &mut self,
        stamp: Stamp,
        change: Change,
        live: &dyn Fn() -> bool,
    ) -> Result<(), Failure> {
        self.core.heard();
        let preview = self.previewed.take();
        let verified = self.verified.take();
        let picked = self.picked.take();
        let pending = self.import.take();
        match change {
            Change::DeleteLocalVault(password) => {
                return self
                    .core
                    .write_session(live, |core| core.remove_local_vault(stamp, password, live));
            }
            Change::EnableWebsiteIcons(proof) => {
                return self
                    .core
                    .write_session(live, |_| self.core.enable_icons(stamp, proof, live))
                    .and_then(|()| {
                        self.core
                            .change_preferences(|next| next.site_icons = true)
                            .inspect_err(|_| self.core.icons.stop())
                    });
            }
            Change::StopWebsiteIcons { clear } => {
                return self.core.write_session(live, |core| {
                    if core.current()?.0 != stamp || !live() {
                        return Err(Failure::Conflict);
                    }
                    if clear {
                        return core.clear_icon_cache(stamp.epoch);
                    }
                    core.icons.stop();
                    core.change_preferences(|next| next.site_icons = false)
                });
            }
            Change::BreachCheck(proof) => {
                return self
                    .core
                    .write_session(live, |_| self.core.breach_check(stamp, proof, live));
            }
            Change::StopBreachCheck => {
                return self.core.write_session(live, |core| {
                    if core.current()?.0 != stamp {
                        return Err(Failure::Conflict);
                    }
                    core.scan.cancel();
                    Ok(())
                });
            }
            Change::CheckLogin(id, proof) => {
                return self
                    .core
                    .write_session(live, |_| self.core.check_login(stamp, id, proof, live));
            }
            Change::Export(format, proof) => return self.core.export(stamp, format, proof, live),
            Change::Import {
                plan,
                proof,
                include_duplicates,
            } => {
                let pending = pending.ok_or(Failure::Conflict)?;
                return self.core.write_session(live, |core| {
                    core.confirm_change(stamp, proof, live, || {
                        pending.commit(core, stamp, &plan, include_duplicates)
                    })
                });
            }
            Change::SaveKit(kit, proof) => {
                let newest = self.core.held_kit().is_some_and(|held| held.kit == kit);
                self.core.save_kit(Some(stamp), kit, proof, live)?;
                if newest {
                    let _ = self.core.forget_unsaved_kit();
                }
                return Ok(());
            }
            Change::Key(change) => {
                return self
                    .core
                    .write_session(live, |core| core.change_key(stamp, change, live));
            }
            Change::ClearDiagnostics => return self.core.clear_diagnostics(stamp, live),
            Change::CheckAccount => return self.core.check_account(stamp, live),
            Change::PickBackup => {
                self.picked = Some(crate::backups::Selection::pick(&self.core, stamp, live)?);
                return Ok(());
            }
            Change::VerifyBackup(file, secret) => {
                let result = self.core.write_session(live, |core| {
                    core.verify_selected(stamp, file, picked.as_ref(), secret, live)
                });
                if matches!(&result, Err(Failure::Denied)) {
                    self.picked = picked;
                }
                self.verified = Some(result?);
                return Ok(());
            }
            Change::RestoreBackup {
                file,
                proof,
                secret,
                allow_older,
            } => {
                let saved = verified.ok_or(Failure::Conflict)?;
                return self.core.write_session(live, |core| {
                    core.confirm_change(stamp, proof, live, || {
                        saved.restore(core, stamp, file, secret, allow_older, live)
                    })
                });
            }
            _ => {}
        }
        if let Change::Document { id, action, proof } = change {
            return self.core.document_file(stamp, &id, action, proof, live);
        }
        if let Change::Restore(version) = &change
            && preview.as_ref() != Some(&(stamp, version.clone()))
        {
            return Err(Failure::Denied);
        }
        self.core
            .write_session(live, |core| core.change(stamp, change, live))
    }
    fn report(&mut self) -> Option<String> {
        self.core.heard()
    }
    fn capabilities(&self) -> VaultCapabilities {
        VaultCapabilities {
            folders: true,
            bulk_and_favourite: true,
            secret_release: true,
            lifecycle: true,
            extended_records: true,
            create_notes: true,
            create_items: true,
        }
    }

    fn session_revoker(&self) -> Option<Box<dyn Fn() + Send>> {
        let core = self.core.clone();
        Some(Box::new(move || {
            core.stop_releases();
            core.lock_beside_the_worker();
        }))
    }

    fn lock(&mut self) {
        self.import = None;
        self.verified = None;
        self.picked = None;
        self.previewed = None;
        self.core.reports.release();
        let opener = self.core.opener.lock().ok().and_then(|held| held.clone());
        let locked = answering(opener, || {
            application::lifecycle::lock_if_unlocked(&self.core.state, self.core.as_ref())
        });
        if !matches!(locked, Ok(true)) {
            self.core.revoke_access();
        }
    }

    fn unlock(&mut self, pwd: Secret, live: &dyn Fn() -> bool) -> Result<Snapshot, Failure> {
        self.authenticate(live, |core| {
            let password = Zeroizing::new(pwd.expose().to_owned());
            drop(pwd);
            application::lifecycle::unlock_vault_in_state(
                &core.state,
                &core.presence,
                core,
                password,
            )
            .map_err(unproven)
        })
    }

    fn supports_windows_hello(&self) -> bool {
        self.core.hello_enabled().unwrap_or(false)
    }

    fn unlock_windows_hello(&mut self, live: &dyn Fn() -> bool) -> Result<Snapshot, Failure> {
        if !cfg!(windows) {
            return Err(Failure::Unsupported);
        }
        self.authenticate(live, |core| {
            if core.hello_enabled() != Some(true) {
                return Err(Failure::Denied);
            }
            application::unlock::unlock_with_windows_hello_in_state(&core.state, core)
                .map_err(unproven)
        })
    }

    fn unlock_pin(&mut self, pin: Secret, live: &dyn Fn() -> bool) -> Result<Snapshot, Failure> {
        self.authenticate(live, |core| {
            let digits = pin.expose().to_owned();
            drop(pin);
            application::unlock::unlock_pin_vault_in_state(&core.state, core, digits).map_err(
                |error| match error.as_str() {
                    "That PIN is not correct." => Failure::Denied,
                    message if message.starts_with("Too many incorrect PIN attempts.") => {
                        Failure::Said(message.into())
                    }
                    _ => Failure::Storage,
                },
            )
        })
    }

    fn unlock_recovery(
        &mut self,
        kit: Secret,
        live: &dyn Fn() -> bool,
    ) -> Result<Snapshot, Failure> {
        self.authenticate(live, |core| {
            let recovery = Zeroizing::new(kit.expose().to_owned());
            drop(kit);
            application::unlock::unlock_recovery_vault_in_state(&core.state, core, recovery)
                .inspect(|_| {
                    let _ = core.forget_unsaved_kit();
                })
                .map_err(unproven)
        })
    }

    fn refresh(&mut self) -> Result<Snapshot, Failure> {
        let _writer = self.core.writers.lock().map_err(|_| Failure::Storage)?;
        let snapshot = vault_snapshot_in_state(&self.core.state).map_err(|_| Failure::Denied)?;
        Self::snapshot(&self.core.state, snapshot)
    }

    fn save(
        &mut self,
        draft: Draft<String, String>,
        proof: Option<Secret>,
        live: &dyn Fn() -> bool,
    ) -> Result<Record, Failure> {
        let _writer = self.core.writers.lock().map_err(|_| Failure::Storage)?;
        self.edit_login(draft, proof, live)
    }

    fn search(&mut self, query: &str) -> Result<Vec<String>, Failure> {
        Self::require_complete(&self.core.state)?;
        application::search::search_items_in_state(&self.core.state, query)
            .map_err(|_| Failure::Storage)
    }

    fn manage_folder(
        &mut self,
        op: FolderOp,
        live: &dyn Fn() -> bool,
    ) -> Result<Snapshot, Failure> {
        let _writer = self.core.writers.lock().map_err(|_| Failure::Storage)?;
        Self::require_complete(&self.core.state)?;
        if !live() {
            return Err(Failure::Conflict);
        }
        let state = &self.core.state;
        let change = match &op {
            FolderOp::Create(name) => Some((None, name)),
            FolderOp::Rename { id, name } => Some((Some(id), name)),
            FolderOp::Delete(_) => None,
        };
        if let Some((id, name)) = change {
            let current = vault_snapshot_in_state(state).map_err(|_| Failure::Denied)?;
            let normalized = name.to_lowercase();
            if !Folder::valid_name(name)
                || current.folders.iter().any(|folder| {
                    Some(&folder.id) != id && folder.name.to_lowercase() == normalized
                })
            {
                return Err(Failure::Conflict);
            }
        }
        use application::logins::FolderChange;
        let change = match &op {
            FolderOp::Create(name) => FolderChange::Create(name),
            FolderOp::Rename { id, name } => FolderChange::Rename(id, name),
            FolderOp::Delete(id) => FolderChange::Delete(id),
        };
        let snapshot = application::logins::change_folder_in_state(state, change, live)
            .map_err(|_| Failure::Storage)?;
        if !live() {
            return Err(Failure::Conflict);
        }
        Self::snapshot(state, snapshot)
    }

    fn set_favourite(
        &mut self,
        id: &str,
        favourite: bool,
        live: &dyn Fn() -> bool,
    ) -> Result<Snapshot, Failure> {
        self.bulk_mutate(
            BulkMutation::SetFavourite {
                ids: vec![id.to_owned()],
                favourite,
            },
            live,
        )
    }

    fn bulk_mutate(
        &mut self,
        op: BulkMutation,
        live: &dyn Fn() -> bool,
    ) -> Result<Snapshot, Failure> {
        let _writer = self.core.writers.lock().map_err(|_| Failure::Storage)?;
        Self::require_complete(&self.core.state)?;
        if !live() {
            return Err(Failure::Conflict);
        }
        let state = &self.core.state;
        use application::logins::BulkItemChange;
        let (ids, change) = match op {
            BulkMutation::SetFavourite { ids, favourite } => {
                (ids, BulkItemChange::Favourite(favourite))
            }
            BulkMutation::MoveFolder { ids, ref folder_id } => {
                (ids, BulkItemChange::MoveFolder(folder_id.as_deref()))
            }
            BulkMutation::AddTag { ids, ref tag } => (ids, BulkItemChange::AddTag(tag)),
            BulkMutation::Delete { ids } => (ids, BulkItemChange::Trash),
        };
        let snapshot = application::logins::change_items_in_state(state, ids, change, live)
            .map_err(|_| Failure::Storage)?;
        if !live() {
            return Err(Failure::Conflict);
        }
        Self::snapshot(state, snapshot)
    }

    fn release_secret(
        &mut self,
        id: &str,
        revision: u64,
        field: SecretField,
        kind: ReleaseKind,
        proof: Option<Secret>,
        live: &dyn Fn() -> bool,
    ) -> Result<Secret, Failure> {
        let _writer = self.core.writers.lock().map_err(|_| Failure::Storage)?;
        Self::require_complete(&self.core.state)?;
        if !live() {
            return Err(Failure::Conflict);
        }
        let state = &self.core.state;
        let snapshot = vault_snapshot_in_state(state).map_err(|_| Failure::Denied)?;
        if snapshot.revision != revision {
            return Err(Failure::Conflict);
        }
        if kind == ReleaseKind::AutoType {
            #[cfg(windows)]
            if field == SecretField::Password
                && let Some(proof) = proof.filter(|v| !v.is_empty())
            {
                return crate::autotype::fill(state, &self.core.presence, id, proof, live);
            }
            return Err(Failure::Denied);
        }
        match field {
            SecretField::Username | SecretField::Website => {
                let card = login_card_in_state(state, id).map_err(|_| Failure::Conflict)?;
                let value = if field == SecretField::Username {
                    card.username
                } else {
                    card.url
                };
                let mut secret = Secret::with_capacity(value.len());
                secret.push_str(&value);
                Ok(secret)
            }
            SecretField::Password
            | SecretField::CustomField(_)
            | SecretField::Imported(_)
            | SecretField::BackupCodes => {
                self.core.accept_proof(proof)?;
                if live() {
                    let entry = if kind == ReleaseKind::Copy {
                        EntryKind::Copy
                    } else {
                        EntryKind::Reveal
                    };
                    let login_field = |field: &str| {
                        application::reveal::release_item_field_in_state(
                            state,
                            &self.core.presence,
                            entry,
                            id,
                            "login",
                            field,
                        )
                    };
                    match field {
                        SecretField::Imported(index) => {
                            self.core.reveal_imported_field(id, index, entry)
                        }
                        SecretField::CustomField(index)
                            if snapshot.items.iter().any(|entry| entry.id == id) =>
                        {
                            self.core.reveal_stored_field(id, index, entry)
                        }
                        SecretField::CustomField(index) => login_field(&format!("field:{index}")),
                        SecretField::BackupCodes => login_field("backupCodes"),
                        _ => login_field("password"),
                    }
                    .map(|revealed| {
                        let mut secret = Secret::with_capacity(revealed.len());
                        secret.push_str(&revealed);
                        self.core.activity_changed();
                        secret
                    })
                    .map_err(crate::services::refused)
                } else {
                    Err(Failure::Conflict)
                }
            }
            _ => Err(Failure::Unsupported),
        }
    }
}

#[cfg(windows)]
impl HostCore {
    pub(crate) fn lock_for_update(&self, live: &dyn Fn() -> bool) -> VaultResult<()> {
        let _guard = self
            .writers
            .lock()
            .map_err(|_| "Sesame could not lock the vault.")?;
        if !live() {
            return Err("Update cancelled.".into());
        }
        self.revoke_access();
        application::lifecycle::lock_and_notify(&self.state, self)
    }
}
