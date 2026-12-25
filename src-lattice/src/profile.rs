use sesame_core::last_vault::LastVault;
use sesame_core::profile_lock::{PROFILE_IN_USE, ProfileLock, ProfileLockError, RESTART_WAIT};

use crate::paths::AppPaths;

const LOCK_UNAVAILABLE: &str = "Sesame couldn't open the lock file in its data folder. Check the permissions of profile.lock and open Sesame again.";
pub const LAST_VAULT_FILE: &str = "native-last-vault";

#[derive(Debug)]
pub struct OpenProfile {
    _last_vault: LastVault,
    _lock: Option<ProfileLock>,
}

impl OpenProfile {
    pub fn open(paths: &AppPaths) -> Result<Self, String> {
        let lock = held(ProfileLock::acquire_within(paths.data_dir(), RESTART_WAIT))?;
        Ok(Self {
            _last_vault: LastVault::open(
                &paths.vault_path(),
                &paths.data_dir().join(LAST_VAULT_FILE),
            )?,
            _lock: lock,
        })
    }
}

fn held(
    acquired: Result<ProfileLock, ProfileLockError>,
) -> Result<Option<ProfileLock>, &'static str> {
    match acquired {
        Ok(lock) => Ok(Some(lock)),
        Err(ProfileLockError::Unsupported) => Ok(None),
        Err(ProfileLockError::Unavailable) => Err(LOCK_UNAVAILABLE),
        Err(ProfileLockError::InUse) => Err(PROFILE_IN_USE),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::test_profile::{TempDataDir, fictional_password};
    use sesame_core::storage::write_vault_file;

    const TAURI_VAULT: &[u8] = b"fictional vault saved by the current app";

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

    fn native_vaults() -> impl FnMut(&AppPaths) {
        let (vault, _) =
            sesame_core::api::create_vault(&fictional_password(), "Fictional vault").unwrap();
        let mut file = vault.file.clone();
        move |paths| {
            file.payload.ciphertext.push('A');
            write_vault_file(&paths.vault_path(), &file).unwrap();
        }
    }

    fn kill(open: OpenProfile) {
        let OpenProfile { _last_vault, _lock } = open;
        std::mem::forget(_last_vault);
    }

    #[test]
    fn a_vault_from_the_current_app_is_copied_and_native_edits_are_not() {
        let (_folder, paths) = profile("profile-switch");
        std::fs::write(paths.vault_path(), TAURI_VAULT).unwrap();
        let open = OpenProfile::open(&paths).unwrap();
        assert_eq!(copies(&paths), [TAURI_VAULT]);
        native_vaults()(&paths);
        drop(open);
        drop(OpenProfile::open(&paths).unwrap());
        assert_eq!(copies(&paths), [TAURI_VAULT]);

        std::fs::write(paths.vault_path(), b"changed again by the current app").unwrap();
        drop(OpenProfile::open(&paths).unwrap());
        assert_eq!(copies(&paths).len(), 2);
    }

    #[test]
    fn a_save_by_an_app_without_the_lock_is_copied_at_the_next_start() {
        let (_folder, paths) = profile("profile-older-app");
        std::fs::write(paths.vault_path(), TAURI_VAULT).unwrap();
        let mut save = native_vaults();
        let open = OpenProfile::open(&paths).unwrap();
        save(&paths);
        let older_app: &[u8] = b"fictional vault saved by an older app";
        std::fs::write(paths.vault_path(), older_app).unwrap();
        drop(open);
        drop(OpenProfile::open(&paths).unwrap());
        let copies = copies(&paths);
        assert_eq!(copies.len(), 2);
        assert!(copies.iter().any(|copy| copy == older_app));
    }

    #[test]
    fn a_killed_app_adds_no_copies_and_keeps_the_ones_from_the_current_app() {
        let (_folder, paths) = profile("profile-killed");
        let mut save = native_vaults();
        let first: &[u8] = b"fictional vault from the first switch";
        for vault in [first, TAURI_VAULT] {
            std::fs::write(paths.vault_path(), vault).unwrap();
            for _ in 0..8 {
                let open = OpenProfile::open(&paths).unwrap();
                save(&paths);
                kill(open);
            }
        }
        let copies = copies(&paths);
        assert_eq!(copies.len(), 2);
        assert!(
            [first, TAURI_VAULT]
                .iter()
                .all(|vault| copies.iter().any(|copy| copy == vault))
        );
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
    fn only_a_disk_without_locks_opens_the_profile_unlocked() {
        assert!(held(Err(ProfileLockError::Unsupported)).unwrap().is_none());
        assert_eq!(
            held(Err(ProfileLockError::InUse)).unwrap_err(),
            PROFILE_IN_USE
        );
        let (_folder, paths) = profile("profile-lock-blocked");
        std::fs::write(paths.vault_path(), TAURI_VAULT).unwrap();
        std::fs::create_dir(
            paths
                .data_dir()
                .join(sesame_core::profile_lock::PROFILE_LOCK_FILE),
        )
        .unwrap();
        assert_eq!(OpenProfile::open(&paths).unwrap_err(), LOCK_UNAVAILABLE);
        assert!(copies(&paths).is_empty());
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
