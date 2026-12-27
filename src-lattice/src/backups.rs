use crate::{
    host::HostCore,
    services::{backup_refused, when},
};
use latticeui::secret::Secret;
use sesame_app::application::{
    backups,
    file_choices::{FilePurpose, FileSelectionState},
};
use sesame_core::RestoreBackupRequest;
use sesame_native_ui::backend::{BackupInfo, Failure, LocalBackup, Services, Stamp};
use std::time::{Duration, Instant, SystemTime};

pub(crate) struct Selection {
    stamp: Stamp,
    choices: std::sync::Arc<FileSelectionState>,
    token: String,
    file: LocalBackup,
    created: Instant,
}
fn external_file(path: &std::path::Path) -> Result<LocalBackup, Failure> {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|n| n.ends_with(".sesame") && !n.chars().any(char::is_control))
        .ok_or(Failure::InvalidFile)?;
    let meta = path.symlink_metadata().map_err(|_| Failure::InvalidFile)?;
    if !path.is_absolute() || !meta.is_file() || meta.len() == 0 {
        return Err(Failure::InvalidFile);
    }
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
        .ok_or(Failure::InvalidFile)?;
    Ok(LocalBackup {
        external: true,
        name: name.into(),
        bytes: meta.len(),
        modified: modified.as_nanos(),
        when: format!("Selected file · {}", when(modified.as_secs())),
    })
}
impl Selection {
    pub fn pick(core: &HostCore, stamp: Stamp, live: &dyn Fn() -> bool) -> Result<Self, Failure> {
        if !live() || core.current()?.0 != stamp {
            return Err(Failure::Conflict);
        }
        let path =
            crate::attachments::choose_file("Choose an encrypted Sesame backup", None, live)?;
        let file = external_file(&path)?;
        if path
            .canonicalize()
            .map_err(|_| Failure::InvalidFile)?
            .starts_with(
                core.paths()
                    .data_dir()
                    .canonicalize()
                    .map_err(|_| Failure::Storage)?,
            )
        {
            return Err(Failure::InvalidFile);
        }
        let choices = std::sync::Arc::new(FileSelectionState::default());
        let token = choices
            .issue(FilePurpose::BackupRead, path)
            .map_err(|_| Failure::InvalidFile)?;
        core.write_session(live, |host| {
            if host.current()?.0 != stamp {
                return Err(Failure::Conflict);
            }
            backups::inspect_backup_in_state(&host.state, host, &choices, Some(&token), None)
                .map_err(backup_refused)?;
            Ok(())
        })?;
        Ok(Self {
            stamp,
            choices,
            token,
            file,
            created: Instant::now(),
        })
    }
    pub fn current(&self, stamp: Stamp) -> Option<LocalBackup> {
        if stamp != self.stamp || self.created.elapsed() >= Duration::from_secs(120) {
            return None;
        }
        let path = self
            .choices
            .peek(&self.token, FilePurpose::BackupRead)
            .ok()?;
        external_file(&path).ok().filter(|f| f == &self.file)
    }
}

pub(crate) struct Verified {
    pub info: BackupInfo,
    stamp: Stamp,
    vault_id: String,
    choices: std::sync::Arc<FileSelectionState>,
    token: String,
    created: Instant,
}

impl HostCore {
    pub(crate) fn remove_local_vault(
        &self,
        stamp: Stamp,
        password: Secret,
        live: &dyn Fn() -> bool,
    ) -> Result<(), Failure> {
        let directory = self.paths().data_dir();
        let store = sesame_app::application::sync::SyncStore::new(directory.to_owned());
        if !live() || self.current()?.0 != stamp || password.is_empty() {
            return Err(Failure::Conflict);
        }
        if store.identity_present()
            || store
                .load_join_state()
                .map_err(|_| Failure::Storage)?
                .is_some()
            || sesame_app::network::desktop_sync::linked_device(directory)
                .map_err(|_| Failure::Storage)?
                .is_some()
        {
            return Err(Failure::Unsupported);
        }
        let result = backups::delete_checked_local_vault_in_state(
            &self.state,
            self,
            password.expose().to_owned(),
            |session| {
                live()
                    && self.state.session_epoch() == stamp.epoch
                    && session.is_some_and(|s| {
                        s.setup_complete && s.snapshot().revision == stamp.revision
                    })
            },
        );
        if self.state.session_epoch() != stamp.epoch {
            self.revoke_access();
        }
        result.map_err(|_| {
            if self.state.session_epoch() == stamp.epoch {
                Failure::Denied
            } else {
                Failure::RefreshRequired
            }
        })?;
        self.revoke_access();
        self.remove_icon_cache()
            .map_err(|_| Failure::RefreshRequired)?;
        sesame_app::sync::state::forget_protected(&directory.join("vault-high-water.json"))
            .map_err(|_| Failure::RefreshRequired)?;
        sesame_app::sync::state::forget(&directory.join("activity-settings.json"))
            .map_err(|_| Failure::RefreshRequired)?;
        self.forget_unsaved_kit()
            .map_err(|_| Failure::RefreshRequired)?;
        if let Ok(mut notice) = self.rollback.lock() {
            *notice = None;
        }
        Ok(())
    }

