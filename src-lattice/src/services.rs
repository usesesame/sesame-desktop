use crate::host::HostCore;
use latticeui::secret::Secret;
use sesame_app::application::pending_changes;
use sesame_app::application::{backups, browser_fill, email_aliases, history};
use sesame_core::{VaultSnapshot, email_aliases::EmailAliasService};
use sesame_native_ui::backend::{
    BackupHealth, BrowserChange, Change, DuplicateLogin, Failure, Preview, Provider, SavedVersion,
    Services, Stamp, Version,
};
use time::OffsetDateTime;

pub(crate) fn local_time(seconds: u64) -> Option<OffsetDateTime> {
    let offset = sesame_platform::local_time::utc_offset_seconds(seconds)
        .and_then(|offset| time::UtcOffset::from_whole_seconds(offset).ok())?;
    let date = OffsetDateTime::from_unix_timestamp(i64::try_from(seconds).ok()?).ok()?;
    date.checked_to_offset(offset)
}

pub(crate) fn when(seconds: u64) -> String {
    let Some(date) = local_time(seconds) else {
        return "Unknown time".into();
    };
    let month = date.month().to_string();
    format!(
        "{} {} {}, {:02}:{:02}",
        date.day(),
        &month[..3],
        date.year(),
        date.hour(),
        date.minute()
    )
}

pub(crate) fn record_kind(name: &str) -> Option<sesame_native_ui::backend::RecordKind> {
    use sesame_native_ui::backend::RecordKind::*;
    Some(match name {
        "login" => Login,
        "secure_note" => SecureNote,
        "card" => Card,
        "wifi_network" => Wifi,
        "identity" => Identity,
        "ssh_key" => SshKey,
        "document" => Document,
        "software_license" => SoftwareLicense,
        "custom_record" => CustomRecord,
        _ => return None,
    })
}

fn removed_title(kind: &str) -> String {
    format!("Removed {}", kind.replace('_', " "))
}

pub fn refused(error: String) -> Failure {
    if error == sesame_app::release::PRESENCE_REQUIRED {
        Failure::Denied
    } else {
        Failure::Storage
    }
}

pub fn told(error: String) -> Failure {
    if error == sesame_app::release::PRESENCE_REQUIRED {
        Failure::Denied
    } else {
        Failure::Said(error.into())
    }
}

pub fn unproven(error: String) -> Failure {
    if error.starts_with("Too many") {
        Failure::Said(error.into())
    } else {
        Failure::Denied
    }
}

pub(crate) fn backup_refused(error: String) -> Failure {
    if error == sesame_app::release::PRESENCE_REQUIRED
        || error == sesame_core::loader::LoadFailure::WrongSecret.to_string()
    {
        Failure::Denied
    } else if error.starts_with(sesame_app::application::unlock::OLDER_BACKUP_PREFIX) {
        Failure::Conflict
    } else {
        Failure::Said(error.into())
    }
}

fn health(revision: Option<u64>, at: Option<OffsetDateTime>) -> Option<(u64, String)> {
    let at = at.and_then(|at| u64::try_from(at.unix_timestamp()).ok());
    Some((revision?, at.map(when).unwrap_or_default()))
}

pub(crate) fn split_tags(tags: &str) -> Vec<String> {
    tags.split(',')
        .map(str::trim)
        .filter(|tag| !tag.is_empty())
        .map(str::to_owned)
        .collect()
}

impl HostCore {
    pub(crate) fn say(&self, message: String) {
        if let Ok(mut said) = self.said.lock() {
            *said = Some(message);
        }
    }

    pub(crate) fn heard(&self) -> Option<String> {
        self.said.lock().ok()?.take()
    }

