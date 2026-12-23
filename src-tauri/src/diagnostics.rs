use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};

use crate::app_identity::{APP_IDENTIFIER, APP_VERSION};

mod report;
use report::{
    allowed_browser_host_code, allowed_code, allowed_operation, allowed_terminal_code,
    ensure_not_link, severity,
};
use sesame_app::diagnostics::log::{
    self, prepare_directory, prune_stale_at, unix_now, StoredEvent, DIAGNOSTIC_FILE,
};
#[cfg(test)]
pub(crate) mod report_tests;

pub use report::{
    BuiltReport, DiagnosticReportState, ReportContext, ReportLinkage, MAX_UNTIED_REPORT_EVENTS,
};

const MAX_EXPORT_EVENTS: usize = report::MAX_REPORT_EVENTS;

type DiagnosticResult<T> = Result<T, String>;

fn install_panic_hook_at(path: PathBuf) {
    log::install_panic_hook_at(path, APP_VERSION);
}

fn append_event(path: &Path, operation: &str, code: &str) -> DiagnosticResult<()> {
    log::append_event(path, APP_VERSION, operation, code)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticInput {
    operation: String,
    code: String,
}

#[derive(Serialize, ts_rs::TS)]
#[ts(export, optional_fields)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticStatus {
    exists: bool,
    event_count: usize,
    error_count: usize,
    size_bytes: u64,
    local_only: bool,
    by_operation: Vec<OperationCount>,
    by_code: Vec<CodeCount>,
    recent: Vec<RecentEvent>,
}

#[derive(Serialize, ts_rs::TS)]
#[ts(export, optional_fields)]
#[serde(rename_all = "camelCase")]
pub struct OperationCount {
    operation: String,
    count: usize,
    error_count: usize,
}

#[derive(Serialize, ts_rs::TS)]
#[ts(export, optional_fields)]
#[serde(rename_all = "camelCase")]
pub struct CodeCount {
    code: String,
    count: usize,
    level: String,
}

#[derive(Serialize, ts_rs::TS)]
#[ts(export, optional_fields)]
#[serde(rename_all = "camelCase")]
pub struct RecentEvent {
    timestamp: u64,
    operation: String,
    code: String,
    level: String,
}

pub fn install_panic_hook(app: AppHandle) {
    let Ok(path) = diagnostic_path(&app) else {
        return;
    };
    install_panic_hook_at(path.clone());
    // Each launch prunes routine events; failures are retained for support.
    let _ = prune_stale_at(&path, unix_now());
    let _ = append_event(&path, "app", "started");
}

pub fn record_browser_host_registration(app: &AppHandle, code: &'static str) {
    if let Ok(path) = diagnostic_path(app) {
        record_browser_host_at(&path, code);
    }
}

fn record_browser_host_at(path: &Path, code: &'static str) {
    if allowed_browser_host_code(code) {
        let _ = append_event(path, "browser_host", code);
    }
}

pub fn record_terminal_listener(app: &AppHandle, code: &'static str) {
    if let Ok(path) = diagnostic_path(app) {
        record_terminal_listener_at(&path, code);
    }
}

fn record_terminal_listener_at(path: &Path, code: &'static str) {
    if allowed_terminal_code(code) {
        let _ = append_event(path, "terminal", code);
    }
}

pub fn record_backup_io_error(app: &AppHandle) {
    if let Ok(path) = diagnostic_path(app) {
        let _ = append_event(&path, "backup", "io_error");
    }
}

pub fn record_vault_key_fallback(app: &AppHandle, code: &'static str) {
    if let Ok(path) = diagnostic_path(app) {
        record_vault_key_fallback_at(&path, code);
    }
}

fn record_vault_key_fallback_at(path: &Path, code: &'static str) {
    if allowed_code(code) {
        let _ = append_event(path, "vault_open", code);
    }
}

pub fn record_web_process_terminated(app: &AppHandle) {
    if let Ok(path) = diagnostic_path(app) {
        let _ = append_event(&path, "renderer", "web_process_terminated");
    }
}

pub fn record_browser_host_process(code: &'static str) {
    if !allowed_browser_host_code(code) {
        return;
    }
    let Some(local_data) = std::env::var_os("LOCALAPPDATA") else {
        return;
    };
    let directory = PathBuf::from(local_data).join(APP_IDENTIFIER).join("logs");
    if fs::create_dir_all(&directory).is_ok() {
        record_browser_host_at(&directory.join(DIAGNOSTIC_FILE), code);
    }
}

pub fn record(app: &AppHandle, input: DiagnosticInput) -> DiagnosticResult<()> {
    record_at(&diagnostic_path(app)?, &input)
}

fn record_at(path: &Path, input: &DiagnosticInput) -> DiagnosticResult<()> {
    if !allowed_operation(&input.operation) || !allowed_code(&input.code) {
        return Err("Sesame rejected an unsupported diagnostic event.".into());
    }
    append_event(path, &input.operation, &input.code)
}

