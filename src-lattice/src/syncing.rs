use crate::host::HostCore;
use latticeui::secret::Secret;
use sesame_app::application::{
    DesktopEffects,
    sync::{self, SyncStore},
    sync_join as joining, sync_pairing as pairing, sync_transfer,
};
use sesame_app::network::desktop_sync as account;
use sesame_app::sync::failure::SyncFailure;
use sesame_native_ui::backend::{DesktopServices, Failure, Stamp, SyncAction, SyncDetails};

mod administration;
use sesame_native_ui::backend::SyncDevice;

pub(crate) struct Membership {
    epoch: u64,
    devices: Vec<SyncDevice>,
    warning: Option<&'static str>,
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
        let warning =
            if view.alarm.is_some() || view.invalid_checkpoints > 0 || view.peer_checks_skipped {
                Some("Sesame could not confirm all device histories.")
            } else if view.refresh_error.is_some() {
                Some("Sesame could not refresh the device list.")
            } else if view.needs_new_key {
                Some("This device needs a new vault key.")
            } else {
                None
            };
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
            devices,
            warning,
            needs_key: view.needs_new_key,
            verified,
        }
    }
}
const VERSION: &str = env!("CARGO_PKG_VERSION");

impl HostCore {
    pub(crate) fn desktop_services(&self, stamp: Stamp) -> DesktopServices {
        let (pairing, pairing_expires) =
            self.pairings.enrollment(&self.state).ok().flatten().unzip();
        DesktopServices {
            timeouts: Some(self.timeouts()),
            diagnostics: self.diagnostics_count(),
            backup_health: None,
            duplicates: Vec::new(),
            row_keys: Default::default(),
            browser_ready: self.bridge.browser_ready(),
            icons: self.icon_snapshot(stamp.epoch),
            breach: Default::default(),
            hello_enabled: self.hello_enabled(),
            registrations: self.registrations(),
            pairing,
            pairing_expires,
            cli_ready: self
                .bridge
                .cli_ready
                .load(std::sync::atomic::Ordering::Acquire),
            clear_seconds: self.cli.clear_after_seconds(),
            sync: self.sync_details(stamp).ok(),
        }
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
        let problem = match status.halt.as_str() {
            "fork" => Some("Sync stopped because the saved histories disagree."),
            "too_large" => Some("The vault is too large to sync."),
            "revoked" | "link_ended" => Some("The server no longer recognizes this device."),
            "incompatible" | "floor_damaged" => {
                Some("Check for a desktop update before syncing again.")
            }
            _ if status.conflict_revision > 0 => {
                Some("There are conflicting changes. Resolve them before syncing again.")
            }
            _ if !status.halt.is_empty() => Some("Sync needs attention before it can continue."),
            _ if status.phase == "retrying" || status.phase == "gave_up" => {
                Some("Sesame could not reach the server. Try again later.")
            }
            _ => cache.and_then(|row| row.warning),
        };
        Ok(SyncDetails {
            linked: account::linked_device(directory).map_err(|_| Failure::Storage)?,
            resume_join,
            conflict: status.conflict_revision > 0,
            can_schedule: matches!(status.phase.as_str(), "idle" | "retrying" | "busy"),
            enrolled: local.state == "approved",
            pairing: local.state == "pairing",
            unsynced: local.unsynced,
            revision: local.revision,
            devices: cache.map(|row| row.devices.clone()).unwrap_or_default(),
            copies: self
                .sync_copies
                .lock()
                .map_err(|_| Failure::Storage)?
                .as_ref()
                .filter(|row| row.0 == stamp)
                .map(|row| row.1.clone()),
            needs_key: cache.is_some_and(|row| row.needs_key),
            verified_devices: cache.is_some_and(|row| row.verified),
            fork: status.halt == "fork",
            problem,
            rollback: self
                .rollback
                .lock()
                .map_err(|_| Failure::Storage)?
                .as_ref()
                .map(|n| (n.found_revision, n.recorded_revision)),
        })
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
                | Resolve
                | Scheduled
                | ListCopies
                | RestoreCopy(_)
                | UpgradeKey
                | TakeKey
                | RemoveDevice(_)
                | RotateKey
                | RecheckHistory
                | StopJoining
                | ResetRemote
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
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| Failure::Storage)?;
        let change = async {
            if matches!(action, Run | Scheduled) && details.enrolled {
                if action == Run {
                    self.coordinator.retry_after_user_action();
                } else if !details.can_schedule {
                    return Err(Failure::Conflict);
                }
                if self.coordinator.halted_size().is_some()
                    && let Some(size) = sync::sync_size_in_state(&self.state)
                {
                    self.coordinator.vault_resized(size);
                }
                sync_transfer::hold_stored_fork(&store, &self.coordinator);
                if !self.coordinator.begin() {
                    return Err(Failure::Conflict);
                }
                let run = async {
                    let local = store
                        .load_state()
                        .map_err(SyncFailure::local)?
                        .ok_or_else(SyncFailure::locked)?;
                    let client = account::connect(directory, VERSION).await?;
                    if !current() {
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
                let mut transfer = std::pin::pin!(run);
                let result = loop {
                    if !live() {
                        break Err(SyncFailure::locked());
                    }
                    if let Ok(result) = tokio::time::timeout(
                        std::time::Duration::from_millis(75),
                        transfer.as_mut(),
                    )
                    .await
                    {
                        break result;
                    }
                };
                sync_transfer::finish_run_in_state(
                    &self.state,
                    Some(&store),
                    &self.coordinator,
                    result,
                );
                return Ok(());
            }
            let _manual = self.coordinator.begin_manual().ok_or(Failure::Conflict)?;
            match action {
                ListCopies | RestoreCopy(_) | UpgradeKey | TakeKey | RemoveDevice(_)
                | RotateKey | RecheckHistory | StopJoining | ResetRemote => {
                    self.administer_sync(&store, stamp, action, &details, &proof, live)
                        .await
                }
                Resolve if details.enrolled && details.conflict => {
                    let client = account::connect(directory, VERSION)
                        .await
                        .map_err(|_| Failure::Storage)?;
                    let compare =
                        sync_transfer::sync_conflict_details_in_state(&self.state, &store, &client)
                            .await
                            .map_err(|_| Failure::Storage)?;
                    let other = compare.other_device;
                    let choices = vec![
                        format!(
                            "Keep this device · {} items",
                            compare.this_device.entry_count
                        ),
                        format!(
                            "Keep synced revision {} · {} items",
                            other.revision, other.entry_count
                        ),
                    ];
                    let detail = format!(
                        "{} also changed this vault. Sesame backs up both copies and replaces the other copy with the one you choose.",
                        sesame_app::application::browser_fill_broker::prompt_text(
                            &other.device_label
                        )
                    );
                    let answer = self
                        .bridge
                        .prompt(
                            "Which copy should Sesame keep?",
                            detail,
                            choices,
                            true,
                            true,
                            None,
                            &current,
                        )
                        .ok_or(Failure::Denied)?;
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
                    result.map(|_| ()).map_err(|_| Failure::RefreshRequired)
                }
                Join if details.linked.is_some() && !details.enrolled => {
                    store
                        .require_no_fork_alarm()
                        .map_err(|_| Failure::Conflict)?;
                    let (label, pending) = joining::join_preflight_in_state(
                        &self.state,
                        &store,
                        &label,
                        proof.expose(),
                    )
                    .map_err(|_| Failure::Denied)?;
                    if pending.is_none() && code.is_empty() {
                        return Err(Failure::Conflict);
                    }
                    let client = account::connect(directory, VERSION)
                        .await
                        .map_err(|_| Failure::Storage)?;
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
                    .map_err(|_| Failure::Storage)?;
                    self.revoke_presence();
                    self.forget_terminal_allowances();
                    *self.devices.lock().map_err(|_| Failure::Storage)? = None;
                    let epoch = self.state.session_epoch();
                    let active = || live() && self.state.session_epoch() == epoch;
                    let kit = Secret::from(adopted.recovery_kit);
                    let saved=self.bridge.sync_prompt("Save your new recovery kit","The synced vault replaced your local items. Keep this kit somewhere private. Your previous kit no longer opens this vault.","I saved the kit",Some(kit),&active);
                    if !saved {
                        return Err(Failure::RefreshRequired);
                    }
                    Ok(())
                }
                AddDevice if details.enrolled && details.linked.is_some() => {
                    store
                        .require_no_fork_alarm()
                        .map_err(|_| Failure::Conflict)?;
                    let identity = store
                        .this_identity(&self.state)
                        .map_err(|_| Failure::Storage)?;
                    let client = account::connect(directory, VERSION)
                        .await
                        .map_err(|_| Failure::Storage)?;
                    if !current() {
                        return Err(Failure::Conflict);
                    }
                    let generated = pairing::pairing_code_in_state(&self.state, proof.expose())
                        .map_err(|_| Failure::Denied)?;
                    let started = std::time::Instant::now();
                    let typed=self.bridge.sync_prompt("Pair your other device","Choose Join vault there and enter this code. Continue here once you have entered it.","Continue",Some(Secret::from(generated.code)),&current);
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
                        allow_classical: false,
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
                    .map_err(|_| Failure::Storage)?;
                    *self.devices.lock().map_err(|_| Failure::Storage)? = None;
                    Ok(())
                }
                Link if details.linked.is_none() => account::link(
                    directory,
                    VERSION,
                    server.trim(),
                    fingerprint.trim(),
                    code.expose(),
                    &current,
                )
                .await
                .map_err(|_| Failure::Storage),
                Unlink if !store.state_files_exist() && !store.identity_present() => {
                    account::unlink(directory, VERSION, &current)
                        .await
                        .map_err(|_| Failure::Storage)
                }
                Devices | Create if details.linked.is_some() => {
                    let client = account::connect(directory, VERSION)
                        .await
                        .map_err(|_| Failure::Storage)?;
                    if !current() {
                        return Err(Failure::Conflict);
                    }
                    let view = if action == Create && !details.enrolled && !details.pairing {
                        let label = sync::clean_label(&label).map_err(|_| Failure::Conflict)?;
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
                    .map_err(|_| Failure::Storage)?;
                    if !current() {
                        return Err(Failure::RefreshRequired);
                    }
                    *self.devices.lock().map_err(|_| Failure::Storage)? =
                        Some(Membership::from_status(stamp.epoch, view));
                    Ok(())
                }
                Leave if details.enrolled && !details.unsynced => {
                    let identity = store
                        .this_identity(&self.state)
                        .map_err(|_| Failure::Storage)?;
                    let client = account::connect(directory, VERSION)
                        .await
                        .map_err(|_| Failure::Storage)?;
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
                    .map_err(|_| Failure::Storage)?;
                    store.forget_everything().map_err(|_| Failure::Storage)?;
                    self.coordinator.resume();
                    self.coordinator.clear_fork();
                    *self.devices.lock().map_err(|_| Failure::Storage)? = None;
                    Ok(())
                }
                _ => Err(Failure::Conflict),
            }
        };
        runtime.block_on(async {
            let mut work = std::pin::pin!(change);
            loop {
                if !live() && !matches!(action, Run | Scheduled) {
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
}
