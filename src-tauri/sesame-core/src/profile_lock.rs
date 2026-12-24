use std::fs::{File, OpenOptions, TryLockError};
use std::path::Path;
use std::time::{Duration, Instant};

pub const PROFILE_LOCK_FILE: &str = "profile.lock";
pub const PROFILE_IN_USE: &str =
    "Another Sesame app is using this vault. Quit it first, then open Sesame again.";
pub const RESTART_WAIT: Duration = Duration::from_secs(5);
const RETRY_EVERY: Duration = Duration::from_millis(50);

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum ProfileLockError {
    InUse,
    Unavailable,
    Unsupported,
}

#[derive(Debug)]
pub struct ProfileLock(File);

impl Drop for ProfileLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

impl ProfileLock {
    pub fn acquire(directory: &Path) -> Result<Self, ProfileLockError> {
        let file = open_lock_file(&directory.join(PROFILE_LOCK_FILE))
            .ok_or(ProfileLockError::Unavailable)?;
        match file.try_lock() {
            Ok(()) => Ok(Self(file)),
            Err(TryLockError::WouldBlock) => Err(ProfileLockError::InUse),
            Err(TryLockError::Error(_)) => Err(ProfileLockError::Unsupported),
        }
    }

    pub fn acquire_within(directory: &Path, wait: Duration) -> Result<Self, ProfileLockError> {
        let deadline = Instant::now() + wait;
        loop {
            match Self::acquire(directory) {
                Err(ProfileLockError::InUse) if Instant::now() < deadline => {
                    std::thread::sleep(RETRY_EVERY);
                }
                outcome => return outcome,
            }
        }
    }
}

fn open_lock_file(path: &Path) -> Option<File> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
        #[cfg(target_os = "linux")]
        options.custom_flags(libc::O_NOFOLLOW);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = options.open(path).ok()?;
    file.metadata()
        .is_ok_and(|metadata| metadata.is_file())
        .then_some(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            let path =
                std::env::temp_dir().join(format!("sesame-lock-{}", crate::util::random_id()));
            std::fs::create_dir_all(&path).expect("scratch directory");
            Self(path)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_second_holder_waits_until_the_first_lets_go() {
        let profile = Scratch::new();
        let first = ProfileLock::acquire(&profile.0).expect("first holder");
        assert_eq!(
            ProfileLock::acquire(&profile.0).err(),
            Some(ProfileLockError::InUse)
        );
        drop(first);
        assert!(profile.0.join(PROFILE_LOCK_FILE).is_file());
        assert!(ProfileLock::acquire(&profile.0).is_ok());
    }

    #[test]
    fn a_restart_gets_the_lock_once_the_old_process_leaves() {
        let profile = Scratch::new();
        let first = ProfileLock::acquire(&profile.0).expect("first holder");
        let directory = profile.0.clone();
        let next =
            std::thread::spawn(move || ProfileLock::acquire_within(&directory, RESTART_WAIT));
        std::thread::sleep(Duration::from_millis(120));
        drop(first);
        assert!(next.join().expect("waiting thread").is_ok());
    }

    #[test]
    fn waiting_ends_with_a_refusal_when_the_profile_stays_in_use() {
        let profile = Scratch::new();
        let _first = ProfileLock::acquire(&profile.0).expect("first holder");
        assert_eq!(
            ProfileLock::acquire_within(&profile.0, Duration::from_millis(120)).err(),
            Some(ProfileLockError::InUse)
        );
    }

    #[test]
    fn a_missing_folder_is_unavailable_and_not_in_use() {
        let profile = Scratch::new();
        assert_eq!(
            ProfileLock::acquire(&profile.0.join("missing")).err(),
            Some(ProfileLockError::Unavailable)
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_linked_lock_file_is_refused_and_its_target_is_left_alone() {
        let profile = Scratch::new();
        let target = profile.0.join("target");
        std::fs::write(&target, b"untouched").expect("target");
        std::os::unix::fs::symlink(&target, profile.0.join(PROFILE_LOCK_FILE)).expect("link");
        assert_eq!(
            ProfileLock::acquire(&profile.0).err(),
            Some(ProfileLockError::Unavailable)
        );
        assert_eq!(std::fs::read(&target).expect("target"), b"untouched");
    }
}