    pub fn save_kit(
        &self,
        stamp: Option<Stamp>,
        kit: Secret,
        password: Secret,
        live: &dyn Fn() -> bool,
    ) -> Result<(), Failure> {
        use sesame_core::key_proof::SecretProof;
        let epoch = self.state.session_epoch();
        if !live() || kit.is_empty() || password.is_empty() {
            return Err(Failure::Denied);
        }
        let path = crate::attachments::choose_file(
            "Save recovery kit",
            Some("sesame-recovery-kit.txt".into()),
            live,
        )?;
        let dir = path
            .parent()
            .and_then(|p| p.canonicalize().ok())
            .ok_or(Failure::InvalidFile)?;
        if !path.is_absolute()
            || path.extension().and_then(|s| s.to_str()) != Some("txt")
            || dir.starts_with(
                self.paths()
                    .data_dir()
                    .canonicalize()
                    .map_err(|_| Failure::Storage)?,
            )
        {
            return Err(Failure::InvalidFile);
        }
        let path = dir.join(path.file_name().ok_or(Failure::InvalidFile)?);
        if !path
            .symlink_metadata()
            .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
        {
            return Err(Failure::InvalidFile);
        }
        self.write_session(live, |core| {
            if epoch != core.state.session_epoch()
                || stamp.is_some_and(|s| !core.current().is_ok_and(|(current, _)| current == s))
            {
                return Err(Failure::Conflict);
            }
            let presence = sesame_app::release::ReleasePresence::default();
            presence.set_strict_secret_presence(true);
            presence
                .grant_with_password_in(&core.state, password.expose())
                .map_err(|_| Failure::Denied)?;
            let settings = sesame_app::application::lifecycle::key_settings_in_state(
                &core.state,
                "Vault locked",
            )
            .map_err(|_| Failure::Conflict)?;
            let proof =
                SecretProof::recovery_kit(&settings, kit.expose()).map_err(|_| Failure::Denied)?;
            {
                let session = core.state.session.lock().map_err(|_| Failure::Storage)?;
                let vault = session.as_ref().ok_or(Failure::Conflict)?;
                if vault.setup_complete != stamp.is_some()
                    || !proof.opens(vault).map_err(|_| Failure::Denied)?
                {
                    return Err(Failure::Conflict);
                }
            }
            if !live() || epoch != core.state.session_epoch() {
                return Err(Failure::Conflict);
            }
            let choices = FileSelectionState::default();
            let token = choices
                .issue(FilePurpose::RecoveryKitExport, path)
                .map_err(|_| Failure::InvalidFile)?;
            backups::save_new_recovery_kit_in_state(
                &core.state,
                &presence,
                &choices,
                zeroize::Zeroizing::new(kit.expose().to_owned()),
                &token,
            )
            .map_err(|_| Failure::Storage)?;
            Ok(())
        })
    }

    pub fn restore_new_profile(
        &self,
        secret: Secret,
        live: &dyn Fn() -> bool,
    ) -> Result<(), Failure> {
        let target = self.paths().vault_path();
        let empty = || {
            target
                .symlink_metadata()
                .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
        };
        if !live() || !empty() || secret.is_empty() {
            return Err(Failure::Conflict);
        }
        let source =
            crate::attachments::choose_file("Restore an encrypted Sesame backup", None, live)?;
        external_file(&source)?;
        let choices = FileSelectionState::default();
        let token = choices
            .issue(FilePurpose::BackupRead, source)
            .map_err(|_| Failure::InvalidFile)?;
        self.write_session(live, |core| {
            if !empty()
                || core
                    .state
                    .session
                    .lock()
                    .map_err(|_| Failure::Storage)?
                    .is_some()
            {
                return Err(Failure::Conflict);
            }
            backups::inspect_backup_in_state(&core.state, core, &choices, Some(&token), None)
                .map_err(backup_refused)?;
            if !live() || !empty() {
                return Err(Failure::Conflict);
            }
            backups::restore_checked_backup_in_state(
                &core.state,
                &core.presence,
                core,
                &choices,
                RestoreBackupRequest {
                    token: Some(token),
                    source: None,
                    secret: secret.expose().to_owned(),
                    confirm_older: false,
                },
                |_, _, replaced| live() && replaced.is_none() && empty(),
            )
            .map_err(backup_refused)?;
            core.record_profile_created();
            Ok(())
        })
    }

