use crate::host::HostCore;
use latticeui::secret::Secret;
use sesame_app::application::{
    DesktopEffects,
    sync::{self, SyncStore},
    sync_join as joining, sync_pairing as pairing, sync_transfer,
};
use sesame_app::network::desktop_sync as account;
use sesame_app::sync::failure::SyncFailure;
use sesame_native_ui::approval::Display;
use sesame_native_ui::backend::{
    DesktopServices, Failure, OwnServer, Stamp, SyncAction, SyncDetails,
};
use time::OffsetDateTime;

mod administration;
pub(crate) mod background;
mod words;
use sesame_native_ui::backend::SyncDevice;
use words::said;

pub(crate) struct Membership {
    epoch: u64,
    standing: String,
    devices: Vec<SyncDevice>,
    warning: Option<String>,
    checks: Vec<String>,
    needs_key: bool,
    verified: bool,
}
impl Membership {
    fn from_status(epoch: u64, view: sync::SyncStatusView) -> Self {
        let verified = view.enrolled
            && view.state == "approved"
            && view.alarm.is_none()
            && (view.refresh_error.is_none() || view.needs_new_key)
            && view.invalid_checkpoints == 0
            && !view.peer_checks_skipped;
        let checks = checks(&view);
        let warning = view
            .alarm
            .map(|alarm| {
                format!(
                    "{} Sync is paused and nothing was changed on this device.",
                    words::plain(&alarm)
                )
            })
            .or_else(|| view.refresh_error.as_deref().map(words::plain))
            .or_else(|| {
                (view.invalid_checkpoints > 0).then(|| {
                    "The service sent checks from another device that do not verify, so Sesame ignored them.".into()
                })
            })
            .or_else(|| {
                view.needs_new_key
                    .then(|| "This device needs the new vault key before it can sync.".into())
            });
        let devices = view
            .devices
            .into_iter()
            .map(|row| SyncDevice {
                id: row.device_id,
                label: row.label,
                local: row.is_this_device,
                index: row.added_index,
                approved: row.state == "approved",
                upgraded: row.newer_key,
            })
            .collect();
        Self {
            epoch,
            standing: view.state,
            devices,
            warning,
            checks,
            needs_key: view.needs_new_key,
            verified,
        }
    }

    fn unreachable(epoch: u64, held: Option<Self>, message: &str) -> Self {
        let warning = Some(words::plain(message));
        match held {
            Some(held) => Self {
                warning,
                verified: false,
                ..held
            },
            None => Self {
                epoch,
                standing: String::new(),
                devices: Vec::new(),
                warning,
                checks: Vec::new(),
                needs_key: false,
                verified: false,
            },
        }
    }
}

fn checks(view: &sync::SyncStatusView) -> Vec<String> {
    if view.state != "approved" {
        return Vec::new();
    }
    let others = view
        .devices
        .iter()
        .any(|device| !device.is_this_device && device.state == "approved");
    let confirmed = others.then(|| match view.confirmed_at {
        _ if view.peer_checks_skipped => {
            "Sesame could not check your other devices and will retry on the next sync.".to_owned()
        }
        Some(at) if at > 0 => format!("Last confirmed by another device on {}.", local_date(at)),
        _ => "No other device has confirmed this vault yet.".to_owned(),
    });
    let version = match view.floor_confirmed_at {
        Some(at) if at > 0 => format!(
            "Sesame last checked the minimum Sync version on {}.",
            local_date(at)
        ),
        _ => "Sesame has not checked the minimum Sync version yet.".to_owned(),
    };
    confirmed.into_iter().chain([version]).collect()
}

fn local_date(seconds: u64) -> String {
    crate::services::when(seconds)
}

fn stored_date(value: &str) -> String {
    OffsetDateTime::parse(value, &time::format_description::well_known::Rfc3339)
        .ok()
        .and_then(|date| u64::try_from(date.unix_timestamp()).ok())
        .map_or_else(|| value.to_owned(), local_date)
}

const VERSION: &str = env!("CARGO_PKG_VERSION");

