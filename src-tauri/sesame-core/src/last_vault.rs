use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use sha2::{Digest, Sha256};

use crate::backup::preserve_vault_before_switch;
use crate::storage::{atomic_replace, FileDigest};
use crate::VaultResult;

struct Tracked {
    vault: PathBuf,
    record: PathBuf,
    on_disk: Option<FileDigest>,
}

static TRACKED: Mutex<Vec<Tracked>> = Mutex::new(Vec::new());

fn tracked() -> MutexGuard<'static, Vec<Tracked>> {
    TRACKED.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Debug)]
pub struct LastVault {
    vault: PathBuf,
    record: PathBuf,
}

impl LastVault {
    pub fn open(vault: &Path, record: &Path) -> VaultResult<Self> {
        let on_disk = preserve_vault_before_switch(vault, &recorded(record))?;
        if let Some(digest) = on_disk {
            write_record(record, &[digest]);
        }
        let mut tracked = tracked();
        tracked.retain(|entry| entry.vault != vault);
        tracked.push(Tracked {
            vault: vault.to_path_buf(),
            record: record.to_path_buf(),
            on_disk,
        });
        Ok(Self {
            vault: vault.to_path_buf(),
            record: record.to_path_buf(),
        })
    }
}

impl Drop for LastVault {
    fn drop(&mut self) {
        tracked().retain(|entry| entry.vault != self.vault);
        if self.vault.try_exists().is_ok_and(|exists| !exists) {
            let _ = std::fs::remove_file(&self.record);
        }
    }
}

pub(crate) fn replace_vault(
    vault: &Path,
    bytes: &[u8],
    replace: impl FnOnce() -> VaultResult<()>,
) -> VaultResult<()> {
    let mut tracked = tracked();
    let Some(entry) = tracked.iter_mut().find(|entry| entry.vault == vault) else {
        drop(tracked);
        return replace();
    };
    let next: FileDigest = Sha256::digest(bytes).into();
    let known: Vec<FileDigest> = std::iter::once(next).chain(entry.on_disk).collect();
    write_record(&entry.record, &known);
    replace()?;
    entry.on_disk = Some(next);
    Ok(())
}

fn write_record(record: &Path, digests: &[FileDigest]) {
    let _ = atomic_replace(record, &digests.concat());
}

fn recorded(record: &Path) -> Vec<FileDigest> {
    if !record
        .symlink_metadata()
        .is_ok_and(|entry| entry.is_file() && matches!(entry.len(), 32 | 64))
    {
        return Vec::new();
    }
    std::fs::read(record)
        .unwrap_or_default()
        .chunks(32)
        .filter_map(|digest| digest.try_into().ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::{write_vault_file, write_vault_file_without_previous};
    use crate::util::random_id;
    use std::fs;

    struct Profile(PathBuf);

    impl Profile {
        fn new() -> Self {
            let folder = std::env::temp_dir().join(format!("sesame-last-vault-{}", random_id()));
            fs::create_dir_all(&folder).expect("profile");
            Self(folder)
        }

        fn vault(&self) -> PathBuf {
            self.0.join("vault.sesame")
        }

        fn open(&self) -> LastVault {
            LastVault::open(&self.vault(), &self.0.join("record")).expect("opened")
        }

        fn copies(&self) -> usize {
            fs::read_dir(self.0.join("backups"))
                .into_iter()
                .flatten()
                .flatten()
                .filter(|entry| {
                    entry
                        .file_name()
                        .to_string_lossy()
                        .starts_with("sesame-before-switch-")
                })
                .count()
        }
    }

    impl Drop for Profile {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_save_cut_off_on_either_side_of_the_swap_needs_no_new_copy() {
        let profile = Profile::new();
        fs::write(profile.vault(), b"left by another app").expect("vault");
        let open = profile.open();
        assert_eq!(profile.copies(), 1);
        for attempt in ["first", "second", "third"] {
            assert!(replace_vault(&profile.vault(), attempt.as_bytes(), || Err(
                "cut off".into()
            ))
            .is_err());
        }
        drop(open);
        let open = profile.open();
        assert_eq!(profile.copies(), 1);
        let stopped = std::panic::catch_unwind(|| {
            replace_vault(&profile.vault(), b"saved", || {
                fs::write(profile.vault(), b"saved").expect("swap");
                panic!("fictional power cut")
            })
        });
        assert!(stopped.is_err());
        drop(open);
        drop(profile.open());
        assert_eq!(profile.copies(), 1);
    }

    #[test]
    fn every_way_this_app_writes_the_vault_is_recorded() {
        let profile = Profile::new();
        let password = format!("fictional {}", random_id());
        let (made, _) = crate::api::create_vault(&password, "Fictional vault").expect("vault");
        let backup = profile.0.join("export.sesame");
        write_vault_file(&backup, &made.file).expect("backup");
        let open = profile.open();
        let prepared =
            crate::backup::prepare_backup_for_restore(&backup, &profile.vault(), &password)
                .expect("prepared");
        let writes: [&dyn Fn() -> VaultResult<()>; 4] = [
            &|| write_vault_file(&profile.vault(), &made.file),
            &|| write_vault_file_without_previous(&profile.vault(), &made.file),
            &|| crate::backup::apply_restored_vault_file(&profile.vault(), &prepared).map(|_| ()),
            &|| {
                fs::remove_file(profile.vault()).expect("removed");
                crate::backup::install_restored_vault_if_absent(&profile.vault(), &prepared)
                    .map(|_| ())
            },
        ];
        for write in writes {
            fs::write(profile.0.join("record"), b"stale").expect("record");
            write().expect("written");
            let on_disk: FileDigest =
                Sha256::digest(fs::read(profile.vault()).expect("vault")).into();
            assert_eq!(recorded(&profile.0.join("record")).first(), Some(&on_disk));
        }
        drop(open);
        drop(profile.open());
        assert_eq!(profile.copies(), 0);
        fs::remove_file(profile.vault()).expect("removed");
        drop(profile.open());
        assert!(!profile.0.join("record").exists());
    }
}