fn report_context(sync_state: Option<&str>, max_events: usize) -> ReportContext<'_> {
    ReportContext {
        app_version: crate::app_identity::APP_VERSION,
        platform: std::env::consts::OS,
        sync_state,
        now: unix_now(),
        max_events,
    }
}

pub fn log_path(app: &AppHandle) -> DiagnosticResult<PathBuf> {
    diagnostic_path(app)
}

pub fn build_report_at(
    log: &Path,
    sync_state: Option<&str>,
    linkage: ReportLinkage,
) -> DiagnosticResult<BuiltReport> {
    report::build_report_from(log, &report_context(sync_state, linkage.max_events()))
}

pub fn save_report(destination: &Path, text: &str) -> DiagnosticResult<String> {
    report::write_report(destination, text)?;
    destination
        .file_name()
        .and_then(|value| value.to_str())
        .map(str::to_string)
        .ok_or_else(|| "Sesame saved the report, but could not read its file name.".to_string())
}

pub fn status(app: &AppHandle) -> DiagnosticResult<DiagnosticStatus> {
    let path = diagnostic_path(app)?;
    ensure_not_link(&path)?;
    let metadata = fs::metadata(&path).ok();
    let content = fs::read_to_string(&path).unwrap_or_default();
    let (event_count, error_count, by_operation, by_code, recent) = summarise(&content);
    Ok(DiagnosticStatus {
        exists: metadata.is_some(),
        event_count,
        error_count,
        size_bytes: metadata.map(|value| value.len()).unwrap_or(0),
        local_only: true,
        by_operation,
        by_code,
        recent,
    })
}

#[derive(Deserialize)]
struct OperationEvent {
    #[serde(default)]
    operation: String,
    #[serde(flatten)]
    event: StoredEvent,
}

fn summarise(
    content: &str,
) -> (
    usize,
    usize,
    Vec<OperationCount>,
    Vec<CodeCount>,
    Vec<RecentEvent>,
) {
    let mut event_count = 0;
    let mut error_count = 0;
    let mut by_operation: HashMap<String, (usize, usize)> = HashMap::new();
    let mut by_code: HashMap<String, (usize, String)> = HashMap::new();
    let mut all: Vec<RecentEvent> = Vec::new();
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(OperationEvent {
            event,
            operation: recorded,
        }) = serde_json::from_str::<OperationEvent>(trimmed)
        else {
            continue;
        };
        event_count += 1;
        let level = event
            .level
            .clone()
            .unwrap_or_else(|| severity(&event.code).to_string());
        let is_error = level == "error";
        if is_error {
            error_count += 1;
        }
        let operation = if recorded.is_empty() {
            "unknown"
        } else {
            recorded.as_str()
        };
        let operation_entry = by_operation.entry(operation.to_string()).or_insert((0, 0));
        operation_entry.0 += 1;
        if is_error {
            operation_entry.1 += 1;
        }
        let code_entry = by_code
            .entry(event.code.clone())
            .or_insert((0, level.clone()));
        code_entry.0 += 1;
        all.push(RecentEvent {
            timestamp: event.timestamp,
            operation: recorded,
            code: event.code,
            level,
        });
    }
    let mut operations: Vec<OperationCount> = by_operation
        .into_iter()
        .map(|(operation, (count, errors))| OperationCount {
            operation,
            count,
            error_count: errors,
        })
        .collect();
    operations.sort_by(|a, b| {
        b.count
            .cmp(&a.count)
            .then_with(|| a.operation.cmp(&b.operation))
    });
    let mut codes: Vec<CodeCount> = by_code
        .into_iter()
        .map(|(code, (count, level))| CodeCount { code, count, level })
        .collect();
    codes.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.code.cmp(&b.code)));
    all.reverse();
    all.truncate(10);
    (event_count, error_count, operations, codes, all)
}

pub fn export(
    app: &AppHandle,
    destination: &Path,
    sync_state: Option<&str>,
) -> DiagnosticResult<String> {
    let source = diagnostic_path(app)?;
    ensure_not_link(&source)?;
    if !source.is_file() {
        return Err("There is no local diagnostic log to export yet.".into());
    }
    let report =
        report::build_report_from(&source, &report_context(sync_state, MAX_EXPORT_EVENTS))?;
    save_report(destination, &report.text)
}

pub fn clear(app: &AppHandle) -> DiagnosticResult<()> {
    let path = diagnostic_path(app)?;
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err("Sesame could not clear the local diagnostic log.".into()),
    }
}

