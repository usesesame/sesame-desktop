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
    ChangeMasterPasswordRequest, LoginCard, LoginInput, UnlockedVault, VaultResult, VaultSnapshot,
    VaultState, normalise_url,
};
use sesame_core::storage;
use sesame_native_ui::backend::{
    BulkMutation, Change, Draft, Failure, Fields, Folder, FolderOp, LoginOptions, Password,
    Preview, Record, RecordVault, ReleaseKind, Row, SecretField, Services, Snapshot, Stamp,
    VaultCapabilities, Version, WebsiteMatch,
};
use time::OffsetDateTime;
use zeroize::Zeroizing;

use crate::paths::AppPaths;

pub struct HostCore {
    paths: AppPaths,
    pub state: VaultState,
    writers: Mutex<()>,
    pub presence: ReleasePresence,
    pub terminal: TerminalAllowances,
    pub scan: BreachScanState,
    pub approvals: BrowserFillState,
    reset: Mutex<Option<ResetSender<sesame_native_ui::Msg>>>,
}

impl HostCore {
    pub fn new(paths: AppPaths) -> Arc<Self> {
        let presence = ReleasePresence::default();
        presence.set_strict_secret_presence(true);
        Arc::new(Self {
            paths,
            state: VaultState::default(),
            writers: Mutex::new(()),
            presence,
            terminal: TerminalAllowances::default(),
            scan: BreachScanState::default(),
            approvals: BrowserFillState::default(),
            reset: Mutex::new(None),
        })
    }

    pub fn write_session<T>(
        &self,
        live: &dyn Fn() -> bool,
        operation: impl FnOnce(&Self) -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        let _writer = self.writers.lock().map_err(|_| Failure::Storage)?;
        if !live() {
            return Err(Failure::Conflict);
        }
        let result = operation(self);
        if !live() {
            application::lifecycle::lock_and_notify(&self.state, self)
                .map_err(|_| Failure::Storage)?;
            return Err(Failure::Conflict);
        }
        result
    }

    pub fn paths(&self) -> &AppPaths {
        &self.paths
    }

    pub fn bind_reset_sender(&self, sender: ResetSender<sesame_native_ui::Msg>) {
        if let Ok(mut guard) = self.reset.lock() {
            *guard = Some(sender);
        }
    }

    pub fn revoke_access(&self) {
        self.revoke_presence();
        self.cancel_pending_approvals();
        self.forget_terminal_allowances();
        self.cancel_breach_scan();
    }
}

impl DesktopEffects for HostCore {
    fn vault_path(&self) -> VaultResult<PathBuf> {
        Ok(self.paths.vault_path())
    }

    fn report_key_page_fallback(&self, _: &UnlockedVault) {}

    fn observe_unlock(&self, _: &VaultSnapshot) {}

    fn claim_idle_sync_store(&self) -> Option<(SyncStore, ManualRun)> {
        None
    }

    fn sync_store(&self) -> Option<SyncStore> {
        Some(SyncStore::new(self.paths.data_dir().to_path_buf()))
    }

    fn observe_lock(&self, _: &VaultState) {
        self.cancel_pending_approvals();
    }

    fn clear_armed_clipboard(&self) -> VaultResult<()> {
        Ok(())
    }

    fn copy_secret(&self, _: Zeroizing<String>, _: Option<u64>) -> VaultResult<u64> {
        Err("Clipboard copies flow through the Lattice window host.".into())
    }

    fn revoke_presence(&self) {
        self.presence.revoke();
    }

    fn forget_terminal_allowances(&self) {
        self.terminal.forget_all();
    }

    fn cancel_breach_scan(&self) {
        self.scan.cancel();
    }

