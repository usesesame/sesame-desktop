use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Instant;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use serde::Serialize;

use crate::sync::canonical::{ProofError, ProofKind};
use crate::sync::client::{StateView, SyncClient, SyncError};
use crate::sync::devicelist::DeviceList;
use crate::sync::engine::{
    check_peer_checkpoints, create_entry, key_entry, oldest_revision_to_compare, open_label,
    seal_label, verify_server_view, PeerView, ServedCheckpoint, ServerView, VerifiedUpdate,
};
use crate::sync::header::{verify_header_chain, Header};
use crate::sync::identity::DeviceIdentity;
use crate::sync::key_change::PreparedKeyChange;
use crate::sync::state::{StateNames, SyncState};
use crate::vault::crypto::{default_kdf_params, derive_key, encrypt_bytes};
use crate::vault::key_proof::SecretProof;
use crate::vault::util::generate_recovery_kit;
use crate::vault::{UnlockedVault, VaultResult, VaultState, RECOVERY_WRAP_AAD};

pub const KEY_CHANGE_PENDING: &str =
    "This device has not finished changing the vault key. Open Sync and finish it before syncing.";

pub use crate::sync::failure::{
    present, too_large_message, SyncFailure, BUSY_PREFIX, NOT_ACTIVATED, TOO_LARGE_PREFIX,
};
pub use sesame_sync::wire::STORAGE_FULL;

pub struct SyncStore {
    data_dir: PathBuf,
}

impl SyncStore {
    pub fn new(data_dir: PathBuf) -> Self {
        Self { data_dir }
    }

    pub fn state_path(&self) -> PathBuf {
        crate::sync::state::state_path(&self.data_dir)
    }

    pub fn identity_path(&self) -> PathBuf {
        crate::sync::identity::identity_path(&self.data_dir)
    }

    pub fn journal_path(&self) -> PathBuf {
        crate::sync::rekey_journal::journal_path(&self.data_dir)
    }

    pub fn backup_dir(&self) -> PathBuf {
        crate::sync::conflict_backup::backup_dir(&self.data_dir)
    }

    pub fn floor_confirmed_at(&self) -> Option<u64> {
        crate::sync::floor::confirmed_at(&crate::sync::floor::floor_path(&self.data_dir))
    }

    pub fn load_join_state(&self) -> VaultResult<Option<SyncState>> {
        Ok(crate::sync::state::read_protected(&self.state_path()))
    }

    pub fn load_state(&self) -> VaultResult<Option<SyncState>> {
        let state = self.load_join_state()?;
        if let Some(state) = &state {
            state.require_join_complete()?;
        }
        Ok(state)
    }

    pub fn save_state(&self, state: &SyncState) -> VaultResult<()> {
        let _writing = state_writes();
        self.write_state(state)
    }

    pub fn save_state_over(&self, read: &SyncState, next: &SyncState) -> VaultResult<()> {
        let _writing = state_writes();
        if self.load_state()?.as_ref() != Some(read) {
            return Ok(());
        }
        self.write_state(next)
    }

    pub fn change_state(
        &self,
        change: impl FnOnce(&mut SyncState) -> VaultResult<()>,
    ) -> VaultResult<SyncState> {
        let _writing = state_writes();
        let read = self.load_state()?.ok_or(SYNC_IS_OFF)?;
        let mut next = read.clone();
        change(&mut next)?;
        if next != read {
            self.write_state(&next)?;
        }
        Ok(next)
    }

    fn write_state(&self, state: &SyncState) -> VaultResult<()> {
        crate::sync::state::write_protected(&self.state_path(), state)
    }

    pub fn upgrade_path(&self) -> PathBuf {
        crate::sync::state::upgrade_path(&self.data_dir)
    }

    pub fn save_upgrade(&self, upgrade: &sesame_core::UpgradeDigests) -> VaultResult<()> {
        crate::sync::state::write_upgrade(&self.upgrade_path(), upgrade)
    }

    pub fn load_upgrade(&self) -> Option<sesame_core::UpgradeDigests> {
        crate::sync::state::read_upgrade(&self.upgrade_path())
    }

    pub fn forget_upgrade(&self) -> VaultResult<()> {
        crate::sync::state::forget_protected(&self.upgrade_path())
    }

    pub fn forget_state(&self) -> VaultResult<()> {
        let _writing = state_writes();
        crate::sync::state::forget_protected(&self.state_path())
    }

    pub fn state_files_exist(&self) -> bool {
        crate::sync::state::tagged_files_exist(&self.state_path())
    }

    pub fn identity_present(&self) -> bool {
        self.identity_path().exists()
    }

    pub fn this_identity(&self, state: &VaultState) -> VaultResult<DeviceIdentity> {
        let session = state
            .session
            .lock()
            .map_err(|_| "Sesame could not read the unlocked vault.".to_string())?;
        self.this_identity_for(session.as_ref().ok_or(UNLOCK_FOR_SYNC)?)
    }

    pub fn this_identity_for(&self, vault: &UnlockedVault) -> VaultResult<DeviceIdentity> {
        let path = self.identity_path();
        if !path.exists() {
            return Err("Set up Sesame Sync on this device first.".to_string());
        }
        let identity =
            vault.expose_vault_key(|key| crate::sync::identity::load_sealed(&path, key))?;
        self.require_pinned_list_for(vault, &identity)?;
        Ok(identity)
    }

    pub fn require_pinned_list(&self, state: &VaultState) -> VaultResult<()> {
        if !self.identity_present() {
            return Ok(());
        }
        let session = state
            .session
            .lock()
            .map_err(|_| "Sesame could not read the unlocked vault.".to_string())?;
        match session.as_ref() {
            Some(vault) => self.this_identity_for(vault).map(|_| ()),
            None => Ok(()),
        }
    }