    pub(crate) fn export(
        &self,
        stamp: Stamp,
        format: sesame_native_ui::backend::ExportFormat,
        proof: Secret,
        live: &dyn Fn() -> bool,
    ) -> Result<(), Failure> {
        use sesame_native_ui::backend::ExportFormat::*;
        if !live() || self.current()?.0 != stamp {
            return Err(Failure::Conflict);
        }
        let (name, purpose) = match format {
            Backup => ("backup.sesame", FilePurpose::BackupExport),
            Csv => ("logins.csv", FilePurpose::CsvExport),
            Json => ("vault.json", FilePurpose::JsonExport),
        };
        let path = crate::attachments::choose_file("Export vault", Some(name.into()), live)?;
        let parent = path
            .parent()
            .ok_or(Failure::InvalidFile)?
            .canonicalize()
            .map_err(|_| Failure::InvalidFile)?;
        if !path.is_absolute()
            || parent.starts_with(
                self.paths()
                    .data_dir()
                    .canonicalize()
                    .map_err(|_| Failure::Storage)?,
            )
        {
            return Err(Failure::InvalidFile);
        }
        let path = parent.join(path.file_name().ok_or(Failure::InvalidFile)?);
        if path.extension() != std::path::Path::new(name).extension() {
            return Err(Failure::InvalidFile);
        }
        self.write_session(live, |core| {
            core.confirm_change(stamp, proof, live, || {
                let unused = |p: &std::path::Path| {
                    p.symlink_metadata()
                        .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
                };
                if !unused(&path) {
                    return Err(Failure::InvalidFile);
                }
                if format == Csv {
                    let stem = path
                        .file_stem()
                        .and_then(|v| v.to_str())
                        .ok_or(Failure::InvalidFile)?;
                    if !unused(&path.with_file_name(format!("{stem}-identities.csv"))) {
                        return Err(Failure::InvalidFile);
                    }
                }
                let choices = std::sync::Arc::new(FileSelectionState::default());
                let token = choices
                    .issue(purpose, path)
                    .map_err(|_| Failure::InvalidFile)?;
                if !live() {
                    return Err(Failure::Conflict);
                }
                match format {
                    Backup => backups::export_backup_in_state(
                        &core.state,
                        &core.presence,
                        core,
                        &choices,
                        Some(&token),
                        None,
                    )
                    .map(|_| ()),
                    Csv => backups::export_vault_csv_in_state(
                        &core.state,
                        &core.presence,
                        &choices,
                        Some(&token),
                        None,
                    )
                    .map(|_| ()),
                    Json => backups::export_vault_json_in_state(
                        &core.state,
                        &core.presence,
                        &choices,
                        Some(&token),
                        None,
                    )
                    .map(|_| ()),
                }
                .map_err(crate::services::told)
            })
        })
    }

    pub(crate) fn local_backups(&self) -> Result<Vec<LocalBackup>, Failure> {
        let directory = self.paths().data_dir().join("backups");
        match directory.symlink_metadata() {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Ok(m) if m.is_dir() => {}
            _ => return Err(Failure::InvalidFile),
        }
        let mut files = Vec::new();
        for entry in directory.read_dir().map_err(|_| Failure::Storage)? {
            let entry = entry.map_err(|_| Failure::Storage)?;
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if !name.ends_with(".sesame") || name.chars().any(char::is_control) {
                continue;
            }
            let Ok(meta) = entry.path().symlink_metadata() else {
                continue;
            };
            if !meta.is_file() || meta.len() == 0 {
                continue;
            }
            let Ok(modified) = meta.modified().and_then(|time| {
                time.duration_since(SystemTime::UNIX_EPOCH)
                    .map_err(std::io::Error::other)
            }) else {
                continue;
            };
            files.push(LocalBackup {
                external: false,
                name,
                bytes: meta.len(),
                modified: modified.as_nanos(),
                when: when(modified.as_secs()),
            });
        }
        files.sort_by_key(|file| std::cmp::Reverse(file.modified));
        Ok(files)
    }

