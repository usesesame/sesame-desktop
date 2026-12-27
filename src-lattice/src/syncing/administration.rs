use super::*;
use sesame_app::application::sync_recovery;
use sesame_app::release::ReleasePresence;
use sesame_app::sync::key_change::PreparedKeyChange;
use sesame_native_ui::backend::SyncCopy;

pub(super) fn same_target(action: SyncAction, target: Option<&str>, details: &SyncDetails) -> bool {
    match action {
        SyncAction::RemoveDevice(_) | SyncAction::RestoreCopy(_) => {
            target.is_some() && target == action.target(details)
        }
        _ => target.is_none(),
    }
}

impl Membership {
    fn matches_displayed(&self, details: &SyncDetails) -> bool {
        self.verified
            && details.verified_devices
            && self.devices == details.devices
            && self.needs_key == details.needs_key
    }

    fn removal_id(&self, index: u64, own: &str) -> Result<&str, Failure> {
        let row = self
            .devices
            .iter()
            .find(|row| row.index == index && row.approved && !row.local)
            .ok_or(Failure::Conflict)?;
        sync::refuse_self_removal(&row.id, own).map_err(|_| Failure::Conflict)?;
        Ok(&row.id)
    }
}

const BEFORE_JOINING: &str = "before-join";

fn copy_origin(side: &str) -> &'static str {
    match side {
        "this-device" => "From this device",
        "other-device" => "From another device",
        BEFORE_JOINING => "Saved before joining",
        _ => "Saved copy",
    }
}

impl HostCore {
    fn read_sync_copies(&self, store: &SyncStore) -> Result<Vec<SyncCopy>, Failure> {
        let rows = sync_recovery::list_conflict_backups_in_state(&self.state, store)
            .map_err(|_| Failure::Storage)?;
        Ok(rows
            .into_iter()
            .map(|row| SyncCopy {
                restorable: row.side != BEFORE_JOINING,
                name: row.name,
                description: format!(
                    "{} · {} items · revision {} · {}",
                    copy_origin(&row.side),
                    row.entry_count,
                    row.revision,
                    stored_date(&row.created_at)
                ),
            })
            .collect())
    }

    fn invalidate_membership(&self) {
        if let Ok(mut cache) = self.devices.lock() {
            *cache = None;
        }
        if let Ok(mut copies) = self.sync_copies.lock() {
            *copies = None;
        }
    }

