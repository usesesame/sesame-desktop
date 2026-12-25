use std::path::PathBuf;

use sesame_core::api::create_vault;
use sesame_core::backup::{prepare_backup_for_restore, restore_revision_delta, verify_backup_file};

use crate::application::sync::SyncStore;
use crate::application::sync_adopt::finish_adoption_in_state;
use crate::application::sync_recovery::list_conflict_backups_in_state;
use crate::application::tests::FakeEffects;
use crate::vault::storage::commit_payload_change;
use crate::vault::{random_id, UnlockedVault, VaultEntry, VaultState};

const PASSWORD: &str = "fictional master password";

struct Device {
    state: VaultState,
    directory: PathBuf,
    recovery_kit: String,
    vault_id: String,
}

impl Device {
    fn set_up() -> Self {
        let (opened, recovery_kit) =
            create_vault(PASSWORD, "Fictional second device").expect("created vault");
        let directory = std::env::temp_dir().join(format!("sesame-join-copy-{}", random_id()));
        std::fs::create_dir_all(&directory).expect("scratch directory");
        let mut session = UnlockedVault::from_opened(directory.join("vault.sesame"), &opened)
            .expect("unlocked vault");
        session.setup_complete = true;
        let mut payload = session.open_payload().expect("payload").clone();
        let mut entry = VaultEntry::default();
        entry.id = "fictional-local-login".to_string();
        entry.title = "Fictional local login".to_string();
        entry.url = "https://local.example".to_string();
        entry.username = "fictional-user".to_string();
        entry.password = "fictional-local-secret".to_string();
        payload.entries.push(entry);
        commit_payload_change(&mut session, payload).expect("seeded vault");
        let vault_id = session
            .open_payload()
            .expect("payload")
            .vault_id
            .clone()
            .expect("vault id");
        let state = VaultState::default();
        *state.session.lock().expect("session lock") = Some(session);
        Self {
            state,
            directory,
            recovery_kit,
            vault_id,
        }
    }

    fn store(&self) -> SyncStore {
        SyncStore::new(self.directory.join("data"))
    }

    fn join(&self) -> String {
        let (synced, _) = create_vault(PASSWORD, "Fictional synced vault").expect("synced vault");
        let effects = FakeEffects::new(PathBuf::new());
        finish_adoption_in_state(
            &self.state,
            &self.store(),
            &effects,
            &[5u8; 32],
            synced.payload.clone(),
            PASSWORD,
            synced.payload.vault_id.as_deref().expect("synced vault id"),
            None,
        )
        .expect("joined");
        synced.payload.vault_id.clone().expect("synced vault id")
    }

    fn copy(&self) -> PathBuf {
        let found: Vec<PathBuf> = std::fs::read_dir(self.store().backup_dir())
            .expect("copies")
            .flatten()
            .map(|entry| entry.path())
            .collect();
        assert_eq!(found.len(), 1);
        found[0].clone()
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.directory);
    }
}

#[test]
fn the_copy_saved_before_joining_is_listed_after_the_vault_key_changed() {
    let device = Device::set_up();
    device.join();

    let listed = list_conflict_backups_in_state(&device.state, &device.store()).expect("listed");
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].side, "before-join");
    assert_eq!(listed[0].revision, 0);
}

#[test]
fn the_copy_opens_with_the_master_password_and_the_recovery_kit_from_before_joining() {
    let device = Device::set_up();
    device.join();
    let copy = device.copy();

    for secret in [PASSWORD, device.recovery_kit.as_str()] {
        let opened = verify_backup_file(&copy, secret).expect("the copy opens");
        assert_eq!(opened.vault_id.as_deref(), Some(device.vault_id.as_str()));
        assert_eq!(opened.entry_count, 1);
    }
    assert!(verify_backup_file(&copy, "a fictional wrong password").is_err());
}

#[test]
fn the_copy_cannot_be_restored_over_the_synced_vault() {
    let device = Device::set_up();
    let synced_id = device.join();
    let copy = device.copy();

    let prepared =
        prepare_backup_for_restore(&copy, &device.directory.join("vault.sesame"), PASSWORD)
            .expect("the copy is a readable backup");
    assert_eq!(
        restore_revision_delta(&prepared, Some(&synced_id), 1).expect_err("refused"),
        "That backup belongs to a different vault. Sesame did not replace this vault."
    );
}
