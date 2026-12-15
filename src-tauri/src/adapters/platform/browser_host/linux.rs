use std::path::PathBuf;

use super::{
    appimage, plan_registration, RegistrationError, RegistrationPlan, RegistrationState, HOST_NAME,
};

pub const HOST_FILE_NAME: &str = "sesame-browser-host";

fn installed_browser(path: &std::path::Path) -> Option<super::Browser> {
    use super::Browser;
    match path.to_str()? {
        "/opt/google/chrome/chrome"
        | "/usr/lib/chromium/chromium"
        | "/usr/lib/chromium/chrome"
        | "/usr/lib64/chromium-browser/chromium-browser"
        | "/usr/lib/chromium-browser/chromium-browser"
        | "/opt/microsoft/msedge/msedge"
        | "/opt/brave.com/brave/brave"
        | "/opt/vivaldi/vivaldi-bin"
        | "/opt/helium-browser-bin/helium"
        | "/opt/helium/helium" => Some(Browser::Chromium),
        "/usr/lib/firefox/firefox"
        | "/usr/lib/firefox/firefox-bin"
        | "/usr/lib64/firefox/firefox"
        | "/usr/lib64/firefox/firefox-bin"
        | "/usr/lib/firefox-esr/firefox-esr"
        | "/opt/firefox/firefox"
        | "/opt/firefox/firefox-bin" => Some(Browser::Firefox),
        _ => None,
    }
}

pub(super) fn launching_browser() -> Option<super::Browser> {
    use std::fs;
    use std::os::unix::fs::MetadataExt;
    let parent = unsafe { libc::getppid() };
    if parent <= 1 {
        return None;
    }
    let exe = format!("/proc/{parent}/exe");
    let path = fs::read_link(&exe).ok()?;
    let identity = fs::metadata(&exe).ok()?;
    let browser =
        installed_browser(&path).filter(|_| identity.uid() == 0 && identity.mode() & 0o022 == 0);
    #[cfg(all(feature = "wdio", debug_assertions))]
    let browser = if option_env!("SESAME_BROWSER_TEST_EXECUTABLE")
        .is_some_and(|p| path == std::path::Path::new(p))
    {
        Some(super::Browser::Chromium)
    } else {
        browser
    };
    let browser = browser?;
    let input = fs::read_link("/proc/self/fd/0").ok()?;
    let output = fs::read_link("/proc/self/fd/1").ok()?;
    let descriptors = fs::read_dir(format!("/proc/{parent}/fd"))
        .ok()?
        .flatten()
        .filter_map(|entry| fs::read_link(entry.path()).ok());
    browser_with_pipes(
        browser,
        input,
        output,
        descriptors,
        (parent, identity.dev(), identity.ino()),
        || {
            let current = fs::metadata(&exe).ok()?;
            Some((unsafe { libc::getppid() }, current.dev(), current.ino()))
        },
    )
}

fn browser_with_pipes(
    browser: super::Browser,
    input: PathBuf,
    output: PathBuf,
    descriptors: impl Iterator<Item = PathBuf>,
    original: (libc::pid_t, u64, u64),
    observe: impl FnOnce() -> Option<(libc::pid_t, u64, u64)>,
) -> Option<super::Browser> {
    if input == output
        || ![&input, &output]
            .iter()
            .all(|fd| fd.as_os_str().as_encoded_bytes().starts_with(b"pipe:["))
    {
        return None;
    }
    let mut reads = false;
    let mut writes = false;
    for pipe in descriptors {
        reads |= pipe == output;
        writes |= pipe == input;
        if reads && writes {
            return (observe()? == original).then_some(browser);
        }
    }
    None
}

pub fn is_supported() -> bool {
    true
}

pub fn unsupported_error() -> RegistrationError {
    RegistrationError::new(
        "registration_unsupported",
        "Browser connection requires an installed Linux package.",
    )
}