    fn require_pinned_list_for(
        &self,
        vault: &UnlockedVault,
        identity: &DeviceIdentity,
    ) -> VaultResult<()> {
        let joined = self
            .load_join_state()?
            .filter(|state| state.require_join_complete().is_ok());
        let Some(state) = joined else {
            return Ok(());
        };
        let list = state
            .list()
            .map_err(|_| crate::sync::identity::LIST_NOT_PINNED.to_string())?;
        identity.require_pinned(&list)?;
        if identity
            .pinned_list()
            .is_some_and(|pinned| pinned.index < list.head())
        {
            let _ = self.pin_device_list_for(vault, &list);
        }
        Ok(())
    }

    pub fn pin_device_list_for(
        &self,
        vault: &UnlockedVault,
        list: &crate::sync::devicelist::DeviceList,
    ) -> VaultResult<()> {
        let path = self.identity_path();
        vault
            .expose_vault_key(|key| crate::sync::identity::pin_list(&path, key, list))
            .map(|_| ())
    }

    pub fn save_identity_for(
        &self,
        vault: &UnlockedVault,
        identity: &DeviceIdentity,
    ) -> VaultResult<()> {
        let path = self.identity_path();
        vault.expose_vault_key(|key| crate::sync::identity::save_sealed(identity, &path, key))
    }

    pub fn save_journal_for(
        &self,
        vault: &UnlockedVault,
        journal: &crate::sync::rekey_journal::Journal,
    ) -> VaultResult<()> {
        let path = self.journal_path();
        vault.expose_vault_key(|key| crate::sync::rekey_journal::save_sealed(journal, &path, key))
    }

    pub fn load_journal_for(
        &self,
        vault: &UnlockedVault,
    ) -> VaultResult<crate::sync::rekey_journal::Journal> {
        let path = self.journal_path();
        vault.expose_vault_key(|key| crate::sync::rekey_journal::load_sealed(&path, key))
    }

    pub fn seal_device_files_for(&self, vault: &UnlockedVault) -> VaultResult<()> {
        self.forget_the_journal_of_a_finished_join(vault);
        self.drop_spare_seal_for(vault)
    }

    fn forget_the_journal_of_a_finished_join(&self, vault: &UnlockedVault) {
        if !self.pending_key_change() {
            return;
        }
        let joined = self
            .load_join_state()
            .ok()
            .flatten()
            .is_some_and(|local| local.require_join_complete().is_ok());
        let join_journal = self
            .load_journal_for(vault)
            .is_ok_and(|journal| journal.purpose == crate::sync::rekey_journal::Purpose::Join);
        if joined && join_journal {
            let _ = crate::sync::rekey_journal::forget(&self.journal_path());
        }
    }

    pub fn older_keys(&self) -> bool {
        crate::sync::identity::older_format(&self.identity_path())
    }

    pub fn identity_to_reset_for(&self, vault: &UnlockedVault) -> VaultResult<DeviceIdentity> {
        let path = self.identity_path();
        vault.expose_vault_key(|key| crate::sync::identity::load_to_reset(&path, key))
    }

    fn drop_spare_seal_for(&self, vault: &UnlockedVault) -> VaultResult<()> {
        let identity = self.identity_path();
        vault.expose_vault_key(|key| crate::sync::identity::keep_only_seal_for(&identity, key))
    }

    pub fn pending_key_change(&self) -> bool {
        crate::sync::rekey_journal::is_pending(&self.journal_path())
    }

    pub fn require_no_pending_key_change(&self) -> VaultResult<()> {
        if self.pending_key_change() {
            return Err(KEY_CHANGE_PENDING.to_string());
        }
        Ok(())
    }

    pub fn fork_alarm_path(&self) -> PathBuf {
        crate::sync::fork_alarm::fork_alarm_path(&self.data_dir)
    }

    pub fn fork_alarm(&self) -> Option<String> {
        crate::sync::fork_alarm::stored(&self.fork_alarm_path())
    }

    pub fn require_no_fork_alarm(&self) -> Result<(), SyncFailure> {
        match self.fork_alarm() {
            Some(message) => Err(SyncFailure::Fork(message)),
            None => Ok(()),
        }
    }

    pub fn note_fork(&self, failure: &SyncFailure) {
        if let SyncFailure::Fork(message) = failure {
            let _ = crate::sync::fork_alarm::record(&self.fork_alarm_path(), message);
        }
    }

    pub fn forget_fork_alarm(&self) -> VaultResult<()> {
        crate::sync::fork_alarm::forget(&self.fork_alarm_path())
    }

    pub fn forget_everything(&self) -> VaultResult<()> {
        let _writing = state_writes();
        self.forget_fork_alarm()?;
        crate::sync::rekey_journal::forget(&self.journal_path())?;
        self.forget_upgrade()?;
        crate::sync::state::forget_protected(&self.state_path())?;
        crate::sync::identity::forget(&self.identity_path())
    }
}

static STATE_WRITES: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn state_writes() -> std::sync::MutexGuard<'static, ()> {
    STATE_WRITES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub const SYNC_IS_OFF: &str = "Sesame Sync is off on this device.";
pub const UNLOCK_FOR_SYNC: &str = "Unlock Sesame before using Sync.";
pub const UNLOCK_FOR_ACCOUNT_LINK: &str = "Unlock Sesame before changing the account connection.";
pub const HISTORY_NOT_KEPT: &str = "This device was away too long to catch up. Turn Sync off here, remove this device from another one, and join again with a code.";
pub const OLDER_KEY_HEAD: &str = "The newest synced version was saved with the old vault key. Sesame will catch up when a device with the new key syncs.";
pub const SEAL_OVERHEAD_BYTES: u64 = 16;

pub fn sync_size_of(vault: &UnlockedVault) -> Result<u64, String> {
    let payload = vault.open_payload()?;
    let padded = crate::vault::crypto::serialize_payload(&payload)?;
    Ok(u64::try_from(padded.len())
        .unwrap_or(u64::MAX)
        .saturating_add(SEAL_OVERHEAD_BYTES))
}

