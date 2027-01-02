//! What this device last agreed with the service: the compare-and-swap base and a payload digest for dirty detection.
//! None of it is secret, but it must be treated as untrusted on read: a corrupt file may only cause a conflict.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::devicelist::{DeviceList, DeviceListEntry};
use crate::header::Header;
use crate::DeviceProtector;
use sesame_core::VaultResult;

pub const STATE_FILE_NAME: &str = "sync-state.json";
pub const UPGRADE_FILE_NAME: &str = "sync-format-upgrade.json";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct StoredReceipt {
    pub signature: String,
    pub accepted_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PostedCheckpoint {
    pub device_list_index: u64,
    pub header_revision: u64,
    pub at: u64,
}

/// An upload this device built and signed and was about to send, recorded before the request
/// so a crash or a lost response can be told apart from an upload that never reached the service.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PendingUpload {
    pub header: Header,
    pub payload_digest: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PendingOutcome {
    Landed,
    NotLanded,
    Diverged,
}

/// The service names exactly the header this device signed as its head, so the upload landed.
pub fn pending_outcome(
    pending: &PendingUpload,
    base_revision: u64,
    server_revision: u64,
    server_head_digest: Option<&str>,
) -> PendingOutcome {
    if server_revision == pending.header.revision
        && server_head_digest == Some(pending.header.digest().as_str())
    {
        PendingOutcome::Landed
    } else if server_revision == base_revision {
        PendingOutcome::NotLanded
    } else {
        PendingOutcome::Diverged
    }
}

pub fn landed_state(
    base: &SyncState,
    pending: &PendingUpload,
    entries: Vec<DeviceListEntry>,
    receipt: StoredReceipt,
) -> SyncState {
    let mut next = base.clone();
    next.entries = entries;
    next.head = Some(pending.header.clone());
    next.payload_digest = pending.payload_digest.clone();
    next.receipt = Some(receipt);
    next.pending_upload = None;
    next
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SyncState {
    pub version: u8,
    pub vault_id: String,
    pub device_id: String,
    pub entries: Vec<DeviceListEntry>,
    pub head: Option<Header>,
    pub payload_digest: String,
    pub floor: u64,
    pub receipt: Option<StoredReceipt>,
    pub activated_epoch: u64,
    #[serde(default)]
    pub last_checkpoint: Option<PostedCheckpoint>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_join: Option<crate::pairing::ApproverIdentity>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_confirmation: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_upload: Option<PendingUpload>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub names: Option<String>,
}

impl std::fmt::Debug for SyncState {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SyncState")
            .field("version", &self.version)
            .field("vault_id", &self.vault_id)
            .field("device_id", &self.device_id)
            .field("entries", &self.entries)
            .field("head", &self.head)
            .field("payload_digest", &self.payload_digest)
            .field("floor", &self.floor)
            .field("receipt", &self.receipt)
            .field("activated_epoch", &self.activated_epoch)
            .field("last_checkpoint", &self.last_checkpoint)
            .field("pending_join", &self.pending_join)
            .field(
                "pending_confirmation",
                &self.pending_confirmation.as_ref().map(|_| "<withheld>"),
            )
            .field("pending_upload", &self.pending_upload)
            .field("names", &self.names.as_ref().map(|_| "<withheld>"))
            .finish()
    }
}

pub const STATE_VERSION: u8 = 3;

pub const CHECKPOINT_INTERVAL_SECS: u64 = 60 * 60;

pub fn checkpoint_due(
    last: Option<&PostedCheckpoint>,
    device_list_index: u64,
    header_revision: u64,
    now: u64,
) -> bool {
    match last {
        None => true,
        Some(last) => {
            last.device_list_index != device_list_index
                || last.header_revision != header_revision
                || now.saturating_sub(last.at) >= CHECKPOINT_INTERVAL_SECS
                || last.at > now
        }
    }
}

impl SyncState {
    pub fn new(vault_id: &str, device_id: &str) -> Self {
        Self {
            version: STATE_VERSION,
            vault_id: vault_id.to_string(),
            device_id: device_id.to_string(),
            entries: Vec::new(),
            head: None,
            payload_digest: String::new(),
            floor: 0,
            receipt: None,
            activated_epoch: 0,
            last_checkpoint: None,
            pending_join: None,
            pending_confirmation: None,
            pending_upload: None,
            names: None,
        }
    }

    /// Device names this device could open once. They are cosmetic, so a value that cannot be read is forgotten.
    pub fn remembered_names_with(
        &self,
        protector: &dyn DeviceProtector,
    ) -> std::collections::BTreeMap<String, String> {
        self.names
            .as_deref()
            .and_then(|encoded| URL_SAFE_NO_PAD.decode(encoded).ok())
            .and_then(|protected| protector.unprotect(&protected).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub fn remember_names_with(
        &mut self,
        names: &std::collections::BTreeMap<String, String>,
        protector: &dyn DeviceProtector,
    ) -> VaultResult<()> {
        if names.is_empty() {
            self.names = None;
            return Ok(());
        }
        let bytes = serde_json::to_vec(names)
            .map_err(|_| "Sesame could not record the Sync state.".to_string())?;
        self.names = Some(URL_SAFE_NO_PAD.encode(protector.protect(&bytes)?));
        Ok(())
    }

    pub fn holds_key_for(&self, list: &DeviceList) -> bool {
        self.is_at_epoch_of(list) && !list.key_maker_left()
    }

    pub fn is_at_epoch_of(&self, list: &DeviceList) -> bool {
        self.activated_epoch == list.epoch()
    }

    pub fn extend_entries(&mut self, entries: Vec<DeviceListEntry>) {
        if entries.len() > self.entries.len() && entries.starts_with(&self.entries) {
            self.entries = entries;
        }
    }

    pub fn advance_head(
        &mut self,
        header: &Header,
        payload_digest: &str,
        receipt: Option<StoredReceipt>,
    ) {
        if header.vault_id != self.vault_id
            || self
                .head
                .as_ref()
                .is_some_and(|head| header.revision <= head.revision)
        {
            return;
        }
        self.head = Some(header.clone());
        self.payload_digest = payload_digest.to_string();
        self.receipt = receipt;
    }

    pub fn settle_upload(&mut self, landed: &PendingUpload, receipt: StoredReceipt) {
        if self.pending_upload.as_ref() == Some(landed) {
            self.pending_upload = None;
        }
        if landed.header.device_id == self.device_id {
            self.advance_head(&landed.header, &landed.payload_digest, Some(receipt));
        }
    }

    pub fn list(&self) -> Result<DeviceList, crate::canonical::ProofError> {
        DeviceList::verify(&self.entries)
    }

    pub fn head_revision(&self) -> u64 {
        self.head.as_ref().map_or(0, |header| header.revision)
    }

    pub fn has_local_changes(&self, payload: &VaultPayload) -> VaultResult<bool> {
        Ok(!digest_describes(&self.payload_digest, payload)?)
    }

    pub fn upgraded_digest(&self, payload: &VaultPayload) -> VaultResult<Option<String>> {
        let current = change_digest(payload)?;
        if self.payload_digest == current || !matches_full_digest(&self.payload_digest, payload)? {
            return Ok(None);
        }
        Ok(Some(current))
    }

    pub fn digest_after_upgrade(&self, upgrade: &UpgradeDigests) -> Option<String> {
        (self.payload_digest != upgrade.after && upgrade.before.contains(&self.payload_digest))
            .then(|| upgrade.after.clone())
    }

    pub fn require_join_complete(&self) -> VaultResult<()> {
        if self.pending_join.is_some() {
            return Err(
                "Finish joining this vault before syncing. Open Sync and try Join again.".into(),
            );
        }
        Ok(())
    }
}

/// Domain-separated; never sent anywhere, only compares this device against its own earlier state.
pub fn payload_digest(payload: &[u8]) -> String {
    let mut digest = Sha256::new();
    digest.update(b"sesame-sync-payload-v1");
    digest.update(payload);
    URL_SAFE_NO_PAD.encode(digest.finalize())
}

pub fn change_digest(payload: &VaultPayload) -> VaultResult<String> {
    let mut normalized = payload.clone();
    normalized.clear_usage_bookkeeping();
    let serialized = serde_json::to_vec(&normalized);
    normalized.zeroize();
    let mut bytes =
        serialized.map_err(|_| "Sesame could not prepare the vault for sync.".to_string())?;
    let mut digest = Sha256::new();
    digest.update(b"sesame-sync-change-v1");
    digest.update(&bytes);
    bytes.zeroize();
    Ok(URL_SAFE_NO_PAD.encode(digest.finalize()))
}

pub fn digest_describes(stored: &str, payload: &VaultPayload) -> VaultResult<bool> {
    if stored == change_digest(payload)? {
        return Ok(true);
    }
    matches_full_digest(stored, payload)
}

pub fn upgrade_digests(before: &VaultPayload, after: &VaultPayload) -> VaultResult<UpgradeDigests> {
    Ok(UpgradeDigests {
        before: vec![full_digest(before)?, change_digest(before)?],
        after: change_digest(after)?,
    })
}

fn full_digest(payload: &VaultPayload) -> VaultResult<String> {
    let mut bytes = serde_json::to_vec(payload)
        .map_err(|_| "Sesame could not prepare the vault for sync.".to_string())?;
    let digest = payload_digest(&bytes);
    bytes.zeroize();
    Ok(digest)
}

fn matches_full_digest(stored: &str, payload: &VaultPayload) -> VaultResult<bool> {
    Ok(stored == full_digest(payload)?)
}

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use sesame_core::types::VaultPayload;
use sesame_core::UpgradeDigests;
use zeroize::Zeroize;

pub fn state_path(app_local_data_dir: &Path) -> PathBuf {
    app_local_data_dir.join(STATE_FILE_NAME)
}

/// DPAPI-protected tag authenticating the state file; edited or foreign files fail to verify.
fn tag_path(path: &Path) -> PathBuf {
    path.with_extension("json.tag")
}

fn next_path(path: &Path) -> PathBuf {
    path.with_extension("json.next")
}

const STATE_TAG_LABEL: &[u8] = b"sesame-sync-state-tag-v1";
const UNREADABLE: &str = "Sesame could not read a file it saved on this device.";
const UPGRADE_TAG_LABEL: &[u8] = b"sesame-sync-format-upgrade-tag-v1";

pub fn upgrade_path(app_local_data_dir: &Path) -> PathBuf {
    app_local_data_dir.join(UPGRADE_FILE_NAME)
}

pub fn write_upgrade_with(
    path: &Path,
    upgrade: &UpgradeDigests,
    protector: &dyn DeviceProtector,
) -> VaultResult<()> {
    let body = serde_json::to_vec(upgrade)
        .map_err(|_| "Sesame could not record the Sync state.".to_string())?;
    write_tagged_with(path, UPGRADE_TAG_LABEL, &body, protector)
}

pub fn read_upgrade_with(path: &Path, protector: &dyn DeviceProtector) -> Option<UpgradeDigests> {
    let body = read_tagged_with(path, UPGRADE_TAG_LABEL, protector)?;
    serde_json::from_slice(&body).ok()
}

fn tag_for(label: &[u8], body: &[u8]) -> Vec<u8> {
    let mut digest = Sha256::new();
    digest.update(label);
    digest.update((body.len() as u64).to_be_bytes());
    digest.update(body);
    digest.finalize().to_vec()
}

#[cfg(test)]
fn state_tag(body: &[u8]) -> Vec<u8> {
    tag_for(STATE_TAG_LABEL, body)
}

pub fn write_tagged_with(
    path: &Path,
    label: &[u8],
    body: &[u8],
    protector: &dyn DeviceProtector,
) -> VaultResult<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|_| "Sesame could not record the Sync state.".to_string())?;
    }
    keep_staged_body(path, label, protector)?;
    let protected = protector.protect(&tag_for(label, body))?;
    let next = next_path(path);
    sesame_core::storage::atomic_replace(&next, body)?;
    sesame_core::storage::atomic_replace(&tag_path(path), &protected)?;
    sesame_core::storage::atomic_replace(path, body)?;
    let _ = std::fs::remove_file(&next);
    Ok(())
}

