use super::{HOST_NAME, firefox_manifest_bytes, manifest_bytes};
use crate::{edition, host::HostCore};
use sesame_native_ui::backend::{BrowserFamily, BrowserProblem, Failure, Registration};
use sesame_platform::browser_host::registration as shared;
use std::fs;
use std::path::{Path, PathBuf};

#[cfg(windows)]
mod windows;

struct Manifest {
    family: BrowserFamily,
    path: PathBuf,
    bytes: Vec<u8>,
}

pub(super) fn ordinary(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|meta| {
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if meta.file_attributes() & 0x400 != 0 {
                return false;
            }
        }
        !meta.is_symlink()
    })
}

fn identical(path: &Path, bytes: &[u8]) -> bool {
    ordinary(path)
        && fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() == bytes.len() as u64)
        && fs::read(path).is_ok_and(|contents| contents == bytes)
}

struct Connection {
    helper: bool,
    listening: bool,
    elsewhere: bool,
    files: bool,
    unregistered: Vec<BrowserFamily>,
}

impl Connection {
    fn problem(self) -> Option<BrowserProblem> {
        Some(if !self.helper {
            BrowserProblem::HelperMissing
        } else if !self.listening && self.elsewhere {
            BrowserProblem::ServedElsewhere
        } else if !self.listening {
            BrowserProblem::Stopped
        } else if !self.files {
            BrowserProblem::Files
        } else if !self.unregistered.is_empty() {
            BrowserProblem::Registration(self.unregistered)
        } else {
            return None;
        })
    }
}

fn staged(profile: &Path, helper: &Path) -> bool {
    let Some(browser) = profile.parent().map(|parent| parent.join("browser")) else {
        return false;
    };
    [
        (
            browser.join("chromium").join("NativeMessagingHosts"),
            manifest_bytes(helper),
        ),
        (browser.join("firefox"), firefox_manifest_bytes(helper)),
    ]
    .into_iter()
    .all(|(folder, bytes)| {
        bytes.is_ok_and(|bytes| identical(&folder.join(format!("{HOST_NAME}.json")), &bytes))
    })
}

impl Manifest {
    fn load(profile: &Path, family: BrowserFamily) -> Option<Self> {
        let helper = edition::browser_helper(&std::env::current_exe().ok()?);
        if !helper.is_file() || !ordinary(&helper) {
            return None;
        }
        let browser = profile.parent()?.join("browser");
        let (dir, bytes) = match family {
            BrowserFamily::Firefox => (browser.join("firefox"), firefox_manifest_bytes(&helper)),
            _ => (
                browser.join("chromium").join("NativeMessagingHosts"),
                manifest_bytes(&helper),
            ),
        };
        let path = dir.join(format!("{HOST_NAME}.json"));
        let bytes = bytes.ok()?;
        if !dir
            .ancestors()
            .take_while(|ancestor| *ancestor != browser.parent().unwrap_or(&browser))
            .all(ordinary)
            || !identical(&path, &bytes)
        {
            return None;
        }
        Some(Self {
            family,
            path,
            bytes,
        })
    }
    fn status(&self) -> Registration {
        #[cfg(windows)]
        {
            windows::status(self)
        }
        #[cfg(target_os = "linux")]
        {
            self.profile_path(false)
                .map_or(Registration::Occupied, |path| {
                    match path.symlink_metadata() {
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                            Registration::Available
                        }
                        Ok(_) if identical(&path, &self.bytes) => Registration::Registered,
                        _ => Registration::Occupied,
                    }
                })
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        {
            Registration::Occupied
        }
    }
    #[cfg(target_os = "linux")]
    fn profile_path(&self, create: bool) -> Option<PathBuf> {
        use std::{
            os::unix::fs::{DirBuilderExt, MetadataExt},
            path::Component,
        };
        let home = std::env::home_dir()?;
        let root = home.canonicalize().ok()?;
        let profile = match self.family {
            BrowserFamily::Firefox => PathBuf::from(".mozilla"),
            family => {
                let vendor = match family {
                    BrowserFamily::Chrome => "google-chrome",
                    BrowserFamily::Chromium => "chromium",
                    BrowserFamily::Edge => "microsoft-edge",
                    BrowserFamily::Brave => "BraveSoftware/Brave-Browser",
                    BrowserFamily::Vivaldi => "vivaldi",
                    BrowserFamily::Helium => "net.imput.helium",
                    BrowserFamily::Firefox => return None,
                };
                let config = std::env::var_os("XDG_CONFIG_HOME")
                    .map(PathBuf::from)
                    .filter(|p| p.is_absolute())
                    .unwrap_or_else(|| home.join(".config"));
                config.strip_prefix(&home).ok()?.join(vendor)
            }
        };
        let owned = |path: &Path| {
            path.symlink_metadata().is_ok_and(|m| {
                m.is_dir() && m.uid() == unsafe { libc::geteuid() } && m.mode() & 0o022 == 0
            })
        };
        let mut path = root;
        if !owned(&path) {
            return None;
        }
        for part in profile.components() {
            let Component::Normal(name) = part else {
                return None;
            };
            path.push(name);
            if !owned(&path) {
                return None;
            }
        }
        path.push(if self.family == BrowserFamily::Firefox {
            "native-messaging-hosts"
        } else {
            "NativeMessagingHosts"
        });
        if !path.try_exists().ok()? && !path.is_symlink() {
            if create {
                fs::DirBuilder::new().mode(0o700).create(&path).ok()?
            }
        } else if !owned(&path) {
            return None;
        }
        Some(path.join(format!("{HOST_NAME}.json")))
    }
    fn update(&self, enable: bool) -> Result<(), Failure> {
        let expected = if enable {
            Registration::Available
        } else {
            Registration::Registered
        };
        if self.status() != expected || !identical(&self.path, &self.bytes) {
            return Err(Failure::Conflict);
        }
        #[cfg(target_os = "linux")]
        {
            use std::io::Write;
            use std::os::unix::fs::OpenOptionsExt;
            let path = self.profile_path(enable).ok_or(Failure::Storage)?;
            if enable {
                let temp =
                    path.with_file_name(format!(".sesame-{}", sesame_app::vault::random_id()));
                let mut file = fs::OpenOptions::new()
                    .create_new(true)
                    .write(true)
                    .mode(0o600)
                    .open(&temp)
                    .map_err(|_| Failure::Storage)?;
                let saved = file
                    .write_all(&self.bytes)
                    .and_then(|_| file.sync_all())
                    .and_then(|_| fs::hard_link(&temp, &path));
                let _ = fs::remove_file(temp);
                saved.map_err(|_| Failure::Storage)?;
            } else {
                if !identical(&path, &self.bytes) {
                    return Err(Failure::Conflict);
                }
                fs::remove_file(path).map_err(|_| Failure::Storage)?;
            }
        }
        #[cfg(windows)]
        windows::update(self, enable)?;
        if self.status()
            == if enable {
                Registration::Registered
            } else {
                Registration::Available
            }
        {
            Ok(())
        } else {
            Err(Failure::Conflict)
        }
    }
}