pub fn require_sync_size(vault_bytes: u64) -> Result<(), SyncFailure> {
    let limit = crate::sync::canonical::MAX_CIPHERTEXT_BYTES;
    if vault_bytes > limit {
        return Err(SyncFailure::too_large(vault_bytes, limit));
    }
    Ok(())
}

pub fn sync_size_in_state(state: &VaultState) -> Option<u64> {
    let session = state.session.lock().ok()?;
    sync_size_of(session.as_ref()?).ok()
}

pub fn present_proof(error: ProofError) -> String {
    match error.kind {
        ProofKind::Invalid => error.to_string(),
        ProofKind::HistoryNotKept => HISTORY_NOT_KEPT.to_string(),
        ProofKind::OlderKey => OLDER_KEY_HEAD.to_string(),
        ProofKind::DeviceList | ProofKind::History => format!("sync_fork:{error}"),
    }
}

pub struct Refreshed {
    pub server: StateView,
    pub update: VerifiedUpdate,
    pub confirmed_at: Option<u64>,
    pub peer_checks_skipped: bool,
    pub invalid_checkpoints: usize,
}

pub fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

pub fn require_activated(refreshed: &Refreshed, local: &SyncState) -> Result<(), SyncFailure> {
    if refreshed.server.device_state != "approved" {
        return Err(SyncFailure::not_approved());
    }
    if !local.holds_key_for(&refreshed.update.list) {
        return Err(SyncFailure::not_activated());
    }
    Ok(())
}

pub fn require_current_epoch(refreshed: &Refreshed, local: &SyncState) -> Result<(), SyncFailure> {
    if refreshed.server.device_state != "approved" {
        return Err(SyncFailure::not_approved());
    }
    let list = &refreshed.update.list;
    let replaces_a_departed_key =
        list.key_maker_left() && refreshed.server.activated_epoch == list.epoch();
    if !local.is_at_epoch_of(list) && !replaces_a_departed_key {
        return Err(SyncFailure::not_activated());
    }
    Ok(())
}

pub fn local_payload_bytes(vault: &UnlockedVault) -> Result<(Vec<u8>, usize), String> {
    let payload = vault.open_payload()?;
    let bytes = serde_json::to_vec(&*payload)
        .map_err(|_| "Sesame could not prepare the vault for sync.".to_string())?;
    Ok((bytes, payload.entries.len()))
}

pub fn vault_has_local_changes(local: &SyncState, vault: &UnlockedVault) -> Result<bool, String> {
    let payload = vault.open_payload()?;
    match digest_to_adopt(local, vault)? {
        Some(digest) => Ok(!crate::sync::state::digest_describes(&digest, &payload)?),
        None => local.has_local_changes(&payload),
    }
}

pub fn digest_to_adopt(local: &SyncState, vault: &UnlockedVault) -> VaultResult<Option<String>> {
    if let Some(digest) = vault
        .upgrade_digests()
        .and_then(|upgrade| local.digest_after_upgrade(upgrade))
    {
        return Ok(Some(digest));
    }
    let payload = vault.open_payload()?;
    local.upgraded_digest(&payload)
}

pub fn remember_format_upgrade(
    unlocked: &mut UnlockedVault,
    file: &crate::vault::VaultFile,
    opened: &sesame_core::api::OpenedVault,
) {
    if !opened.migrated {
        return;
    }
    let Ok(original) = sesame_core::loader::VaultLoader::authenticate(
        file,
        sesame_core::loader::Credential::VaultKey(&opened.key),
    ) else {
        return;
    };
    if let Ok(digests) = crate::sync::state::upgrade_digests(original.payload(), &opened.payload) {
        unlocked.remember_upgrade_digests(digests);
    }
}

pub fn record_format_upgrade(store: &SyncStore, vault: &mut UnlockedVault) {
    match vault.upgrade_digests() {
        Some(upgrade) => {
            if store.state_files_exist() {
                let _ = store.save_upgrade(upgrade);
            }
        }
        None => recall_format_upgrade(store, vault),
    }
}

pub fn recall_format_upgrade(store: &SyncStore, vault: &mut UnlockedVault) {
    if vault.upgrade_digests().is_some() {
        return;
    }
    if let Some(upgrade) = store.load_upgrade() {
        vault.remember_upgrade_digests(upgrade);
    }
}

pub fn settle_format_upgrade(
    store: &SyncStore,
    local: &SyncState,
    vault: &mut UnlockedVault,
) -> VaultResult<Option<SyncState>> {
    if vault.format_upgrade_pending() {
        return Ok(None);
    }
    let adopted = match digest_to_adopt(local, vault)? {
        Some(digest) => Some(store.change_state(|current| {
            if current.payload_digest == local.payload_digest {
                current.payload_digest = digest;
            }
            Ok(())
        })?),
        None => None,
    };
    vault.forget_upgrade_digests();
    let _ = store.forget_upgrade();
    Ok(adopted)
}

pub fn upgrade_legacy_digest(store: &SyncStore, vault: &mut UnlockedVault) -> VaultResult<bool> {
    let Some(local) = store.load_state()? else {
        return Ok(false);
    };
    Ok(settle_format_upgrade(store, &local, vault)?.is_some())
}

pub fn release_claim_after_failure<T>(
    state: &VaultState,
    store: &SyncStore,
    release: impl FnOnce() -> T,
) -> T {
    let mut session = state.session.lock();
    if let Ok(Some(unlocked)) = session.as_deref_mut() {
        recall_format_upgrade(store, unlocked);
        let _ = upgrade_legacy_digest(store, unlocked);
    }
    let released = release();
    drop(session);
    released
}

pub const WRONG_MASTER_PASSWORD: &str = "That master password is not correct.";

#[cfg(test)]
pub fn verify_master_password(vault: &UnlockedVault, master_password: &str) -> Result<(), String> {
    SecretProof::master_password(
        &crate::vault::key_proof::KeySettings::of(vault),
        master_password,
    )?
    .require(vault, WRONG_MASTER_PASSWORD)
}