fn keep_staged_body(path: &Path, label: &[u8], protector: &dyn DeviceProtector) -> VaultResult<()> {
    let next = next_path(path);
    let Ok(staged) = std::fs::read(&next) else {
        return Ok(());
    };
    let Some(expected) = std::fs::read(tag_path(path))
        .ok()
        .and_then(|protected| protector.unprotect(&protected).ok())
    else {
        return Ok(());
    };
    let current_matches = std::fs::read(path)
        .map(|body| matches_tag(label, &body, &expected))
        .unwrap_or(false);
    if current_matches || !matches_tag(label, &staged, &expected) {
        return Ok(());
    }
    sesame_core::storage::atomic_replace(path, &staged)
}

fn matches_tag(label: &[u8], body: &[u8], expected: &[u8]) -> bool {
    let actual = tag_for(label, body);
    actual.len() == expected.len()
        && actual
            .iter()
            .zip(expected.iter())
            .fold(0_u8, |differences, (left, right)| {
                differences | (left ^ right)
            })
            == 0
}

pub fn read_tagged_with(
    path: &Path,
    label: &[u8],
    protector: &dyn DeviceProtector,
) -> Option<Vec<u8>> {
    find_tagged_with(path, label, protector).ok().flatten()
}

pub fn find_tagged_with(
    path: &Path,
    label: &[u8],
    protector: &dyn DeviceProtector,
) -> VaultResult<Option<Vec<u8>>> {
    let never_saved = |path: &Path| {
        std::fs::symlink_metadata(path)
            .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound)
    };
    if never_saved(path) && never_saved(&tag_path(path)) {
        return Ok(None);
    }
    let protected = std::fs::read(tag_path(path)).map_err(|_| UNREADABLE)?;
    let expected = protector.unprotect(&protected)?;
    if let Ok(body) = std::fs::read(path) {
        if matches_tag(label, &body, &expected) {
            return Ok(Some(body));
        }
    }
    let next = next_path(path);
    let body = std::fs::read(&next).map_err(|_| UNREADABLE)?;
    if !matches_tag(label, &body, &expected) {
        return Err(UNREADABLE.into());
    }
    if sesame_core::storage::atomic_replace(path, &body).is_ok() {
        let _ = std::fs::remove_file(&next);
    }
    Ok(Some(body))
}

