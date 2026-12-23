use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use serde::Serialize;
use sesame_platform::browser_host::{
    firefox_manifest_bytes, launcher_allowed, manifest_bytes, serve, HOST_NAME,
};

#[cfg(target_os = "linux")]
pub(crate) mod appimage;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(not(any(windows, target_os = "linux")))]
mod unsupported;
#[cfg(windows)]
mod windows;

#[cfg(windows)]
use windows::{
    commit, erase, launch_desktop_app, matches, plan, registry_keys, unsupported_error,
    verification_failed_code,
};
#[cfg(windows)]
pub use windows::{is_supported, HOST_FILE_NAME};

#[cfg(target_os = "linux")]
use linux::{
    commit, erase, launch_desktop_app, matches, plan, registry_keys, unsupported_error,
    verification_failed_code,
};
#[cfg(target_os = "linux")]
pub use linux::{is_supported, HOST_FILE_NAME};

#[cfg(not(any(windows, target_os = "linux")))]
use unsupported::{
    commit, erase, launch_desktop_app, matches, plan, registry_keys, unsupported_error,
    verification_failed_code,
};
#[cfg(not(any(windows, target_os = "linux")))]
pub use unsupported::{is_supported, HOST_FILE_NAME};

#[derive(Debug, Serialize, ts_rs::TS)]
#[ts(export, optional_fields)]
#[serde(rename_all = "camelCase")]
pub struct BrowserIntegrationStatus {
    supported: bool,
    host_available: bool,
    manifest_ready: bool,
    chrome_registered: bool,
    edge_registered: bool,
    firefox_registered: bool,
    ready: bool,
    served_elsewhere: bool,
    #[ts(
        type = "'ready' | 'hostMissing' | 'manifestMissing' | 'registrationMissing' | 'unsupported'"
    )]
    code: &'static str,
}

#[derive(Default)]
struct BrowserStatusInputs {
    supported: bool,
    host_available: bool,
    manifest_ready: bool,
    chrome_registered: bool,
    edge_registered: bool,
    firefox_registered: bool,
    served_elsewhere: bool,
}

struct RegistrationPlan {
    host: PathBuf,
    chrome: Vec<PathBuf>,
    edge: Vec<PathBuf>,
    firefox: Vec<PathBuf>,
}

struct RegistrationState {
    manifest_ready: bool,
    chrome_registered: bool,
    edge_registered: bool,
    firefox_registered: bool,
}

#[derive(Debug)]
pub struct RegistrationLocations {
    pub manifests: Vec<PathBuf>,
    pub registry_keys: Vec<&'static str>,
}

#[derive(Debug)]
pub struct RegistrationError {
    diagnostic_code: &'static str,
    message: &'static str,
}

impl RegistrationError {
    fn new(diagnostic_code: &'static str, message: &'static str) -> Self {
        Self {
            diagnostic_code,
            message,
        }
    }

    pub fn diagnostic_code(&self) -> &'static str {
        self.diagnostic_code
    }

    pub fn message(&self) -> &'static str {
        self.message
    }
}

pub fn install() -> Result<BrowserIntegrationStatus, RegistrationError> {
    install_registration()
}

pub fn repair() -> Result<BrowserIntegrationStatus, RegistrationError> {
    install_registration()
}

pub fn uninstall() -> Result<(), RegistrationError> {
    if !is_supported() {
        return Err(unsupported_error());
    }
    let locations = locations()?;
    erase_registration(&locations)
}

pub fn locations() -> Result<RegistrationLocations, RegistrationError> {
    if !is_supported() {
        return Err(unsupported_error());
    }
    let plan = plan()?;
    #[allow(unused_mut)]
    let mut manifests = manifest_paths(&plan);
    #[cfg(target_os = "linux")]
    manifests.extend(appimage::staged_files());
    Ok(RegistrationLocations {
        manifests,
        registry_keys: registry_keys().to_vec(),
    })
}

fn install_registration() -> Result<BrowserIntegrationStatus, RegistrationError> {
    if !is_supported() {
        return Err(unsupported_error());
    }
    #[cfg(target_os = "linux")]
    if appimage::running_from_appimage() {
        appimage::stage_running_app()?;
    }
    let plan = plan()?;
    if !plan.host.is_file() {
        return Err(RegistrationError::new(
            "registration_host_missing",
            "Sesame's browser helper is missing from this build.",
        ));
    }
    write_plan_manifests(&plan)?;
    commit(&plan)?;
    let status = status();
    if !status.ready {
        return Err(RegistrationError::new(
            verification_failed_code(),
            "Sesame could not verify its browser connection.",
        ));
    }
    Ok(status)
}

