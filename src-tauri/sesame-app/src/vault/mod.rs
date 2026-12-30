//! The platform-independent half of the vault boundary; AppHandle-to-path resolution stays in the desktop crate.

pub mod recovery_health;
pub mod storage;

pub use sesame_core::backup;
pub use sesame_core::crypto;
pub use sesame_core::generator;
pub use sesame_core::history;
pub use sesame_core::imports;
pub use sesame_core::key_bytes;
pub use sesame_core::key_proof;
pub use sesame_core::migration;
pub use sesame_core::password_analysis;
pub use sesame_core::pending_change;
pub use sesame_core::pending_import;
pub use sesame_core::platform;
pub use sesame_core::release_record;
pub use sesame_core::snapshot;
pub use sesame_core::throttle;
pub use sesame_core::trash;
pub use sesame_core::types;
pub use sesame_core::util;
pub use sesame_core::windows_hello;

pub use sesame_core::backup::*;
pub use sesame_core::crypto::*;
pub use sesame_core::email_aliases::*;
pub use sesame_core::history::*;
pub use sesame_core::imports::*;
pub use sesame_core::migration::*;
pub use sesame_core::password_analysis::*;
pub use sesame_core::pending_import::*;
pub use sesame_core::platform::*;
pub use sesame_core::snapshot::*;
pub use sesame_core::throttle::*;
pub use sesame_core::trash::*;
pub use sesame_core::types::*;
pub use sesame_core::util::*;
pub use storage::*;

pub use sesame_core::{
    payload_aad_for_file, ClosedVault, HelloWrap, PinWrap, UnlockedVault, VaultKey, VaultResult,
    VaultState, FORMAT_9_PAYLOAD_AAD, HELLO_KEY_NAME_PREFIX, LEGACY_PAYLOAD_AAD, MAX_BACKUP_BYTES,
    MAX_KDF_ITERATIONS, MAX_KDF_MEMORY_KIB, MAX_KDF_PARALLELISM, MAX_VAULT_FILE_BYTES, PAYLOAD_AAD,
    PENDING_SETUP_PAYLOAD_AAD, PIN_WRAP_AAD, RECOVERY_WRAP_AAD, SERVICE_CONNECTION_FORMAT_VERSION,
    VAULT_FORMAT_VERSION, WRAP_AAD,
};
