use crate::host::HostCore;
use serde::{Deserialize, Serialize};
use sesame_app::vault::{VaultResult, storage::atomic_replace, util::read_file_with_limit};
use sesame_core::loader::VaultLoader;
use std::path::Path;

pub(crate) const FILE_NAME: &str = "unsaved-recovery-kit.json";
const MAX_FILE_BYTES: u64 = 1024;

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct UnsavedKit {
    kit_nonce: String,
}

fn read(folder: &Path) -> Option<UnsavedKit> {
    let path = folder.join(FILE_NAME);
    if !path.symlink_metadata().is_ok_and(|entry| entry.is_file()) {
        return None;
    }
    serde_json::from_slice(&read_file_with_limit(&path, MAX_FILE_BYTES).ok()?).ok()
}

impl HostCore {
    pub(crate) fn note_unsaved_kit(&self) {
        let _ = self.write_unsaved_kit();
    }

    fn write_unsaved_kit(&self) -> VaultResult<()> {
        let Some(wrap) = VaultLoader::read(&self.paths().vault_path())?.recovery_wrap else {
            return Ok(());
        };
        let body = serde_json::to_vec(&UnsavedKit {
            kit_nonce: wrap.nonce,
        })
        .map_err(|_| "Sesame could not note the new recovery kit.".to_string())?;
        atomic_replace(&self.paths().data_dir().join(FILE_NAME), &body)
    }

    pub(crate) fn forget_unsaved_kit(&self) -> std::io::Result<()> {
        match std::fs::remove_file(self.paths().data_dir().join(FILE_NAME)) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }

    pub(crate) fn newest_kit_unsaved(&self) -> bool {
        if self.new_kit.lock().map_or(true, |held| held.is_some()) {
            return false;
        }
        let Some(noted) = read(self.paths().data_dir()) else {
            return false;
        };
        self.state.session.lock().is_ok_and(|session| {
            session
                .as_ref()
                .and_then(|vault| vault.recovery_wrap.as_ref())
                .is_some_and(|wrap| wrap.nonce == noted.kit_nonce)
        })
    }
}
