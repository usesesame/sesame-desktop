use super::{AppPaths, create_profile};
use sesame_app::carried_preferences::CARRIED_PREFERENCES_FILE;
use sesame_core::profile_lock::PROFILE_LOCK_FILE;
use sesame_lattice::profile::LAST_VAULT_FILE;
use std::fs::{File, OpenOptions};
use std::path::Path;

pub(super) struct Trial {
    pub paths: AppPaths,
    pub create: bool,
    lease: File,
}

impl Drop for Trial {
    fn drop(&mut self) {
        let _ = self.lease.unlock();
    }
}

impl Trial {
    pub fn open() -> Result<Self, String> {
        #[cfg(target_os = "linux")]
        let parent = std::env::home_dir().map(|home| home.join(".local/share"));
        #[cfg(windows)]
        let parent = std::env::var_os("LOCALAPPDATA").map(std::path::PathBuf::from);
        let parent = parent
            .filter(|dir| dir.is_absolute())
            .ok_or("Sesame couldn't find your local data folder.")?;
        std::fs::create_dir_all(&parent)
            .map_err(|_| "Sesame couldn't open your local data folder.")?;
        Self::reserve(&parent.join("sesame-lattice-trial"))
    }

    fn reserve(root: &Path) -> Result<Self, String> {
        let marker = root.join(".trial");
        let unavailable =
            "Sesame couldn't open the trial folder. Check its contents and permissions.";
        let new = create_profile(root).is_ok();
        if root.is_symlink()
            || !root.is_dir()
            || (!new && (!marker.is_file() || marker.is_symlink()))
        {
            return Err(unavailable.into());
        }
        let lease = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(new)
            .open(&marker)
            .map_err(|_| unavailable)?;
        lease
            .try_lock()
            .map_err(|_| "Close the other Sesame trial window first.")?;
        let paths = AppPaths::from_data_dir(root.join("profile"));
        let dir = paths.data_dir();
        if dir.is_symlink() || paths.vault_path().is_symlink() {
            return Err(unavailable.into());
        }
        if !dir.try_exists().map_err(|_| unavailable)? {
            create_profile(dir)?;
        }
        let create = !paths.vault_path().is_file();
        if create
            && std::fs::read_dir(dir)
                .map_err(|_| unavailable)?
                .any(|entry| {
                    let Ok(entry) = entry else { return true };
                    let Ok(kind) = entry.file_type() else {
                        return true;
                    };
                    match entry.file_name().to_str() {
                        Some(
                            "update-freshness.json"
                            | "sync-floor.json"
                            | PROFILE_LOCK_FILE
                            | CARRIED_PREFERENCES_FILE
                            | LAST_VAULT_FILE,
                        ) => !kind.is_file(),
                        Some("update-freshness.json.tag" | "sync-floor.json.tag") => {
                            let value = entry.path().with_extension("");
                            !kind.is_file() || !value.is_file() || value.is_symlink()
                        }
                        Some("logs") if kind.is_dir() => !std::fs::read_dir(entry.path())
                            .is_ok_and(|mut log| {
                                log.all(|item| {
                                    item.is_ok_and(|file| {
                                        file.file_name() == "sesame-diagnostics.jsonl"
                                            && file.file_type().is_ok_and(|ty| ty.is_file())
                                    })
                                })
                            }),
                        _ => true,
                    }
                })
        {
            return Err(
                "The trial folder contains files but no vault. Sesame left them untouched.".into(),
            );
        }
        Ok(Self {
            paths,
            create,
            lease,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_profile::TempDataDir;

    #[test]
    fn trial_reopens_only_after_release_and_recovers_an_empty_first_launch() {
        let temp = TempDataDir::new("trial");
        let root = temp.0.join("trial");
        let first = Trial::reserve(&root).unwrap();
        assert!(first.create);
        assert!(Trial::reserve(&root).is_err());
        drop(first);
        let next = Trial::reserve(&root).unwrap();
        assert!(next.create);
        let vault = next.paths.vault_path();
        File::create_new(&vault).unwrap();
        drop(next);
        let opened = Trial::reserve(&root).unwrap();
        assert!(!opened.create);
        assert_eq!(opened.paths.vault_path(), vault);
    }

    #[test]
    fn trial_leaves_unknown_directories_and_interrupted_writes_alone() {
        let temp = TempDataDir::new("trial");
        assert!(Trial::reserve(&temp.0).is_err());
        assert!(!temp.0.join(".trial").exists());
        let root = temp.0.join("trial");
        let first = Trial::reserve(&root).unwrap();
        let other = first.paths.data_dir().join("partial");
        std::fs::write(&other, b"unfinished").unwrap();
        drop(first);
        assert!(Trial::reserve(&root).is_err());
        assert_eq!(std::fs::read(other).unwrap(), b"unfinished");
    }

    #[test]
    fn deleting_an_unlocked_vault_keeps_the_trial_reusable() {
        #[cfg(target_os = "linux")]
        if crate::test_profile::run_in_test_wallet() {
            return;
        }
        use crate::sign_in::NativeSignIn;
        use sesame_lattice::host::{HostCore, LatticeVaultHost};
        use sesame_native_ui::backend::{Change, RecordVault, SignIn};
        let temp = TempDataDir::new("remove-trial");
        let root = temp.0.join("trial");
        let trial = Trial::reserve(&root).unwrap();
        let core = HostCore::new(trial.paths.clone());
        let mut sign_in = NativeSignIn(core.clone());
        let password = crate::test_profile::fictional_password();
        let kit = sign_in.create(password.as_str().into(), &|| true).unwrap();
        sign_in.confirm(kit, &|| true).unwrap();
        let mut host = LatticeVaultHost::new(core);
        host.lock();
        host.unlock(password.as_str().into(), &|| true).unwrap();
        let stamp = host.services().unwrap().unwrap().stamp;
        host.change(stamp, Change::SaveTimeouts(15, 60), &|| true)
            .unwrap();
        let directory = trial.paths.data_dir();
        for file in ["update-freshness.json", "sync-floor.json"] {
            sesame_app::sync::state::write_tagged(
                &directory.join(file),
                b"fictional-metadata",
                br#"{"version":"1.0.0"}"#,
            )
            .unwrap();
        }
        let retained = ["update-freshness.json", "sync-floor.json"]
            .into_iter()
            .flat_map(|file| [file.to_owned(), format!("{file}.tag")])
            .chain([CARRIED_PREFERENCES_FILE.to_owned()])
            .map(|name| {
                let bytes = std::fs::read(directory.join(&name)).unwrap();
                (name, bytes)
            })
            .collect::<Vec<_>>();
        let vault = trial.paths.vault_path();
        let before = std::fs::read(&vault).unwrap();
        let backup_dir = trial.paths.data_dir().join("backups");
        std::fs::create_dir_all(&backup_dir).unwrap();
        let backup = backup_dir.join("sesame-backup-123-456.sesame");
        std::fs::copy(&vault, &backup).unwrap();
        let remove = || Change::DeleteLocalVault(password.as_str().into());
        let checks = std::cell::Cell::new(0);
        assert!(
            host.change(stamp, remove(), &|| {
                checks.set(checks.get() + 1);
                checks.get() <= 2
            })
            .is_err()
        );
        assert!(checks.get() >= 3);
        assert!(std::fs::read(&vault).unwrap() == before);
        assert!(std::fs::read(&backup).unwrap() == before);
        host.unlock(password.as_str().into(), &|| true).unwrap();
        let stamp = host.services().unwrap().unwrap().stamp;
        host.change(stamp, remove(), &|| true).unwrap();
        assert!(!vault.exists());
        assert!(!backup.exists());
        drop((host, sign_in, trial));
        let next = Trial::reserve(&root).unwrap();
        assert!(next.create);
        for (name, original) in retained {
            assert!(
                std::fs::read(next.paths.data_dir().join(&name)).unwrap() == original,
                "changed {name}"
            );
        }
        assert!(
            !next
                .paths
                .data_dir()
                .join("vault-high-water.json.tag")
                .exists()
        );
    }

    #[test]
    fn trial_reopens_after_removal_only_with_recognized_metadata() {
        let temp = TempDataDir::new("trial-after-removal");
        let root = temp.0.join("trial");
        let trial = Trial::reserve(&root).unwrap();
        let logs = trial.paths.data_dir().join("logs");
        std::fs::create_dir(&logs).unwrap();
        File::create_new(logs.join("sesame-diagnostics.jsonl")).unwrap();
        for file in [PROFILE_LOCK_FILE, CARRIED_PREFERENCES_FILE, LAST_VAULT_FILE] {
            File::create_new(trial.paths.data_dir().join(file)).unwrap();
        }
        drop(trial);
        assert!(Trial::reserve(&root).unwrap().create);
        let tag = logs.parent().unwrap().join("sync-floor.json.tag");
        File::create_new(&tag).unwrap();
        assert!(Trial::reserve(&root).is_err());
        std::fs::remove_file(tag).unwrap();
        File::create_new(logs.join("unexpected")).unwrap();
        assert!(Trial::reserve(&root).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn trial_rejects_a_redirected_vault() {
        let temp = TempDataDir::new("trial");
        let root = temp.0.join("trial");
        let first = Trial::reserve(&root).unwrap();
        let outside = temp.0.join("other");
        File::create_new(&outside).unwrap();
        std::os::unix::fs::symlink(outside, first.paths.vault_path()).unwrap();
        drop(first);
        assert!(Trial::reserve(&root).is_err());
    }
}
