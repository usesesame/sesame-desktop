use super::{AppPaths, create_profile};
use std::fs::{File, OpenOptions};
use std::path::Path;

pub(super) struct Trial {
    pub paths: AppPaths,
    pub create: bool,
    _lease: File,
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
                .next()
                .is_some()
        {
            return Err(
                "The trial folder contains files but no vault. Sesame left them untouched.".into(),
            );
        }
        Ok(Self {
            paths,
            create,
            _lease: lease,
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