impl HostCore {
    pub(crate) fn browser_problem(&self) -> Option<BrowserProblem> {
        let helper = edition::browser_helper(&std::env::current_exe().ok()?);
        let listening = self.bridge.browser_ready();
        let mut connection = Connection {
            helper: helper.is_file(),
            listening,
            elsewhere: sesame_platform::browser_pipe::served_elsewhere(),
            files: true,
            unregistered: Vec::new(),
        };
        if connection.helper && listening && edition::INSTALLED {
            let status = shared::status();
            connection.files = status.manifest_ready;
            connection.unregistered = [
                (BrowserFamily::Firefox, status.firefox_registered),
                (BrowserFamily::Chrome, status.chrome_registered),
                (BrowserFamily::Edge, status.edge_registered),
            ]
            .into_iter()
            .filter_map(|(family, registered)| (!registered).then_some(family))
            .collect();
        } else if connection.helper && listening {
            connection.files = staged(self.paths().data_dir(), &helper);
        }
        connection.problem()
    }

    pub(crate) fn repair_browser(&self) -> Result<(), Failure> {
        if !self
            .browser_problem()
            .is_some_and(|problem| problem.can_repair())
        {
            return Err(Failure::Conflict);
        }
        if edition::INSTALLED {
            return shared::install().map_err(|error| Failure::Said(error.message().into()));
        }
        let executable = std::env::current_exe().map_err(|_| Failure::Storage)?;
        super::stage_manifests(
            self.paths().data_dir(),
            &edition::browser_helper(&executable),
        )
        .map_err(|error| Failure::Said(error.into()))
    }

