use std::env;
use std::path::{Path, PathBuf};

use sesame_core::{VaultResult, backup, storage};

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

pub fn resolve_assets_dir(explicit: Option<&Path>) -> VaultResult<PathBuf> {
    if let Some(dir) = explicit {
        if has_design_assets(dir) {
            return Ok(dir.to_path_buf());
        }
        return Err(format!(
            "Sesame assets folder is missing design/tokens.css or src/app.css: {}",
            dir.display()
        ));
    }

    if let Ok(exe) = env::current_exe()
        && let Some(parent) = exe.parent()
    {
        for candidate in [parent.join("assets"), parent.to_path_buf()] {
            if has_design_assets(&candidate) {
                return Ok(candidate);
            }
        }
    }

    if let Ok(cwd) = env::current_dir() {
        for candidate in [cwd.clone(), cwd.join("..")] {
            if has_design_assets(&candidate) {
                return Ok(candidate);
            }
        }
    }

    let manifest_parent = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    if has_design_assets(&manifest_parent) {
        return Ok(manifest_parent);
    }

    Err("Could not locate Sesame design assets. Pass --assets <dir>.".into())
}

fn has_design_assets(dir: &Path) -> bool {
    dir.join("design/tokens.css").is_file() && dir.join("src/app.css").is_file()
}
