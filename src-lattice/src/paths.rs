use std::path::{Path, PathBuf};

use sesame_core::{backup, storage};

pub use sesame_platform::APP_IDENTIFIER;
pub const VAULT_FILE: &str = "vault.sesame";
const BACKUPS_FOLDER: &str = "backups";
const WEBSITE_ICONS_FOLDER: &str = "website-icons-v1";

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppPaths {
    data_dir: PathBuf,
    cache_dir: PathBuf,
}

impl AppPaths {
    pub fn from_data_dir(data_dir: PathBuf) -> Self {
        Self {
            cache_dir: data_dir.clone(),
            data_dir,
        }
    }

    pub fn installed() -> Result<Self, String> {
        let paths = installed_folders()
            .into_iter()
            .next()
            .map(Self::from_data_dir)
            .ok_or("Sesame couldn't find your data folder.")?;
        #[cfg(not(windows))]
        let paths = Self {
            cache_dir: cache_home()
                .ok_or("Sesame couldn't find your cache folder.")?
                .join(APP_IDENTIFIER),
            ..paths
        };
        Ok(paths)
    }

    pub fn is_apart_from_the_installed_profile(&self) -> bool {
        let protected: Option<Vec<_>> = installed_folders()
            .into_iter()
            .flat_map(|folder| [folder.join(BACKUPS_FOLDER), folder])
            .map(|at| resolved(&at))
            .collect();
        let Some(protected) = protected.filter(|folders| !folders.is_empty()) else {
            return false;
        };
        self.reachable().is_some_and(|reachable| {
            reachable.iter().all(|used| {
                protected
                    .iter()
                    .all(|kept| !used.starts_with(kept) && !kept.starts_with(used))
            })
        })
    }

    fn reachable(&self) -> Option<Vec<PathBuf>> {
        let mut found = vec![resolved(&self.data_dir)?];
        match std::fs::read_dir(&self.data_dir) {
            Ok(entries) => {
                for entry in entries {
                    found.push(resolved(&entry.ok()?.path())?);
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return None,
        }
        Some(found)
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub fn website_icons_dir(&self) -> PathBuf {
        self.cache_dir.join(WEBSITE_ICONS_FOLDER)
    }

    pub fn vault_path(&self) -> PathBuf {
        self.data_dir.join(VAULT_FILE)
    }

    pub fn desktop_settings_path(&self) -> PathBuf {
        self.data_dir
            .join(sesame_app::desktop_settings::DESKTOP_SETTINGS_FILE)
    }

    pub fn pin_throttle_path(&self) -> PathBuf {
        self.data_dir.join(storage::PIN_THROTTLE_FILE)
    }

    pub fn recovery_health_path(&self) -> PathBuf {
        self.data_dir.join(backup::RECOVERY_HEALTH_FILE)
    }
}

fn installed_folders() -> Vec<PathBuf> {
    data_homes()
        .into_iter()
        .filter(|folder| folder.is_absolute())
        .map(|folder| folder.join(APP_IDENTIFIER))
        .collect()
}

fn resolved(path: &Path) -> Option<PathBuf> {
    let missing = |error: &std::io::Error| error.kind() == std::io::ErrorKind::NotFound;
    let path = std::path::absolute(path).ok()?;
    let mut existing = path.as_path();
    let mut rest = Vec::new();
    let mut found = loop {
        match existing.canonicalize() {
            Ok(found) => break found,
            Err(error)
                if missing(&error)
                    && existing
                        .symlink_metadata()
                        .is_err_and(|error| missing(&error)) =>
            {
                rest.push(existing.file_name()?);
                existing = existing.parent()?;
            }
            Err(_) => return None,
        }
    };
    found.extend(rest.into_iter().rev());
    #[cfg(windows)]
    let found = PathBuf::from(found.to_string_lossy().to_lowercase());
    Some(found)
}

#[cfg(not(windows))]
fn data_homes() -> Vec<PathBuf> {
    let chosen = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from);
    let usual = std::env::home_dir().map(|home| home.join(".local").join("share"));
    chosen.into_iter().chain(usual).collect()
}

#[cfg(not(windows))]
fn cache_home() -> Option<PathBuf> {
    std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|folder| folder.is_absolute())
        .or_else(|| std::env::home_dir().map(|home| home.join(".cache")))
}

#[cfg(windows)]
fn data_homes() -> Vec<PathBuf> {
    local_data_dir().into_iter().collect()
}

#[cfg(windows)]
fn local_data_dir() -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::{FOLDERID_LocalAppData, SHGetKnownFolderPath};

    let mut text = std::ptr::null_mut();
    let found =
        unsafe { SHGetKnownFolderPath(&FOLDERID_LocalAppData, 0, std::ptr::null_mut(), &mut text) };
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

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn the_installed_profile_sits_in_local_app_data_like_the_current_app() {
        let local = PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap());
        assert_eq!(
            AppPaths::installed().unwrap().data_dir(),
            local.join("app.usesesame.desktop")
        );
    }
}
