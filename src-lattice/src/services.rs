use crate::host::HostCore;
use sesame_app::application::{backups, browser_fill, email_aliases, history};
use sesame_core::{VaultSnapshot, email_aliases::EmailAliasService};
use sesame_native_ui::backend::{
    Change, Failure, Preview, Provider, SavedVersion, Services, Stamp, Version,
};
use time::OffsetDateTime;

fn when(seconds: u64) -> String {
    let Some(date) = i64::try_from(seconds)
        .ok()
        .and_then(|ts| OffsetDateTime::from_unix_timestamp(ts).ok())
    else {
        return "Unknown time".into();
    };
    format!(
        "{} {:02}:{:02} UTC",
        date.date(),
        date.hour(),
        date.minute()
    )
}

impl HostCore {
    pub(crate) fn alias_with<F, Fut>(
        &self,
        stamp: Stamp,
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
        runtime.block_on(async {
            let mut work = std::pin::pin!(email_aliases::create_email_alias_in_state(
                &self.state,
                None,
                send
            ));
            loop {
                if !live() || stamp.epoch != self.state.session_epoch() {
                    return Err(Failure::Conflict);
                }
                if let Ok(result) =
                    tokio::time::timeout(std::time::Duration::from_millis(75), work.as_mut()).await
                {
                    return if live() && self.current()?.0 == stamp {
                        result.map_err(|_| Failure::Storage)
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
                title: code.title,
                site: code.site,
                value: code.code.into(),
                period: code.period,
                expires_at: now.saturating_add(code.remaining),
            })
            .collect())
    }

    fn current(&self) -> Result<(Stamp, VaultSnapshot), Failure> {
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

    pub(crate) fn services(&self) -> Result<Services, Failure> {
        let (stamp, snapshot) = self.current()?;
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
        let history = snapshot
            .history
            .into_iter()
            .filter_map(|row| {
                let title = titles.get(&row.item_id)?;
                Some(SavedVersion {
                    version: Version::History(row.id),
                    title: title.to_string(),
                    changed: row.changed.join(", "),
                    when: when(row.captured_at),
                })
            })
            .collect();
        let trash = snapshot
            .trash
            .into_iter()
            .map(|item| SavedVersion {
                version: Version::Trash(item.id),
                title: match item.kind.as_str() {
                    "login" => "Login",
                    "secure_note" => "Secure note",
                    "identity" => "Identity",
                    "card" => "Card",
                    _ => "Deleted item",
                }
                .into(),
                changed: String::new(),
                when: when(item.deleted_at),
            })
            .collect();
        let terminals = self
            .terminal
            .list(stamp.epoch)
            .allowances
            .into_iter()
            .map(|v| v.terminal)
            .collect();
        if self.state.session_epoch() != stamp.epoch {
            return Err(Failure::Conflict);
        }
        Ok(Services {
            stamp,
            history,
            trash,
            excluded,
            terminals,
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
            Change::CreateItem {
                kind,
                title,
                fields,
                proof,
            } => {
                self.presence.revoke();
                if title.trim().is_empty()
                    || title.chars().any(char::is_control)
                    || title.chars().count() > 160
                    || fields.validate(kind).is_err()
                {
                    return Err(Failure::Conflict);
                }
                if proof.is_empty()
                    || self
                        .presence
                        .grant_with_password_in(&self.state, proof.expose())
                        .is_err()
                {
                    self.presence.revoke();
                    return Err(Failure::Denied);
                }
                drop(proof);
                let result = if live() && self.current().is_ok_and(|(now, _)| now == stamp) {
                    self.create_item(kind, title, fields)
                } else {
                    Err(Failure::Conflict)
                };
                self.presence.revoke();
                result?;
            }
            Change::CreateNote { title, body, proof } => {
                use sesame_app::application::record_writes::{
                    check_note_length, save_record_in_state, secure_note_from_input,
                };
                self.presence.revoke();
                if title.trim().is_empty()
                    || title.chars().any(char::is_control)
                    || title.chars().count() > 160
                    || body.expose().trim().is_empty()
                    || check_note_length(body.expose(), 20_000).is_err()
                {
                    return Err(Failure::Conflict);
                }
                if proof.is_empty()
                    || self
                        .presence
                        .grant_with_password_in(&self.state, proof.expose())
                        .is_err()
                {
                    self.presence.revoke();
                    return Err(Failure::Denied);
                }
                drop(proof);
                let result = if live() {
                    save_record_in_state(
                        sesame_core::SecureNoteInput {
                            id: None,
                            title,
                            content: body.expose().to_owned(),
                            locked: true,
                            tags: Vec::new(),
                            kept_secrets: Vec::new(),
                        },
                        &self.state,
                        &self.presence,
                        "Unlock your vault to save a note.",
                        secure_note_from_input,
                        None,
                    )
                    .map(|_| ())
                    .map_err(|_| Failure::Storage)
                } else {
                    Err(Failure::Conflict)
                };
                self.presence.revoke();
                result?;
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
            Change::SaveAlias(provider, token) => {
                if token.is_empty()
                    || email_aliases::email_alias_status_in_state(&self.state)
                        .map_err(|_| Failure::Storage)?
                        .service
                        .is_some()
                {
                    return Err(Failure::Denied);
                }
                let input = email_aliases::EmailAliasSettingsInput {
                    service: match provider {
                        Provider::Addy => EmailAliasService::Addy,
                        Provider::SimpleLogin => EmailAliasService::SimpleLogin,
                    },
                    token: Some(token.expose().to_owned()),
                    domain: None,
                    name_site: false,
                };
                email_aliases::save_email_alias_settings_in_state(&self.state, input)
                    .map_err(|_| Failure::Storage)?;
            }
            Change::RemoveAlias => {
                email_aliases::remove_email_alias_settings_in_state(&self.state)
                    .map_err(|_| Failure::Storage)?;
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