    pub(super) async fn administer_sync(
        &self,
        store: &SyncStore,
        stamp: Stamp,
        action: SyncAction,
        details: &SyncDetails,
        proof: &Secret,
        live: &dyn Fn() -> bool,
    ) -> Result<(), Failure> {
        use SyncAction::*;
        let current = &|| live() && self.state.session_epoch() == stamp.epoch;
        let directory = self.paths().data_dir();
        if action == ListCopies {
            let copies = self.read_sync_copies(store)?;
            if !current() {
                return Err(Failure::Conflict);
            }
            *self.sync_copies.lock().map_err(|_| Failure::Storage)? = Some((stamp, copies));
            return Ok(());
        }
        if proof.is_empty() || !current() {
            return Err(Failure::Denied);
        }
        match action {
            RestoreCopy(index) => {
                let selected = details
                    .copies
                    .as_ref()
                    .and_then(|rows| rows.get(index))
                    .ok_or(Failure::Conflict)?;
                let presence = ReleasePresence::default();
                presence.set_strict_secret_presence(true);
                presence
                    .grant_with_password_in(&self.state, proof.expose())
                    .map_err(|_| Failure::Denied)?;
                if !self.read_sync_copies(store)?.contains(selected) || !current() {
                    return Err(Failure::Conflict);
                }
                sync_recovery::restore_conflict_backup_in_state(
                    &self.state,
                    &presence,
                    store,
                    self,
                    &selected.name,
                )
                .map_err(|_| Failure::Storage)?;
                presence.revoke();
                self.invalidate_membership();
                self.revoke_access();
                return Ok(());
            }
            RecheckHistory if details.fork => {
                sync::clear_fork_alarm_in_state(
                    &self.state,
                    store,
                    &self.coordinator,
                    proof.expose(),
                )
                .map_err(said)?;
                self.invalidate_membership();
                self.background.soon(false);
                return Ok(());
            }
            StopJoining if !details.enrolled && details.pairing => {
                if store
                    .load_join_state()
                    .map_err(|_| Failure::Storage)?
                    .is_some_and(|s| s.pending_join.is_none())
                {
                    return Err(Failure::Conflict);
                }
                sync::forget_sync_in_state(&self.state, store, proof.expose()).map_err(said)?;
                self.invalidate_membership();
                self.coordinator.resume();
                return Ok(());
            }
            TurnOff if details.forget.is_some() => {
                sync::forget_sync_in_state(&self.state, store, proof.expose()).map_err(said)?;
                self.invalidate_membership();
                self.coordinator.resume();
                self.coordinator.clear_fork();
                return Ok(());
            }
            ResetRemote if (details.enrolled || details.older_keys) && !details.fork => {
                if !self.bridge.sync_prompt("Delete the synced vault?","All devices will lose access to the server copy. Your local items will stay here.","Delete synced vault",None,current){return Err(Failure::Cancelled)}
                sync::reset_vault_in_state(&self.state, store, proof.expose(), || async {
                    let client = account::connect(directory, VERSION)
                        .await
                        .map_err(String::from)?;
                    if !current() {
                        return Err("The vault changed.".to_string());
                    }
                    Ok(client)
                })
                .await
                .map_err(said)?;
                self.invalidate_membership();
                self.coordinator.resume();
                return Ok(());
            }
            TakeKey | UpgradeKey | RotateKey | RemoveDevice(_) if details.enrolled => {}
            _ => return Err(Failure::Conflict),
        }
        store
            .require_no_fork_alarm()
            .map_err(|_| Failure::Conflict)?;
        let client = account::connect(directory, VERSION).await.map_err(said)?;
        if !current() {
            return Err(Failure::Conflict);
        }
        let state = store.load_state().map_err(|_| Failure::Storage)?;
        let latest = sync::sync_status_in_state(
            &self.state,
            store,
            state,
            store.identity_present(),
            &client,
        )
        .await
        .map_err(|_| Failure::Storage)?;
        let fresh = Membership::from_status(stamp.epoch, latest);
        if !current() || !fresh.matches_displayed(details) {
            if current() {
                *self.devices.lock().map_err(|_| Failure::Storage)? = Some(fresh);
            }
            return Err(Failure::RefreshRequired);
        }
        if action == TakeKey && fresh.needs_key {
            let taken = sync_transfer::take_new_key_in_state(
                &self.state,
                store,
                self,
                &client,
                proof.expose().to_owned(),
            )
            .await
            .map_err(said)?;
            self.coordinator.key_taken();
            self.background.soon(false);
            self.invalidate_membership();
            self.revoke_access();
            self.hold_new_kit(
                taken.recovery_kit.into(),
                if taken.kept_other_version {
                    "This device now uses the new vault key. Your old kit no longer opens this vault. The other device's version is in Recovery copies."
                } else {
                    "This device now uses the new vault key. Your old kit no longer opens this vault."
                },
                None,
                Some(taken.kit_generation),
            )?;
            return Ok(());
        }
        if fresh.needs_key {
            return Err(Failure::Conflict);
        }
        if action == UpgradeKey
            && fresh
                .devices
                .iter()
                .any(|d| d.local && d.approved && !d.upgraded)
        {
            sync::require_master_password_in_state(
                &self.state,
                proof.expose(),
                sync::UNLOCK_FOR_ACCOUNT_LINK,
            )
            .map_err(|_| Failure::Denied)?;
            if !current() {
                return Err(Failure::Conflict);
            }
            sync::upgrade_device_key_in_state(&self.state, store, &client)
                .await
                .map_err(said)?;
            self.invalidate_membership();
            return Ok(());
        }
        let subject = match action {
            RemoveDevice(index) => {
                let own = store
                    .this_identity(&self.state)
                    .map_err(|_| Failure::Storage)?;
                Some(fresh.removal_id(index, &own.device_id)?)
            }
            RotateKey if fresh.devices.iter().all(|d| !d.approved || d.upgraded) => None,
            _ => return Err(Failure::Conflict),
        };
        let prepared = PreparedKeyChange::default();
        let kit = sync::prepare_key_change_in_state(&self.state, store, &prepared, proof.expose())
            .map_err(said)?;
        let kit = Secret::from(kit.recovery_kit);
        let saved = self.bridge.sync_prompt(
            "Save the replacement recovery kit",
            "Keep your current kit until Sesame confirms the change. The new kit will replace it.",
            "I saved the replacement kit",
            Some(Display::Kit(kit.clone())),
            current,
        );
        if !saved || !current() {
            prepared.discard();
            return Err(Failure::Cancelled);
        }
        let request = sync_transfer::RekeyRequest {
            prepared: &prepared,
            subject,
            master_password: proof.expose(),
            adopt_locally: true,
            shown_kit: Some(kit.expose()),
        };
        let result =
            sync_transfer::rekey_without_in_state(&self.state, store, self, &client, request).await;
        prepared.discard();
        self.invalidate_membership();
        self.revoke_access();
        self.background.soon(true);
        self.background.soon(false);
        result.map(|_| ()).map_err(said)
    }
}