    pub(crate) fn registrations(&self) -> Vec<(BrowserFamily, Registration)> {
        if edition::INSTALLED || !self.bridge.browser_ready() {
            return Vec::new();
        }
        let families = [
            BrowserFamily::Firefox,
            BrowserFamily::Chrome,
            BrowserFamily::Edge,
            #[cfg(target_os = "linux")]
            BrowserFamily::Chromium,
            #[cfg(target_os = "linux")]
            BrowserFamily::Brave,
            #[cfg(target_os = "linux")]
            BrowserFamily::Vivaldi,
            #[cfg(target_os = "linux")]
            BrowserFamily::Helium,
        ];
        families
            .into_iter()
            .filter_map(|family| {
                let manifest = Manifest::load(self.paths().data_dir(), family)?;
                #[cfg(target_os = "linux")]
                manifest.profile_path(false)?;
                Some((family, manifest.status()))
            })
            .collect()
    }
    pub(crate) fn register_browser(
        &self,
        family: BrowserFamily,
        enable: bool,
    ) -> Result<(), Failure> {
        if !self.bridge.browser_ready()
            || self
                .pairings
                .enrollment(&self.state)
                .map_err(|_| Failure::Storage)?
                .is_some()
        {
            return Err(Failure::Conflict);
        }
        if edition::INSTALLED {
            return Err(Failure::Conflict);
        }
        Manifest::load(self.paths().data_dir(), family)
            .ok_or(Failure::Conflict)?
            .update(enable)
    }
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn registration_preserves_foreign_files_and_refuses_links() {
    use crate::tests::test_profile::TempDataDir;
    use std::{env, os::unix::fs::symlink, process::Command};
    const CHILD: &str = "SESAME_REGISTRATION_TEST_HOME";
    let Some(sandbox) = env::var_os(CHILD) else {
        let home = TempDataDir::new("registration");
        let run = Command::new(env::current_exe().unwrap())
            .env_clear()
            .env("HOME", &home.0)
            .env(CHILD, &home.0)
            .current_dir(&home.0)
            .arg("--exact")
            .arg(std::thread::current().name().unwrap())
            .status()
            .unwrap();
        assert!(run.success());
        assert!(home.0.join("checked").exists());
        return;
    };
    let home = PathBuf::from(sandbox);
    assert_eq!(env::home_dir().unwrap(), home);
    assert_eq!(env::current_dir().unwrap(), home);
    assert!(home.read_dir().unwrap().next().is_none());
    fs::create_dir_all(home.join(".config/chromium")).unwrap();
    let manifest = Manifest {
        family: BrowserFamily::Chromium,
        path: home.join("source"),
        bytes: b"fictional manifest".to_vec(),
    };
    fs::write(&manifest.path, &manifest.bytes).unwrap();
    assert!(manifest.status() == Registration::Available);
    manifest.update(true).unwrap();
    assert!(manifest.status() == Registration::Registered);
    let path = manifest.profile_path(false).unwrap();
    assert!(path.starts_with(&home));
    manifest.update(false).unwrap();
    fs::write(&path, "other program").unwrap();
    assert!(manifest.status() == Registration::Occupied);
    for enable in [true, false] {
        assert!(manifest.update(enable).is_err());
    }
    assert_eq!(fs::read_to_string(&path).unwrap(), "other program");
    fs::remove_file(&path).unwrap();
    symlink(&manifest.path, &path).unwrap();
    assert!(manifest.status() == Registration::Occupied);
    assert!(manifest.update(false).is_err());
    assert!(path.is_symlink());
    fs::remove_file(&path).unwrap();
    let hosts = path.parent().unwrap();
    fs::remove_dir(hosts).unwrap();
    symlink(&home, hosts).unwrap();
    assert!(manifest.update(true).is_err());
    assert!(!path.exists());
    fs::File::create_new(home.join("checked")).unwrap();
}

#[cfg(test)]
#[test]
fn each_browser_problem_is_named_in_the_order_it_must_be_fixed() {
    use BrowserProblem::*;
    let problem = |helper, listening, elsewhere, files, unregistered: &[BrowserFamily]| {
        Connection {
            helper,
            listening,
            elsewhere,
            files,
            unregistered: unregistered.to_vec(),
        }
        .problem()
    };
    let edge = [BrowserFamily::Edge];
    assert_eq!(
        problem(false, false, true, false, &edge),
        Some(HelperMissing)
    );
    assert_eq!(problem(true, false, true, true, &[]), Some(ServedElsewhere));
    assert_eq!(problem(true, false, false, true, &[]), Some(Stopped));
    assert_eq!(problem(true, true, true, false, &edge), Some(Files));
    let unregistered = problem(true, true, false, true, &edge).unwrap();
    assert_eq!(unregistered, Registration(edge.to_vec()));
    assert!(unregistered.can_repair() && Files.can_repair());
    assert!(!HelperMissing.can_repair() && !ServedElsewhere.can_repair() && !Stopped.can_repair());
    assert_eq!(problem(true, true, true, true, &[]), None);
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn changed_browser_files_are_noticed_and_written_again() {
    use crate::tests::test_profile::TempDataDir;
    let root = TempDataDir::new("browser-files");
    let profile = root.0.join("profile");
    let helper = root.0.join("helper");
    assert!(!staged(&profile, &helper));
    super::stage_manifests(&profile, &helper).unwrap();
    assert!(staged(&profile, &helper));
    let file = root
        .0
        .join("browser/firefox")
        .join(format!("{HOST_NAME}.json"));
    fs::write(&file, "{}").unwrap();
    assert!(!staged(&profile, &helper));
    super::stage_manifests(&profile, &helper).unwrap();
    assert!(staged(&profile, &helper));
    fs::remove_file(&file).unwrap();
    std::os::unix::fs::symlink(&helper, &file).unwrap();
    assert!(!staged(&profile, &helper));
    assert!(super::stage_manifests(&profile, &helper).is_err());
}