pub fn master_password_proof(
    state: &VaultState,
    master_password: &str,
    locked: &str,
) -> Result<SecretProof, String> {
    let mut attempts = state.password_attempts.begin()?;
    let settings = crate::application::lifecycle::key_settings_in_state(state, locked)?;
    let proof = SecretProof::master_password(&settings, master_password)?;
    state.pause_for_test("syncPasswordDerived");
    let session = state
        .session
        .lock()
        .map_err(|_| "Sesame could not read the unlocked vault session.".to_string())?;
    let session = session.as_ref().ok_or(locked)?;
    if !proof.opens(session)? {
        attempts.failed();
        return Err(WRONG_MASTER_PASSWORD.into());
    }
    attempts.succeeded();
    Ok(proof)
}

pub fn confirm_master_password(vault: &UnlockedVault, proof: &SecretProof) -> Result<(), String> {
    proof.require(vault, WRONG_MASTER_PASSWORD)
}

pub fn prepare_recovery(
    key: &[u8; 32],
) -> Result<(String, crate::sync::key_change::PreparedRecovery), String> {
    let kit = generate_recovery_kit()?;
    let kdf = default_kdf_params();
    let wrapping_key = derive_key(&kit, &kdf)?;
    let wrap = encrypt_bytes(&wrapping_key, key, RECOVERY_WRAP_AAD)?;
    Ok((kit, crate::sync::key_change::PreparedRecovery { wrap, kdf }))
}

pub fn vault_id_of(vault: &UnlockedVault) -> Result<String, String> {
    let payload = vault.open_payload()?;
    payload.vault_id.clone().ok_or_else(|| {
        "This vault has no identity yet. Lock and unlock it once, then try again.".to_string()
    })
}

pub fn clean_label(label: &str) -> Result<String, String> {
    let label = label.trim().to_string();
    if label.is_empty() || label.chars().count() > crate::sync::engine::MAX_LABEL_CHARS {
        return Err("Give this device a name of 1 to 64 characters.".into());
    }
    Ok(label)
}