fn manifest_paths(plan: &RegistrationPlan) -> Vec<PathBuf> {
    plan.chrome
        .iter()
        .chain(&plan.edge)
        .chain(&plan.firefox)
        .cloned()
        .collect()
}

fn erase_registration(locations: &RegistrationLocations) -> Result<(), RegistrationError> {
    let cleanup_failed = || {
        RegistrationError::new(
            "registration_cleanup_failed",
            "Sesame could not remove its browser connection.",
        )
    };
    for path in &locations.manifests {
        match std::fs::remove_file(path) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(_) => return Err(cleanup_failed()),
        }
    }
    erase(&locations.registry_keys)
}

pub fn status() -> BrowserIntegrationStatus {
    if !is_supported() {
        return browser_status(BrowserStatusInputs::default());
    }
    let Ok(plan) = plan() else {
        return browser_status(BrowserStatusInputs {
            supported: true,
            ..Default::default()
        });
    };
    let RegistrationState {
        manifest_ready,
        chrome_registered,
        edge_registered,
        firefox_registered,
    } = matches(&plan);
    browser_status(BrowserStatusInputs {
        supported: true,
        host_available: plan.host.is_file(),
        manifest_ready,
        chrome_registered,
        edge_registered,
        firefox_registered,
        served_elsewhere: crate::browser_pipe::served_elsewhere(),
    })
}

pub fn run() {
    let mut args = std::env::args_os().skip(1);
    let first = args.next();
    match first.as_deref().and_then(|value| value.to_str()) {
        Some("unregister") => {
            finish_verb(uninstall(), "unregister_ok");
            return;
        }
        Some("register") => {
            finish_verb(install().map(|_| ()), "registration_ok");
            return;
        }
        _ => {}
    }
    crate::diagnostics::record_browser_host_process("host_started");
    let second = args.next();
    if !launcher_allowed(first.as_deref(), second.as_deref()) {
        crate::diagnostics::record_browser_host_process("host_origin_rejected");
        return;
    }
    let stdin = io::stdin();
    let stdout = io::stdout();
    match serve(stdin.lock(), stdout.lock(), launch_desktop_app) {
        Ok(response_count) if response_count > 0 => {
            crate::diagnostics::record_browser_host_process("host_response_sent")
        }
        Ok(_) => crate::diagnostics::record_browser_host_process("host_no_request"),
        Err(error) if error.kind() == ErrorKind::InvalidData => {
            crate::diagnostics::record_browser_host_process("host_protocol_error")
        }
        Err(_) => crate::diagnostics::record_browser_host_process("host_io_error"),
    }
}

fn finish_verb(result: Result<(), RegistrationError>, ok_code: &'static str) {
    let code = match &result {
        Ok(()) => ok_code,
        Err(error) => error.diagnostic_code(),
    };
    crate::diagnostics::record_browser_host_process(code);
    if result.is_err() {
        std::process::exit(1);
    }
}

fn manifest_write_failed<E>(_: E) -> RegistrationError {
    RegistrationError::new(
        "registration_manifest_failed",
        "Sesame could not save its browser connection.",
    )
}

fn write_manifest_file(path: &Path, bytes: &[u8]) -> Result<(), RegistrationError> {
    let folder = path.parent().ok_or_else(|| {
        RegistrationError::new(
            "registration_manifest_failed",
            "Sesame could not prepare its browser connection.",
        )
    })?;
    std::fs::create_dir_all(folder).map_err(manifest_write_failed)?;
    std::fs::write(path, bytes).map_err(manifest_write_failed)?;
    Ok(())
}

fn write_plan_manifests(plan: &RegistrationPlan) -> Result<(), RegistrationError> {
    let chromium_bytes = manifest_bytes(&plan.host).map_err(manifest_write_failed)?;
    let firefox_bytes = firefox_manifest_bytes(&plan.host).map_err(manifest_write_failed)?;
    for path in plan.chrome.iter().chain(&plan.edge) {
        write_manifest_file(path, &chromium_bytes)?;
    }
    for path in &plan.firefox {
        write_manifest_file(path, &firefox_bytes)?;
    }
    Ok(())
}