pub fn write_protected_with(
    path: &Path,
    base: &SyncState,
    protector: &dyn DeviceProtector,
) -> VaultResult<()> {
    let body = serde_json::to_vec(base)
        .map_err(|_| "Sesame could not record the Sync state.".to_string())?;
    write_tagged_with(path, STATE_TAG_LABEL, &body, protector)
}

pub fn read_protected_with(path: &Path, protector: &dyn DeviceProtector) -> Option<SyncState> {
    let body = read_tagged_with(path, STATE_TAG_LABEL, protector)?;
    let state: SyncState = serde_json::from_slice(&body).ok()?;
    if state.version != STATE_VERSION || state.vault_id.is_empty() || state.device_id.is_empty() {
        return None;
    }
    state.list().ok()?;
    Some(state)
}

pub fn tagged_files_exist(path: &Path) -> bool {
    path.exists() || tag_path(path).exists() || next_path(path).exists()
}

pub fn forget_protected(path: &Path) -> VaultResult<()> {
    forget(path)?;
    forget(&next_path(path))?;
    forget(&tag_path(path))
}

pub fn forget(path: &Path) -> VaultResult<()> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err("Sesame could not remove the Sync state.".to_string()),
    }
}

/// The decision an upload makes from its own recorded base, never the server head.
#[derive(Debug, PartialEq, Eq)]
pub enum UploadDecision {
    Offer { revision: u64 },
    Conflict { server_revision: u64 },
}

