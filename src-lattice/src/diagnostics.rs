use crate::{host::HostCore, paths::AppPaths};
use sesame_app::diagnostics::{
    self as report, DiagnosticResult, ensure_not_link,
    log::{self, DIAGNOSTIC_FILE, prepare_directory, prune_stale_at, unix_now},
};
use sesame_app::network::{
    account_service::{read_service_token, service_api_base_url},
    support_report::{self, ReportSources, SentReport},
};
use sesame_core::open_private_file;
use sesame_native_ui::backend::{Failure, Report, ReportLink, ReportReceipt, Stamp};
use std::{fs, io::Write, path::PathBuf, sync::atomic::Ordering};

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
        self.log_unwatched_screen();
    }

    pub fn record_unwatched_screen(&self) {
        self.unwatched_screen.store(true, Ordering::Release);
        self.log_unwatched_screen();
    }

    fn log_unwatched_screen(&self) {
        if self.unwatched_screen.load(Ordering::Acquire) && self.paths().vault_path().is_file() {
            self.record_event("app", "screen_lock_unwatched");
        }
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

    fn report_sources(&self) -> Result<ReportSources, Failure> {
        Ok(ReportSources {
            log: log_path(self.paths()).map_err(|reason| Failure::Said(reason.into()))?,
            local_data: Some(self.paths().data_dir().to_owned()),
            connection: self.paths().data_dir().join("service-connection.json"),
            official_base_url: service_api_base_url().ok(),
        })
    }

    pub(crate) fn prepare_report(
        &self,
        stamp: Stamp,
        live: &dyn Fn() -> bool,
    ) -> Result<Report, Failure> {
        if !live() || self.current()?.0 != stamp {
            return Err(Failure::Conflict);
        }
        let view = support_report::prepare(VERSION, &self.report_sources()?, &self.reports)
            .map_err(|reason| Failure::Said(reason.into()))?;
        Ok(Report {
            id: view.report_id,
            text: view.text.into(),
            left_out: view.dropped_lines,
            link: match view.linkage {
                report::ReportLinkage::Account => ReportLink::Account,
                report::ReportLinkage::Anonymous => ReportLink::Anonymous,
                report::ReportLinkage::OwnServer => ReportLink::OwnServer,
                report::ReportLinkage::Unknown => ReportLink::Unknown,
            },
            can_send: view.can_send,
        })
    }

    pub(crate) fn send_report(
        &self,
        stamp: Stamp,
        id: &str,
        live: &dyn Fn() -> bool,
    ) -> Result<ReportReceipt, Failure> {
        if !live() || self.current()?.0 != stamp {
            return Err(Failure::Conflict);
        }
        let sources = self.report_sources()?;
        let sent = crate::syncing::while_live(live, async {
            support_report::send(
                crate::account::SITE,
                &sources,
                &self.reports,
                id,
                read_service_token,
            )
            .await
            .map_err(|reason| Failure::Said(reason.into()))
        })?;
        Ok(receipt(sent))
    }

    pub(crate) fn save_report(
        &self,
        stamp: Stamp,
        id: &str,
        live: &dyn Fn() -> bool,
    ) -> Result<String, Failure> {
        if !live() || self.current()?.0 != stamp {
            return Err(Failure::Conflict);
        }
        let held = self
            .reports
            .held_for(id)
            .map_err(|reason| Failure::Said(reason.into()))?;
        let path = crate::attachments::choose_file(
            "Save diagnostics report",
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
        let name = path.file_name().ok_or(Failure::InvalidFile)?;
        if !live() || self.current()?.0.epoch != stamp.epoch {
            return Err(Failure::Conflict);
        }
        let mut file = open_private_file(&dir.join(name)).map_err(|_| Failure::InvalidFile)?;
        file.write_all(held.text.as_bytes())
            .and_then(|_| file.sync_all())
            .map_err(|_| Failure::Storage)?;
        Ok(name.to_string_lossy().into_owned())
    }

    pub(crate) fn clear_diagnostics(
        &self,
        stamp: Stamp,
        live: &dyn Fn() -> bool,
    ) -> Result<(), Failure> {
        self.write_session(live, |core| {
            if core.current()?.0 != stamp || !live() {
                return Err(Failure::Conflict);
            }
            core.reports.release();
            match fs::remove_file(log_path(core.paths()).map_err(|_| Failure::Storage)?) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(_) => Err(Failure::Storage),
            }
        })
    }
}

fn receipt(sent: SentReport) -> ReportReceipt {
    let tied = match sent.tied.as_deref() {
        Some("account") => Some("Sesame support tied this report to your account.".to_owned()),
        Some("none") => {
            Some("Sesame support stored this report without tying it to an account.".to_owned())
        }
        _ => None,
    };
    let kept = sent
        .expires_at
        .and_then(|at| u64::try_from(at).ok())
        .and_then(crate::services::local_time)
        .zip(sent.kept_days)
        .map(|(until, days)| {
            format!(
                "Sesame keeps this report for {days} {}, until {} {} {}, and then deletes it.",
                if days == 1 { "day" } else { "days" },
                until.day(),
                until.month(),
                until.year()
            )
        });
    ReportReceipt {
        code: sent.report_code,
        notes: tied.into_iter().chain(kept).collect(),
        support: sent.support_url,
    }
}
