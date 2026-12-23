use crate::{host::HostCore, paths::AppPaths};
use sesame_app::diagnostics::{
    self as report, DiagnosticResult, ensure_not_link,
    log::{self, DIAGNOSTIC_FILE, prepare_directory, prune_stale_at, unix_now},
};
use sesame_core::open_private_file;
use sesame_native_ui::backend::{Failure, Stamp};
use std::{fs, io::Write, path::PathBuf};

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn log_path(paths: &AppPaths) -> DiagnosticResult<PathBuf> {
    let dir = paths.data_dir().join("logs");
    prepare_directory(&dir)?;
    let path = dir.join(DIAGNOSTIC_FILE);
    ensure_not_link(&path)?;
    if let Ok(metadata) = path.symlink_metadata()
        && !metadata.is_file()
    {
        return Err("Sesame couldn't open the diagnostics file.".into());
    }
    Ok(path)
}

pub fn start(paths: &AppPaths) {
    if !paths.vault_path().is_file() {
        log::install_panic_hook_at(paths.data_dir().join("logs").join(DIAGNOSTIC_FILE), VERSION);
        return;
    }
    if let Ok(path) = log_path(paths) {
        log::install_panic_hook_at(path.clone(), VERSION);
        let _ = prune_stale_at(&path, unix_now());
        let _ = log::append_event(&path, VERSION, "app", "started");
    }
}

pub(crate) fn record_browser_helper(code: &'static str) {
    if report::reportable("browser_host", code)
        && let Ok(paths) = AppPaths::installed()
        && paths.vault_path().is_file()
        && let Ok(path) = log_path(&paths)
    {
        let _ = log::append_event(&path, VERSION, "browser_host", code);
    }
}

impl HostCore {
    pub fn record_profile_created(&self) {
        self.record_event("app", "started");
    }
    pub(crate) fn record_event(&self, operation: &'static str, code: &'static str) {
        if report::reportable(operation, code)
            && let Ok(path) = log_path(self.paths())
        {
            let _ = log::append_event(&path, VERSION, operation, code);
        }
    }

    fn local_report(&self) -> DiagnosticResult<report::BuiltReport> {
        report::build_report_from(
            &log_path(self.paths())?,
            &report::ReportContext {
                app_version: env!("CARGO_PKG_VERSION"),
                platform: std::env::consts::OS,
                sync_state: None,
                now: unix_now(),
                max_events: report::MAX_REPORT_EVENTS,
            },
        )
    }

    pub(crate) fn diagnostics_count(&self) -> Option<usize> {
        self.local_report().ok().map(|report| report.event_count)
    }

    pub(crate) fn diagnostics(
        &self,
        stamp: Stamp,
        clear: bool,
        live: &dyn Fn() -> bool,
    ) -> Result<(), Failure> {
        if !live() || self.current()?.0 != stamp {
            return Err(Failure::Conflict);
        }
        let destination = if clear {
            None
        } else {
            let path = crate::attachments::choose_file(
                "Save local diagnostics",
                Some("sesame-diagnostics.json".into()),
                live,
            )?;
            let dir = path
                .parent()
                .and_then(|p| p.canonicalize().ok())
                .ok_or(Failure::InvalidFile)?;
            if !path.is_absolute()
                || path.extension().and_then(|v| v.to_str()) != Some("json")
                || dir.starts_with(
                    self.paths()
                        .data_dir()
                        .canonicalize()
                        .map_err(|_| Failure::Storage)?,
                )
            {
                return Err(Failure::InvalidFile);
            }
            Some(dir.join(path.file_name().ok_or(Failure::InvalidFile)?))
        };
        self.write_session(live, |core| {
            if core.current()?.0 != stamp || !live() {
                return Err(Failure::Conflict);
            }
            if let Some(destination) = destination {
                let report = core.local_report().map_err(|_| Failure::Storage)?;
                if !live() {
                    return Err(Failure::Conflict);
                }
                let mut file = open_private_file(&destination).map_err(|_| Failure::InvalidFile)?;
                file.write_all(report.text.as_bytes())
                    .and_then(|_| file.sync_all())
                    .map_err(|_| Failure::Storage)
            } else {
                match fs::remove_file(log_path(core.paths()).map_err(|_| Failure::Storage)?) {
                    Ok(()) => Ok(()),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                    Err(_) => Err(Failure::Storage),
                }
            }
        })
    }
}