pub fn plan() -> Result<RegistrationPlan, RegistrationError> {
    let host = if appimage::running_from_appimage() {
        appimage::staged_host().ok_or_else(|| {
            RegistrationError::new(
                "registration_manifest_failed",
                "Sesame could not locate your home directory.",
            )
        })?
    } else {
        std::env::current_exe()
            .map(|executable| executable.with_file_name(HOST_FILE_NAME))
            .map_err(|_| {
                RegistrationError::new(
                    "registration_host_missing",
                    "Sesame could not locate its browser helper.",
                )
            })?
    };
    let home = std::env::var_os("HOME").map(PathBuf::from).ok_or_else(|| {
        RegistrationError::new(
            "registration_manifest_failed",
            "Sesame could not locate your home directory.",
        )
    })?;
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".config"));
    let file = format!("{HOST_NAME}.json");
    let chromium = |vendor: &str| config.join(vendor).join("NativeMessagingHosts").join(&file);
    Ok(RegistrationPlan {
        host,
        chrome: vec![
            chromium("google-chrome"),
            chromium("chromium"),
            chromium("net.imput.helium"),
            chromium("BraveSoftware/Brave-Browser"),
            chromium("vivaldi"),
        ],
        edge: vec![chromium("microsoft-edge")],
        firefox: vec![home
            .join(".mozilla")
            .join("native-messaging-hosts")
            .join(&file)],
    })
}

pub fn commit(_plan: &RegistrationPlan) -> Result<(), RegistrationError> {
    Ok(())
}

pub fn registry_keys() -> &'static [&'static str] {
    &[]
}

pub fn erase(_keys: &[&str]) -> Result<(), RegistrationError> {
    Ok(())
}

pub fn matches(plan: &RegistrationPlan) -> RegistrationState {
    let (chrome, edge, firefox) = plan_registration(plan);
    RegistrationState {
        manifest_ready: if appimage::running_from_appimage() {
            std::env::current_exe()
                .is_ok_and(|desktop| appimage::staged_host_matches(&plan.host, &desktop))
        } else {
            plan.host.is_file()
        },
        chrome_registered: chrome,
        edge_registered: edge,
        firefox_registered: firefox,
    }
}

pub fn verification_failed_code() -> &'static str {
    "registration_manifest_failed"
}

