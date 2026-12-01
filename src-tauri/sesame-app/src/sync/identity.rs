use std::path::Path;

use sesame_core::VaultResult;

use super::protection::DEVICE_PROTECTOR;

pub use sesame_sync::identity::*;

#[cfg(test)]
pub trait IdentityFiles {
    fn save(&self, path: &Path) -> VaultResult<()>;
    fn load(path: &Path) -> VaultResult<Self>
    where
        Self: Sized;
}

#[cfg(test)]
impl IdentityFiles for DeviceIdentity {
    fn save(&self, path: &Path) -> VaultResult<()> {
        self.save_with(path, &DEVICE_PROTECTOR)
    }

    fn load(path: &Path) -> VaultResult<Self> {
        DeviceIdentity::load_with(path, &DEVICE_PROTECTOR)
    }
}

pub fn save_sealed(identity: &DeviceIdentity, path: &Path, key: &[u8; 32]) -> VaultResult<()> {
    identity.save_sealed(path, &DEVICE_PROTECTOR, key)
}

pub fn load_sealed(path: &Path, key: &[u8; 32]) -> VaultResult<DeviceIdentity> {
    DeviceIdentity::load_sealed(path, &DEVICE_PROTECTOR, key)
}

pub fn load_or_create(path: &Path, key: &[u8; 32]) -> VaultResult<DeviceIdentity> {
    sesame_sync::identity::load_or_create_sealed(path, &DEVICE_PROTECTOR, key)
}

pub fn add_next_seal(path: &Path, current: &[u8; 32], next: &[u8; 32]) -> VaultResult<()> {
    sesame_sync::identity::add_seal(path, &DEVICE_PROTECTOR, current, next)
}

pub fn keep_only_seal_for(path: &Path, key: &[u8; 32]) -> VaultResult<()> {
    sesame_sync::identity::keep_seal_for(path, &DEVICE_PROTECTOR, key)
}

pub fn load_to_reset(path: &Path, key: &[u8; 32]) -> VaultResult<DeviceIdentity> {
    DeviceIdentity::load_to_reset(path, &DEVICE_PROTECTOR, key)
}

pub fn older_format(path: &Path) -> bool {
    sesame_sync::identity::is_older_format(path, &DEVICE_PROTECTOR)
}

pub fn pin_list(
    path: &Path,
    key: &[u8; 32],
    list: &sesame_sync::devicelist::DeviceList,
) -> VaultResult<bool> {
    sesame_sync::identity::pin_list(path, &DEVICE_PROTECTOR, key, list)
}
