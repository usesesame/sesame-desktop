use std::ffi::{CString, OsStr};
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::application::updater::{
    self, is_newer_release, matches_receipt, staging_name, verify_linux_package, UpdaterTrust,
};
use crate::browser_host::registration::appimage::replace_file;

pub const INSTALL_ARGUMENT: &str = "--install-update";
const PROGRAM: &str = "/usr/bin/sesame";
const PKEXEC: &str = "/usr/bin/pkexec";
const MANIFEST_FILE: &str = "update.json";
const PACKAGE_FILE: &str = "package";
const MAX_MANIFEST_BYTES: u64 = 64 * 1024;
const DISMISSED: i32 = 126;
const NOT_ALLOWED: i32 = 127;

const FOLDER_IS_READ_ONLY: &str = "Sesame can't change its file in this folder. Move the AppImage to a folder you own, then try again.";
const NOT_REPLACED: &str = "Sesame couldn't save the update. Check your free space and try again.";
const NOT_PREPARED: &str =
    "Sesame couldn't prepare the update. Check your free space and try again.";
const CANCELLED: &str = "Update cancelled.";
const NOT_ASKED: &str = "Sesame didn't get permission to install the update.";
const NOT_INSTALLED: &str =
    "Your system didn't install the update. Close other package managers and try again.";
const NOT_TRUSTED: &str = "Sesame could not verify the update.";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Installed {
    AppImage(PathBuf),
    Deb,
    Rpm,
}

impl Installed {
    pub fn here() -> Option<Self> {
        let program = std::env::current_exe().ok()?;
        let variable = |name| std::env::var_os(name).map(PathBuf::from);
        if let Some(image) = running_image(&program, variable("APPIMAGE"), variable("APPDIR")) {
            return Some(Self::AppImage(image));
        }
        if program != Path::new(PROGRAM)
            || !Path::new(PKEXEC).is_file()
            || Path::new("/run/ostree-booted").exists()
        {
            return None;
        }
        Self::ALL_PACKAGES
            .into_iter()
            .find(|package| package.owns_the_program())
    }

    const ALL_PACKAGES: [Self; 2] = [Self::Deb, Self::Rpm];

    pub fn format(&self) -> &'static str {
        match self {
            Self::AppImage(_) => "appimage",
            Self::Deb => "deb",
            Self::Rpm => "rpm",
        }
    }

    pub fn program(&self) -> &Path {
        match self {
            Self::AppImage(image) => image,
            Self::Deb | Self::Rpm => Path::new(PROGRAM),
        }
    }

    pub fn asks_for_a_password(&self) -> bool {
        !matches!(self, Self::AppImage(_))
    }

    pub fn can_be_replaced(&self) -> Result<(), String> {
        match self {
            Self::AppImage(image) if !folder_is_writable(image) => Err(FOLDER_IS_READ_ONLY.into()),
            _ => Ok(()),
        }
    }

    pub fn install(&self, package: &[u8], manifest: &serde_json::Value) -> Result<(), String> {
        match self {
            Self::AppImage(image) => replace_image(image, package).map_err(|_| NOT_REPLACED.into()),
            Self::Deb | Self::Rpm => {
                let handed_over = hand_over(&std::env::temp_dir(), package, manifest)
                    .map_err(|_| NOT_PREPARED)?;
                let mut ask = Command::new(PKEXEC);
                ask.arg(PROGRAM).arg(INSTALL_ARGUMENT).arg(&handed_over.0);
                answer(quietly(&mut ask).map_err(|_| NOT_ASKED)?.code())
            }
        }
    }

    fn owns_the_program(&self) -> bool {
        let (tool, arguments): (_, &[&str]) = match self {
            Self::AppImage(_) => return false,
            Self::Deb => ("/usr/bin/dpkg-query", &["--search", PROGRAM]),
            Self::Rpm => (
                "/usr/bin/rpm",
                &["--query", "--queryformat", "%{NAME}:", "--file", PROGRAM],
            ),
        };
        Command::new(tool)
            .args(arguments)
            .stdin(Stdio::null())
            .output()
            .is_ok_and(|found| found.status.success() && found.stdout.starts_with(b"sesame:"))
    }

    fn installer(&self, package: &Path) -> Option<Command> {
        let mut command = match self {
            Self::AppImage(_) => return None,
            Self::Deb => {
                let mut apt = Command::new("/usr/bin/apt-get");
                apt.args(["install", "--yes", "--no-remove"])
                    .args(["-o", "DPkg::Lock::Timeout=120"])
                    .env("DEBIAN_FRONTEND", "noninteractive");
                apt
            }
            Self::Rpm => {
                let mut rpm = Command::new("/usr/bin/rpm");
                rpm.args(["--upgrade", "--nosignature"]);
                rpm
            }
        };
        command.arg(package);
        Some(command)
    }
}