    pub(crate) fn alias_with<F, Fut>(
        &self,
        stamp: Stamp,
        site: Option<String>,
        live: &dyn Fn() -> bool,
        send: F,
    ) -> Result<String, Failure>
    where
        F: FnOnce(sesame_app::network::email_alias::AliasRequest) -> Fut,
        Fut: Future<Output = Result<String, sesame_app::network::email_alias::AliasFailure>>,
    {
        if self.current()?.0 != stamp || !live() {
            return Err(Failure::Conflict);
        }
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| Failure::Storage)?;
        let refusal = std::cell::Cell::new(None);
        runtime.block_on(async {
            let mut work = std::pin::pin!(email_aliases::create_email_alias_in_state(
                &self.state,
                site,
                |request| {
                    let answer = send(request);
                    async {
                        answer
                            .await
                            .inspect_err(|reason| refusal.set(Some(*reason)))
                    }
                }
            ));
            loop {
                if !live() || stamp.epoch != self.state.session_epoch() {
                    return Err(Failure::Conflict);
                }
                if let Ok(result) =
                    tokio::time::timeout(std::time::Duration::from_millis(75), work.as_mut()).await
                {
                    return if live() && self.current()?.0 == stamp {
                        result.map_err(|_| {
                            refusal.get().map_or(Failure::Storage, |reason| {
                                Failure::Said(reason.message().into())
                            })
                        })
                    } else {
                        Err(Failure::Conflict)
                    };
                }
            }
        })
    }

    pub(crate) fn codes(
        &self,
        stamp: Stamp,
    ) -> Result<Vec<sesame_native_ui::backend::CurrentCode>, Failure> {
        if self.current()?.0 != stamp {
            return Err(Failure::Conflict);
        }
        let now = sesame_core::unix_timestamp();
        let codes = sesame_app::application::logins::totp_codes_in_state(&self.state)
            .map_err(|_| Failure::Storage)?;
        Ok(codes
            .into_iter()
            .map(|code| sesame_native_ui::backend::CurrentCode {
                id: code.id,
                title: code.title,
                site: code.site,
                value: code.code.into(),
                period: code.period,
                expires_at: now.saturating_add(code.remaining),
            })
            .collect())
    }

    pub fn accept_proof(&self, proof: Option<Secret>) -> Result<(), Failure> {
        match proof.filter(|value| !value.is_empty()) {
            Some(password) => self
                .presence
                .grant_with_password_in(&self.state, password.expose())
                .map_err(unproven),
            None => Ok(()),
        }
    }

    pub(crate) fn confirm_change<T>(
        &self,
        stamp: Stamp,
        proof: Secret,
        live: &dyn Fn() -> bool,
        apply: impl FnOnce() -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        self.presence.revoke();
        if !live() || self.current()?.0 != stamp {
            return Err(Failure::Conflict);
        }
        if proof.is_empty() {
            return Err(Failure::Denied);
        }
        if let Err(error) = self
            .presence
            .grant_with_password_in(&self.state, proof.expose())
        {
            self.presence.revoke();
            return Err(unproven(error));
        }
        drop(proof);
        let result = if live() && self.current().is_ok_and(|(now, _)| now == stamp) {
            apply()
        } else {
            Err(Failure::Conflict)
        };
        self.presence.revoke();
        result
    }

    pub(crate) fn current(&self) -> Result<(Stamp, VaultSnapshot), Failure> {
        let guard = self.state.session.lock().map_err(|_| Failure::Storage)?;
        let session = guard
            .as_ref()
            .filter(|s| s.setup_complete)
            .ok_or(Failure::Denied)?;
        let snapshot = session.snapshot();
        Ok((
            Stamp {
                revision: snapshot.revision,
                epoch: self.state.session_epoch(),
            },
            snapshot,
        ))
    }

    pub(crate) fn opened(&self) -> Option<(u64, u64)> {
        let session = self.state.session.lock().ok()?;
        let vault = session.as_ref().filter(|vault| vault.setup_complete)?;
        Some((
            vault.opened_in_lock_generation(),
            self.state.session_epoch(),
        ))
    }

    pub(crate) fn epoch_in(&self, unlock: u64) -> Option<u64> {
        self.opened()
            .filter(|(held, _)| *held == unlock)
            .map(|(_, epoch)| epoch)
    }

    fn pending_changes(&self) -> Result<Vec<BrowserChange>, Failure> {
        let list = pending_changes::list_pending_changes_in_state(&self.state)
            .map_err(|_| Failure::Storage)?;
        Ok(list
            .changes
            .into_iter()
            .map(|offer| BrowserChange {
                id: offer.id,
                title: offer.title,
                host: offer.host,
                new_login: offer.kind == sesame_core::pending_change::PendingKind::New,
                can_revert: offer.can_go_back,
                superseded: offer.superseded,
                item_id: offer.item_id,
                username: offer.username,
                not_filled: offer.fill == sesame_core::pending_change::FillState::NotFilled,
                days_left: offer.days_left,
                urgent: offer.urgent,
            })
            .collect())
    }

    pub(crate) fn pin_enabled(&self) -> Option<bool> {
        let session = self.state.session.lock().ok()?;
        session.as_ref().map(|vault| vault.pin_wrap.is_some())
    }

    pub(crate) fn hello_enabled(&self) -> Option<bool> {
        if !cfg!(windows) {
            return None;
        }
        sesame_app::application::unlock::get_vault_status_in_state(&self.state, self)
            .ok()
            .map(|status| status.hello_unlock_available)
    }

    pub(crate) fn services(&self) -> Result<Services, Failure> {
        let (stamp, snapshot) = self.current()?;
        if let Some((unlock, _)) = self.opened() {
            self.background.vault_is(unlock, stamp.revision);
        }
        let aliases = email_aliases::email_alias_status_in_state(&self.state)
            .map_err(|_| Failure::Storage)?;
        let excluded =
            browser_fill::never_save_sites_in_state(&self.state).map_err(|_| Failure::Storage)?;
        let titles: std::collections::HashMap<_, _> = snapshot
            .entries
            .iter()
            .map(|item| (&item.id, &item.title))
            .chain(snapshot.items.iter().map(|item| (&item.id, &item.title)))
            .collect();
        let mut desktop = self.desktop_services(stamp);
        desktop.extras = self.item_extras(&snapshot)?;
        desktop.backup_health = sesame_app::application::DesktopEffects::recovery_health(
            self,
            snapshot.vault_id.as_deref(),
        )
        .ok()
        .map(|h| BackupHealth {
            exported: health(h.last_exported_revision, h.last_exported_at),
            verified: health(h.last_verified_revision, h.last_verified_at),
        });
        desktop.two_factor_total = snapshot.security.two_factor_sites;
        desktop.two_factor = snapshot
            .security
            .two_factor_logins
            .iter()
            .map(|login| login.id.clone())
            .collect();
        desktop.breach = self.breach_summary(stamp.epoch, &snapshot);
        if snapshot.security.duplicate_candidates > 0 {
            use sesame_app::application::logins;
            let groups =
                logins::duplicate_groups_in_state(&self.state).map_err(|_| Failure::Storage)?;
            desktop.duplicates = groups
                .into_iter()
                .map(|group| {
                    group
                        .entries
                        .into_iter()
                        .map(|entry| DuplicateLogin {
                            id: entry.id,
                            title: entry.title,
                            site: entry.site,
                            username: entry.username,
                            reason: entry.reason,
                        })
                        .collect()
                })
                .collect();
        }
        let trashed: std::collections::HashSet<_> =
            snapshot.trash.iter().map(|item| item.id.clone()).collect();
        let history = snapshot
            .history
            .into_iter()
            .map(|row| {
                let kind = record_kind(&row.kind);
                let title = titles.get(&row.item_id);
                SavedVersion {
                    kind,
                    restored: matches!(row.operation, sesame_core::HistoryOperation::Restore),
                    removed: title.is_none(),
                    in_trash: title.is_none() && trashed.contains(&row.item_id),
                    deleted_at: None,
                    version: Version::History(row.id),
                    title: title
                        .map_or_else(|| removed_title(&row.kind), |title| title.to_string()),
                    changed: row.changed.join(", "),
                    when: when(row.captured_at),
                    item_id: row.item_id,
                }
            })
            .collect();
        let trash = snapshot
            .trash
            .into_iter()
            .map(|item| SavedVersion {
                item_id: item.id.clone(),
                kind: record_kind(&item.kind),
                restored: false,
                removed: false,
                in_trash: true,
                deleted_at: Some(item.deleted_at),
                version: Version::Trash(item.id),
                title: record_kind(&item.kind)
                    .map_or("Deleted item", |k| k.label())
                    .into(),
                changed: String::new(),
                when: when(item.deleted_at),
            })
            .collect();
        let pending = self.pending_changes().ok();
        let access = self.terminal.list(stamp.epoch);
        let terminal_requests = access
            .requests
            .into_iter()
            .map(|request| {
                let title = request
                    .item_id
                    .as_ref()
                    .and_then(|id| titles.get(id))
                    .map(|name| format!(" · {name}"))
                    .unwrap_or_default();
                format!(
                    "{} · {} · {}{title}",
                    when(request.at),
                    request.terminal,
                    request.command
                )
            })
            .collect();
        let terminals = access
            .allowances
            .into_iter()
            .map(|allowed| {
                let program = allowed
                    .program
                    .map(|program| format!(" · {}", program.reported_name))
                    .unwrap_or_default();
                let remote = if allowed.remote {
                    " · Remote session"
                } else {
                    ""
                };
                format!(
                    "{}{program}{remote} · {} left",
                    allowed.terminal,
                    crate::terminal::time_left(allowed.expires_in_ms)
                )
            })
            .collect();
        if self.state.session_epoch() != stamp.epoch {
            return Err(Failure::Conflict);
        }
        Ok(Services {
            desktop,
            pending,
            terminal_requests,
            backups: self.local_backups().ok(),
            verified: None,
            stamp,
            history,
            trash,
            excluded,
            terminals,
            alias_domain: aliases.domain.unwrap_or_default(),
            name_site: aliases.name_site,
            provider: aliases.service.map(|p| match p {
                EmailAliasService::Addy => Provider::Addy,
                EmailAliasService::SimpleLogin => Provider::SimpleLogin,
            }),
        })
    }

    pub(crate) fn preview(&self, stamp: Stamp, version: &Version) -> Result<Preview, Failure> {
        let (now, snapshot) = self.current()?;
        if now != stamp {
            return Err(Failure::Conflict);
        }
        let item = match version {
            Version::History(id) if snapshot.history.iter().any(|row| &row.id == id) => {
                history::preview_history_version_in_state(&self.state, id)
            }
            Version::Trash(id) if snapshot.trash.iter().any(|row| &row.id == id) => {
                history::preview_trashed_item_in_state(&self.state, id)
            }
            _ => return Err(Failure::Conflict),
        }
        .map_err(|_| Failure::Conflict)?;
        Ok(Preview {
            title: item.title,
            detail: item.detail.unwrap_or_default(),
        })
    }

    pub(crate) fn change(
        &self,
        stamp: Stamp,
        change: Change,
        live: &dyn Fn() -> bool,
    ) -> Result<(), Failure> {
        if self.current()?.0 != stamp || !live() {
            return Err(Failure::Conflict);
        }
        match change {
            Change::RecordUse(id, kind) => self.record_use(&id, kind)?,
            Change::RestoreItems(ids) => {
                for id in &ids {
                    if !live() {
                        return Err(Failure::Conflict);
                    }
                    history::restore_trashed_item_in_state(&self.state, id).map_err(refused)?;
                }
            }
            Change::NoRecoveryOptions(id) => {
                sesame_app::application::logins::mark_login_recovery_not_applicable_in_state(
                    &self.state,
                    &id,
                )
                .map_err(refused)?;
            }
            Change::KeepOlderVault => {
                sesame_app::application::unlock::accept_rollback_in_state(&self.state, self)
                    .map_err(told)?
            }
            Change::UpdateChecks(enabled) => {
                self.change_preferences(|next| next.update_checks = enabled)?
            }
            Change::SaveTimeouts(minutes, seconds) => self.save_timeouts((minutes, seconds))?,
            Change::Sync {
                action,
                target,
                proof,
                code,
                server,
                fingerprint,
                label,
            } => {
                return self.sync_change(
                    stamp,
                    action,
                    target.as_deref(),
                    proof,
                    code,
                    server,
                    fingerprint,
                    label,
                    live,
                );
            }
            Change::SetHello(enabled, password) => {
                if self.hello_enabled() != Some(!enabled) || password.is_empty() || !live() {
                    return Err(Failure::Conflict);
                }
                let request = sesame_app::vault::MasterPasswordRequest {
                    master_password: password.expose().to_owned(),
                };
                let update = if enabled {
                    sesame_app::application::unlock::enable_windows_hello_in_state
                } else {
                    sesame_app::application::unlock::disable_windows_hello_in_state
                };
                let result = update(&self.state, &self.presence, request);
                self.presence.revoke();
                result.map_err(|_| Failure::Denied)?;
            }
            Change::RepairBrowser => self.repair_browser()?,
            Change::RegisterBrowser(family, enabled) => self.register_browser(family, enabled)?,
            Change::StartPairing if self.bridge.browser_ready() => {
                self.pairings
                    .manage(&self.state, "start")
                    .map_err(|_| Failure::Denied)?;
            }
            Change::CancelPairing(revision) if revision.starts_with("cancel:") => {
                self.pairings
                    .manage(&self.state, &revision)
                    .map_err(|_| Failure::Conflict)?;
            }
            Change::ForgetBrowsers(proof) => {
                self.confirm_change(stamp, proof, live, || {
                    self.pairings
                        .manage(&self.state, "forget")
                        .map(|_| ())
                        .map_err(|_| Failure::Storage)
                })?;
                self.revoke_access();
            }
            Change::StartPairing | Change::CancelPairing(_) => {
                return Err(Failure::Unsupported);
            }
            Change::EnableWebsiteIcons(_)
            | Change::StopWebsiteIcons { .. }
            | Change::BreachCheck(_)
            | Change::StopBreachCheck
            | Change::CheckLogin(..)
            | Change::Export(..)
            | Change::Import { .. }
            | Change::Document { .. }
            | Change::DeleteLocalVault(_)
            | Change::SaveKit(..)
            | Change::Key(_)
            | Change::ClearDiagnostics
            | Change::CheckAccount
            | Change::PickBackup
            | Change::VerifyBackup(..)
            | Change::RestoreBackup { .. } => return Err(Failure::Unsupported),
            Change::SaveItem {
                target,
                kind,
                title,
                fields,
                proof,
            } => {
                if title.trim().is_empty()
                    || title.chars().any(char::is_control)
                    || title.chars().count() > 160
                    || fields.validate(kind).is_err()
                {
                    return Err(Failure::Conflict);
                }
                self.accept_proof(Some(proof))?;
                let result = if live() && self.current().is_ok_and(|(now, _)| now == stamp) {
                    self.save_item(target, kind, title, fields, live)
                } else {
                    Err(Failure::Conflict)
                };
                result?;
            }
            Change::CreateNote {
                title,
                body,
                locked,
                tags,
                proof,
            } => {
                use sesame_app::application::record_writes::{
                    check_note_length, save_record_in_state, secure_note_from_input,
                };
                if title.trim().is_empty()
                    || title.chars().any(char::is_control)
                    || title.chars().count() > 160
                    || body.expose().trim().is_empty()
                    || check_note_length(body.expose(), 20_000).is_err()
                {
                    return Err(Failure::Conflict);
                }
                self.accept_proof(Some(proof))?;
                let result = if live() {
                    save_record_in_state(
                        sesame_core::SecureNoteInput {
                            id: None,
                            title,
                            content: body.expose().to_owned(),
                            locked,
                            tags: split_tags(&tags),
                            kept_secrets: Vec::new(),
                        },
                        &self.state,
                        &self.presence,
                        "Unlock your vault to save a note.",
                        secure_note_from_input,
                        None,
                    )
                    .map(|_| ())
                    .map_err(refused)
                } else {
                    Err(Failure::Conflict)
                };
                result?;
            }
            Change::SetRetention(days, proof) => self.set_retention(stamp, days, proof, live)?,
            Change::NoteLock(id, locked, proof) => {
                let apply = || {
                    {
                        let guard = self.state.session.lock().map_err(|_| Failure::Storage)?;
                        let session = guard.as_ref().ok_or(Failure::Denied)?;
                        let item = session.open_item(&id).map_err(|_| Failure::Conflict)?;
                        if !matches!(&*item,sesame_app::vault::TaggedItem::SecureNote(note) if note.locked!=locked)
                        {
                            return Err(Failure::Conflict);
                        }
                    }
                    if !live() {
                        return Err(Failure::Conflict);
                    }
                    sesame_app::application::record_writes::set_secure_note_lock_in_state(
                        &id,
                        locked,
                        &self.state,
                        &self.presence,
                    )
                    .map(|_| ())
                    .map_err(|_| Failure::Storage)
                };
                if locked {
                    apply()?
                } else {
                    self.confirm_change(stamp, proof, live, apply)?
                }
            }
            Change::MergeLogins(request, proof) => {
                self.confirm_change(stamp, proof, live, || {
                    use sesame_app::application::logins;
                    let group = logins::duplicate_groups_in_state(&self.state)
                        .map_err(|_| Failure::Storage)?
                        .into_iter()
                        .find(|g| g.entries.iter().any(|entry| entry.id == request.keep_id))
                        .ok_or(Failure::Conflict)?;
                    let offered: std::collections::BTreeSet<_> =
                        group.entries.iter().map(|r| &r.id).collect();
                    let supplied: std::collections::BTreeSet<_> = std::iter::once(&request.keep_id)
                        .chain(&request.remove_ids)
                        .collect();
                    if !live()
                        || !supplied.is_subset(&offered)
                        || supplied.len() < 2
                        || supplied.len() != request.remove_ids.len() + 1
                    {
                        return Err(Failure::Conflict);
                    }
                    let merged = logins::merge_duplicate_logins_in_state(
                        &self.state,
                        &self.presence,
                        *request,
                    )
                    .map_err(told)?;
                    if let Some(name) = merged.revision_backup_name {
                        self.say(format!(
                            "Sesame merged the logins. To undo this, restore {name} in Backups."
                        ));
                    }
                    Ok(())
                })?;
            }
            Change::ClearActivity(proof) => {
                self.confirm_change(stamp, proof, live, || {
                    sesame_app::application::release_record::clear_release_record_in_state(
                        &self.state,
                        &self.presence,
                    )
                    .map(|_| ())
                    .map_err(|_| Failure::Storage)
                })?;
            }
            Change::Purge { shown, all, proof } => {
                if shown.is_empty() || (!all && shown.len() != 1) {
                    return Err(Failure::Conflict);
                }
                self.confirm_change(stamp, proof, live, || {
                    let (_, snapshot) = self.current()?;
                    if (all && shown.len() != snapshot.trash.len())
                        || shown.iter().any(|(id, at)| {
                            !snapshot
                                .trash
                                .iter()
                                .any(|item| item.id == *id && item.deleted_at == *at)
                        })
                    {
                        return Err(Failure::Conflict);
                    }
                    if !live() {
                        return Err(Failure::Conflict);
                    }
                    if all {
                        history::empty_trash_in_state(&self.state, &self.presence, &shown)
                    } else {
                        history::delete_trashed_item_in_state(
                            &self.state,
                            &self.presence,
                            &shown[0].0,
                            shown[0].1,
                        )
                    }
                    .map(|_| ())
                    .map_err(|_| Failure::Storage)
                })?;
                self.terminal.forget_all();
            }
            Change::ResolveBrowser { offer, undo } => {
                if !self.pending_changes()?.contains(&offer)
                    || !live()
                    || self.current()?.0 != stamp
                {
                    return Err(Failure::Conflict);
                }
                let result = if !undo {
                    pending_changes::keep_pending_change_in_state(&self.state, &offer.id)
                } else if offer.new_login {
                    pending_changes::discard_pending_login_in_state(&self.state, &offer.id)
                } else if offer.can_revert && !offer.superseded {
                    pending_changes::go_back_pending_change_in_state(&self.state, &offer.id)
                } else {
                    return Err(Failure::Conflict);
                };
                if self.state.session_epoch() != stamp.epoch {
                    self.presence.revoke();
                    self.terminal.forget_all();
                }
                result.map_err(|reason| {
                    if self.state.session_epoch() == stamp.epoch {
                        told(reason)
                    } else {
                        Failure::RefreshRequired
                    }
                })?;
            }
            Change::Restore(version) => {
                self.preview(stamp, &version)?;
                if !live() {
                    return Err(Failure::Conflict);
                }
                match version {
                    Version::History(id) => {
                        history::restore_history_version_in_state(&self.state, &id).map(|_| ())
                    }
                    Version::Trash(id) => {
                        history::restore_trashed_item_in_state(&self.state, &id).map(|_| ())
                    }
                }
                .map_err(|_| Failure::Conflict)?;
                self.presence.revoke();
                self.terminal.forget_all();
            }
            Change::Exclude(origin) => {
                browser_fill::add_never_save_site_in_state(&self.state, &origin).map_err(
                    |error| match error.as_str() {
                        "Sesame can only skip saving for a website address." => {
                            Failure::InvalidSite
                        }
                        _ => Failure::Storage,
                    },
                )?;
            }
            Change::Allow(origin) => {
                if !browser_fill::never_save_sites_in_state(&self.state)
                    .map_err(|_| Failure::Storage)?
                    .contains(&origin)
                {
                    return Err(Failure::Conflict);
                }
                browser_fill::remove_never_save_site_in_state(&self.state, &origin)
                    .map_err(|_| Failure::Storage)?;
            }
            Change::SaveAlias(provider, token, domain, name_site) => {
                let current = email_aliases::email_alias_status_in_state(&self.state)
                    .map_err(|_| Failure::Storage)?;
                let service = match provider {
                    Provider::Addy => EmailAliasService::Addy,
                    Provider::SimpleLogin => EmailAliasService::SimpleLogin,
                };
                if token.is_empty() && current.service != Some(service) {
                    return Err(Failure::Denied);
                }
                let input = email_aliases::EmailAliasSettingsInput {
                    service,
                    token: (!token.is_empty()).then(|| token.expose().to_owned()),
                    domain: Some(domain),
                    name_site,
                };
                email_aliases::save_email_alias_settings_in_state(&self.state, input)
                    .map_err(told)?;
            }
            Change::RemoveAlias => {
                email_aliases::remove_email_alias_settings_in_state(&self.state)
                    .map_err(|_| Failure::Storage)?;
            }
            Change::SyncNoticeSeen => {
                self.change_preferences(|next| next.sync_notice_seen = true)?;
            }
            Change::BrowserStepSeen => {
                self.change_preferences(|next| next.onboarding_dismissed = true)?;
            }
            Change::ForgetTerminals => self.terminal.forget_all(),
            Change::Backup => {
                backups::create_backup_in_state(&self.state).map_err(|error| {
                    match error.as_str() {
                        "Wait one minute between local backups." => Failure::Busy,
                        _ => Failure::Storage,
                    }
                })?;
            }
        }
        Ok(())
    }
}
