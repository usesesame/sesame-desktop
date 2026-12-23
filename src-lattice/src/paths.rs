use std::path::{Path, PathBuf};

use sesame_core::{backup, storage};

pub const APP_IDENTIFIER: &str = "app.usesesame.desktop";
pub const VAULT_FILE: &str = "vault.sesame";

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppPaths {
    data_dir: PathBuf,
}

impl AppPaths {
    pub fn from_data_dir(data_dir: PathBuf) -> Self {
        Self { data_dir }
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub fn vault_path(&self) -> PathBuf {
        self.data_dir.join(VAULT_FILE)
    }

    pub fn pin_throttle_path(&self) -> PathBuf {
        self.data_dir.join(storage::PIN_THROTTLE_FILE)
    }

    pub fn recovery_health_path(&self) -> PathBuf {
        self.data_dir.join(backup::RECOVERY_HEALTH_FILE)
    }
}
