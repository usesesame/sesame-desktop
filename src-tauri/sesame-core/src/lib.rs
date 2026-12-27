//! The platform-agnostic vault, crypto, migration, item, and Sync boundary.
//! [`CORE_API_VERSION`] is the compatibility contract: fields are only ever added, never removed or repurposed.

pub mod api;
pub mod backup;
pub mod card_expiry;
pub mod crypto;
pub mod custom_fields;
pub mod email_aliases;
pub mod ffi;
pub mod generator;
pub mod history;
pub mod imports;
pub mod key_bytes;
pub mod key_proof;
pub mod last_vault;
pub mod loader;
pub mod migration;
pub mod password_analysis;
pub mod password_attempts;
pub mod pending_change;
pub mod pending_import;
pub mod platform;
pub mod profile_lock;
pub mod record_store;
pub mod release_record;
pub mod secret_fields;
pub mod snapshot;
#[cfg(test)]
#[path = "../tests/support/stack_probe.rs"]
mod stack_probe;
pub mod storage;
#[cfg(feature = "low-cost-test-kdf")]
mod test_kdf;
pub mod throttle;
pub mod trash;
pub mod two_factor;
pub mod two_factor_sites;
pub mod types;
pub mod util;
pub mod vault_key;
pub mod windows_hello;

#[allow(unused_imports)]
pub use backup::*;
#[allow(unused_imports)]
pub use card_expiry::*;
#[allow(unused_imports)]
pub use crypto::*;
// `capabilities` stays in the desktop crate: it reaches out over HTTP, which a mobile build would not need.
#[allow(unused_imports)]
pub use email_aliases::*;
#[allow(unused_imports)]
pub use history::*;
#[allow(unused_imports)]
pub use imports::*;
#[allow(unused_imports)]
pub use migration::*;
#[allow(unused_imports)]
pub use password_analysis::*;
#[allow(unused_imports)]
pub use pending_import::*;
#[allow(unused_imports)]
pub use platform::*;
#[allow(unused_imports)]
pub use record_store::*;
#[allow(unused_imports)]
pub use secret_fields::*;
#[allow(unused_imports)]
pub use snapshot::*;
#[allow(unused_imports)]
pub use storage::*;
#[allow(unused_imports)]
pub use throttle::*;
#[allow(unused_imports)]
pub use trash::*;
#[allow(unused_imports)]
pub use two_factor::*;
#[allow(unused_imports)]
pub use two_factor_sites::*;
#[allow(unused_imports)]
pub use types::*;
#[allow(unused_imports)]
pub use util::*;
#[allow(unused_imports)]
pub use vault_key::*;

use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    Arc, Mutex, Weak,
};

pub const CORE_API_VERSION: u32 = 1;

/// The later format generations bind the cleartext format and setup state into the payload AEAD.
pub const VAULT_FORMAT_VERSION: u8 = 11;
pub const SETUP_STATE_FORMAT: u8 = 10;
pub const WRAP_AAD: &[u8] = b"sesame:wrapped-vault-key:v1";
pub const RECOVERY_WRAP_AAD: &[u8] = b"sesame:recovery-wrapped-vault-key:v1";
pub const PIN_WRAP_AAD: &[u8] = b"sesame:pin-wrapped-vault-key:v1";
pub const LEGACY_PAYLOAD_AAD: &[u8] = b"sesame:vault-payload:v1";
pub const FORMAT_9_PAYLOAD_AAD: &[u8] = b"sesame:vault-payload:format:9";
pub const FORMAT_10_PENDING_SETUP_PAYLOAD_AAD: &[u8] =
    b"sesame:vault-payload:format:10:setup:pending";
