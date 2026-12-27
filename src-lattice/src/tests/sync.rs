use super::fictional_password;
use super::{AppPaths, Failure, HostCore, LatticeVaultHost, RecordVault, TempDataDir};
use sesame_app::application::sync::SyncStore;
use sesame_app::application::{lifecycle, unlock};
use sesame_app::sync::conflict_backup::{Side, write_verified};
use sesame_app::sync::coordinator::{Halt, Outcome, Phase};
use sesame_app::sync::state::SyncState;
use sesame_native_ui::backend::{Change, SyncAction, SyncDetails};
use std::sync::Arc;
use zeroize::Zeroizing;

struct Opened {
    core: Arc<HostCore>,
    host: LatticeVaultHost,
    password: String,
    dir: TempDataDir,
}

fn opened(label: &str) -> Opened {
    let dir = TempDataDir::new(label);
    let core = HostCore::new(AppPaths::from_data_dir(dir.0.clone()));
    let password = fictional_password();
    let setup =
        unlock::create_vault_in_state(&core.state, core.as_ref(), Zeroizing::new(password.clone()))
            .unwrap();
    unlock::complete_recovery_setup_in_state(&core.state, Zeroizing::new(setup.recovery_kit))
        .unwrap();
    Opened {
        host: LatticeVaultHost::new(core.clone()),
        core,
        password,
        dir,
    }
}

impl Opened {
    fn details(&self) -> SyncDetails {
        self.host.services().unwrap().unwrap().desktop.sync.unwrap()
    }

    fn sync(&mut self, action: SyncAction, proof: &str) -> Result<(), Failure> {
        let stamp = self.core.current().unwrap().0;
        self.host.change(
            stamp,
            Change::Sync {
                action,
                target: None,
                proof: proof.into(),
                code: Default::default(),
                server: String::new(),
                fingerprint: String::new(),
                label: String::new(),
            },
            &|| true,
        )
    }

    fn join_records(&self) -> SyncStore {
        let store = SyncStore::new(self.dir.0.clone());
        store
            .save_state(&SyncState::new(
                "fictionalVault00000001",
                "fictionalDevice00001",
            ))
            .unwrap();
        store
    }

    fn stop(&self, halt: Halt) {
        assert!(self.core.coordinator.begin());
        self.core.coordinator.finish(Outcome::Halt(halt));
    }
}

#[test]
fn a_removed_device_can_turn_sync_off_and_keep_its_vault() {
    #[cfg(target_os = "linux")]
    if super::run_in_test_wallet() {
        return;
    }
    let mut vault = opened("sync-removed");
    assert!(vault.details().headline.is_none());
    let store = vault.join_records();
    let active = vault.details();
    assert!(active.enrolled && active.forget.is_none() && active.headline.is_some());
    assert!(matches!(
        vault.sync(SyncAction::TurnOff, &vault.password.clone()),
        Err(Failure::Conflict)
    ));
    vault.stop(Halt::Revoked);
    let removed = vault.details();
    assert!(!removed.enrolled && removed.holds_records && removed.forget.is_some());
    assert!(removed.headline.unwrap().needs_attention);
    assert!(matches!(
        vault.sync(SyncAction::TurnOff, "not the password"),
        Err(Failure::Denied)
    ));
    assert!(store.state_files_exist());
    vault
        .sync(SyncAction::TurnOff, &vault.password.clone())
        .unwrap();
    assert!(!store.state_files_exist());
    assert_eq!(vault.core.coordinator.status().phase, Phase::Idle);
    let after = vault.details();
    assert!(!after.holds_records && after.headline.is_none() && after.problem.is_none());
    assert!(vault.core.current().is_ok());
}

#[test]
fn every_final_stop_offers_a_way_out() {
    #[cfg(target_os = "linux")]
    if super::run_in_test_wallet() {
        return;
    }
    let vault = opened("sync-stops");
    vault.join_records();
    vault.stop(Halt::HistoryNotKept);
    assert!(vault.details().forget.is_some());
    vault.core.coordinator.resume();
    vault.stop(Halt::Conflict { server_revision: 0 });
    let conflict = vault.details();
    assert_eq!(conflict.conflict, Some(0));
    assert!(conflict.enrolled && conflict.problem.is_some());
    vault.core.coordinator.resume();
    assert!(vault.details().problem.is_none());
}

#[test]
fn an_older_vault_waits_for_a_choice_before_it_syncs() {
    #[cfg(target_os = "linux")]
    if super::run_in_test_wallet() {
        return;
    }
    let mut vault = opened("older-vault");
    vault.join_records();
    let (stamp, snapshot) = vault.core.current().unwrap();
    let id = snapshot.vault_id.unwrap();
    crate::rollback::observe(&vault.dir.0, &id, stamp.revision + 20);
    lifecycle::lock_and_notify(&vault.core.state, vault.core.as_ref()).unwrap();
    vault
        .host
        .unlock(vault.password.as_str().into(), &|| true)
        .unwrap();
    let older = vault.host.services().unwrap().unwrap().desktop.rollback;
    assert_eq!(older, Some((stamp.revision, stamp.revision + 20)));
    assert!(matches!(
        vault.sync(SyncAction::Run, ""),
        Err(Failure::Conflict)
    ));
    let stamp = vault.core.current().unwrap().0;
    vault
        .host
        .change(stamp, Change::KeepOlderVault, &|| true)
        .unwrap();
    let services = vault.host.services().unwrap().unwrap();
    assert_eq!(services.desktop.rollback, None);
    lifecycle::lock_and_notify(&vault.core.state, vault.core.as_ref()).unwrap();
    vault
        .host
        .unlock(vault.password.as_str().into(), &|| true)
        .unwrap();
    let services = vault.host.services().unwrap().unwrap();
    assert_eq!(services.desktop.rollback, None);
}

#[test]
fn a_copy_from_before_joining_is_listed_but_never_restored() {
    #[cfg(target_os = "linux")]
    if super::run_in_test_wallet() {
        return;
    }
    let mut vault = opened("sync-copies");
    let store = vault.join_records();
    {
        let guard = vault.core.state.session.lock().unwrap();
        let session = guard.as_ref().unwrap();
        let payload = serde_json::to_vec(&*session.open_payload().unwrap()).unwrap();
        for (side, stamp) in [
            (Side::BeforeJoin, "20261226-010000"),
            (Side::OtherDevice, "20261226-020000"),
        ] {
            write_verified(&store.backup_dir(), session, side, 0, &payload, stamp).unwrap();
        }
    }
    let password = vault.password.clone();
    vault.sync(SyncAction::ListCopies, "").unwrap();
    let details = vault.details();
    let copies = details.copies.clone().unwrap();
    assert_eq!(copies.len(), 2);
    for (index, copy) in copies.iter().enumerate() {
        let early = copy.description.starts_with("Saved before joining");
        assert_eq!(copy.restorable, !early, "{}", copy.description);
        let target = SyncAction::RestoreCopy(index).target(&details);
        assert_eq!(target, (!early).then_some(copy.name.as_str()));
        if early {
            let stamp = vault.core.current().unwrap().0;
            let refused = vault.host.change(
                stamp,
                Change::Sync {
                    action: SyncAction::RestoreCopy(index),
                    target: Some(copy.name.clone()),
                    proof: password.as_str().into(),
                    code: Default::default(),
                    server: String::new(),
                    fingerprint: String::new(),
                    label: String::new(),
                },
                &|| true,
            );
            assert!(
                matches!(refused, Err(Failure::RefreshRequired)),
                "{refused:?}"
            );
            assert!(vault.core.current().unwrap().0 == stamp);
        }
    }
}