impl HostCore {
    pub(crate) fn desktop_services(&self, stamp: Stamp) -> DesktopServices {
        let (pairing, pairing_expires) =
            self.pairings.enrollment(&self.state).ok().flatten().unzip();
        DesktopServices {
            extras: Default::default(),
            rollback: self.older_than_seen(),
            update_checks: crate::updater_bridge::configured()
                .then(|| self.preferences().update_checks),
            timeouts: Some(self.timeouts()),
            diagnostics: self.diagnostics_count(),
            backup_health: None,
            new_kit: self.held_kit(),
            kit_unsaved: self.newest_kit_unsaved(),
            kit_request: self.kit_request(),
            asks_password: self.asks_for_password(),
            screen_capture: self.screen_capture(),
            duplicates: Vec::new(),
            two_factor: Vec::new(),
            two_factor_total: 0,
            row_keys: Default::default(),
            browser_ready: self.bridge.browser_ready(),
            browser_paired: self.pairings.has_browsers(&self.state),
            browser_unseen: !self.preferences().onboarding_dismissed,
            browser_problem: self.browser_problem(),
            icons: self.icon_snapshot(stamp.epoch),
            breach: Default::default(),
            hello_enabled: self.hello_enabled(),
            pin_enabled: self.pin_enabled(),
            registrations: self.registrations(),
            pairing,
            pairing_expires,
            sync_unseen: !self.preferences().sync_notice_seen,
            cli_ready: self
                .bridge
                .cli_ready
                .load(std::sync::atomic::Ordering::Acquire),
            sync: self.sync_details(stamp).ok(),
        }
    }

    fn older_than_seen(&self) -> Option<(u64, u64)> {
        self.rollback
            .lock()
            .ok()?
            .as_ref()
            .map(|notice| (notice.found_revision, notice.recorded_revision))
    }

    fn sync_details_now(&self) -> Result<SyncDetails, Failure> {
        self.sync_details(self.current()?.0)
    }

    fn sync_details(&self, stamp: Stamp) -> Result<SyncDetails, Failure> {
        let directory = self.paths().data_dir();
        let store = SyncStore::new(directory.to_owned());
        let resume_join = store
            .load_join_state()
            .map_err(|_| Failure::Storage)?
            .is_some_and(|pending| pending.pending_join.is_some());
        let local = if resume_join {
            sync::local_status_for(None, true, false)
        } else {
            sync::local_status_in_state(&self.state, &store).map_err(|_| Failure::Storage)?
        };
        sync_transfer::hold_stored_fork(&store, &self.coordinator);
        let status = sync::coordinator_view(&self.coordinator.status());
        let cached = self.devices.lock().map_err(|_| Failure::Storage)?;
        let cache = cached.as_ref().filter(|row| row.epoch == stamp.epoch);
        let holds_records = local.state != "not_enrolled";
        let standing = if resume_join || !holds_records {
            local.state.as_str()
        } else if store.older_keys() {
            "older_keys"
        } else if store.require_pinned_list(&self.state).is_err() {
            "mismatch"
        } else if status.halt == "revoked" {
            "removed"
        } else {
            cache
                .map(|row| row.standing.as_str())
                .filter(|standing| matches!(*standing, "removed" | "no_vault"))
                .unwrap_or(local.state.as_str())
        };
        let forget = match standing {
            "removed" => Some("This device was removed from the vault."),
            "no_vault" => {
                Some("The synced vault was deleted or reset. Your local vault is unchanged.")
            }
            "mismatch" => Some("Sesame cannot trust the Sync records saved on this device."),
            "older_keys" => Some("This device uses older Sync keys that this version cannot open."),
            _ if status.halt == "history_not_kept" => {
                Some("This device was away too long to catch up.")
            }
            _ => None,
        };
        let enrolled = standing == "approved";
        let fork = status.halt == "fork";
        let needs_key = cache.is_some_and(|row| row.needs_key) || status.halt == "needs_new_key";
        let problem = forget
            .map(str::to_owned)
            .or_else(|| words::problem(&status))
            .or_else(|| cache.and_then(|row| row.warning.clone()))
            .filter(|_| holds_records);
        let headline = (local.state == "approved" && !resume_join).then(|| match forget {
            Some(_) => sesame_native_ui::backend::SyncHeadline {
                label: "Synced vault · Needs attention".into(),
                tone: sesame_native_ui::backend::SyncTone::Trouble,
                needs_attention: true,
            },
            None => words::headline(&words::Standing {
                fork,
                needs_key,
                unsynced: local.unsynced,
                status: &status,
            }),
        });
        Ok(SyncDetails {
            linked: account::linked_device(directory).map_err(|_| Failure::Storage)?,
            server: account::linked_server(directory).map(|connection| {
                let pin = connection.custom_server;
                OwnServer {
                    address: connection.api_base_url,
                    name: pin.as_ref().map(|pin| pin.name.clone()).unwrap_or_default(),
                    fingerprint: pin.map(|pin| pin.fingerprint).unwrap_or_default(),
                }
            }),
            resume_join,
            conflict: (status.halt == "conflict").then_some(status.conflict_revision),
            enrolled,
            holds_records,
            pairing: standing == "pairing",
            unsynced: local.unsynced,
            revision: local.revision,
            headline,
            forget,
            older_keys: standing == "older_keys",
            checks: cache.map(|row| row.checks.clone()).unwrap_or_default(),
            devices: cache
                .filter(|_| enrolled)
                .map(|row| row.devices.clone())
                .unwrap_or_default(),
            copies: self
                .sync_copies
                .lock()
                .map_err(|_| Failure::Storage)?
                .as_ref()
                .filter(|row| row.0 == stamp)
                .map(|row| row.1.clone()),
            needs_key,
            verified_devices: cache.is_some_and(|row| row.verified),
            fork,
            problem,
            rollback: self.older_than_seen(),
        })
    }