fn diagnostic_path(app: &AppHandle) -> DiagnosticResult<PathBuf> {
    let directory = app
        .path()
        .app_log_dir()
        .map_err(|_| "Sesame could not open its local diagnostic folder.".to_string())?;
    prepare_directory(&directory)?;
    Ok(directory.join(DIAGNOSTIC_FILE))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use sesame_app::diagnostics::log::{rewrite_log, MAX_DIAGNOSTIC_BYTES};
    use sesame_core::random_id;

    fn test_directory(name: &str) -> PathBuf {
        let directory =
            std::env::temp_dir().join(format!("sesame-diagnostics-{name}-{}", random_id()));
        fs::create_dir_all(&directory).unwrap();
        directory
    }

    fn log_line(index: usize) -> String {
        format!(
            "{{\"timestamp\":{index},\"version\":\"0.0.0\",\"platform\":\"linux\",\"session\":\"fictional\",\"operation\":\"app\",\"code\":\"started\",\"level\":\"info\"}}\n"
        )
    }

    #[cfg(unix)]
    fn mode_of(path: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        fs::symlink_metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[cfg(unix)]
    #[test]
    fn the_log_folder_and_file_are_private() {
        use std::os::unix::fs::PermissionsExt;

        let root = test_directory("modes");
        let folder = root.join("logs");
        prepare_directory(&folder).unwrap();
        let log = folder.join(DIAGNOSTIC_FILE);
        append_event(&log, "app", "started").unwrap();

        assert_eq!(mode_of(&folder), 0o700);
        assert_eq!(mode_of(&log), 0o600);

        fs::set_permissions(&folder, fs::Permissions::from_mode(0o755)).unwrap();
        fs::set_permissions(&log, fs::Permissions::from_mode(0o644)).unwrap();
        prepare_directory(&folder).unwrap();
        append_event(&log, "app", "started").unwrap();

        assert_eq!(mode_of(&folder), 0o700);
        assert_eq!(mode_of(&log), 0o600);
        assert_eq!(fs::read_to_string(&log).unwrap().lines().count(), 2);
        fs::remove_dir_all(&root).unwrap();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_symlink_at_the_log_path_is_refused_everywhere() {
        use std::os::unix::fs::symlink;

        let root = test_directory("symlink");
        let canary = root.join("canary.txt");
        fs::write(&canary, "fictional canary\n").unwrap();
        let log = root.join(DIAGNOSTIC_FILE);
        symlink(&canary, &log).unwrap();

        assert!(append_event(&log, "app", "started").is_err());
        assert!(prune_stale_at(&log, u64::MAX).is_err());
        assert!(ensure_not_link(&log).is_err());

        assert_eq!(fs::read_to_string(&canary).unwrap(), "fictional canary\n");
        assert!(fs::symlink_metadata(&log).unwrap().file_type().is_symlink());
        fs::remove_dir_all(&root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn rotation_replaces_a_planted_symlink_instead_of_writing_through_it() {
        use std::os::unix::fs::symlink;

        let root = test_directory("rotate-link");
        let canary = root.join("canary.txt");
        fs::write(&canary, "fictional canary\n").unwrap();
        let log = root.join(DIAGNOSTIC_FILE);
        symlink(&canary, &log).unwrap();

        rewrite_log(&log, "kept line\n").unwrap();

        assert_eq!(fs::read_to_string(&canary).unwrap(), "fictional canary\n");
        let metadata = fs::symlink_metadata(&log).unwrap();
        assert!(metadata.file_type().is_file());
        assert_eq!(mode_of(&log), 0o600);
        assert_eq!(fs::read_to_string(&log).unwrap(), "kept line\n");
        let leftovers: Vec<_> = fs::read_dir(&root)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty());
        fs::remove_dir_all(&root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn rotation_keeps_the_newest_half_in_a_private_file() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};

        let root = test_directory("rotate");
        let log = root.join(DIAGNOSTIC_FILE);
        let lines = (MAX_DIAGNOSTIC_BYTES as usize / log_line(0).len()) + 10;
        let content: String = (0..lines).map(log_line).collect();
        fs::write(&log, &content).unwrap();
        fs::set_permissions(&log, fs::Permissions::from_mode(0o644)).unwrap();
        let before = fs::metadata(&log).unwrap().ino();

        append_event(&log, "app", "started").unwrap();

        let rotated = fs::read_to_string(&log).unwrap();
        assert_ne!(fs::metadata(&log).unwrap().ino(), before);
        assert_eq!(mode_of(&log), 0o600);
        assert_eq!(rotated.lines().count(), lines - lines / 2 + 1);
        assert!(rotated.starts_with(&log_line(lines / 2)));
        fs::remove_dir_all(&root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn pruning_rewrites_through_a_private_file() {
        use std::os::unix::fs::PermissionsExt;

        let root = test_directory("prune");
        let log = root.join(DIAGNOSTIC_FILE);
        let failure = "{\"timestamp\":1,\"version\":\"0.0.0\",\"platform\":\"linux\",\"session\":\"fictional\",\"operation\":\"vault_open\",\"code\":\"failed\",\"level\":\"error\"}\n";
        fs::write(&log, format!("{failure}{}", log_line(2))).unwrap();
        fs::set_permissions(&log, fs::Permissions::from_mode(0o644)).unwrap();

        prune_stale_at(&log, 10 * 24 * 60 * 60).unwrap();

        assert_eq!(fs::read_to_string(&log).unwrap(), failure);
        assert_eq!(mode_of(&log), 0o600);
        fs::remove_dir_all(&root).unwrap();
    }
}