fn running_image(
    program: &Path,
    image: Option<PathBuf>,
    mounted: Option<PathBuf>,
) -> Option<PathBuf> {
    let mounted = fs::canonicalize(mounted?).ok()?;
    let image = fs::canonicalize(image?).ok()?;
    (mounted != Path::new("/") && program.starts_with(mounted) && image.is_file()).then_some(image)
}

fn folder_is_writable(image: &Path) -> bool {
    let Some(folder) = image
        .parent()
        .and_then(|folder| CString::new(folder.as_os_str().as_bytes()).ok())
    else {
        return false;
    };
    // SAFETY: the path is a valid string that ends with a zero byte.
    unsafe { libc::access(folder.as_ptr(), libc::W_OK | libc::X_OK) == 0 }
}

fn replace_image(image: &Path, package: &[u8]) -> io::Result<()> {
    let refused = || io::Error::from(io::ErrorKind::InvalidInput);
    let folder = image.parent().ok_or_else(refused)?;
    let name = image
        .file_name()
        .and_then(OsStr::to_str)
        .ok_or_else(refused)?;
    let mode = fs::metadata(image)?.mode() & 0o777;
    replace_file(folder, name, package, mode)?;
    File::open(folder)?.sync_all()
}

fn quietly(command: &mut Command) -> io::Result<std::process::ExitStatus> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
}

fn answer(code: Option<i32>) -> Result<(), String> {
    match code {
        Some(0) => Ok(()),
        Some(DISMISSED) => Err(CANCELLED.into()),
        Some(NOT_ALLOWED) => Err(NOT_ASKED.into()),
        _ => Err(NOT_INSTALLED.into()),
    }
}

struct PrivateFolder(PathBuf);

impl PrivateFolder {
    fn create(root: &Path) -> io::Result<Self> {
        let path = root.join(staging_name(""));
        DirBuilder::new().mode(0o700).create(&path)?;
        Ok(Self(path))
    }

    fn write(&self, name: &str, bytes: &[u8]) -> io::Result<PathBuf> {
        let path = self.0.join(name);
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)?;
        file.write_all(bytes)?;
        Ok(path)
    }
}

impl Drop for PrivateFolder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn hand_over(
    root: &Path,
    package: &[u8],
    manifest: &serde_json::Value,
) -> io::Result<PrivateFolder> {
    let folder = PrivateFolder::create(root)?;
    folder.write(MANIFEST_FILE, &serde_json::to_vec(manifest)?)?;
    folder.write(PACKAGE_FILE, package)?;
    Ok(folder)
}

pub fn install_as_administrator(
    arguments: &[std::ffi::OsString],
    installed: &str,
) -> Result<(), String> {
    let [_, folder] = arguments else {
        return Err(NOT_TRUSTED.into());
    };
    // SAFETY: geteuid cannot fail and touches no memory.
    if unsafe { libc::geteuid() } != 0 {
        return Err("Only an administrator can install an update.".into());
    }
    let package = Installed::ALL_PACKAGES
        .into_iter()
        .find(|package| package.owns_the_program())
        .ok_or(NOT_INSTALLED)?;
    let trust = updater::updater_trust()?;
    let (_folder, file) = take_over(
        Path::new(folder),
        &std::env::temp_dir(),
        &package,
        installed,
        &trust,
    )?;
    let finished = package
        .installer(&file)
        .and_then(|mut installer| installer.status().ok())
        .is_some_and(|status| status.success());
    finished.then_some(()).ok_or_else(|| NOT_INSTALLED.into())
}

fn take_over(
    handed_over: &Path,
    root: &Path,
    installed: &Installed,
    installed_version: &str,
    trust: &UpdaterTrust,
) -> Result<(PrivateFolder, PathBuf), String> {
    let read = |name: &str, most: u64| -> Result<Vec<u8>, String> {
        let mut bytes = Vec::new();
        File::open(handed_over.join(name))
            .and_then(|file| file.take(most.saturating_add(1)).read_to_end(&mut bytes))
            .map_err(|_| NOT_TRUSTED)?;
        (bytes.len() as u64 <= most)
            .then_some(bytes)
            .ok_or_else(|| NOT_TRUSTED.into())
    };
    let manifest = serde_json::from_slice(&read(MANIFEST_FILE, MAX_MANIFEST_BYTES)?)
        .map_err(|_| NOT_TRUSTED)?;
    let package = verify_linux_package(trust, &manifest, installed.format())?;
    if !is_newer_release(installed_version, &package.version) {
        return Err("This update is not newer than the installed Sesame.".into());
    }
    let bytes = read(PACKAGE_FILE, package.artifact.bytes)?;
    if !matches_receipt(&bytes, &package.artifact) {
        return Err(NOT_TRUSTED.into());
    }
    let folder = PrivateFolder::create(root).map_err(|_| NOT_PREPARED)?;
    let file = folder
        .write(&format!("sesame.{}", installed.format()), &bytes)
        .map_err(|_| NOT_PREPARED)?;
    Ok((folder, file))
}

#[cfg(test)]
#[path = "linux_update_tests.rs"]
mod tests;
