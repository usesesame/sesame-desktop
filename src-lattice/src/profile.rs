use sesame_core::backup::{digest_of_vault_at, preserve_vault_before_switch};
use sesame_core::profile_lock::{PROFILE_IN_USE, ProfileLock, ProfileLockError, RESTART_WAIT};
use std::path::PathBuf;

use crate::paths::AppPaths;

pub const LAST_VAULT_FILE: &str = "native-last-vault";

#[derive(Debug)]
pub struct OpenProfile {
    vault: PathBuf,
    last_vault: PathBuf,
    lock: Option<ProfileLock>,
}

impl OpenProfile {
    pub fn open(paths: &AppPaths) -> Result<Self, String> {
        let lock = match ProfileLock::acquire_within(paths.data_dir(), RESTART_WAIT) {
            Ok(lock) => Some(lock),
            Err(ProfileLockError::Unavailable) => None,
            Err(ProfileLockError::InUse) => return Err(PROFILE_IN_USE.into()),
        };
        let profile = Self {
            vault: paths.vault_path(),
            last_vault: paths.data_dir().join(LAST_VAULT_FILE),
            lock,
        };
        match preserve_vault_before_switch(&profile.vault, profile.recorded()) {
            Ok(_) => Ok(profile),
            Err(message) => {
                profile.release();
                Err(message)
            }
        }
    }

    fn recorded(&self) -> Option<[u8; 32]> {
        if !self
            .last_vault
            .symlink_metadata()
            .is_ok_and(|entry| entry.is_file() && entry.len() == 32)
        {
            return None;
        }
        std::fs::read(&self.last_vault).ok()?.try_into().ok()
    }

    fn release(mut self) {
        self.lock = None;
    }
}

impl Drop for OpenProfile {
    fn drop(&mut self) {
        if self.lock.is_none() {
            return;
        }
        match digest_of_vault_at(&self.vault) {
            Some(digest) => {
                let _ = sesame_core::storage::atomic_replace(&self.last_vault, &digest);
            }
            None => {
                let _ = std::fs::remove_file(&self.last_vault);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::test_profile::TempDataDir;

    const TAURI_VAULT: &[u8] = b"fictional vault saved by the current app";
    const NATIVE_VAULT: &[u8] = b"fictional vault saved by the native app";

    fn profile(name: &str) -> (TempDataDir, AppPaths) {
        let folder = TempDataDir::new(name);
        let paths = AppPaths::from_data_dir(folder.0.clone());
        (folder, paths)
    }

    fn copies(paths: &AppPaths) -> Vec<Vec<u8>> {
        std::fs::read_dir(paths.data_dir().join("backups"))
            .into_iter()
            .flatten()
            .map(|entry| std::fs::read(entry.unwrap().path()).unwrap())
            .collect()
    }

    #[test]
    fn a_vault_from_the_current_app_is_copied_and_native_edits_are_not() {
        let (_folder, paths) = profile("profile-switch");
        std::fs::write(paths.vault_path(), TAURI_VAULT).unwrap();
        let open = OpenProfile::open(&paths).unwrap();
        assert_eq!(copies(&paths), [TAURI_VAULT]);
        std::fs::write(paths.vault_path(), NATIVE_VAULT).unwrap();
        drop(open);
        drop(OpenProfile::open(&paths).unwrap());
        assert_eq!(copies(&paths), [TAURI_VAULT]);

        std::fs::write(paths.vault_path(), b"changed again by the current app").unwrap();
        drop(OpenProfile::open(&paths).unwrap());
        assert_eq!(copies(&paths).len(), 2);
    }

    #[test]
    fn an_empty_profile_opens_without_a_copy() {
        let (_folder, paths) = profile("profile-empty");
        drop(OpenProfile::open(&paths).unwrap());
        assert!(copies(&paths).is_empty());
        assert!(!paths.data_dir().join(LAST_VAULT_FILE).exists());
    }

    #[test]
    fn a_profile_open_in_another_app_is_left_alone() {
        let (_folder, paths) = profile("profile-busy");
        std::fs::write(paths.vault_path(), TAURI_VAULT).unwrap();
        let other = ProfileLock::acquire(paths.data_dir()).unwrap();
        assert_eq!(OpenProfile::open(&paths).unwrap_err(), PROFILE_IN_USE);
        assert!(copies(&paths).is_empty());
        assert!(!paths.data_dir().join(LAST_VAULT_FILE).exists());
        drop(other);
        assert!(OpenProfile::open(&paths).is_ok());
    }

    #[test]
    fn a_failed_copy_stops_the_app_and_is_tried_again() {
        let (_folder, paths) = profile("profile-blocked");
        std::fs::write(paths.vault_path(), TAURI_VAULT).unwrap();
        let blocked = paths.data_dir().join("backups");
        std::fs::write(&blocked, b"not a folder").unwrap();
        assert!(OpenProfile::open(&paths).is_err());
        assert_eq!(std::fs::read(paths.vault_path()).unwrap(), TAURI_VAULT);
        std::fs::remove_file(blocked).unwrap();
        drop(OpenProfile::open(&paths).unwrap());
        assert_eq!(copies(&paths), [TAURI_VAULT]);
    }

    #[test]
    fn a_damaged_record_costs_one_more_copy_and_never_skips_one() {
        let (_folder, paths) = profile("profile-record");
        std::fs::write(paths.vault_path(), TAURI_VAULT).unwrap();
        for record in [&b""[..], b"short", &[0; 32], &[7; 4096]] {
            let _ = std::fs::remove_dir_all(paths.data_dir().join("backups"));
            std::fs::write(paths.data_dir().join(LAST_VAULT_FILE), record).unwrap();
            drop(OpenProfile::open(&paths).unwrap());
            assert_eq!(copies(&paths), [TAURI_VAULT]);
        }
    }
}