pub fn decide_upload(base_revision: u64, server_revision: u64) -> UploadDecision {
    if server_revision != base_revision {
        return UploadDecision::Conflict { server_revision };
    }
    match base_revision.checked_add(1) {
        Some(revision) => UploadDecision::Offer { revision },
        None => UploadDecision::Conflict { server_revision },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TestProtector;

    fn write_protected(path: &Path, base: &SyncState) -> VaultResult<()> {
        write_protected_with(path, base, &TestProtector)
    }

    fn read_protected(path: &Path) -> Option<SyncState> {
        read_protected_with(path, &TestProtector)
    }

    fn protect(bytes: &[u8]) -> VaultResult<Vec<u8>> {
        TestProtector.protect(bytes)
    }

    fn dir_for(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("sesame-sync-state-{name}-{}", std::process::id()))
    }

    fn path_for(dir: &Path) -> PathBuf {
        dir.join(STATE_FILE_NAME)
    }

    fn sample_base(revision: u64) -> SyncState {
        let mut state = SyncState::new("vault-1-0000000000000", "device-1-000000000000");
        state.payload_digest = payload_digest(b"payload-bytes");
        state.floor = revision;
        state
    }

    #[test]
    fn a_printed_state_withholds_the_pairing_confirmation_and_the_device_names() {
        let mut state = sample_base(3);
        state.pending_confirmation = Some("ZmljdGlvbmFsLWNvbmZpcm1hdGlvbi10YWc".to_string());
        state.names = Some("ZmljdGlvbmFsLXNlYWxlZC1uYW1lcw".to_string());
        let printed = format!("{state:?}");
        assert!(!printed.contains("ZmljdGlvbmFsLWNvbmZpcm1hdGlvbi10YWc"));
        assert!(!printed.contains("ZmljdGlvbmFsLXNlYWxlZC1uYW1lcw"));
        assert!(printed.contains("vault-1-0000000000000"));
        assert!(printed.contains("<withheld>"));
        assert!(format!("{:?}", sample_base(3)).contains("pending_confirmation: None"));
    }

    fn signed_header(revision: u64, signature: &str) -> Header {
        Header {
            version: 3,
            vault_id: "vault-1-0000000000000".to_string(),
            device_id: "device-1-000000000000".to_string(),
            revision,
            vault_epoch: 1,
            device_list_index: 1,
            device_list_digest: "list-digest".to_string(),
            previous_digest: "previous-digest".to_string(),
            ciphertext_digest: "ciphertext-digest".to_string(),
            ciphertext_length: 64,
            nonce: "nonce".to_string(),
            signature: signature.to_string(),
        }
    }

    fn pending(revision: u64) -> PendingUpload {
        PendingUpload {
            header: signed_header(revision, "signature-a"),
            payload_digest: payload_digest(b"uploaded-payload"),
        }
    }

    #[test]
    fn a_state_without_a_pending_upload_is_stored_exactly_as_before() {
        let value = serde_json::to_value(sample_base(3)).unwrap();
        assert!(value.get("pendingUpload").is_none());

        let mut with_pending = sample_base(3);
        with_pending.pending_upload = Some(pending(4));
        let round_trip: SyncState =
            serde_json::from_slice(&serde_json::to_vec(&with_pending).unwrap()).unwrap();
        assert_eq!(round_trip, with_pending);
    }

    #[test]
    fn an_upload_the_service_names_as_its_head_is_reported_as_landed() {
        let upload = pending(4);
        let digest = upload.header.digest();
        assert_eq!(
            pending_outcome(&upload, 3, 4, Some(&digest)),
            PendingOutcome::Landed
        );
    }

    #[test]
    fn an_upload_that_never_reached_the_service_is_reported_as_not_landed() {
        let upload = pending(4);
        assert_eq!(
            pending_outcome(&upload, 3, 3, None),
            PendingOutcome::NotLanded
        );
        assert_eq!(
            pending_outcome(&upload, 3, 3, Some("some-other-digest")),
            PendingOutcome::NotLanded
        );
    }

    #[test]
    fn another_device_at_the_same_revision_or_beyond_is_never_taken_for_our_upload() {
        let upload = pending(4);
        let theirs = signed_header(4, "signature-of-another-device").digest();
        assert_eq!(
            pending_outcome(&upload, 3, 4, Some(&theirs)),
            PendingOutcome::Diverged
        );
        assert_eq!(
            pending_outcome(&upload, 3, 6, Some(&upload.header.digest())),
            PendingOutcome::Diverged
        );
    }

    #[test]
    fn a_landed_upload_becomes_the_new_base_and_clears_the_pending_record() {
        let mut base = sample_base(3);
        base.pending_upload = Some(pending(4));
        let upload = pending(4);
        let receipt = StoredReceipt {
            signature: "receipt-signature".to_string(),
            accepted_at: 1_800_000_000,
        };

        let next = landed_state(&base, &upload, Vec::new(), receipt.clone());

        assert_eq!(next.head, Some(upload.header));
        assert_eq!(next.payload_digest, upload.payload_digest);
        assert_eq!(next.receipt, Some(receipt));
        assert_eq!(next.pending_upload, None);
        assert_eq!(next.vault_id, base.vault_id);
        assert_eq!(next.device_id, base.device_id);
    }

    #[test]
    fn a_save_interrupted_after_the_tag_still_reads_the_new_state() {
        let dir = dir_for("interrupted-after-tag");
        std::fs::create_dir_all(&dir).unwrap();
        let path = path_for(&dir);
        write_protected(&path, &sample_base(3)).unwrap();

        let next = sample_base(4);
        let body = serde_json::to_vec(&next).unwrap();
        sesame_core::storage::atomic_replace(&next_path(&path), &body).unwrap();
        sesame_core::storage::atomic_replace(
            &tag_path(&path),
            &protect(&tag_for(STATE_TAG_LABEL, &body)).unwrap(),
        )
        .unwrap();

        assert_eq!(read_protected(&path), Some(next.clone()));
        assert_eq!(read_protected(&path), Some(next));
        assert!(!next_path(&path).exists());
        std::fs::remove_dir_all(&dir).ok();
    }

    struct StopsBeforeSaving;

    impl DeviceProtector for StopsBeforeSaving {
        fn ensure_available(&self) -> VaultResult<()> {
            Ok(())
        }

        fn protect(&self, _plaintext: &[u8]) -> VaultResult<Vec<u8>> {
            Err("stopped".to_string())
        }

        fn unprotect(&self, protected: &[u8]) -> VaultResult<Vec<u8>> {
            Ok(protected.to_vec())
        }
    }

    #[test]
    fn a_second_interrupted_save_cannot_lose_a_state_that_only_the_next_file_held() {
        let dir = dir_for("two-interrupted-saves");
        std::fs::create_dir_all(&dir).unwrap();
        let path = path_for(&dir);
        write_protected(&path, &sample_base(3)).unwrap();

        let staged = sample_base(4);
        let staged_body = serde_json::to_vec(&staged).unwrap();
        sesame_core::storage::atomic_replace(&next_path(&path), &staged_body).unwrap();
        sesame_core::storage::atomic_replace(
            &tag_path(&path),
            &protect(&tag_for(STATE_TAG_LABEL, &staged_body)).unwrap(),
        )
        .unwrap();

        let later = serde_json::to_vec(&sample_base(5)).unwrap();
        assert!(write_tagged_with(&path, STATE_TAG_LABEL, &later, &StopsBeforeSaving).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), staged_body);
        sesame_core::storage::atomic_replace(&next_path(&path), &later).unwrap();

        assert_eq!(read_protected(&path), Some(staged));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_save_interrupted_before_the_tag_keeps_the_old_state_and_ignores_the_leftover() {
        let dir = dir_for("interrupted-before-tag");
        std::fs::create_dir_all(&dir).unwrap();
        let path = path_for(&dir);
        let old = sample_base(3);
        write_protected(&path, &old).unwrap();

        let body = serde_json::to_vec(&sample_base(4)).unwrap();
        sesame_core::storage::atomic_replace(&next_path(&path), &body).unwrap();

        assert_eq!(read_protected(&path), Some(old));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_first_save_interrupted_before_the_tag_counts_as_never_saved() {
        let dir = dir_for("interrupted-first-save");
        std::fs::create_dir_all(&dir).unwrap();
        let path = path_for(&dir);
        std::fs::write(next_path(&path), b"first").unwrap();

        let found = find_tagged_with(&path, STATE_TAG_LABEL, &StopsBeforeSaving);
        assert_eq!(found, Ok(None));
        std::fs::write(&path, b"first").unwrap();
        let found = find_tagged_with(&path, STATE_TAG_LABEL, &StopsBeforeSaving);
        assert_eq!(found, Err(UNREADABLE.to_string()));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_leftover_next_file_that_does_not_match_the_tag_is_never_adopted() {
        let dir = dir_for("forged-next");
        std::fs::create_dir_all(&dir).unwrap();
        let path = path_for(&dir);
        write_protected(&path, &sample_base(3)).unwrap();
        std::fs::write(&path, b"damaged").unwrap();
        let forged = serde_json::to_vec(&sample_base(9)).unwrap();
        std::fs::write(next_path(&path), forged).unwrap();

        assert_eq!(read_protected(&path), None);
        let found = find_tagged_with(&path, STATE_TAG_LABEL, &TestProtector);
        assert_eq!(found, Err(UNREADABLE.to_string()));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_completed_save_leaves_no_next_file_and_forgetting_removes_it() {
        let dir = dir_for("no-leftover");
        std::fs::create_dir_all(&dir).unwrap();
        let path = path_for(&dir);
        write_protected(&path, &sample_base(3)).unwrap();
        assert!(!next_path(&path).exists());

        std::fs::write(next_path(&path), b"leftover").unwrap();
        forget_protected(&path).unwrap();
        assert!(!next_path(&path).exists());
        assert!(!path.exists());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn protected_state_round_trips_and_refuses_edits() {
        let dir = dir_for("roundtrip");
        std::fs::create_dir_all(&dir).unwrap();
        let path = path_for(&dir);
        let base = sample_base(3);
        write_protected(&path, &base).unwrap();
        assert_eq!(read_protected(&path), Some(base.clone()));

        let body = std::fs::read(&path).unwrap();
        let mut edited = body.clone();
        edited[0] ^= 0xff;
        std::fs::write(&path, &edited).unwrap();
        assert_eq!(read_protected(&path), None);

        std::fs::write(&path, &body).unwrap();
        std::fs::write(tag_path(&path), b"not-a-real-tag").unwrap();
        assert_eq!(read_protected(&path), None);

        std::fs::write(tag_path(&path), protect(&state_tag(&body)).unwrap()).unwrap();
        assert_eq!(read_protected(&path), Some(base));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn authenticated_garbage_reads_as_absent() {
        let dir = dir_for("garbage");
        std::fs::create_dir_all(&dir).unwrap();
        let path = path_for(&dir);
        write_protected(&path, &sample_base(1)).unwrap();
        let garbage = b"{broken";
        std::fs::write(&path, garbage).unwrap();
        std::fs::write(tag_path(&path), protect(&state_tag(garbage)).unwrap()).unwrap();
        assert_eq!(read_protected(&path), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn forget_is_idempotent_and_missing_state_reads_as_absent() {
        let dir = dir_for("forget");
        std::fs::create_dir_all(&dir).unwrap();
        let path = path_for(&dir);
        assert_eq!(read_protected(&path), None);
        write_protected(&path, &sample_base(1)).unwrap();
        forget_protected(&path).unwrap();
        assert_eq!(read_protected(&path), None);
        assert!(!path.exists());
        forget_protected(&path).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn writes_replace_the_recorded_base() {
        let dir = dir_for("replace");
        std::fs::create_dir_all(&dir).unwrap();
        let path = path_for(&dir);
        write_protected(&path, &sample_base(1)).unwrap();
        write_protected(&path, &sample_base(2)).unwrap();
        assert_eq!(read_protected(&path).map(|base| base.floor), Some(2));
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn used_vault() -> VaultPayload {
        let mut entry = sesame_core::types::VaultEntry::default();
        entry.id = "fictional-login".into();
        entry.title = "Northwind".into();
        entry.password = "fictional-stored-secret".into();
        entry.updated_at = 41;
        entry.revision = 7;
        let mut payload = VaultPayload::default();
        payload.vault_name = "Fictional vault".into();
        payload.entries = vec![entry];
        payload.revision = 3;
        payload
    }

    fn state_with(digest: String) -> SyncState {
        let mut state = SyncState::new("vault-1-0000000000000", "device-1-000000000000");
        state.payload_digest = digest;
        state
    }

    #[test]
    fn recording_use_does_not_read_as_a_local_change() {
        let before = used_vault();
        let state = state_with(change_digest(&before).unwrap());
        let mut used = before.clone();
        used.entries[0].last_used_at = Some(1_800_000_000);
        used.entries[0].updated_at = 1_800_000_000;
        used.entries[0].revision = 8;
        used.revision = 4;

        assert_eq!(
            change_digest(&used).unwrap(),
            change_digest(&before).unwrap()
        );
        assert!(!state.has_local_changes(&used).unwrap());
    }

    #[test]
    fn every_real_edit_still_reads_as_a_local_change() {
        let before = used_vault();
        let state = state_with(change_digest(&before).unwrap());
        let edits: [fn(&mut VaultPayload); 5] = [
            |vault| vault.entries[0].password = "fictional-new-secret".into(),
            |vault| vault.entries[0].title = "Northwind renamed".into(),
            |vault| vault.entries[0].favourite = true,
            |vault| vault.vault_name = "Fictional vault renamed".into(),
            |vault| {
                vault.entries.pop();
            },
        ];
        for edit in edits {
            let mut edited = before.clone();
            edit(&mut edited);
            assert!(state.has_local_changes(&edited).unwrap());
        }
    }

    #[test]
    fn a_digest_written_by_an_earlier_version_is_still_honoured_and_upgraded() {
        let vault = used_vault();
        let legacy = state_with(payload_digest(&serde_json::to_vec(&vault).unwrap()));
        assert!(!legacy.has_local_changes(&vault).unwrap());
        assert_eq!(
            legacy.upgraded_digest(&vault).unwrap(),
            Some(change_digest(&vault).unwrap())
        );

        let mut edited = vault.clone();
        edited.vault_name = "Fictional vault edited before the update".into();
        assert!(legacy.has_local_changes(&edited).unwrap());
        assert_eq!(legacy.upgraded_digest(&edited).unwrap(), None);

        let current = state_with(change_digest(&vault).unwrap());
        assert_eq!(current.upgraded_digest(&vault).unwrap(), None);
    }

    #[test]
    fn an_empty_or_foreign_digest_always_reads_as_changed() {
        let vault = used_vault();
        assert!(state_with(String::new()).has_local_changes(&vault).unwrap());
        assert!(state_with("not-a-digest".into())
            .has_local_changes(&vault)
            .unwrap());
        assert!(state_with(payload_digest(b"other bytes"))
            .has_local_changes(&vault)
            .unwrap());
    }

    #[test]
    fn upload_decisions_compare_against_the_recorded_base() {
        assert_eq!(decide_upload(0, 0), UploadDecision::Offer { revision: 1 });
        assert_eq!(decide_upload(3, 3), UploadDecision::Offer { revision: 4 });
        assert_eq!(
            decide_upload(3, 4),
            UploadDecision::Conflict { server_revision: 4 }
        );
        assert_eq!(
            decide_upload(3, 2),
            UploadDecision::Conflict { server_revision: 2 }
        );
    }
}