pub const FORMAT_10_PAYLOAD_AAD: &[u8] = b"sesame:vault-payload:format:10:setup:complete";
pub const PENDING_SETUP_PAYLOAD_AAD: &[u8] = b"sesame:vault-payload:format:11:setup:pending";
pub const PAYLOAD_AAD: &[u8] = b"sesame:vault-payload:format:11:setup:complete";
/// CNG key-name prefix; never a secret, names a device-local key.
pub const HELLO_KEY_NAME_PREFIX: &str = "sesame-vault-hello-";
pub const MAX_BACKUP_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_VAULT_FILE_BYTES: u64 = 64 * 1024 * 1024;
/// The plaintext encoding is always smaller than the encoded file, so rejecting it at
/// this bound can never refuse a save the file limit would have accepted.
pub const VAULT_SIZE_LIMIT_MESSAGE: &str = "This change would exceed the vault's 64 MiB storage limit. Remove unneeded attachments or records and try again. Your saved vault has not changed.";
pub const MIN_KDF_MEMORY_KIB: u32 = 65_536;
pub const MIN_KDF_ITERATIONS: u32 = 3;
pub const MAX_KDF_MEMORY_KIB: u32 = 262_144;
pub const MAX_KDF_ITERATIONS: u32 = 10;
pub const MAX_KDF_PARALLELISM: u32 = 16;
/// KiB multiplied by iterations; bounds the worst-case Argon2 cost an untrusted file can request.
pub const MAX_KDF_TOTAL_WORK: u64 = 1_048_576;
pub const SERVICE_CONNECTION_FORMAT_VERSION: u8 = 1;

pub type VaultResult<T> = Result<T, String>;

