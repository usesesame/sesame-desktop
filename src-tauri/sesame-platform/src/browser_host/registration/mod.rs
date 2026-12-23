use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use super::{firefox_manifest_bytes, launcher_allowed, manifest_bytes, serve, HOST_NAME};

#[cfg(target_os = "linux")]
pub mod appimage;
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RegistrationStatus {
    pub supported: bool,
    pub host_available: bool,
    pub manifest_ready: bool,
    pub chrome_registered: bool,
    pub edge_registered: bool,
    pub firefox_registered: bool,
}

impl RegistrationStatus {
    pub fn is_ready(&self) -> bool {
        self.supported
            && self.host_available
            && self.manifest_ready
            && self.chrome_registered
            && self.edge_registered
            && self.firefox_registered
    }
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

pub fn install() -> Result<(), RegistrationError> {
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
    if !status().is_ready() {
        return Err(RegistrationError::new(
            verification_failed_code(),
            "Sesame could not verify its browser connection.",
        ));
    }
    Ok(())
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

pub fn status() -> RegistrationStatus {
    let supported = is_supported();
    let Some(plan) = supported.then(plan).and_then(Result::ok) else {
        return RegistrationStatus {
            supported,
            ..Default::default()
        };
    };
    let RegistrationState {
        manifest_ready,
        chrome_registered,
        edge_registered,
        firefox_registered,
    } = matches(&plan);
    RegistrationStatus {
        supported,
        host_available: plan.host.is_file(),
        manifest_ready,
        chrome_registered,
        edge_registered,
        firefox_registered,
    }
}

pub fn run(record: fn(&'static str)) {
    let mut args = std::env::args_os().skip(1);
    let first = args.next();
    match first.as_deref().and_then(|value| value.to_str()) {
        Some("unregister") => {
            finish_verb(uninstall(), "unregister_ok", record);
            return;
        }
        Some("register") => {
            finish_verb(install(), "registration_ok", record);
            return;
        }
        _ => {}
    }
    record("host_started");
    let second = args.next();
    if !launcher_allowed(first.as_deref(), second.as_deref()) {
        record("host_origin_rejected");
        return;
    }
    let stdin = io::stdin();
    let stdout = io::stdout();
    match serve(stdin.lock(), stdout.lock(), launch_desktop_app) {
        Ok(response_count) if response_count > 0 => record("host_response_sent"),
        Ok(_) => record("host_no_request"),
        Err(error) if error.kind() == ErrorKind::InvalidData => record("host_protocol_error"),
        Err(_) => record("host_io_error"),
    }
}

fn finish_verb(
    result: Result<(), RegistrationError>,
    ok_code: &'static str,
    record: fn(&'static str),
) {
    let code = match &result {
        Ok(()) => ok_code,
        Err(error) => error.diagnostic_code(),
    };
    record(code);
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
