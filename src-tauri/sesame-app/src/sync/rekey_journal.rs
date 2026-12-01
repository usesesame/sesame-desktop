use std::path::Path;

use sesame_core::VaultResult;

use super::protection::DEVICE_PROTECTOR;

pub use sesame_sync::rekey_journal::*;

#[cfg(test)]
pub trait JournalFiles {
    fn save(&self, path: &Path) -> VaultResult<()>;
    fn load(path: &Path) -> VaultResult<Self>
    where
        Self: Sized;
}

#[cfg(test)]
impl JournalFiles for Journal {
    fn save(&self, path: &Path) -> VaultResult<()> {
        self.save_with(path, &DEVICE_PROTECTOR)
    }

    fn load(path: &Path) -> VaultResult<Self> {
        Journal::load_with(path, &DEVICE_PROTECTOR)
    }
}

pub fn save_sealed(journal: &Journal, path: &Path, session_key: &[u8; 32]) -> VaultResult<()> {
    journal.save_sealed_with(path, &DEVICE_PROTECTOR, session_key)
}

pub fn load_sealed(path: &Path, session_key: &[u8; 32]) -> VaultResult<Journal> {
    Journal::load_sealed_with(path, &DEVICE_PROTECTOR, session_key)
}

pub fn migrate_to_sealed(path: &Path, session_key: &[u8; 32]) -> VaultResult<bool> {
    Journal::migrate_with(path, &DEVICE_PROTECTOR, session_key)
}