    pub(crate) fn verify_selected(
        &self,
        stamp: Stamp,
        file: LocalBackup,
        picked: Option<&Selection>,
        secret: Secret,
        live: &dyn Fn() -> bool,
    ) -> Result<Verified, Failure> {
        let (now, snapshot) = self.current()?;
        if now != stamp || !live() {
            return Err(Failure::Conflict);
        }
        let vault_id = snapshot.vault_id.ok_or(Failure::Unsupported)?;
        let (choices, token, created) = if file.external {
            let picked = picked
                .filter(|p| p.current(stamp).as_ref() == Some(&file))
                .ok_or(Failure::Conflict)?;
            (picked.choices.clone(), picked.token.clone(), picked.created)
        } else {
            if !self.local_backups()?.contains(&file) {
                return Err(Failure::Conflict);
            }
            let choices = std::sync::Arc::new(FileSelectionState::default());
            let created = Instant::now();
            let token = choices
                .issue(
                    FilePurpose::BackupRead,
                    self.paths().data_dir().join("backups").join(&file.name),
                )
                .map_err(|_| Failure::Storage)?;
            (choices, token, created)
        };
        let request = RestoreBackupRequest {
            token: Some(token.clone()),
            source: None,
            secret: secret.expose().to_owned(),
            confirm_older: false,
        };
        let verified = backups::verify_backup_in_state(&self.state, self, &choices, request)
            .map_err(backup_refused)?;
        if self.current()?.0 != stamp || !live() {
            return Err(Failure::Conflict);
        }
        if verified.vault_id.as_ref() != Some(&vault_id) {
            return Err(Failure::Said(
                "That backup opens, but it belongs to a different vault.".into(),
            ));
        }
        Ok(Verified {
            info: BackupInfo {
                file,
                revision: verified.revision,
                logins: verified.entry_count,
            },
            stamp,
            vault_id,
            choices,
            token,
            created,
        })
    }
}

impl Verified {
    pub fn external(&self, stamp: Stamp) -> Option<LocalBackup> {
        if !self.info.file.external
            || self.stamp != stamp
            || self.created.elapsed() >= Duration::from_secs(120)
        {
            return None;
        }
        let path = self
            .choices
            .peek(&self.token, FilePurpose::BackupRead)
            .ok()?;
        external_file(&path).ok().filter(|f| f == &self.info.file)
    }
    pub fn current(&self, data: &Services) -> bool {
        self.stamp == data.stamp
            && self.created.elapsed() < Duration::from_secs(120)
            && data
                .backups
                .as_ref()
                .is_some_and(|files| files.contains(&self.info.file))
    }

    pub fn restore(
        self,
        core: &HostCore,
        stamp: Stamp,
        file: LocalBackup,
        secret: Secret,
        allow_older: bool,
        live: &dyn Fn() -> bool,
    ) -> Result<(), Failure> {
        if self.stamp != stamp
            || file != self.info.file
            || self.created.elapsed() >= Duration::from_secs(120)
            || (file.external && self.external(stamp).as_ref() != Some(&file))
            || (!file.external && !core.local_backups()?.contains(&file))
            || !live()
        {
            return Err(Failure::Conflict);
        }
        let request = RestoreBackupRequest {
            token: Some(self.token),
            source: None,
            secret: secret.expose().to_owned(),
            confirm_older: allow_older,
        };
        let restored = backups::restore_checked_backup_in_state(
            &core.state,
            &core.presence,
            core,
            &self.choices,
            request,
            |id, revision, replaced| {
                live()
                    && id == Some(self.vault_id.as_str())
                    && revision == self.info.revision
                    && replaced == Some(stamp.revision)
                    && core.state.session_epoch() == stamp.epoch
            },
        )
        .map_err(backup_refused)?;
        core.revoke_access();
        let kept = restored
            .safety_backup_name
            .map(|name| format!(" Sesame kept the previous vault as {name}."))
            .unwrap_or_default();
        core.say(format!(
            "Backup restored.{kept} It holds revision {} and replaced revision {}.",
            restored.restored_revision, stamp.revision
        ));
        Ok(())
    }
}