pub fn signed_revision(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncTransferResult {
    pub revision: i64,
    pub vault_epoch: i64,
    pub entry_count: usize,
}

pub fn transfer_result(revision: u64, epoch: u64, entries: usize) -> SyncTransferResult {
    SyncTransferResult {
        revision: signed_revision(revision),
        vault_epoch: signed_revision(epoch),
        entry_count: entries,
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncDeviceView {
    pub device_id: String,
    pub label: String,
    pub state: String,
    pub is_this_device: bool,
    pub added_index: u64,
    pub newer_key: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncStatusView {
    pub enrolled: bool,
    pub state: String,
    pub vault_epoch: u64,
    pub revision: u64,
    pub devices: Vec<SyncDeviceView>,
    pub needs_new_key: bool,
    pub alarm: Option<String>,
    pub refresh_error: Option<String>,
    pub confirmed_at: Option<u64>,
    pub peer_checks_skipped: bool,
    pub invalid_checkpoints: usize,
    pub floor_confirmed_at: Option<u64>,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SyncLocalStatusView {
    pub state: String,
    pub revision: u64,
    pub unsynced: bool,
}

pub fn peer_history_outcome(
    fetched: Option<Vec<Header>>,
    head: Option<&Header>,
) -> (Vec<Header>, bool) {
    let Some(plain) = fetched else {
        return (Vec::new(), true);
    };
    let reaches_head = match (plain.last(), head) {
        (Some(last), Some(head)) => last.digest() == head.digest(),
        _ => false,
    };
    if reaches_head {
        (plain, false)
    } else {
        (Vec::new(), true)
    }
}

pub fn headers_through_head(
    served: impl IntoIterator<Item = Header>,
    head: Option<&Header>,
) -> Vec<Header> {
    let head_revision = head.map_or(0, |head| head.revision);
    served
        .into_iter()
        .filter(|header| header.revision <= head_revision)
        .collect()
}

async fn history_for_peers(
    client: &SyncClient,
    update: &VerifiedUpdate,
    own_device_id: &str,
    checkpoints: &[ServedCheckpoint],
) -> Result<(Vec<Header>, bool), SyncFailure> {
    let Some(oldest) = oldest_revision_to_compare(
        &update.list,
        update.head.as_ref(),
        own_device_id,
        checkpoints,
    ) else {
        return Ok((Vec::new(), false));
    };
    let Ok(served) = client.headers(oldest.saturating_sub(1)).await else {
        return Ok(peer_history_outcome(None, update.head.as_ref()));
    };
    let plain = headers_through_head(
        served.into_iter().map(|item| item.header),
        update.head.as_ref(),
    );
    verify_header_chain(&update.list, None, &plain).map_err(SyncFailure::from_proof)?;
    Ok(peer_history_outcome(Some(plain), update.head.as_ref()))
}

pub async fn refresh(client: &SyncClient, state: &SyncState) -> Result<Refreshed, SyncFailure> {
    refresh_using(client, state, verify_server_view).await
}

pub async fn refresh_history(
    client: &SyncClient,
    state: &SyncState,
) -> Result<Refreshed, SyncFailure> {
    refresh_using(client, state, crate::sync::engine::verify_server_history).await
}

type ViewCheck =
    fn(&SyncState, &str, &ServerView<'_>) -> crate::sync::canonical::ProofResult<VerifiedUpdate>;

async fn refresh_using(
    client: &SyncClient,
    state: &SyncState,
    verify: ViewCheck,
) -> Result<Refreshed, SyncFailure> {
    let peer_checkpoints = client.checkpoints().await.ok();
    let mut peer_checks_skipped = peer_checkpoints.is_none();
    let server = client.state().await?;
    if server.vault_id != state.vault_id {
        return Err(SyncFailure::local(
            "This device is set up for a different synced vault.",
        ));
    }
    let known = u64::try_from(state.entries.len())
        .map_err(|_| "The stored device list is too long.".to_string())
        .map_err(SyncFailure::local)?;
    let entries_after = client.device_list(known).await?;
    let after = match &state.head {
        Some(head) => head.revision.saturating_sub(1),
        None => server.current_revision.saturating_sub(1),
    };
    let headers = if server.current_revision == 0 {
        Vec::new()
    } else {
        client.headers(after).await?
    };
    let update = verify(
        state,
        client.instance_key(),
        &ServerView {
            entries_after: &entries_after,
            headers: &headers,
            latest_revision: server.current_revision,
        },
    )
    .map_err(SyncFailure::from_proof)?;
    let peers = match peer_checkpoints {
        Some(checkpoints) if !checkpoints.is_empty() => {
            let (history, history_missing) =
                history_for_peers(client, &update, &state.device_id, &checkpoints).await?;
            peer_checks_skipped |= history_missing;
            check_peer_checkpoints(
                &update.list,
                update.head.as_ref(),
                &state.device_id,
                &PeerView {
                    checkpoints: &checkpoints,
                    history: &history,
                },
                unix_now(),
            )
            .map_err(SyncFailure::from_proof)?
        }
        _ => crate::sync::engine::PeerCheck::default(),
    };
    Ok(Refreshed {
        server,
        update,
        confirmed_at: peers.confirmed_at,
        peer_checks_skipped,
        invalid_checkpoints: peers.invalid_records,
    })
}

pub fn names_for(
    list: &DeviceList,
    remembered: &BTreeMap<String, String>,
    vault_id: &str,
    vault_key: Option<&[u8; 32]>,
) -> BTreeMap<String, String> {
    let usable = |name: &String| {
        !name.is_empty() && name.chars().count() <= crate::sync::engine::MAX_LABEL_CHARS
    };
    list.all_members()
        .into_iter()
        .filter_map(|member| {
            let opened = vault_key
                .and_then(|key| open_label(key, vault_id, &member.device_id, &member.sealed_label));
            opened
                .or_else(|| remembered.get(&member.device_id).cloned())
                .filter(usable)
                .map(|name| (member.device_id.clone(), name))
        })
        .collect()
}

pub fn views_from(
    list: &DeviceList,
    state: &SyncState,
    names: &BTreeMap<String, String>,
) -> Vec<SyncDeviceView> {
    let mut devices: Vec<SyncDeviceView> = list
        .all_members()
        .into_iter()
        .map(|member| {
            let label = names
                .get(&member.device_id)
                .cloned()
                .unwrap_or_else(|| "A device".to_string());
            SyncDeviceView {
                device_id: member.device_id.clone(),
                label,
                state: if member.removed_index == 0 {
                    "approved".to_string()
                } else {
                    "removed".to_string()
                },
                is_this_device: member.device_id == state.device_id,
                added_index: member.added_index,
                newer_key: is_newer_key(&member.package_key),
            }
        })
        .collect();
    devices.sort_by_key(|device| device.added_index);
    devices
}

pub fn is_newer_key(encoded: &str) -> bool {
    URL_SAFE_NO_PAD
        .decode(encoded)
        .is_ok_and(|bytes| bytes.len() == crate::sync::xwing::PUBLIC_KEY_BYTES)
}

fn remember_names(store: &SyncStore, names: &BTreeMap<String, String>) {
    let _ = store.change_state(|current| current.remember_names(names));
}

pub fn status(state: &str) -> SyncStatusView {
    SyncStatusView {
        enrolled: false,
        state: state.to_string(),
        vault_epoch: 0,
        revision: 0,
        devices: Vec::new(),
        needs_new_key: false,
        alarm: None,
        refresh_error: None,
        confirmed_at: None,
        peer_checks_skipped: false,
        invalid_checkpoints: 0,
        floor_confirmed_at: None,
    }
}

pub fn never_enrolled_status() -> SyncStatusView {
    status("not_enrolled")
}

pub fn sync_status_needs_service(local_present: bool, identity_present: bool) -> bool {
    !never_turned_on(local_present, identity_present)
}

pub async fn initial_status(
    client: &SyncClient,
    identity_present: bool,
) -> Result<SyncStatusView, String> {
    match client.state().await {
        Ok(server) => {
            let mut view = status(if identity_present {
                "pairing"
            } else {
                "not_enrolled"
            });
            view.vault_epoch = server.vault_epoch;
            Ok(view)
        }
        Err(SyncError::NotApproved) => Ok(status("not_enrolled")),
        Err(SyncError::NotFound) => Ok(status("no_vault")),
        Err(other) => Err(present(other)),
    }
}

pub fn never_turned_on(has_state: bool, has_identity: bool) -> bool {
    !has_state && !has_identity
}

pub fn local_status_for(
    state: Option<&SyncState>,
    has_identity: bool,
    unsynced: bool,
) -> SyncLocalStatusView {
    match state {
        Some(state) => SyncLocalStatusView {
            state: "approved".to_string(),
            revision: state.head_revision(),
            unsynced,
        },
        None if has_identity => SyncLocalStatusView {
            state: "pairing".to_string(),
            revision: 0,
            unsynced: false,
        },
        None => SyncLocalStatusView {
            state: "not_enrolled".to_string(),
            revision: 0,
            unsynced: false,
        },
    }
}

pub fn local_status_in_state(
    state: &VaultState,
    store: &SyncStore,
) -> VaultResult<SyncLocalStatusView> {
    let local = store.load_state()?;
    let identity_present = store.identity_present();
    let unsynced = match &local {
        Some(local) => {
            let session = state
                .session
                .lock()
                .map_err(|_| "Sesame could not read the unlocked vault.".to_string())?;
            session
                .as_ref()
                .is_some_and(|unlocked| vault_has_local_changes(local, unlocked).unwrap_or(true))
        }
        None => false,
    };
    Ok(local_status_for(local.as_ref(), identity_present, unsynced))
}

pub fn needs_new_key(
    device_state: &str,
    holds_current_key: bool,
    pending_key_change: bool,
) -> bool {
    device_state == "approved" && (!holds_current_key || pending_key_change)
}

pub fn device_is_removed(current_member: bool, server_state: &str) -> bool {
    !current_member || server_state != "approved"
}

pub async fn sync_status_in_state(
    vault: &VaultState,
    store: &SyncStore,
    local: Option<SyncState>,
    identity_present: bool,
    client: &SyncClient,
) -> Result<SyncStatusView, String> {
    if store.older_keys() {
        let mut view = status("older_keys");
        view.enrolled = true;
        return Ok(view);
    }
    if store.require_pinned_list(vault).is_err() {
        let mut view = status("mismatch");
        view.enrolled = true;
        return Ok(view);
    }
    let Some(local) = local else {
        return initial_status(client, identity_present).await;
    };
    let server = match client.state().await {
        Ok(server) => server,
        Err(SyncError::NotFound) => {
            let mut view = status("no_vault");
            view.enrolled = true;
            view.alarm = Some(
                "The service no longer has this vault. It was reset and your local vault is untouched."
                    .to_string(),
            );
            return Ok(view);
        }
        Err(other) => return Err(present(other)),
    };
    if local.pending_join.is_some() {
        let mut view = status("joining");
        view.vault_epoch = server.vault_epoch;
        return Ok(view);
    }
    let mut view = status("approved");
    view.enrolled = true;
    view.vault_epoch = server.vault_epoch;
    view.revision = server.current_revision;
    view.floor_confirmed_at = store.floor_confirmed_at();
    let (list, state) = match refresh_history(client, &local).await {
        Ok(refreshed) => {
            if refreshed.update.newest_is_under_an_older_key(&local) {
                view.refresh_error = Some(OLDER_KEY_HEAD.to_string());
            }
            view.confirmed_at = refreshed.confirmed_at;
            view.peer_checks_skipped = refreshed.peer_checks_skipped;
            view.invalid_checkpoints = refreshed.invalid_checkpoints;
            let mut next = local.clone();
            next.entries = refreshed.update.entries.clone();
            if next.entries != local.entries {
                store.save_state_over(&local, &next)?;
            }
            (refreshed.update.list, next)
        }
        Err(SyncFailure::Fork(message)) => {
            let list = local.list().map_err(present_proof)?;
            store.note_fork(&SyncFailure::Fork(message.clone()));
            view.alarm = Some(message);
            (list, local.clone())
        }
        Err(SyncFailure::Stopped {
            halt: crate::sync::coordinator::Halt::WaitingForNewKey,
            message,
        }) => {
            let list = local.list().map_err(present_proof)?;
            view.refresh_error = Some(message);
            (list, local.clone())
        }
        Err(other) => return Err(other.into()),
    };
    let remembered = state.remembered_names();
    let names = {
        let session = vault
            .session
            .lock()
            .map_err(|_| "Sesame could not read the unlocked vault.".to_string())?;
        match session.as_ref() {
            Some(unlocked) => unlocked.expose_vault_key(|key| {
                Ok(names_for(&list, &remembered, &state.vault_id, Some(key)))
            })?,
            None => names_for(&list, &remembered, &state.vault_id, None),
        }
    };
    if names != remembered && !names.is_empty() {
        remember_names(store, &names);
    }
    view.devices = views_from(&list, &state, &names);
    let this_device = list.member(&state.device_id);
    if device_is_removed(
        this_device.is_some_and(|member| member.removed_index == 0),
        &server.device_state,
    ) {
        view.state = "removed".to_string();
    }
    view.needs_new_key = needs_new_key(
        &server.device_state,
        state.holds_key_for(&list),
        store.pending_key_change(),
    );
    if view.alarm.is_none() {
        view.alarm = store.fork_alarm();
    }
    Ok(view)
}

pub const ACCOUNT_HAS_A_VAULT: &str =
    "This account already has a synced vault. Join it with a code from another device.";

pub async fn create_vault_in_state(
    state: &VaultState,
    store: &SyncStore,
    client: &SyncClient,
    label: &str,
) -> Result<SyncStatusView, String> {
    const LOCKED: &str = "Unlock Sesame before setting up Sync.";
    if store.load_state()?.is_some() {
        return Err("Sesame Sync is already set up on this device.".into());
    }
    {
        let session = state
            .session
            .lock()
            .map_err(|_| "Sesame could not read the unlocked vault.".to_string())?;
        let unlocked = session.as_ref().ok_or(LOCKED)?;
        require_sync_size(sync_size_of(unlocked)?)?;
    }
    match client.state().await {
        Err(SyncError::NotFound) => {}
        Ok(_) => return finish_interrupted_create(state, store, client).await,
        Err(other) => return Err(present(other)),
    }
    let path = store.identity_path();
    let (identity, vault_id, entry) = {
        let session = state
            .session
            .lock()
            .map_err(|_| "Sesame could not read the unlocked vault.".to_string())?;
        let unlocked = session.as_ref().ok_or(LOCKED)?;
        require_sync_size(sync_size_of(unlocked)?)?;
        let vault_id = vault_id_of(unlocked)?;
        let identity =
            unlocked.expose_vault_key(|key| crate::sync::identity::load_or_create(&path, key))?;
        let sealed = unlocked.expose_vault_key(|key| {
            seal_label(key, &vault_id, &identity.device_id, label).map_err(present_proof)
        })?;
        let entry = create_entry(&identity, &vault_id, &sealed);
        let list = DeviceList::verify(std::slice::from_ref(&entry)).map_err(present_proof)?;
        store.pin_device_list_for(unlocked, &list)?;
        (identity, vault_id, entry)
    };
    client
        .create_vault(&identity, &entry)
        .await
        .map_err(crate::sync::failure::present_for_create)?;
    save_created_vault(store, &vault_id, &identity.device_id, vec![entry])
}

fn save_created_vault(
    store: &SyncStore,
    vault_id: &str,
    device_id: &str,
    entries: Vec<crate::sync::devicelist::DeviceListEntry>,
) -> Result<SyncStatusView, String> {
    let mut state = SyncState::new(vault_id, device_id);
    state.entries = entries;
    state.activated_epoch = 1;
    store.save_state(&state)?;
    let mut view = status("approved");
    view.enrolled = true;
    view.vault_epoch = 1;
    Ok(view)
}

async fn finish_interrupted_create(
    state: &VaultState,
    store: &SyncStore,
    client: &SyncClient,
) -> Result<SyncStatusView, String> {
    if !store.identity_present() || store.older_keys() {
        return Err(ACCOUNT_HAS_A_VAULT.into());
    }
    let (identity, vault_id) = {
        let session = state
            .session
            .lock()
            .map_err(|_| "Sesame could not read the unlocked vault.".to_string())?;
        let unlocked = session
            .as_ref()
            .ok_or("Unlock Sesame before setting up Sync.")?;
        let Ok(identity) = store.this_identity_for(unlocked) else {
            return Err(ACCOUNT_HAS_A_VAULT.into());
        };
        (identity, vault_id_of(unlocked)?)
    };
    let entries = client.device_list(0).await.map_err(present)?;
    let created_here = entries.len() == 1
        && DeviceList::verify(&entries).is_ok_and(|list| {
            list.vault_id() == vault_id
                && identity.require_pinned(&list).is_ok()
                && identity
                    .pinned_list()
                    .is_some_and(|pinned| pinned.index == list.head())
                && list
                    .member(&identity.device_id)
                    .is_some_and(|member| member.removed_index == 0)
        });
    if !created_here {
        return Err(ACCOUNT_HAS_A_VAULT.into());
    }
    save_created_vault(store, &vault_id, &identity.device_id, entries)
}

pub fn require_unlocked(state: &VaultState, locked: &str) -> Result<(), String> {
    let session = state
        .session
        .lock()
        .map_err(|_| "Sesame could not read the unlocked vault.".to_string())?;
    if session.is_none() {
        return Err(locked.to_string());
    }
    Ok(())
}

pub fn require_master_password_in_state(
    state: &VaultState,
    master_password: &str,
    locked: &str,
) -> Result<(), String> {
    let proof = master_password_proof(state, master_password, locked)?;
    let session = state
        .session
        .lock()
        .map_err(|_| "Sesame could not read the unlocked vault.".to_string())?;
    confirm_master_password(session.as_ref().ok_or(locked)?, &proof)
}

pub const CHECK_AGAIN_LOCKED: &str = "Unlock Sesame before checking Sync again.";

pub fn clear_fork_alarm_in_state(
    state: &VaultState,
    store: &SyncStore,
    coordinator: &crate::sync::coordinator::Coordinator,
    master_password: &str,
) -> Result<(), String> {
    require_master_password_in_state(state, master_password, CHECK_AGAIN_LOCKED)?;
    coordinator.clear_fork_after(|| store.forget_fork_alarm())
}

pub fn forget_sync_in_state(
    state: &VaultState,
    store: &SyncStore,
    master_password: &str,
) -> Result<(), String> {
    require_master_password_in_state(
        state,
        master_password,
        "Unlock Sesame before turning Sync off.",
    )?;
    store.forget_everything()
}

pub async fn reset_vault_in_state<Connect, Connecting>(
    state: &VaultState,
    store: &SyncStore,
    master_password: &str,
    connect: Connect,
) -> Result<(), String>
where
    Connect: FnOnce() -> Connecting,
    Connecting: std::future::Future<Output = Result<SyncClient, String>>,
{
    require_master_password_in_state(
        state,
        master_password,
        "Unlock Sesame before resetting Sync.",
    )?;
    let identity = {
        let session = state
            .session
            .lock()
            .map_err(|_| "Sesame could not read the unlocked vault.".to_string())?;
        store.identity_to_reset_for(
            session
                .as_ref()
                .ok_or("Unlock Sesame before resetting Sync.")?,
        )?
    };
    let client = connect().await?;
    match client.state().await {
        Ok(server) => client
            .reset(&identity, server.vault_epoch)
            .await
            .map_err(present)?,
        Err(SyncError::NotFound) => {}
        Err(other) => return Err(present(other)),
    }
    store.forget_everything()
}

pub async fn upgrade_device_key_in_state(
    state: &VaultState,
    store: &SyncStore,
    client: &SyncClient,
) -> Result<(), String> {
    store.require_no_fork_alarm()?;
    store.require_no_pending_key_change()?;
    let identity = store.this_identity(state)?;
    let local = store
        .load_state()?
        .ok_or("Set up Sesame Sync on this device first.")?;
    let refreshed = refresh_history(client, &local)
        .await
        .inspect_err(|failure| store.note_fork(failure))?;
    require_current_epoch(&refreshed, &local)?;
    let list = &refreshed.update.list;
    let member = list
        .member(&identity.device_id)
        .filter(|member| member.removed_index == 0)
        .ok_or("This device is not part of the vault.")?;
    if is_newer_key(&member.package_key) {
        return Err("This device already has the newer key.".into());
    }
    let identity = identity.with_hybrid_key()?;
    {
        let session = state
            .session
            .lock()
            .map_err(|_| "Sesame could not read the unlocked vault.".to_string())?;
        store.save_identity_for(session.as_ref().ok_or(UNLOCK_FOR_SYNC)?, &identity)?;
    }
    let entry = key_entry(
        &identity,
        list,
        &URL_SAFE_NO_PAD.encode(identity.package_public_key()),
    )
    .map_err(present_proof)?;
    client
        .upgrade_device_key(&identity, &entry)
        .await
        .map_err(present)?;
    let mut entries = refreshed.update.entries;
    entries.push(entry);
    store.change_state(|current| {
        current.extend_entries(entries);
        Ok(())
    })?;
    Ok(())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncPreparedKit {
    pub recovery_kit: String,
}

pub fn prepare_key_change_in_state(
    state: &VaultState,
    store: &SyncStore,
    prepared: &PreparedKeyChange,
    master_password: &str,
) -> Result<SyncPreparedKit, String> {
    store.require_no_pending_key_change()?;
    store
        .load_state()?
        .ok_or("Set up Sesame Sync on this device first.")?;
    const LOCKED: &str = "Unlock Sesame before changing the vault key.";
    let proof = master_password_proof(state, master_password, LOCKED)?;
    {
        let session = state
            .session
            .lock()
            .map_err(|_| "Sesame could not read the unlocked vault.".to_string())?;
        let unlocked = session.as_ref().ok_or(LOCKED)?;
        confirm_master_password(unlocked, &proof)?;
    }
    let key = crate::vault::key_bytes::KeyBytes::random()?;
    let (kit, recovery) = prepare_recovery(&key)?;
    prepared.stage_with_kit(&key, recovery, &kit, Instant::now());
    Ok(SyncPreparedKit { recovery_kit: kit })
}

pub fn refuse_self_removal(device_id: &str, own_device_id: &str) -> Result<(), String> {
    if device_id == own_device_id {
        return Err("Turn Sesame Sync off on this device instead of removing it.".into());
    }
    Ok(())
}

pub fn disable_needs_leave(local_present: bool, force: bool) -> bool {
    local_present && !force
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncCoordinatorView {
    pub phase: String,
    pub halt: String,
    pub conflict_revision: i64,
    pub retry_after_seconds: u64,
    pub vault_bytes: u64,
    pub limit_bytes: u64,
    pub pending: bool,
    pub last_success_revision: i64,
    pub consecutive_failures: u32,
    pub downloads_applied: u32,
    pub trouble: String,
    pub reason: String,
}

pub fn coordinator_view(status: &crate::sync::coordinator::Status) -> SyncCoordinatorView {
    use crate::sync::coordinator::{Halt, Phase};

    let mut retry_after_seconds = 0;
    let mut sizes = (0, 0);
    let (phase, halt, conflict_revision) = match &status.phase {
        Phase::Idle => ("idle", "", 0),
        Phase::Working => ("working", "", 0),
        Phase::Retrying { .. } => ("retrying", "", 0),
        Phase::Waiting { retry_after_secs } => {
            retry_after_seconds = *retry_after_secs;
            ("busy", "", 0)
        }
        Phase::Halted(Halt::TooLarge {
            vault_bytes,
            limit_bytes,
        }) => {
            sizes = (*vault_bytes, *limit_bytes);
            ("halted", "too_large", 0)
        }
        Phase::Halted(Halt::LinkEnded) => ("halted", "link_ended", 0),
        Phase::GaveUp => ("gave_up", "", 0),
        Phase::Paused => ("paused", "locked", 0),
        Phase::Halted(Halt::Revoked) => ("halted", "revoked", 0),
        Phase::Halted(Halt::NotEntitled) => ("halted", "not_entitled", 0),
        Phase::Halted(Halt::PaymentDue) => ("halted", "payment_due", 0),
        Phase::Halted(Halt::Incompatible) => ("halted", "incompatible", 0),
        Phase::Halted(Halt::FloorDamaged) => ("halted", "floor_damaged", 0),
        Phase::Halted(Halt::Fork) => ("halted", "fork", 0),
        Phase::Halted(Halt::HistoryNotKept) => ("halted", "history_not_kept", 0),
        Phase::Halted(Halt::SetUpAgain) => ("halted", "set_up_again", 0),
        Phase::Halted(Halt::Locked) => ("halted", "locked", 0),
        Phase::Halted(Halt::Conflict { server_revision }) => {
            ("halted", "conflict", *server_revision)
        }
        Phase::Halted(Halt::NeedsNewKey) => ("halted", "needs_new_key", 0),
        Phase::Halted(Halt::WaitingForNewKey) => ("halted", "waiting_for_new_key", 0),
        Phase::Halted(Halt::SyncOff { .. }) => ("halted", "sync_off", 0),
        Phase::Halted(Halt::AccountSuspended { .. }) => ("halted", "account_suspended", 0),
        Phase::Halted(Halt::StorageFull) => ("halted", "storage_full", 0),
        Phase::Halted(Halt::ServerFull { .. }) => ("halted", "server_full", 0),
        Phase::Halted(Halt::NewerVault) => ("halted", "newer_vault", 0),
        Phase::Halted(Halt::ServerKeyChanged) => ("halted", "server_key_changed", 0),
        Phase::Halted(Halt::ServerOutdated { .. }) => ("halted", "server_outdated", 0),
        Phase::Halted(Halt::NotLinked) => ("halted", "not_linked", 0),
    };
    let trouble = match (&status.phase, status.trouble) {
        (Phase::Retrying { .. } | Phase::GaveUp, Some(trouble)) => Some(trouble),
        _ => None,
    };
    let reason = match (&status.phase, trouble) {
        (Phase::Halted(halt), _) => crate::sync::failure::halt_reason(halt).unwrap_or_default(),
        (_, Some(trouble)) => crate::sync::failure::trouble_reason(trouble),
        _ => String::new(),
    };
    SyncCoordinatorView {
        phase: phase.to_string(),
        halt: halt.to_string(),
        conflict_revision,
        retry_after_seconds,
        vault_bytes: sizes.0,
        limit_bytes: sizes.1,
        pending: status.pending,
        last_success_revision: status.last_success_revision.unwrap_or(0),
        consecutive_failures: status.consecutive_failures,
        downloads_applied: status.downloads_applied,
        trouble: trouble
            .map(crate::sync::failure::trouble_name)
            .unwrap_or_default()
            .to_string(),
        reason,
    }
}

pub fn require_no_service_connection(connected: bool) -> VaultResult<()> {
    if connected {
        return Err(
            "This desktop is already connected. Disconnect it before pairing with another server."
                .into(),
        );
    }
    Ok(())
}

pub fn connection_ended_state(
    connection: &crate::vault::ServiceConnectionFile,
    now: i64,
) -> &'static str {
    match connection.expires_at {
        Some(expires_at) if i64::try_from(expires_at).is_ok_and(|expires_at| expires_at <= now) => {
            "expired"
        }
        _ => "revoked",
    }
}
