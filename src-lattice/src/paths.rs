use std::path::{Path, PathBuf};

use sesame_core::{backup, storage};

pub use sesame_platform::APP_IDENTIFIER;
pub const VAULT_FILE: &str = "vault.sesame";

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppPaths {
    data_dir: PathBuf,
}

impl AppPaths {
    pub fn from_data_dir(data_dir: PathBuf) -> Self {
        Self { data_dir }
    }

    pub fn installed() -> Result<Self, String> {
        roaming_data_dir()
            .filter(|folder| folder.is_absolute())
            .map(|folder| Self::from_data_dir(folder.join(APP_IDENTIFIER)))
            .ok_or_else(|| "Sesame couldn't find your data folder.".into())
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

#[cfg(not(windows))]
fn roaming_data_dir() -> Option<PathBuf> {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|folder| folder.is_absolute())
        .or_else(|| std::env::home_dir().map(|home| home.join(".local").join("share")))
}

#[cfg(windows)]
fn roaming_data_dir() -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::{FOLDERID_RoamingAppData, SHGetKnownFolderPath};

    let mut text = std::ptr::null_mut();
    let found = unsafe {
        SHGetKnownFolderPath(&FOLDERID_RoamingAppData, 0, std::ptr::null_mut(), &mut text)
    };
    let folder = (found == 0 && !text.is_null()).then(|| {
        let length = (0..)
            .take_while(|&at| unsafe { *text.add(at) } != 0)
            .count();
        let units = unsafe { std::slice::from_raw_parts(text, length) };
        PathBuf::from(std::ffi::OsString::from_wide(units))
    });
    unsafe { CoTaskMemFree(text.cast()) };
    folder
}