#[cfg(any(windows, target_os = "linux"))]
fn plan_registration(plan: &RegistrationPlan) -> (bool, bool, bool) {
    let chrome = plan
        .chrome
        .iter()
        .all(|target| manifest_matches(target, &plan.host));
    let edge = plan
        .edge
        .iter()
        .all(|target| manifest_matches(target, &plan.host));
    let firefox = plan
        .firefox
        .iter()
        .all(|target| firefox_manifest_matches(target, &plan.host));
    (chrome, edge, firefox)
}

fn browser_status(inputs: BrowserStatusInputs) -> BrowserIntegrationStatus {
    let BrowserStatusInputs {
        supported,
        host_available,
        manifest_ready,
        chrome_registered,
        edge_registered,
        firefox_registered,
        served_elsewhere,
    } = inputs;
    let ready = supported
        && host_available
        && manifest_ready
        && chrome_registered
        && edge_registered
        && firefox_registered;
    let code = if !supported {
        "unsupported"
    } else if !host_available {
        "hostMissing"
    } else if !manifest_ready {
        "manifestMissing"
    } else if !chrome_registered || !edge_registered || !firefox_registered {
        "registrationMissing"
    } else {
        "ready"
    };
    BrowserIntegrationStatus {
        supported,
        host_available,
        manifest_ready,
        chrome_registered,
        edge_registered,
        firefox_registered,
        ready,
        served_elsewhere,
        code,
    }
}

#[cfg(any(windows, target_os = "linux"))]
fn firefox_manifest_matches(manifest_path: &Path, host: &Path) -> bool {
    let Ok(bytes) = std::fs::read(manifest_path) else {
        return false;
    };
    let Ok(actual) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
        return false;
    };
    let Ok(expected) = firefox_manifest_bytes(host)
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes))
    else {
        return false;
    };
    actual == expected
}

#[cfg(any(windows, target_os = "linux"))]
fn manifest_matches(manifest_path: &Path, host: &Path) -> bool {
    let Ok(bytes) = std::fs::read(manifest_path) else {
        return false;
    };
    let Ok(actual) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
        return false;
    };
    let Ok(expected) =
        manifest_bytes(host).and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes))
    else {
        return false;
    };
    actual == expected
}

#[cfg(test)]
mod lifecycle_tests {
    use super::*;

    fn scratch_root(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "sesame-host-lifecycle-{}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("a scratch directory");
        root
    }

    #[test]
    fn cleanup_removes_every_manifest_and_tolerates_missing_ones() {
        let root = scratch_root("missing-tolerated");
        let written = root.join("written.json");
        let never_written = root.join("never-written.json");
        std::fs::write(&written, b"manifest").expect("a manifest");

        let locations = RegistrationLocations {
            manifests: vec![written.clone(), never_written],
            registry_keys: Vec::new(),
        };
        erase_registration(&locations).expect("cleanup succeeds");

        assert!(!written.exists());
    }

    #[test]
    fn cleanup_fails_when_a_manifest_cannot_be_removed() {
        let root = scratch_root("undeletable");
        let directory = root.join("a-directory");
        std::fs::create_dir_all(&directory).expect("a stand-in manifest");

        let locations = RegistrationLocations {
            manifests: vec![directory],
            registry_keys: Vec::new(),
        };
        assert!(erase_registration(&locations).is_err());
    }
}

#[cfg(test)]
mod served_elsewhere_tests {
    use super::*;

    fn registered() -> BrowserStatusInputs {
        BrowserStatusInputs {
            supported: true,
            host_available: true,
            manifest_ready: true,
            chrome_registered: true,
            edge_registered: true,
            firefox_registered: true,
            served_elsewhere: false,
        }
    }

    #[test]
    fn a_connection_that_another_sesame_holds_does_not_make_the_registration_look_broken() {
        let held = browser_status(BrowserStatusInputs {
            served_elsewhere: true,
            ..registered()
        });
        assert!(held.served_elsewhere);
        assert!(held.ready);
        assert_eq!(held.code, "ready");
    }

    #[test]
    fn a_registered_connection_that_nobody_else_holds_says_nothing_extra() {
        let free = browser_status(registered());
        assert!(!free.served_elsewhere);
        assert!(free.ready);
    }
}