    fn emit_vault_locked(&self) -> Result<(), ()> {
        let reset = self.reset.lock().ok().and_then(|mut guard| guard.take());
        if let Some(sender) = reset {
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

    fn reset_rollback_after_restore(&self, _: Option<&str>, _: u64) {}

    fn cancel_pending_approvals(&self) {
        self.approvals.cancel_pending();
    }

    fn report_backup_io_error(&self) {}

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

    fn reset_rollback_record(&self, _: &str, _: u64) -> VaultResult<()> {
        Ok(())
    }

    fn record_browser_host_registration(&self, _: &'static str) {}

    fn confirm_natively(&self, _: &NativePrompt, _: &dyn Fn() -> bool) -> bool {
        false
    }

    fn emit_browser_approval_cancelled(&self, _: ApprovalKind, _: &str, _: &'static str) {}

    fn emit_breach_scan_progress(&self, _: usize, _: usize) {}

    fn emit_breach_scan_finished(&self) {}
}

pub struct LatticeVaultHost {
    previewed: Option<(Stamp, Version)>,
    core: Arc<HostCore>,
}

impl LatticeVaultHost {
    pub fn new(core: Arc<HostCore>) -> Self {
        Self {
            core,
            previewed: None,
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
        if !live() {
            return Err(Failure::Conflict);
        }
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
    }

    fn record(state: &VaultState, id: &str, revision: u64) -> Result<Record, Failure> {
        let card = login_card_in_state(state, id).map_err(|_| Failure::Conflict)?;
        Ok(Record {
            id: card.id,
            row: Row {
                revision,
                favourite: card.favourite,
                has_password: card.has_password,
                fields: Fields {
                    options: Some(Box::new(LoginOptions {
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
                        has_totp: card.has_totp,
                        backup_code_count: card.backup_code_count,
                        recovery_not_applicable: card.recovery_not_applicable,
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
                    folder: card.folder_id,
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
                .map(|folder| Folder {
                    id: folder.id.clone(),
                    name: folder.name.clone(),
                })
                .collect(),
            records: snapshot
                .entries
                .iter()
                .map(|entry| Self::record(state, &entry.id, snapshot.revision))
                .collect::<Result<_, _>>()?,
        })
    }

    fn login_input_from_card(
        card: LoginCard,
        fields: Fields<String>,
        replacing_urls: bool,
    ) -> Result<LoginInput, Failure> {
        if card.editor_addresses.is_some()
            || card.tags.iter().any(|tag| {
                tag.contains([',', ';', '\n']) || tag.trim() != tag || tag.chars().count() > 100
            })
            || card.email.trim() != card.email
            || card.recovery_email.as_ref().is_some_and(|s| s.trim() != s)
            || card.recovery_phone.as_ref().is_some_and(|s| s.trim() != s)
            || (card.recovery_not_applicable
                && (card.recovery_email.is_some()
                    || card.recovery_phone.is_some()
                    || card.backup_code_count != 0))
        {
            return Err(Failure::Unsupported);
        }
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
            folder: String::new(),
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
            if card.folder_id.as_ref().is_some_and(|folder_id| {
                !current
                    .folders
                    .iter()
                    .any(|folder| folder.id == *folder_id && folder.name == card.folder)
            }) || (card.folder_id.is_none() && !card.folder.is_empty())
            {
                return Err(Failure::Unsupported);
            }
            Self::login_input_from_card(card, draft.fields, options.is_some())?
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
        match (replace.is_some() || draft.changes.requires_proof(), proof) {
            (true, Some(password)) if !password.is_empty() => {
                self.core
                    .presence
                    .grant_with_password_in(state, password.expose())
                    .map_err(|_| Failure::Denied)?;
            }
            (false, None) => {}
            _ => return Err(Failure::Denied),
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
                _ => Failure::Storage,
            })?;
        Self::record(state, &saved.id, saved.snapshot.revision)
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
    fn create_alias(&mut self, stamp: Stamp, live: &dyn Fn() -> bool) -> Result<String, Failure> {
        self.core.write_session(live, |core| {
            core.alias_with(stamp, live, |request| async move {
                sesame_app::network::email_alias::create_alias(&request).await
            })
        })
    }
    fn services(&self) -> Result<Option<Services>, Failure> {
        self.core
            .write_session(&|| true, |core| core.services().map(Some))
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
        let preview = self.previewed.take();
        if let Change::Restore(version) = &change
            && preview.as_ref() != Some(&(stamp, version.clone()))
        {
            return Err(Failure::Denied);
        }
        self.core
            .write_session(live, |core| core.change(stamp, change, live))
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
        Some(Box::new(move || core.revoke_access()))
    }

    fn lock(&mut self) {
        self.previewed = None;
        if !matches!(
            application::lifecycle::lock_if_unlocked(&self.core.state, self.core.as_ref()),
            Ok(true)
        ) {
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
            .map_err(|_| Failure::Denied)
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
                        Failure::Busy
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
                .map_err(|_| Failure::Denied)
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
        self.core.presence.revoke();
        let result = self.edit_login(draft, proof, live);
        self.core.presence.revoke();
        result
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
        let snapshot = match op {
            FolderOp::Create(name) => application::logins::create_folder_in_state(state, &name),
            FolderOp::Rename { id, name } => {
                application::logins::rename_folder_in_state(state, &id, &name)
            }
            FolderOp::Delete(id) => application::logins::delete_folder_in_state(state, &id),
        }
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
        let _writer = self.core.writers.lock().map_err(|_| Failure::Storage)?;
        Self::require_complete(&self.core.state)?;
        if !live() {
            return Err(Failure::Conflict);
        }
        let snapshot =
            application::logins::set_item_favourite_in_state(&self.core.state, id, favourite)
                .map_err(|_| Failure::Storage)?;
        if !live() {
            return Err(Failure::Conflict);
        }
        Self::snapshot(&self.core.state, snapshot)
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
        let snapshot = match op {
            BulkMutation::SetFavourite { ids, favourite } => {
                let mut latest = None;
                for id in ids {
                    if !live() {
                        return Err(Failure::Conflict);
                    }
                    latest = Some(
                        application::logins::set_item_favourite_in_state(state, &id, favourite)
                            .map_err(|_| Failure::Storage)?,
                    );
                }
                latest.ok_or(Failure::Conflict)?
            }
            BulkMutation::MoveFolder { ids, folder_id } => {
                application::logins::bulk_assign_folder_in_state(state, ids, folder_id.as_deref())
                    .map_err(|_| Failure::Storage)?
            }
            BulkMutation::AddTag { ids, tag } => {
                application::logins::add_items_tag_in_state(state, ids, &tag)
                    .map_err(|_| Failure::Storage)?
            }
            BulkMutation::Delete { ids } => {
                let mut latest = None;
                for id in ids {
                    if !live() {
                        return Err(Failure::Conflict);
                    }
                    latest = Some(
                        application::logins::delete_login_in_state(state, &id)
                            .map_err(|_| Failure::Storage)?
                            .snapshot,
                    );
                }
                latest.ok_or(Failure::Conflict)?
            }
        };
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
        if kind == ReleaseKind::AutoType {
            return Err(Failure::Denied);
        }
        let snapshot = vault_snapshot_in_state(state).map_err(|_| Failure::Denied)?;
        if snapshot.revision != revision {
            return Err(Failure::Conflict);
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
            SecretField::Password | SecretField::CustomField(_) | SecretField::BackupCodes => {
                self.core.presence.revoke();
                let Some(password) = proof.filter(|p| !p.is_empty()) else {
                    return Err(Failure::Denied);
                };
                let grant = self
                    .core
                    .presence
                    .grant_with_password_in(state, password.expose());
                drop(password);
                if grant.is_err() {
                    self.core.presence.revoke();
                    return Err(Failure::Denied);
                }
                let result = if live() {
                    match field {
                        SecretField::CustomField(index)
                            if snapshot.items.iter().any(|entry| entry.id == id) =>
                        {
                            self.core.reveal_stored_field(id, index)
                        }
                        SecretField::CustomField(index) => {
                            application::reveal::reveal_item_field_in_state(
                                state,
                                &self.core.presence,
                                id,
                                "login",
                                &format!("field:{index}"),
                            )
                        }
                        SecretField::BackupCodes => {
                            application::reveal::reveal_item_field_in_state(
                                state,
                                &self.core.presence,
                                id,
                                "login",
                                "backupCodes",
                            )
                        }
                        _ => application::logins::reveal_login_secret_in_state(
                            state,
                            &self.core.presence,
                            id,
                        ),
                    }
                    .map(|revealed| {
                        let mut secret = Secret::with_capacity(revealed.len());
                        secret.push_str(&revealed);
                        secret
                    })
                    .map_err(|_| Failure::Denied)
                } else {
                    Err(Failure::Conflict)
                };
                self.core.presence.revoke();
                result
            }
            _ => Err(Failure::Unsupported),
        }
    }

    fn change_master_password(
        &mut self,
        current: Secret,
        next: Secret,
        live: &dyn Fn() -> bool,
    ) -> Result<(), Failure> {
        let _writer = self.core.writers.lock().map_err(|_| Failure::Storage)?;
        self.core.presence.revoke();
        Self::require_complete(&self.core.state)?;
        if !live() {
            return Err(Failure::Conflict);
        }
        let state = &self.core.state;
        let has_recovery = state
            .session
            .lock()
            .ok()
            .and_then(|session| session.as_ref().map(|vault| vault.recovery_wrap.is_some()))
            .unwrap_or(false);
        let request = if has_recovery {
            ChangeMasterPasswordRequest {
                current_password: None,
                recovery_kit: Some(current.expose().to_owned()),
                new_password: next.expose().to_owned(),
            }
        } else {
            ChangeMasterPasswordRequest {
                current_password: Some(current.expose().to_owned()),
                recovery_kit: None,
                new_password: next.expose().to_owned(),
            }
        };
        drop(current);
        drop(next);
        let result = application::unlock::change_master_password_in_state(
            state,
            &self.core.presence,
            self.core.as_ref(),
            request,
        )
        .map(|_| ())
        .map_err(|_| Failure::Denied);
        self.core.presence.revoke();
        result
    }
}