    async fn fetch_status(&self, store: &SyncStore) -> Result<sync::SyncStatusView, String> {
        let client = account::connect(self.paths().data_dir(), VERSION)
            .await
            .map_err(String::from)?;
        sync::sync_status_in_state(
            &self.state,
            store,
            store.load_join_state()?,
            store.identity_present(),
            &client,
        )
        .await
    }

    fn begin_transfer(&self) -> bool {
        if self.coordinator.halted_size().is_some()
            && let Some(size) = sync::sync_size_in_state(&self.state)
        {
            self.coordinator.vault_resized(size);
        }
        let store = SyncStore::new(self.paths().data_dir().to_owned());
        sync_transfer::hold_stored_fork(&store, &self.coordinator);
        self.coordinator.begin()
    }

    fn transfer(&self, live: &dyn Fn() -> bool) {
        let directory = self.paths().data_dir();
        let store = SyncStore::new(directory.to_owned());
        let run = async {
            let local = store
                .load_state()
                .map_err(SyncFailure::local)?
                .ok_or_else(SyncFailure::locked)?;
            let client = account::connect(directory, VERSION).await?;
            if !live() {
                return Err(SyncFailure::locked());
            }
            sync_transfer::run_one_transfer_in_state(
                &self.state,
                &store,
                &client,
                self,
                local,
                || account::connect(directory, VERSION),
            )
            .await
        };
        let result = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| SyncFailure::local("Sesame could not start Sync."))
            .and_then(|runtime| {
                runtime.block_on(async {
                    let mut transfer = std::pin::pin!(run);
                    while live() {
                        if let Ok(result) = tokio::time::timeout(
                            std::time::Duration::from_millis(75),
                            transfer.as_mut(),
                        )
                        .await
                        {
                            return result;
                        }
                    }
                    Err(SyncFailure::locked())
                })
            });
        sync_transfer::finish_run_in_state(&self.state, Some(&store), &self.coordinator, result);
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn sync_change(
        &self,
        stamp: Stamp,
        action: SyncAction,
        target: Option<&str>,
        proof: Secret,
        code: Secret,
        server: String,
        fingerprint: String,
        label: String,
        live: &dyn Fn() -> bool,
    ) -> Result<(), Failure> {
        use SyncAction::*;
        let directory = self.paths().data_dir();
        let store = SyncStore::new(directory.to_owned());
        let details = self.sync_details(stamp)?;
        if !administration::same_target(action, target, &details) {
            return Err(Failure::RefreshRequired);
        }
        if details.rollback.is_some() && !matches!(action, Devices | ListCopies) {
            return Err(Failure::Conflict);
        }
        let current = || live() && self.state.session_epoch() == stamp.epoch;
        if !matches!(
            action,
            Devices
                | Run
                | Join
                | AddDevice
                | AddOlderDevice
                | Resolve
                | ListCopies
                | RestoreCopy(_)
                | UpgradeKey
                | TakeKey
                | RemoveDevice(_)
                | RotateKey
                | RecheckHistory
                | StopJoining
                | ResetRemote
                | TurnOff
        ) {
            sync::require_master_password_in_state(
                &self.state,
                proof.expose(),
                sync::UNLOCK_FOR_ACCOUNT_LINK,
            )
            .map_err(|_| Failure::Denied)?;
        }
        if !current() {
            return Err(Failure::Conflict);
        }
        if action == Run {
            if !details.enrolled || details.linked.is_none() {
                return Err(Failure::RefreshRequired);
            }
            let (unlock, _) = self
                .opened()
                .filter(|(_, epoch)| *epoch == stamp.epoch)
                .ok_or(Failure::Conflict)?;
            self.coordinator.retry_after_user_action();
            if self.begin_transfer() {
                self.transfer(&|| live() && self.epoch_in(unlock).is_some());
            } else if details.problem.is_none() {
                return Err(Failure::Said(words::ALREADY_SYNCING.into()));
            }
            self.background.soon(true);
            return Ok(());
        }
        let change = async {
            let _manual = self
                .coordinator
                .begin_manual()
                .ok_or_else(|| Failure::Said(words::ALREADY_SYNCING.into()))?;
            match action {
                ListCopies | RestoreCopy(_) | UpgradeKey | TakeKey | RemoveDevice(_)
                | RotateKey | RecheckHistory | StopJoining | ResetRemote | TurnOff => {
                    self.administer_sync(&store, stamp, action, &details, &proof, live)
                        .await
                }
                Resolve if details.enrolled && details.conflict.is_some() => {
                    let client = account::connect(directory, VERSION).await.map_err(said)?;
                    let compare =
                        sync_transfer::sync_conflict_details_in_state(&self.state, &store, &client)
                            .await
                            .map_err(said)?;
                    let other = compare.other_device;
                    let version = |side: &sync_transfer::SyncConflictSideView, when: &str| {
                        let changed = if side.changed_at.is_empty() {
                            String::new()
                        } else {
                            format!(", {when} {}", stored_date(&side.changed_at))
                        };
                        format!(
                            "{} {}{changed}",
                            side.entry_count,
                            if side.entry_count == 1 {
                                "item"
                            } else {
                                "items"
                            }
                        )
                    };
                    let name = sesame_app::application::browser_fill_broker::prompt_text(
                        &other.device_label,
                    );
                    let choices = vec![
                        format!(
                            "Keep this device: {}",
                            version(&compare.this_device, "changed")
                        ),
                        format!("Keep {name}: {}", version(&other, "uploaded")),
                    ];
                    let detail = format!(
                        "{name} saved changes while this device was offline. Sesame does not merge vaults. It saves a copy of both first, so you can go back to either one."
                    );
                    let answer = self
                        .bridge
                        .prompt(
                            "Two devices changed this vault",
                            detail,
                            choices,
                            true,
                            true,
                            None,
                            &current,
                        )
                        .ok_or(Failure::Cancelled)?;
                    let presence = sesame_app::release::ReleasePresence::default();
                    presence.set_strict_secret_presence(true);
                    presence
                        .grant_with_password_in(&self.state, answer.proof.expose())
                        .map_err(|_| Failure::Denied)?;
                    if !current() {
                        return Err(Failure::Conflict);
                    }
                    let keep = if answer.index == 0 { "this" } else { "other" };
                    let result = sync_transfer::resolve_displayed_conflict(
                        &self.state,
                        &presence,
                        &store,
                        self,
                        &client,
                        keep.into(),
                        Some((stamp.epoch, other.revision)),
                    )
                    .await;
                    presence.revoke();
                    if sync_transfer::resolution_settles_the_halt(&result) {
                        self.coordinator.resume();
                    }
                    self.background.soon(true);
                    result.map(|_| ()).map_err(said)
                }
                Join if details.linked.is_some() && !details.enrolled => {
                    store.require_no_fork_alarm().map_err(said)?;
                    let (label, pending) = joining::join_preflight_in_state(
                        &self.state,
                        &store,
                        &label,
                        proof.expose(),
                    )
                    .map_err(said)?;
                    if pending.is_none() && code.is_empty() {
                        return Err(Failure::Conflict);
                    }
                    let client = account::connect(directory, VERSION).await.map_err(said)?;
                    if !current() {
                        return Err(Failure::Conflict);
                    }
                    let request = joining::JoinRequest {
                        label: &label,
                        code: code.expose(),
                        master_password: proof.expose(),
                        pending,
                    };
                    let adopted = joining::join_with_code_in_state(
                        &self.state,
                        &store,
                        self,
                        &client,
                        request,
                        || tokio::time::sleep(pairing::PAIRING_POLL),
                    )
                    .await
                    .map_err(said)?;
                    self.revoke_presence();
                    self.forget_terminal_allowances();
                    *self.devices.lock().map_err(|_| Failure::Storage)? = None;
                    self.background.soon(false);
                    self.hold_new_kit(
                        adopted.recovery_kit.into(),
                        "The synced vault replaced your local items. Your previous kit no longer opens this vault.",
                        None,
                        None,
                    )?;
                    Ok(())
                }
                AddDevice | AddOlderDevice if details.enrolled && details.linked.is_some() => {
                    store.require_no_fork_alarm().map_err(said)?;
                    let identity = store
                        .this_identity(&self.state)
                        .map_err(|_| Failure::Storage)?;
                    let client = account::connect(directory, VERSION).await.map_err(said)?;
                    if !current() {
                        return Err(Failure::Conflict);
                    }
                    let generated = pairing::pairing_code_in_state(&self.state, proof.expose())
                        .map_err(said)?;
                    let started = std::time::Instant::now();
                    let typed=self.bridge.sync_prompt("Pair your other device","Choose Join vault there and enter this code. Continue here once you have entered it.","Continue",Some(Display::Code(Secret::from(generated.code))),&current);
                    if !typed || !current() {
                        let _ = pairing::cancel_pairing();
                        return Err(Failure::Denied);
                    }
                    let shown = pairing::take_shown_code().map_err(|_| Failure::Conflict)?;
                    let request = pairing::ApproveRequest {
                        code: &shown.code,
                        session: shown.session,
                        attempt: shown.attempt,
                        started,
                        allow_classical: action == AddOlderDevice,
                    };
                    let wanted = || {
                        current()
                            && pairing::approval_still_wanted(
                                &self.state,
                                shown.session,
                                shown.attempt,
                            )
                    };
                    pairing::approve_in_state(
                        &self.state,
                        &store,
                        &client,
                        &identity,
                        request,
                        || tokio::time::sleep(pairing::PAIRING_POLL),
                        |prompt| async move {
                            self.bridge.sync_prompt(
                                &prompt.title,
                                &prompt.message,
                                &prompt.action,
                                None,
                                &wanted,
                            )
                        },
                    )
                    .await
                    .map_err(said)?;
                    *self.devices.lock().map_err(|_| Failure::Storage)? = None;
                    Ok(())
                }
                Link | Pair if details.linked.is_none() => account::link(
                    directory,
                    VERSION,
                    server.trim(),
                    fingerprint.trim(),
                    code.expose(),
                    &current,
                )
                .await
                .map_err(said),
                Unlink if !store.state_files_exist() && !store.identity_present() => {
                    let own_server = details.server.is_some();
                    let revoked = account::unlink(directory, VERSION, &current)
                        .await
                        .map_err(said)?;
                    if let Some(note) = crate::account::disconnected(own_server, revoked) {
                        self.say(note.to_owned());
                    }
                    Ok(())
                }
                Devices | Create if details.linked.is_some() => {
                    let client = account::connect(directory, VERSION).await.map_err(said)?;
                    if !current() {
                        return Err(Failure::Conflict);
                    }
                    let view = if action == Create && !details.enrolled && !details.pairing {
                        let label = sync::clean_label(&label).map_err(said)?;
                        sync::create_vault_in_state(&self.state, &store, &client, &label).await
                    } else if action == Devices {
                        let local = store.load_join_state().map_err(|_| Failure::Storage)?;
                        sync::sync_status_in_state(
                            &self.state,
                            &store,
                            local,
                            store.identity_present(),
                            &client,
                        )
                        .await
                    } else {
                        return Err(Failure::Conflict);
                    }
                    .map_err(said)?;
                    if !current() {
                        return Err(Failure::RefreshRequired);
                    }
                    *self.devices.lock().map_err(|_| Failure::Storage)? =
                        Some(Membership::from_status(stamp.epoch, view));
                    if action == Create {
                        self.background.soon(false);
                    }
                    Ok(())
                }
                Leave if details.enrolled && !details.unsynced => {
                    let identity = store
                        .this_identity(&self.state)
                        .map_err(|_| Failure::Storage)?;
                    let client = account::connect(directory, VERSION).await.map_err(said)?;
                    if !current() {
                        return Err(Failure::Conflict);
                    }
                    sync_transfer::leave_vault_in_state(
                        &self.state,
                        &store,
                        self,
                        &client,
                        &identity.device_id,
                        proof.expose(),
                    )
                    .await
                    .map_err(said)?;
                    store.forget_everything().map_err(|_| Failure::Storage)?;
                    self.coordinator.resume();
                    self.coordinator.clear_fork();
                    *self.devices.lock().map_err(|_| Failure::Storage)? = None;
                    Ok(())
                }
                _ => Err(Failure::Conflict),
            }
        };
        while_live(live, change)
    }
}

pub(crate) fn while_live<T>(
    live: &dyn Fn() -> bool,
    work: impl Future<Output = Result<T, Failure>>,
) -> Result<T, Failure> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| Failure::Storage)?;
    runtime.block_on(async {
        let mut work = std::pin::pin!(work);
        loop {
            if !live() {
                return Err(Failure::Conflict);
            }
            if let Ok(result) =
                tokio::time::timeout(std::time::Duration::from_millis(100), work.as_mut()).await
            {
                return result;
            }
        }
    })
}
