use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};

use serde::Serialize;
use zeroize::Zeroizing;

use crate::browser_protocol::{
    supported_protocol_version, BrowserRequest, BrowserResponse, MAX_NATIVE_MESSAGE_BYTES,
};

const HOST_NAME: &str = "app.usesesame.browser";
const TRUSTED_CHROMIUM_EXTENSION_IDS: &[&str] = &[
    "idbkfhhjnniibleeanchljhakfhecnlg",
    "aodkkjabifjcbppgccgjidcmaiamddla",
];
const PINNED_FIREFOX_EXTENSION_ID: &str = "sesame@usesesame.app";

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
    match serve(stdin.lock(), stdout.lock()) {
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

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Browser {
    Chromium,
    Firefox,
}

fn launcher_allowed(first: Option<&std::ffi::OsStr>, second: Option<&std::ffi::OsStr>) -> bool {
    #[cfg(target_os = "linux")]
    let browser = linux::launching_browser();
    #[cfg(windows)]
    let browser = crate::browser_pipe::launching_browser();
    #[cfg(not(any(windows, target_os = "linux")))]
    let browser = None;
    allowed_arguments(browser, first, second)
}

fn allowed_arguments(
    browser: Option<Browser>,
    first: Option<&std::ffi::OsStr>,
    second: Option<&std::ffi::OsStr>,
) -> bool {
    match browser {
        Some(Browser::Chromium) => launcher_origin_allowed(first),
        Some(Browser::Firefox) => firefox_launcher_allowed(second),
        None => false,
    }
}

fn firefox_launcher_allowed(extension_id: Option<&std::ffi::OsStr>) -> bool {
    extension_id.is_some_and(|value| value == std::ffi::OsStr::new(PINNED_FIREFOX_EXTENSION_ID))
}

fn launcher_origin_allowed(origin: Option<&std::ffi::OsStr>) -> bool {
    // Chrome registers the origin with a trailing slash but launches it bare; accept only those two spellings.
    origin.is_some_and(|value| {
        TRUSTED_CHROMIUM_EXTENSION_IDS.iter().any(|id| {
            let bare = format!("chrome-extension://{id}");
            value == std::ffi::OsStr::new(&bare)
                || value == std::ffi::OsStr::new(&format!("{bare}/"))
        })
    })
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

fn manifest_bytes(host: &Path) -> Result<Vec<u8>, serde_json::Error> {
    serde_json::to_vec_pretty(&serde_json::json!({
        "name": HOST_NAME,
        "description": "Sesame Browser Helper native host",
        "path": host,
        "type": "stdio",
        "allowed_origins": TRUSTED_CHROMIUM_EXTENSION_IDS
            .iter()
            .map(|id| format!("chrome-extension://{id}/"))
            .collect::<Vec<_>>()
    }))
}

fn firefox_manifest_bytes(host: &Path) -> Result<Vec<u8>, serde_json::Error> {
    serde_json::to_vec_pretty(&serde_json::json!({
        "name": HOST_NAME,
        "description": "Sesame Browser Helper native host",
        "path": host,
        "type": "stdio",
        "allowed_extensions": [PINNED_FIREFOX_EXTENSION_ID]
    }))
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

fn serve<R: Read, W: Write>(mut input: R, mut output: W) -> io::Result<usize> {
    serve_with_relay(&mut input, &mut output, desktop_response)
}

fn serve_with_relay<R, W, F>(input: &mut R, output: &mut W, mut relay: F) -> io::Result<usize>
where
    R: Read,
    W: Write,
    F: FnMut(&BrowserRequest) -> BrowserResponse,
{
    let mut response_count = 0;
    loop {
        let mut size_bytes = [0_u8; 4];
        match input.read_exact(&mut size_bytes) {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::UnexpectedEof => return Ok(response_count),
            Err(error) => return Err(error),
        }
        let size = u32::from_le_bytes(size_bytes) as usize;
        if size == 0 || size > crate::browser_pipe::MAX_PIPE_MESSAGE_BYTES {
            return Err(io::Error::new(
                ErrorKind::InvalidData,
                "invalid native message size",
            ));
        }
        let mut payload = Zeroizing::new(vec![0_u8; size]);
        input.read_exact(&mut payload)?;
        if crate::browser_pairing::is_frame(&payload) {
            let bytes = crate::browser_pipe::request(&payload)
                .unwrap_or_else(|_| Zeroizing::new(crate::browser_pairing::offline()));
            if !crate::browser_pairing::valid_reply(&bytes) {
                return Err(io::Error::new(
                    ErrorKind::InvalidData,
                    "invalid paired response",
                ));
            }
            output.write_all(&(bytes.len() as u32).to_le_bytes())?;
            output.write_all(&bytes)?;
            output.flush()?;
            response_count += 1;
            continue;
        }
        if size > MAX_NATIVE_MESSAGE_BYTES {
            return Err(io::Error::new(
                ErrorKind::InvalidData,
                "invalid native message size",
            ));
        }
        let request = match serde_json::from_slice::<BrowserRequest>(&payload) {
            Ok(request) => request,
            Err(_) => {
                return Err(io::Error::new(
                    ErrorKind::InvalidData,
                    "invalid native message",
                ));
            }
        };
        if !supported_protocol_version(&request.message_type, request.version) {
            write_message(
                output,
                &BrowserResponse::error_for(&request, "Unsupported protocol version."),
            )?;
            response_count += 1;
            continue;
        }
        if !request.validate() {
            write_message(
                output,
                &BrowserResponse::error_for(&request, "Invalid browser request."),
            )?;
            response_count += 1;
            continue;
        }

        // This process never opens a vault or derives a key; it relays the broker's closed schema.
        let response = relay(&request);
        if !response.validate_for(&request) {
            return Err(io::Error::new(
                ErrorKind::InvalidData,
                "invalid desktop broker response",
            ));
        }
        write_message(output, &response)?;
        response_count += 1;
    }
}

fn desktop_response(request: &BrowserRequest) -> BrowserResponse {
    public_response(request, crate::browser_pipe::request)
}

fn public_response(
    request: &BrowserRequest,
    send: impl FnOnce(&[u8]) -> io::Result<Zeroizing<Vec<u8>>>,
) -> BrowserResponse {
    if !crate::browser_pairing::public(request) {
        return BrowserResponse::error_for(request, "Invalid browser request.");
    }
    let request_bytes = match request.to_zeroizing_bytes() {
        Ok(bytes) if !bytes.is_empty() && bytes.len() <= MAX_NATIVE_MESSAGE_BYTES => bytes,
        _ => return unavailable_without_desktop(request),
    };
    let response_bytes = match send(&request_bytes) {
        Ok(bytes) => bytes,
        Err(_) => return unavailable_without_desktop(request),
    };
    match serde_json::from_slice::<BrowserResponse>(&response_bytes) {
        Ok(response) if response.validate_for(request) => response,
        _ => unavailable_without_desktop(request),
    }
}

fn unavailable_without_desktop(request: &BrowserRequest) -> BrowserResponse {
    match request.message_type.as_str() {
        "capabilities" => BrowserResponse::capabilities_for(request, false, None),
        "activate" => BrowserResponse::activated(&request.request_id, launch_desktop_app()),
        "identity" => {
            BrowserResponse::identity_unavailable(&request.request_id, "desktopUnavailable")
        }
        "save" => BrowserResponse::save_unavailable(&request.request_id, "desktopUnavailable"),
        "card" => BrowserResponse::card_unavailable(&request.request_id, "desktopUnavailable"),
        "totp" => BrowserResponse::totp_unavailable(&request.request_id, "desktopUnavailable"),
        "change" | "create" | "pending" => {
            BrowserResponse::operation_unavailable(request, "desktopUnavailable")
        }
        _ => BrowserResponse::unavailable(request, "desktopUnavailable"),
    }
}

fn write_message<W: Write>(output: &mut W, response: &BrowserResponse) -> io::Result<()> {
    let bytes = response.to_zeroizing_bytes().map_err(|_| {
        io::Error::new(
            ErrorKind::InvalidData,
            "native response could not be encoded",
        )
    })?;
    if bytes.is_empty() || bytes.len() > MAX_NATIVE_MESSAGE_BYTES {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            "native response too large",
        ));
    }
    output.write_all(&(bytes.len() as u32).to_le_bytes())?;
    output.write_all(&bytes)?;
    output.flush()
}

#[cfg(test)]
mod launcher_tests {
    use super::*;
    use std::ffi::OsStr;

    #[test]
    fn public_ids_do_not_authorize_a_non_browser_launcher() {
        for id in TRUSTED_CHROMIUM_EXTENSION_IDS {
            let origin = format!("chrome-extension://{id}/");
            assert!(!launcher_allowed(Some(OsStr::new(&origin)), None));
        }
        assert!(!launcher_allowed(
            Some(OsStr::new("host.json")),
            Some(OsStr::new(PINNED_FIREFOX_EXTENSION_ID))
        ));
    }

    #[test]
    fn one_browser_cannot_supply_the_other_browsers_argument() {
        let origin = format!("chrome-extension://{}/", TRUSTED_CHROMIUM_EXTENSION_IDS[0]);
        assert!(!allowed_arguments(
            Some(Browser::Firefox),
            Some(OsStr::new(&origin)),
            None
        ));
        assert!(!allowed_arguments(
            Some(Browser::Chromium),
            Some(OsStr::new("host.json")),
            Some(OsStr::new(PINNED_FIREFOX_EXTENSION_ID))
        ));
    }

    #[test]
    fn every_trusted_chromium_origin_is_accepted_bare_and_with_a_slash() {
        for id in TRUSTED_CHROMIUM_EXTENSION_IDS {
            let bare = format!("chrome-extension://{id}");
            assert!(allowed_arguments(
                Some(Browser::Chromium),
                Some(OsStr::new(&bare)),
                None
            ));
            assert!(allowed_arguments(
                Some(Browser::Chromium),
                Some(OsStr::new(&format!("{bare}/"))),
                None
            ));
        }
    }

    #[test]
    fn the_side_loaded_and_the_store_extension_are_the_only_trusted_chromium_ids() {
        let expected = [
            "idbkfhhjnniibleeanchljhakfhecnlg",
            "aodkkjabifjcbppgccgjidcmaiamddla",
        ];
        assert_eq!(TRUSTED_CHROMIUM_EXTENSION_IDS, &expected[..]);
        for id in expected {
            let bare = format!("chrome-extension://{id}");
            assert!(allowed_arguments(
                Some(Browser::Chromium),
                Some(OsStr::new(&bare)),
                None
            ));
            assert!(allowed_arguments(
                Some(Browser::Chromium),
                Some(OsStr::new(&format!("{bare}/"))),
                None
            ));
        }
    }

    #[test]
    fn an_unrelated_chromium_id_is_refused_even_with_the_right_shape() {
        for id in [
            "aaaabbbbccccddddeeeeffffgggghhhh",
            "aodkkjabifjcbppgccgjidcmaiamddlb",
            "bodkkjabifjcbppgccgjidcmaiamddla",
        ] {
            assert!(!allowed_arguments(
                Some(Browser::Chromium),
                Some(OsStr::new(&format!("chrome-extension://{id}"))),
                None
            ));
        }
    }

    #[test]
    fn trusted_chromium_ids_are_exact_unique_extension_ids() {
        let mut seen = std::collections::HashSet::new();
        for id in TRUSTED_CHROMIUM_EXTENSION_IDS {
            assert_eq!(id.len(), 32, "{id} is not 32 characters");
            assert!(
                id.bytes().all(|byte| (b'a'..=b'p').contains(&byte)),
                "{id} has characters outside a to p"
            );
            assert!(seen.insert(*id), "{id} is listed twice");
        }
    }

    #[test]
    fn near_miss_chromium_origins_are_refused() {
        for id in TRUSTED_CHROMIUM_EXTENSION_IDS {
            let upper = format!("chrome-extension://{}", id.to_uppercase());
            let truncated = format!("chrome-extension://{}", &id[..31]);
            let extended = format!("chrome-extension://{id}a");
            let with_path = format!("chrome-extension://{id}/popup.html");
            let double_slash = format!("chrome-extension://{id}//");
            let other_scheme = format!("moz-extension://{id}");
            let https = format!("https://{id}");
            let bare_id = (*id).to_string();
            let suffixed = format!("chrome-extension://{id}.example.test");
            let wildcard = "chrome-extension://*".to_string();
            let empty = String::new();
            for candidate in [
                upper,
                truncated,
                extended,
                with_path,
                double_slash,
                other_scheme,
                https,
                bare_id,
                suffixed,
                wildcard,
                empty,
            ] {
                assert!(
                    !allowed_arguments(Some(Browser::Chromium), Some(OsStr::new(&candidate)), None),
                    "{candidate} was accepted"
                );
            }
        }
    }

    /// Firefox passes the manifest path first and the extension id second.
    #[test]
    fn the_pinned_firefox_extension_id_is_accepted_in_the_second_argument() {
        assert!(allowed_arguments(
            Some(Browser::Firefox),
            Some(OsStr::new(
                r"C:\Users\someone\AppData\Local\Sesame\host.json"
            )),
            Some(OsStr::new(PINNED_FIREFOX_EXTENSION_ID)),
        ));
    }

    #[test]
    fn another_extension_is_refused_in_either_position() {
        assert!(!allowed_arguments(
            Some(Browser::Chromium),
            Some(OsStr::new(
                "chrome-extension://aaaabbbbccccddddeeeeffffgggghhhh"
            )),
            None
        ));
        assert!(!allowed_arguments(
            Some(Browser::Firefox),
            Some(OsStr::new("/path/to/host.json")),
            Some(OsStr::new("someone-else@example.test")),
        ));
    }

    #[test]
    fn a_launch_with_no_arguments_is_refused() {
        assert!(!allowed_arguments(Some(Browser::Chromium), None, None));
    }

    /// The firefox id must not be honoured where Chromium states its origin.
    #[test]
    fn the_firefox_id_is_not_accepted_in_the_chromium_position() {
        assert!(!allowed_arguments(
            Some(Browser::Chromium),
            Some(OsStr::new(PINNED_FIREFOX_EXTENSION_ID)),
            None
        ));
    }
}

#[cfg(test)]
mod manifest_tests {
    use super::*;

    #[test]
    fn the_chromium_manifest_pins_the_host_and_each_trusted_origin() {
        let bytes = manifest_bytes(Path::new("/opt/sesame/sesame-browser-host")).unwrap();
        let manifest: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(manifest["name"], HOST_NAME);
        assert_eq!(manifest["path"], "/opt/sesame/sesame-browser-host");
        assert_eq!(manifest["type"], "stdio");
        assert_eq!(
            manifest["allowed_origins"],
            serde_json::json!(TRUSTED_CHROMIUM_EXTENSION_IDS
                .iter()
                .map(|id| format!("chrome-extension://{id}/"))
                .collect::<Vec<_>>())
        );
    }

    #[test]
    fn the_firefox_manifest_names_the_pinned_extension() {
        let bytes = firefox_manifest_bytes(Path::new("/opt/sesame/sesame-browser-host")).unwrap();
        let manifest: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(manifest["name"], HOST_NAME);
        assert_eq!(manifest["type"], "stdio");
        assert_eq!(
            manifest["allowed_extensions"],
            serde_json::json!([PINNED_FIREFOX_EXTENSION_ID])
        );
        assert!(manifest.get("allowed_origins").is_none());
    }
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

    #[test]
    fn the_verb_words_are_never_valid_launcher_arguments() {
        assert!(!allowed_arguments(
            Some(Browser::Chromium),
            Some(std::ffi::OsStr::new("register")),
            None
        ));
        assert!(!allowed_arguments(
            Some(Browser::Chromium),
            Some(std::ffi::OsStr::new("unregister")),
            None
        ));
    }
}

#[cfg(test)]
mod boundary_tests {
    use super::*;

    fn request(message_type: &str) -> BrowserRequest {
        let version = match message_type {
            "fill" => crate::browser_protocol::LOOKALIKE_PROTOCOL_VERSION,
            "card" => crate::browser_protocol::CARD_PROTOCOL_VERSION,
            "totp" => crate::browser_protocol::TOTP_PROTOCOL_VERSION,
            "change" | "create" | "pending" => {
                crate::browser_protocol::PENDING_PASSWORD_PROTOCOL_VERSION
            }
            _ => crate::browser_protocol::PROTOCOL_VERSION,
        };
        let generates = matches!(message_type, "change" | "create");
        BrowserRequest {
            version,
            message_type: message_type.to_string(),
            request_id: "request-1".to_string(),
            origin: Some("https://example.test".to_string()),
            fields: if message_type == "identity" {
                Some("email".to_string())
            } else if message_type == "card" {
                Some("number".to_string())
            } else {
                None
            },
            username: None,
            password: (message_type == "save").then(|| "fictional-password".to_string()),
            title: None,
            kind: (message_type == "save").then(|| "new".to_string()),
            style: generates.then(|| "characters".to_string()),
            size: generates.then_some(20),
            handle: (message_type == "pending")
                .then(|| "fictional-handle-for-examples-only-AAAAAAAA".to_string()),
            action: (message_type == "pending").then(|| "filled".to_string()),
        }
    }

    #[test]
    fn unavailable_fallbacks_carry_the_request_type() {
        for (message_type, expected) in [
            ("identity", "identity-unavailable"),
            ("save", "save-unavailable"),
            ("fill", "fill-unavailable"),
            ("card", "card-unavailable"),
            ("totp", "totp-unavailable"),
            ("change", "change-unavailable"),
            ("create", "create-unavailable"),
            ("pending", "pending-unavailable"),
        ] {
            let request = request(message_type);
            assert!(request.validate(), "{message_type} request validates");
            let response = unavailable_without_desktop(&request);
            assert_eq!(response.message_type, expected);
            assert!(
                response.validate_for(&request),
                "{expected} binds to its request"
            );
        }
    }

    fn frame(payload: &[u8]) -> Vec<u8> {
        let mut framed = (payload.len() as u32).to_le_bytes().to_vec();
        framed.extend_from_slice(payload);
        framed
    }

    fn decode_frame(bytes: &[u8]) -> BrowserResponse {
        let size = u32::from_le_bytes(bytes[..4].try_into().expect("a frame size")) as usize;
        serde_json::from_slice(&bytes[4..4 + size]).expect("a framed response")
    }

    fn v3_fill_request() -> BrowserRequest {
        BrowserRequest {
            version: crate::browser_protocol::FILL_MATCH_PROTOCOL_VERSION,
            message_type: "fill".to_string(),
            request_id: "fill-3-1".to_string(),
            origin: Some("https://example.test".to_string()),
            fields: None,
            username: None,
            password: None,
            title: None,
            kind: None,
            style: None,
            size: None,
            handle: None,
            action: None,
        }
    }

    #[test]
    fn a_legacy_save_never_reaches_the_pipe() {
        let request = crate::browser_fill::parse_pipe_request(br#"{"version":1,"type":"save","requestId":"fictional-save","kind":"new","origin":"https://example.test","password":"fictional-secret"}"#).unwrap();
        let response = public_response(&request, |_| panic!("plaintext save reached the pipe"));
        assert!(response.validate_for(&request));
        assert_eq!(response.message_type, "error");
    }

    #[test]
    fn a_version_three_fill_is_refused_by_the_host_relay() {
        let request = v3_fill_request();
        let input = frame(&serde_json::to_vec(&request).expect("the request encodes")).to_vec();
        let mut output = Vec::new();
        let response_count =
            serve_with_relay(&mut input.as_slice(), &mut output, |_| unreachable!())
                .expect("the host answers an unsupported version");

        assert_eq!(response_count, 1);
        let response = decode_frame(&output);
        assert_eq!(
            response.version,
            crate::browser_protocol::FILL_MATCH_PROTOCOL_VERSION
        );
        assert_eq!(response.message_type, "error");
        assert_eq!(
            response.message.as_deref(),
            Some("Unsupported protocol version.")
        );
    }

    fn v4_totp_request() -> BrowserRequest {
        BrowserRequest {
            version: crate::browser_protocol::TOTP_PROTOCOL_VERSION,
            message_type: "totp".to_string(),
            request_id: "totp-4-1".to_string(),
            origin: Some("https://example.test".to_string()),
            fields: None,
            username: None,
            password: None,
            title: None,
            kind: None,
            style: None,
            size: None,
            handle: None,
            action: None,
        }
    }

    #[test]
    fn a_version_four_totp_survives_the_host_relay() {
        let request = v4_totp_request();
        let input = frame(&serde_json::to_vec(&request).expect("the request encodes")).to_vec();
        let mut output = Vec::new();
        let response_count = serve_with_relay(&mut input.as_slice(), &mut output, |request| {
            BrowserResponse::totp_for(request, "287082".to_string(), 18)
        })
        .expect("the relay serves the request");

        assert_eq!(response_count, 1);
        let response = decode_frame(&output);
        assert_eq!(
            response.version,
            crate::browser_protocol::TOTP_PROTOCOL_VERSION
        );
        assert_eq!(response.message_type, "totp");
        assert_eq!(response.code.as_deref(), Some("287082"));
        assert_eq!(response.remaining_seconds, Some(18));
    }

    #[test]
    fn the_desktop_unavailable_fallback_binds_version_four() {
        let request = v4_totp_request();
        assert!(request.validate());
        let response = unavailable_without_desktop(&request);
        assert_eq!(response.message_type, "totp-unavailable");
        assert_eq!(response.reason.as_deref(), Some("desktopUnavailable"));
        assert_eq!(
            response.version,
            crate::browser_protocol::TOTP_PROTOCOL_VERSION
        );
        assert!(response.validate_for(&request));
    }

    fn v5_fill_request() -> BrowserRequest {
        BrowserRequest {
            version: crate::browser_protocol::LOOKALIKE_PROTOCOL_VERSION,
            message_type: "fill".to_string(),
            request_id: "fill-5-1".to_string(),
            origin: Some("https://example.test".to_string()),
            fields: None,
            username: None,
            password: None,
            title: None,
            kind: None,
            style: None,
            size: None,
            handle: None,
            action: None,
        }
    }

    #[test]
    fn a_version_five_fill_survives_the_host_relay() {
        let request = v5_fill_request();
        let input = frame(&serde_json::to_vec(&request).expect("the request encodes")).to_vec();
        let mut output = Vec::new();
        let response_count = serve_with_relay(&mut input.as_slice(), &mut output, |request| {
            BrowserResponse::lookalike_unavailable(request, "apple.com".to_string())
        })
        .expect("the relay serves the request");

        assert_eq!(response_count, 1);
        let response = decode_frame(&output);
        assert_eq!(
            response.version,
            crate::browser_protocol::LOOKALIKE_PROTOCOL_VERSION
        );
        assert_eq!(response.message_type, "fill-unavailable");
        assert_eq!(response.reason.as_deref(), Some("lookalike"));
        assert_eq!(response.lookalike.as_deref(), Some("apple.com"));
    }

    #[test]
    fn the_desktop_unavailable_fallback_binds_version_five() {
        let request = v5_fill_request();
        assert!(request.validate());
        let response = unavailable_without_desktop(&request);
        assert_eq!(response.message_type, "fill-unavailable");
        assert_eq!(response.reason.as_deref(), Some("desktopUnavailable"));
        assert_eq!(
            response.version,
            crate::browser_protocol::LOOKALIKE_PROTOCOL_VERSION
        );
        assert!(response.validate_for(&request));
    }

    #[test]
    fn a_version_five_request_that_is_not_fill_is_refused() {
        for message_type in ["totp", "identity", "card", "save", "capabilities"] {
            let mut request = v5_fill_request();
            request.message_type = message_type.to_string();
            assert!(
                !request.validate(),
                "version five accepted a {message_type} request"
            );
        }
    }

    fn v5_capabilities_request() -> BrowserRequest {
        BrowserRequest {
            version: crate::browser_protocol::LOOKALIKE_PROTOCOL_VERSION,
            message_type: "capabilities".to_string(),
            request_id: "capabilities-5-1".to_string(),
            origin: None,
            fields: None,
            username: None,
            password: None,
            title: None,
            kind: None,
            style: None,
            size: None,
            handle: None,
            action: None,
        }
    }

    #[test]
    fn a_version_five_capabilities_probe_is_refused_by_the_host_relay() {
        let request = v5_capabilities_request();
        let input = frame(&serde_json::to_vec(&request).expect("the request encodes")).to_vec();
        let mut output = Vec::new();
        let response_count =
            serve_with_relay(&mut input.as_slice(), &mut output, |_| unreachable!())
                .expect("the host answers an unsupported version");

        assert_eq!(response_count, 1);
        let response = decode_frame(&output);
        assert_eq!(
            response.version,
            crate::browser_protocol::LOOKALIKE_PROTOCOL_VERSION
        );
        assert_eq!(response.message_type, "error");
        assert_eq!(response.request_id, request.request_id);
        assert_eq!(
            response.message.as_deref(),
            Some("Unsupported protocol version.")
        );
        assert!(response.validate_for(&request));
    }

    #[test]
    fn a_change_create_or_pending_request_at_another_version_never_reaches_the_desktop() {
        for message_type in ["change", "create", "pending"] {
            let mut request = request(message_type);
            assert!(request.validate());
            request.version = crate::browser_protocol::SITE_MATCH_PROTOCOL_VERSION;
            let input = frame(&serde_json::to_vec(&request).expect("the request encodes")).to_vec();
            let mut output = Vec::new();
            let response_count =
                serve_with_relay(&mut input.as_slice(), &mut output, |_| unreachable!())
                    .expect("the host answers");
            assert_eq!(response_count, 1);
            let response = decode_frame(&output);
            assert_eq!(response.message_type, "error");
            assert_eq!(
                response.message.as_deref(),
                Some("Unsupported protocol version.")
            );
        }
    }

    fn relayed_change_answer(request: &BrowserRequest) -> BrowserResponse {
        BrowserResponse::changed(
            request,
            "fictional-current-value".to_string(),
            "fictional-new-value".to_string(),
            "fictional-handle-for-examples-only-AAAAAAAA".to_string(),
            "exact",
        )
    }

    #[test]
    fn a_relayed_change_answer_with_an_unexpected_secret_is_refused() {
        let request = request("change");
        let input = frame(&serde_json::to_vec(&request).expect("the request encodes")).to_vec();

        let mut output = Vec::new();
        serve_with_relay(&mut input.as_slice(), &mut output, relayed_change_answer)
            .expect("a well formed change answer is relayed");
        assert_eq!(decode_frame(&output).message_type, "changed");

        let mut output = Vec::new();
        let result = serve_with_relay(&mut input.as_slice(), &mut output, |request| {
            let mut response = relayed_change_answer(request);
            response.password = Some("fictional-example-value".to_string());
            response
        });
        assert!(result.is_err());
        assert!(output.is_empty());
    }

    #[test]
    fn a_relayed_pending_answer_with_an_unexpected_secret_is_refused() {
        let request = request("pending");
        let input = frame(&serde_json::to_vec(&request).expect("the request encodes")).to_vec();
        let mut output = Vec::new();
        let result = serve_with_relay(&mut input.as_slice(), &mut output, |request| {
            let mut response = BrowserResponse::pending_state(request, "confirmed");
            response.password = Some("fictional-example-value".to_string());
            response
        });
        assert!(result.is_err());
        assert!(output.is_empty());
    }

    #[test]
    fn a_totp_request_on_an_older_protocol_is_refused() {
        for version in [
            crate::browser_protocol::PROTOCOL_VERSION,
            crate::browser_protocol::CARD_PROTOCOL_VERSION,
            crate::browser_protocol::FILL_MATCH_PROTOCOL_VERSION,
        ] {
            let mut request = v4_totp_request();
            request.version = version;
            assert!(
                !request.validate(),
                "version {version} accepted a totp request"
            );
            let input = frame(&serde_json::to_vec(&request).expect("the request encodes")).to_vec();
            let mut output = Vec::new();
            let response_count =
                serve_with_relay(&mut input.as_slice(), &mut output, |_| unreachable!())
                    .expect("the host answers an invalid request");
            assert_eq!(response_count, 1);
            let response = decode_frame(&output);
            assert_eq!(response.message_type, "error");
            assert_eq!(
                response.message.as_deref(),
                Some("Unsupported protocol version.")
            );
        }
    }

    #[test]
    fn a_version_four_request_that_is_not_totp_is_refused() {
        for message_type in ["fill", "identity", "card", "save", "capabilities"] {
            let mut request = v4_totp_request();
            request.message_type = message_type.to_string();
            assert!(
                !request.validate(),
                "version four accepted a {message_type} request"
            );
        }
    }

    #[test]
    fn host_errors_are_bound_to_the_request_version() {
        let future = br#"{"version":9,"type":"fill","requestId":"fill-future-1","origin":"https://example.test"}"#;
        let input = frame(future);
        let mut output = Vec::new();
        let response_count =
            serve_with_relay(&mut input.as_slice(), &mut output, |_| unreachable!())
                .expect("the host answers an unsupported version");
        assert_eq!(response_count, 1);
        let response = decode_frame(&output);
        assert_eq!(response.version, 9);
        assert_eq!(response.message_type, "error");
        assert_eq!(
            response.message.as_deref(),
            Some("Unsupported protocol version.")
        );

        let invalid = br#"{"version":3,"type":"fill","requestId":"fill-3-invalid"}"#;
        let input = frame(invalid);
        let mut output = Vec::new();
        let response_count =
            serve_with_relay(&mut input.as_slice(), &mut output, |_| unreachable!())
                .expect("the host answers an unsupported version");
        assert_eq!(response_count, 1);
        let response = decode_frame(&output);
        assert_eq!(
            response.version,
            crate::browser_protocol::FILL_MATCH_PROTOCOL_VERSION
        );
        assert_eq!(
            response.message.as_deref(),
            Some("Unsupported protocol version.")
        );

        let malformed = br#"{"version":1,"type":"save","requestId":"save-1-invalid","origin":"https://example.test","kind":"new"}"#;
        let input = frame(malformed);
        let mut output = Vec::new();
        let response_count =
            serve_with_relay(&mut input.as_slice(), &mut output, |_| unreachable!())
                .expect("the host answers an invalid request");
        assert_eq!(response_count, 1);
        let response = decode_frame(&output);
        assert_eq!(response.version, crate::browser_protocol::PROTOCOL_VERSION);
        assert_eq!(
            response.message.as_deref(),
            Some("Invalid browser request.")
        );
    }

    #[test]
    fn malformed_frames_end_the_host_without_a_response() {
        let mut zero_size: &[u8] = &[0, 0, 0, 0];
        let mut output = Vec::new();
        let error = serve_with_relay(&mut zero_size, &mut output, |_| unreachable!())
            .expect_err("a zero size frame fails");
        assert_eq!(error.kind(), ErrorKind::InvalidData);

        let oversize = (crate::browser_pipe::MAX_PIPE_MESSAGE_BYTES as u32 + 1).to_le_bytes();
        let mut oversize_reader: &[u8] = &oversize;
        let mut output = Vec::new();
        let error = serve_with_relay(&mut oversize_reader, &mut output, |_| unreachable!())
            .expect_err("an oversize frame fails");
        assert_eq!(error.kind(), ErrorKind::InvalidData);

        let payload = b"{";
        let mut invalid: Vec<u8> = (payload.len() as u32).to_le_bytes().to_vec();
        invalid.extend_from_slice(payload);
        let mut invalid_reader: &[u8] = &invalid;
        let mut output = Vec::new();
        let error = serve_with_relay(&mut invalid_reader, &mut output, |_| unreachable!())
            .expect_err("invalid JSON fails");
        assert_eq!(error.kind(), ErrorKind::InvalidData);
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