/// Every format generation must get its own label here, or header-downgrade ambiguity returns.
pub fn payload_aad_for_file(
    format_version: u8,
    setup_complete: bool,
) -> VaultResult<&'static [u8]> {
    match (format_version, setup_complete) {
        (2..=8, true) => Ok(LEGACY_PAYLOAD_AAD),
        (9, true) => Ok(FORMAT_9_PAYLOAD_AAD),
        (10, false) => Ok(FORMAT_10_PENDING_SETUP_PAYLOAD_AAD),
        (10, true) => Ok(FORMAT_10_PAYLOAD_AAD),
        (VAULT_FORMAT_VERSION, false) => Ok(PENDING_SETUP_PAYLOAD_AAD),
        (VAULT_FORMAT_VERSION, true) => Ok(PAYLOAD_AAD),
        _ => Err("This vault uses a format Sesame does not understand yet.".into()),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClosedVault {
    pub vault_id: String,
    pub revision: u64,
}

pub struct VaultState {
    pub session: Mutex<Option<UnlockedVault>>,
    pub unlock_gate: Mutex<()>,
    pub password_attempts: password_attempts::PasswordAttempts,
    /// Parsed import entries; never reach the interface, dropped on lock.
    pub pending_import: Mutex<Option<pending_import::PendingImport>>,
    pub pin_guard: Mutex<throttle::PinAttemptGuard>,
    pin_status_loaded: AtomicBool,
    pin_throttle_loaded: AtomicBool,
    pin_unlock_available: AtomicBool,
    hello_status_loaded: AtomicBool,
    hello_unlock_available: AtomicBool,
    auto_lock_minutes: AtomicU64,
    session_epoch: AtomicU64,
    lock_generation: AtomicU64,
    closed: Mutex<Option<ClosedVault>>,
    new_kits: Mutex<NewKitHolds>,
    pub last_local_backup: Mutex<Option<std::time::Instant>>,
    pub release_record: release_record::RecordState,
    #[cfg(any(test, feature = "test-util"))]
    pub test_pause: Mutex<Option<TestPause>>,
}

#[cfg(any(test, feature = "test-util"))]
pub type TestPause = std::sync::Arc<dyn Fn(&VaultState, &str) + Send + Sync>;

#[derive(Default)]
struct NewKitHolds {
    issued: u64,
    in_flight: std::collections::BTreeSet<u64>,
    shown: std::collections::BTreeSet<u64>,
}

impl Default for VaultState {
    fn default() -> Self {
        Self {
            session: Mutex::new(None),
            unlock_gate: Mutex::new(()),
            password_attempts: password_attempts::PasswordAttempts::default(),
            pending_import: Mutex::new(None),
            pin_guard: Mutex::new(throttle::PinAttemptGuard::default()),
            pin_status_loaded: AtomicBool::new(false),
            pin_throttle_loaded: AtomicBool::new(false),
            pin_unlock_available: AtomicBool::new(false),
            hello_status_loaded: AtomicBool::new(false),
            hello_unlock_available: AtomicBool::new(false),
            auto_lock_minutes: AtomicU64::new(5),
            session_epoch: AtomicU64::new(1),
            lock_generation: AtomicU64::new(0),
            closed: Mutex::new(None),
            new_kits: Mutex::new(NewKitHolds::default()),
            last_local_backup: Mutex::default(),
            release_record: release_record::RecordState::default(),
            #[cfg(any(test, feature = "test-util"))]
            test_pause: Mutex::new(None),
        }
    }
}

impl VaultState {
    /// Monotonic: an approval cannot survive a lock, restore, deletion, or re-unlock.
    pub fn session_epoch(&self) -> u64 {
        self.session_epoch.load(Ordering::Acquire)
    }

    pub fn advance_session_epoch(&self) -> u64 {
        self.session_epoch.fetch_add(1, Ordering::AcqRel) + 1
    }

    fn new_kits(&self) -> std::sync::MutexGuard<'_, NewKitHolds> {
        self.new_kits
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn begin_new_kit(&self) -> Option<u64> {
        let mut kits = self.new_kits();
        if !kits.in_flight.is_empty() {
            return None;
        }
        kits.issued += 1;
        let generation = kits.issued;
        kits.in_flight.insert(generation);
        Some(generation)
    }

    pub fn show_new_kit(&self, generation: u64) {
        let mut kits = self.new_kits();
        if kits.in_flight.remove(&generation) {
            kits.shown.insert(generation);
        }
    }

    pub fn withdraw_new_kit(&self, generation: u64) {
        self.new_kits().in_flight.remove(&generation);
    }

    pub fn confirm_new_kit(&self, generation: u64) {
        self.new_kits().shown.retain(|shown| *shown > generation);
    }

    pub fn forget_new_kits(&self) {
        let mut kits = self.new_kits();
        kits.in_flight.clear();
        kits.shown.clear();
    }

    pub fn new_kit_on_screen(&self) -> bool {
        let kits = self.new_kits();
        !kits.in_flight.is_empty() || !kits.shown.is_empty()
    }

    pub fn lock_generation(&self) -> u64 {
        self.lock_generation.load(Ordering::Acquire)
    }

    pub fn pause_for_test(&self, _point: &str) {
        #[cfg(any(test, feature = "test-util"))]
        {
            let pause = self
                .test_pause
                .lock()
                .ok()
                .and_then(|pause| pause.as_ref().map(std::sync::Arc::clone));
            if let Some(pause) = pause {
                pause(self, _point);
            }
        }
    }

    fn mark_locked(&self) {
        self.pause_for_test("lock");
        self.lock_generation.fetch_add(1, Ordering::AcqRel);
        self.advance_session_epoch();
    }

    pub fn install_session(&self, slot: &mut Option<UnlockedVault>, mut unlocked: UnlockedVault) {
        unlocked.opened_in_lock_generation = self.lock_generation();
        *slot = Some(unlocked);
    }

    pub fn lock_if_unlocked(&self) -> VaultResult<bool> {
        let session = self
            .session
            .lock()
            .map_err(|_| "Sesame could not lock the vault session.".to_string())?;
        if session.is_some() {
            return Ok(true);
        }
        self.mark_locked();
        Ok(false)
    }

    pub fn cached_pin_unlock(&self) -> Option<bool> {
        self.pin_status_loaded
            .load(Ordering::Acquire)
            .then(|| self.pin_unlock_available.load(Ordering::Acquire))
    }

    pub fn cache_pin_unlock(&self, available: bool) {
        self.pin_unlock_available
            .store(available, Ordering::Release);
        self.pin_status_loaded.store(true, Ordering::Release);
    }

    pub fn pin_throttle_loaded(&self) -> bool {
        self.pin_throttle_loaded.load(Ordering::Acquire)
    }

    pub fn mark_pin_throttle_loaded(&self) {
        self.pin_throttle_loaded.store(true, Ordering::Release);
    }

    pub fn cached_hello_unlock(&self) -> Option<bool> {
        self.hello_status_loaded
            .load(Ordering::Acquire)
            .then(|| self.hello_unlock_available.load(Ordering::Acquire))
    }

    pub fn cache_hello_unlock(&self, available: bool) {
        self.hello_unlock_available
            .store(available, Ordering::Release);
        self.hello_status_loaded.store(true, Ordering::Release);
    }

    pub fn discard_pending_import(&self) {
        if let Ok(mut pending) = self.pending_import.lock() {
            *pending = None;
        }
    }

    pub fn auto_lock_minutes(&self) -> u64 {
        self.auto_lock_minutes.load(Ordering::Acquire)
    }

    pub fn set_auto_lock_minutes(&self, minutes: u64) {
        self.auto_lock_minutes.store(minutes, Ordering::Release);
    }

    /// Held across file replacement, serializes against every other mutation command.
    pub fn begin_destructive_lifecycle_change(
        &self,
        confirm: impl FnOnce(Option<&UnlockedVault>) -> VaultResult<()>,
    ) -> VaultResult<std::sync::MutexGuard<'_, Option<UnlockedVault>>> {
        let mut session = self.begin_lifecycle_change()?;
        confirm(session.as_ref())?;
        self.wipe(&mut session);
        self.take_closed();
        Ok(session)
    }

    fn begin_lifecycle_change(
        &self,
    ) -> VaultResult<std::sync::MutexGuard<'_, Option<UnlockedVault>>> {
        self.session
            .lock()
            .map_err(|_| "Sesame could not close the current vault session.".to_string())
    }

    pub fn apply_lifecycle_replacement<T>(
        &self,
        replace: impl FnOnce(Option<&UnlockedVault>) -> VaultResult<T>,
    ) -> VaultResult<T> {
        let mut session = self.begin_lifecycle_change()?;
        let result = replace(session.as_ref());
        if result.is_ok() {
            self.wipe(&mut session);
            self.take_closed();
        }
        result
    }

    pub fn lock_for_lifecycle(&self) -> VaultResult<()> {
        let mut session = self
            .session
            .lock()
            .map_err(|_| "Sesame could not lock the vault session.".to_string())?;
        self.wipe(&mut session);
        Ok(())
    }

    pub fn lock_opened_until(&self, generation: u64) -> VaultResult<()> {
        let mut session = self
            .session
            .lock()
            .map_err(|_| "Sesame could not lock the vault session.".to_string())?;
        if session
            .as_ref()
            .is_some_and(|open| open.opened_in_lock_generation <= generation)
        {
            self.wipe(&mut session);
        }
        Ok(())
    }

    fn wipe(&self, session: &mut Option<UnlockedVault>) {
        let closed = session.as_ref().and_then(|open| {
            Some(ClosedVault {
                vault_id: open.vault_id()?.to_string(),
                revision: open.revision(),
            })
        });
        if closed.is_some() {
            *self.closed_note() = closed;
        }
        self.release_record.close(session.as_ref());
        *session = None;
        // Parsed import entries are secrets; they never outlive an unlocked vault.
        self.discard_pending_import();
        self.mark_locked();
    }

    fn closed_note(&self) -> std::sync::MutexGuard<'_, Option<ClosedVault>> {
        self.closed
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn has_closed(&self) -> bool {
        self.closed_note().is_some()
    }

    pub fn take_closed(&self) -> Option<ClosedVault> {
        self.closed_note().take()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpgradeDigests {
    pub before: Vec<String>,
    pub after: String,
}

struct BrowserWrite {
    epoch: u64,
    request_id: String,
    receipt: Weak<()>,
    committed: bool,
}

pub struct UnlockedVault {
    pub path: PathBuf,
    key: vault_key::VaultKey,
    pub kdf: KdfParams,
    pub key_wrap: CipherBlob,
    pub legacy_device_wrap: Option<String>,
    pub recovery_kdf: Option<KdfParams>,
    pub recovery_wrap: Option<CipherBlob>,
    pub pin_wrap: Option<PinWrap>,
    pub hello_wrap: Option<HelloWrap>,
    pub setup_complete: bool,
    format_upgrade_pending: bool,
    known_files: [storage::FileDigest; 2],
    upgrade_digests: Option<UpgradeDigests>,
    opened_in_lock_generation: u64,
    browser_writes: Vec<BrowserWrite>,
    records: record_store::VaultRecordStore,
}

impl UnlockedVault {
    pub fn from_opened(path: PathBuf, opened: &api::OpenedVault) -> VaultResult<Self> {
        Ok(Self {
            path,
            key: vault_key::VaultKey::new(&opened.key)?,
            kdf: opened.file.kdf.clone(),
            key_wrap: opened.file.key_wrap.clone(),
            legacy_device_wrap: opened.file.legacy_device_wrap.clone(),
            recovery_kdf: opened.file.recovery_kdf.clone(),
            recovery_wrap: opened.file.recovery_wrap.clone(),
            pin_wrap: opened.file.pin_wrap.clone(),
            hello_wrap: opened.file.hello_wrap.clone(),
            setup_complete: opened.file.setup_complete,
            format_upgrade_pending: opened.migration.source_format < VAULT_FORMAT_VERSION,
            known_files: [opened.read_as, storage::vault_file_digest(&opened.file)?],
            upgrade_digests: None,
            opened_in_lock_generation: 0,
            browser_writes: Vec::new(),
            records: record_store::VaultRecordStore::from_payload(&opened.payload)?,
        })
    }

    pub fn format_upgrade_pending(&self) -> bool {
        self.format_upgrade_pending
    }

    pub fn remember_upgrade_digests(&mut self, digests: UpgradeDigests) {
        self.upgrade_digests = Some(digests);
    }

    pub fn upgrade_digests(&self) -> Option<&UpgradeDigests> {
        self.upgrade_digests.as_ref()
    }

    pub fn forget_upgrade_digests(&mut self) {
        self.upgrade_digests = None;
    }

    pub fn begin_browser_write(&mut self, epoch: u64, request_id: &str) -> Option<Arc<()>> {
        self.browser_writes
            .retain(|write| write.receipt.strong_count() > 0);
        if self
            .browser_writes
            .iter()
            .any(|write| write.request_id == request_id)
        {
            return None;
        }
        let receipt = Arc::new(());
        self.browser_writes.push(BrowserWrite {
            epoch,
            request_id: request_id.to_owned(),
            receipt: Arc::downgrade(&receipt),
            committed: false,
        });
        Some(receipt)
    }

    pub fn record_browser_write(&mut self, state: &VaultState, request_id: &str) {
        let committed_epoch = state.advance_session_epoch();
        if let Some(write) = self.browser_writes.iter_mut().find(|write| {
            write.epoch.checked_add(1) == Some(committed_epoch) && write.request_id == request_id
        }) {
            write.committed = true;
        }
    }

    pub fn browser_write_committed(&self, epoch: u64, request_id: &str) -> bool {
        self.browser_writes.iter().any(|write| {
            write.epoch == epoch
                && write.request_id == request_id
                && write.committed
                && write.receipt.strong_count() > 0
        })
    }

    pub fn owns_browser_commit(&self, receipt: &Arc<()>) -> bool {
        self.browser_writes
            .iter()
            .any(|write| write.committed && write.receipt.ptr_eq(&Arc::downgrade(receipt)))
    }

    pub fn revoke_browser_writes(&mut self) {
        self.browser_writes.clear();
    }

    pub fn opened_in_lock_generation(&self) -> u64 {
        self.opened_in_lock_generation
    }

    pub fn open_payload(&self) -> VaultResult<record_store::OpenedPayload> {
        self.records.open_payload()
    }

    pub fn expose_vault_key<T>(
        &self,
        operation: impl FnOnce(&[u8; 32]) -> VaultResult<T>,
    ) -> VaultResult<T> {
        self.key.expose(operation)
    }

    pub fn key_uses_page_fallback(&self) -> bool {
        self.key.uses_page_fallback()
    }

    pub fn replace_vault_key(&mut self, key: vault_key::VaultKey) -> vault_key::VaultKey {
        std::mem::replace(&mut self.key, key)
    }

    pub fn open_item(&self, id: &str) -> VaultResult<record_store::OpenedItem> {
        self.records.open_item(id)
    }

    pub fn snapshot(&self) -> VaultSnapshot {
        self.records.snapshot()
    }

    pub fn vault_id(&self) -> Option<&str> {
        self.records.vault_id()
    }

    pub fn revision(&self) -> u64 {
        self.records.revision()
    }

    pub fn trash_item_preview(&self, id: &str) -> VaultResult<ItemPreview> {
        self.records.trash_item_preview(id)
    }

    pub fn history_item_preview(&self, id: &str) -> VaultResult<ItemPreview> {
        self.records.history_item_preview(id)
    }
}