#[cfg(test)]
#[test]
fn sync_targets_reject_replaced_copies_changed_devices_and_self_removal() {
    let mut details = SyncDetails {
        verified_devices: true,
        devices: vec![SyncDevice {
            id: "peer".into(),
            label: "Other device".into(),
            index: 7,
            approved: true,
            local: false,
            upgraded: true,
        }],
        copies: Some(vec![SyncCopy {
            name: "before".into(),
            description: "Earlier copy".into(),
            restorable: true,
        }]),
        ..Default::default()
    };
    let mut fresh = Membership {
        epoch: 3,
        devices: details.devices.clone(),
        standing: "approved".into(),
        checks: Vec::new(),
        warning: None,
        verified: true,
        needs_key: false,
    };
    assert!(fresh.matches_displayed(&details));
    assert_eq!(fresh.removal_id(7, "here").unwrap(), "peer");
    assert!(fresh.removal_id(7, "peer").is_err());
    assert!(fresh.removal_id(9, "here").is_err());
    let remove = SyncAction::RemoveDevice(7);
    let restore = SyncAction::RestoreCopy(0);
    assert!(same_target(remove, Some("peer"), &details));
    assert!(same_target(restore, Some("before"), &details));
    assert!(!same_target(remove, None, &details));
    fresh.verified = false;
    assert!(!fresh.matches_displayed(&details));
    fresh.verified = true;
    details.verified_devices = false;
    assert!(!fresh.matches_displayed(&details));
    details.verified_devices = true;
    fresh.needs_key = true;
    assert!(!fresh.matches_displayed(&details));
    fresh.needs_key = false;
    details.devices[0].id = "replacement".into();
    details.copies.as_mut().unwrap()[0].name = "after".into();
    assert!(!same_target(remove, Some("peer"), &details));
    assert!(!same_target(restore, Some("before"), &details));
    assert!(!fresh.matches_displayed(&details));
    fresh.devices[0].local = true;
    assert!(fresh.removal_id(7, "here").is_err());
    fresh.devices[0].local = false;
    fresh.devices[0].approved = false;
    assert!(fresh.removal_id(7, "here").is_err());
}

#[cfg(test)]
#[test]
fn sync_host_rejects_stale_targets_before_requesting_a_password() {
    use crate::{host::LatticeVaultHost, paths::AppPaths, tests::test_profile::*};
    use sesame_app::application::unlock;
    use sesame_native_ui::backend::{Change, RecordVault};
    use zeroize::Zeroizing;
    #[cfg(target_os = "linux")]
    if run_in_test_wallet() {
        return;
    }
    let dir = TempDataDir::new("sync-target");
    let core = HostCore::new(AppPaths::from_data_dir(dir.0.clone()));
    let mut host = LatticeVaultHost::new(core.clone());
    let kit = unlock::create_vault_in_state(
        &core.state,
        core.as_ref(),
        Zeroizing::new(fictional_password()),
    )
    .unwrap();
    unlock::complete_recovery_setup_in_state(&core.state, Zeroizing::new(kit.recovery_kit))
        .unwrap();
    SyncStore::new(dir.0.clone())
        .save_state(&sesame_app::sync::state::SyncState::new(
            "fictionalVault00000001",
            "fictionalDevice00001",
        ))
        .unwrap();
    let stamp = host.services().unwrap().unwrap().stamp;
    *core.sync_copies.lock().unwrap() = Some((
        stamp,
        vec![SyncCopy {
            name: "updated".into(),
            description: "Updated copy".into(),
            restorable: true,
        }],
    ));
    *core.devices.lock().unwrap() = Some(Membership {
        epoch: stamp.epoch,
        standing: "approved".into(),
        checks: Vec::new(),
        warning: None,
        verified: true,
        needs_key: false,
        devices: vec![SyncDevice {
            id: "peer".into(),
            label: "Other device".into(),
            index: 7,
            local: false,
            approved: true,
            upgraded: true,
        }],
    });
    let screen = host.services().unwrap().unwrap().desktop.sync.unwrap();
    for action in [SyncAction::RestoreCopy(0), SyncAction::RemoveDevice(7)] {
        let request = |target: Option<&str>| Change::Sync {
            action,
            target: target.map(str::to_owned),
            proof: Secret::new(),
            code: Secret::new(),
            server: String::new(),
            fingerprint: String::new(),
            label: String::new(),
        };
        for stale in [None, Some("earlier")] {
            assert!(matches!(
                host.change(stamp, request(stale), &|| true),
                Err(Failure::RefreshRequired)
            ));
        }
        let refused = host.change(stamp, request(action.target(&screen)), &|| true);
        assert!(matches!(refused, Err(Failure::Denied)), "{refused:?}");
    }
    assert!(core.current().unwrap().0 == stamp);
}

#[cfg(test)]
mod tests {
    use super::copy_origin;

    #[test]
    fn a_recovery_copy_says_which_device_it_came_from() {
        assert_eq!(copy_origin("this-device"), "From this device");
        assert_eq!(copy_origin("other-device"), "From another device");
        assert_eq!(copy_origin("before-join"), "Saved before joining");
        assert_eq!(copy_origin("later-version"), "Saved copy");
    }
}
