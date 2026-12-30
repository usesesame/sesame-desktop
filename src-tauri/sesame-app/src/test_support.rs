use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

use sesame_core::api::{create_vault, open_vault_with_password};

use crate::application::logins::{
    change_folder_in_state, change_items_in_state, BulkItemChange, FolderChange,
};
use crate::vault::storage::commit_payload_change;
use crate::vault::{
    random_id, LoginInput, UnlockedVault, VaultEntry, VaultFile, VaultPayload, VaultResult,
    VaultSnapshot, VaultState,
};

const TEST_PASSWORD: &str = "fictional master password";

static PAIRING_STATE_GUARD: Mutex<()> = Mutex::new(());

pub fn pairing_state_guard() -> MutexGuard<'static, ()> {
    PAIRING_STATE_GUARD
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub struct TestVault {
    pub state: VaultState,
    pub recovery_kit: String,
    path: PathBuf,
    directory: PathBuf,
}

impl TestVault {
    pub fn with_login(id: &str, url: &str) -> Self {
        let (opened, recovery_kit) =
            create_vault(TEST_PASSWORD, "Fictional vault").expect("created test vault");
        let directory = std::env::temp_dir().join(format!("sesame-command-{}", random_id()));
        let path = directory.join("vault.sesame");
        let mut session =
            UnlockedVault::from_opened(path.clone(), &opened).expect("unlocked vault");
        session.setup_complete = true;
        let mut payload = session.open_payload().expect("opened payload").clone();
        let mut entry = VaultEntry::default();
        entry.id = id.to_string();
        entry.title = "Northwind".to_string();
        entry.url = url.to_string();
        entry.username = "fictional-user".to_string();
        entry.password = "fictional-stored-secret".to_string();
        entry.updated_at = 41;
        entry.password_updated_at = 42;
        entry.revision = 7;
        payload.entries.push(entry);
        commit_payload_change(&mut session, payload).expect("seeded payload");
        let state = VaultState::default();
        *state.session.lock().expect("session lock") = Some(session);
        Self {
            state,
            recovery_kit,
            path,
            directory,
        }
    }

    pub fn seed(&self, change: impl FnOnce(&mut VaultPayload)) {
        let mut session = self.state.session.lock().expect("session lock");
        let session = session.as_mut().expect("session");
        let mut payload = session.open_payload().expect("opened payload").clone();
        change(&mut payload);
        commit_payload_change(session, payload).expect("seeded payload");
    }

    pub fn change_items(
        &self,
        ids: &[&str],
        change: BulkItemChange<'_>,
    ) -> VaultResult<VaultSnapshot> {
        let ids = ids.iter().map(|id| id.to_string()).collect();
        change_items_in_state(&self.state, ids, change, &|| true)
    }

    pub fn change_folder(&self, change: FolderChange<'_>) -> VaultResult<VaultSnapshot> {
        change_folder_in_state(&self.state, change, &|| true)
    }

    pub fn move_to_trash(&self, id: &str) -> VaultResult<VaultSnapshot> {
        self.change_items(&[id], BulkItemChange::Trash)
    }

    pub fn path(&self) -> &std::path::Path {
        &self.path
    }

    pub fn reopen(&self) {
        let bytes = std::fs::read(&self.path).expect("vault bytes");
        let file: VaultFile = serde_json::from_slice(&bytes).expect("vault file");
        let opened = open_vault_with_password(&file, TEST_PASSWORD).expect("opened vault");
        let mut session =
            UnlockedVault::from_opened(self.path.clone(), &opened).expect("unlocked vault");
        session.setup_complete = true;
        self.state.install_session(
            &mut self.state.session.lock().expect("session lock"),
            session,
        );
        self.state.advance_session_epoch();
    }

    pub fn reopen_after_holding(&self, hold: std::time::Duration) {
        let mut guard = self.state.session.lock().expect("session lock");
        let bytes = std::fs::read(&self.path).expect("vault bytes");
        let file: VaultFile = serde_json::from_slice(&bytes).expect("vault file");
        let opened = open_vault_with_password(&file, TEST_PASSWORD).expect("opened vault");
        let mut session =
            UnlockedVault::from_opened(self.path.clone(), &opened).expect("unlocked vault");
        session.setup_complete = true;
        std::thread::sleep(hold);
        self.state.install_session(&mut guard, session);
        self.state.advance_session_epoch();
    }

    pub fn stored_login(&self, id: &str) -> VaultEntry {
        let bytes = std::fs::read(&self.path).expect("vault bytes");
        let file: VaultFile = serde_json::from_slice(&bytes).expect("vault file");
        let opened = open_vault_with_password(&file, TEST_PASSWORD).expect("opened vault");
        opened
            .payload
            .entries
            .iter()
            .find(|entry| entry.id == id)
            .expect("stored login")
            .clone()
    }
}

impl Drop for TestVault {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.directory);
    }
}

pub fn login_input(id: Option<&str>, url: &str, password: &str) -> LoginInput {
    LoginInput {
        id: id.map(str::to_string),
        title: "Northwind".to_string(),
        url: url.to_string(),
        urls: Vec::new(),
        tags: Vec::new(),
        username: "fictional-user".to_string(),
        email: String::new(),
        password: password.to_string(),
        folder: String::new(),
        folder_id: None,
        totp: None,
        backup_codes: Vec::new(),
        keep_backup_codes: false,
        recovery_email: String::new(),
        recovery_phone: String::new(),
        recovery_not_applicable: false,
        notes: String::new(),
        match_rule: None,
        custom_fields: None,
        kept_secrets: None,
    }
}

pub fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("test runtime")
        .block_on(future)
}

pub fn granted_presence(vault: &TestVault) -> crate::release::ReleasePresence {
    let presence = crate::release::ReleasePresence::default();
    grant(vault, &presence);
    presence
}

pub fn grant(vault: &TestVault, presence: &crate::release::ReleasePresence) {
    let session = vault.state.session.lock().expect("session lock");
    presence
        .grant_with_password(
            session.as_ref().expect("session"),
            vault.state.session_epoch(),
            TEST_PASSWORD,
        )
        .expect("granted presence");
}

pub fn test_update_candidate(
    id: &str,
    saved_origin: &str,
) -> crate::application::browser_fill::BrowserFillCandidate {
    crate::application::browser_fill::BrowserFillCandidate {
        id: id.to_string(),
        title: "Northwind".to_string(),
        username: "fictional-user".to_string(),
        email: String::new(),
        saved_origin: saved_origin.to_string(),
        match_kind: "exact",
    }
}

#[cfg(test)]
pub fn seal_sync_keys(vault: &TestVault, store: &crate::application::sync::SyncStore) {
    use crate::sync::identity::{DeviceIdentity, IdentityFiles};

    let mut identity = DeviceIdentity::load(&store.identity_path()).expect("older test keys");
    let list = store
        .load_join_state()
        .expect("state")
        .filter(|state| state.require_join_complete().is_ok())
        .map(|state| state.list().expect("list"));
    if let Some(list) = &list {
        identity.pin_list(list);
    }
    let session = vault.state.session.lock().expect("session lock");
    store
        .save_identity_for(session.as_ref().expect("unlocked"), &identity)
        .expect("sealed test keys");
}