pub fn launch_desktop_app() -> bool {
    let Ok(host_executable) = std::env::current_exe() else {
        return false;
    };
    if let Some(app_image) = appimage::launch_target_beside(&host_executable) {
        return std::process::Command::new(app_image).spawn().is_ok();
    }
    let app_executable = host_executable.with_file_name("sesame");
    app_executable.is_file() && std::process::Command::new(app_executable).spawn().is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    use super::super::{manifest_matches, write_plan_manifests};

    #[test]
    fn a_browser_filename_outside_an_installation_is_not_a_browser() {
        assert!(installed_browser(std::path::Path::new("/tmp/chrome")).is_none());
        assert!(installed_browser(std::path::Path::new("/tmp/usr/lib/firefox/firefox")).is_none());
        assert!(matches!(
            installed_browser(std::path::Path::new("/opt/google/chrome/chrome")),
            Some(super::super::Browser::Chromium)
        ));
    }

    #[test]
    fn recognized_browser_must_keep_both_pipes_and_its_identity() {
        let browser = installed_browser(std::path::Path::new("/usr/lib/firefox/firefox")).unwrap();
        let original = (23, 10, 52);
        let check = |input: &str, output: &str, current| {
            browser_with_pipes(
                browser,
                input.into(),
                output.into(),
                ["pipe:[1]", "pipe:[2]", "/dev/null"]
                    .into_iter()
                    .map(PathBuf::from),
                original,
                || current,
            )
        };
        assert!(check("pipe:[1]", "pipe:[2]", Some(original)).is_some());
        for (input, output) in [
            ("pipe:[1]", "pipe:[1]"),
            ("pipe:[1]", "pipe:[3]"),
            ("pipe:[4]", "pipe:[2]"),
            ("/dev/null", "pipe:[2]"),
        ] {
            assert!(check(input, output, Some(original)).is_none());
        }
        for current in [
            None,
            Some((1, 10, 52)),
            Some((23, 11, 52)),
            Some((23, 10, 53)),
        ] {
            assert!(check("pipe:[1]", "pipe:[2]", current).is_none());
        }
    }

    fn scratch_plan(name: &str, host_file: &str) -> RegistrationPlan {
        let root =
            std::env::temp_dir().join(format!("sesame-host-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("a scratch directory");
        let manifest = format!("{HOST_NAME}.json");
        let chromium = |vendor: &str| {
            root.join(vendor)
                .join("NativeMessagingHosts")
                .join(&manifest)
        };
        RegistrationPlan {
            host: root.join(host_file),
            chrome: vec![chromium("google-chrome")],
            edge: vec![chromium("microsoft-edge")],
            firefox: vec![root
                .join(".mozilla")
                .join("native-messaging-hosts")
                .join(&manifest)],
        }
    }

    #[test]
    fn the_plan_registers_every_chromium_browser_it_supports() {
        let plan = plan().expect("a registration plan");
        let config = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                PathBuf::from(std::env::var_os("HOME").expect("a home directory")).join(".config")
            });
        let folders: Vec<_> = plan
            .chrome
            .iter()
            .filter_map(|path| path.parent()?.parent()?.strip_prefix(&config).ok())
            .map(|folder| folder.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            folders,
            [
                "google-chrome",
                "chromium",
                "net.imput.helium",
                "BraveSoftware/Brave-Browser",
                "vivaldi",
            ]
        );
        for path in &plan.chrome {
            assert_eq!(
                path.parent().and_then(|folder| folder.file_name()),
                Some(std::ffi::OsStr::new("NativeMessagingHosts"))
            );
            assert_eq!(
                path.file_name(),
                Some(std::ffi::OsStr::new(&format!("{HOST_NAME}.json")))
            );
        }
    }

    #[test]
    fn an_unwritten_plan_matches_no_browser() {
        let state = matches(&scratch_plan("unwritten", "sesame-browser-host"));
        assert!(!state.manifest_ready);
        assert!(!state.chrome_registered);
        assert!(!state.edge_registered);
        assert!(!state.firefox_registered);
    }

    #[test]
    fn a_committed_plan_matches_every_browser_it_named() {
        let plan = scratch_plan("committed", "sesame-browser-host");
        fs::write(&plan.host, b"host").expect("a placeholder host");
        write_plan_manifests(&plan).expect("manifests written");

        let state = matches(&plan);
        assert!(state.manifest_ready);
        assert!(state.chrome_registered);
        assert!(state.edge_registered);
        assert!(state.firefox_registered);
    }

    #[test]
    fn a_manifest_written_for_one_host_does_not_match_another() {
        let plan = scratch_plan("other-host", "sesame-browser-host");
        write_plan_manifests(&plan).expect("manifests written");

        assert!(manifest_matches(&plan.chrome[0], &plan.host));
        assert!(!manifest_matches(
            &plan.chrome[0],
            &plan.host.with_file_name("sesame-browser-host-impostor")
        ));
    }

    #[test]
    fn a_tampered_manifest_stops_matching() {
        let plan = scratch_plan("tampered", "sesame-browser-host");
        write_plan_manifests(&plan).expect("manifests written");
        assert!(matches(&plan).firefox_registered);

        fs::write(&plan.firefox[0], b"not json").expect("a tampered manifest");
        assert!(!matches(&plan).firefox_registered);
    }

    #[test]
    fn cleanup_targets_every_location_a_commit_wrote_and_spares_the_host() {
        use super::super::{erase_registration, manifest_paths, RegistrationLocations};

        let plan = scratch_plan("cleanup", "sesame-browser-host");
        fs::write(&plan.host, b"host").expect("a placeholder host");
        write_plan_manifests(&plan).expect("manifests written");
        assert!(matches(&plan).chrome_registered);

        let locations = RegistrationLocations {
            manifests: manifest_paths(&plan),
            registry_keys: registry_keys().to_vec(),
        };
        assert_eq!(
            locations.manifests.len(),
            plan.chrome.len() + plan.edge.len() + plan.firefox.len()
        );

        erase_registration(&locations).expect("cleanup succeeds");

        let state = matches(&plan);
        assert!(!state.chrome_registered);
        assert!(!state.edge_registered);
        assert!(!state.firefox_registered);
        assert!(plan.host.is_file());
    }
}
