use crate::host::HostCore;
use latticeui::secret::Secret;
use sesame_app::{
    application::breach_scan::*,
    network::breach::{HibpRangeFetcher, scan_logins},
};
use sesame_native_ui::backend::{BreachSummary, Failure, Stamp};
use std::sync::Arc;

impl HostCore {
    pub(crate) fn breach_summary(
        &self,
        epoch: u64,
        snapshot: &sesame_core::VaultSnapshot,
    ) -> BreachSummary {
        let report = self.scan.report_for(epoch);
        let mut unknown = 0;
        let mut findings = Vec::new();
        let saved: std::collections::HashSet<_> =
            snapshot.entries.iter().map(|row| &row.id).collect();
        for row in report.results {
            match row.verdict {
                BreachVerdict::Breached if saved.contains(&row.id) => {
                    findings.push((row.id, row.count));
                }
                BreachVerdict::Unknown => unknown += 1,
                BreachVerdict::Breached | BreachVerdict::Safe => {}
            }
        }
        let finished = report.phase == BreachScanPhase::Finished;
        let mut message = match report.phase {
            BreachScanPhase::Idle => "Not checked yet. Only the first five characters of each password's SHA-1 hash leave this device.".into(),
            BreachScanPhase::Running => {
                format!("Checked {} of {} logins.", report.checked, report.total)
            }
            BreachScanPhase::Cancelled => "The check stopped before it finished.".into(),
            BreachScanPhase::Finished if report.total == 0 => "No saved passwords to check.".into(),
            BreachScanPhase::Finished => match findings.len() {
                0 if unknown > 0 => String::new(),
                0 => "No saved password appears in known breaches.".into(),
                1 => "1 password appears in known breaches. Replace it first.".into(),
                many => format!("{many} passwords appear in known breaches. Replace these first."),
            },
        };
        if finished && unknown > 0 {
            if !message.is_empty() {
                message.push(' ');
            }
            message.push_str(&if unknown == 1 {
                "1 password could not be checked because the service did not answer.".to_owned()
            } else {
                format!(
                    "{unknown} passwords could not be checked because the service did not answer."
                )
            });
        }
        BreachSummary {
            message,
            findings,
            finished,
            running: report.phase == BreachScanPhase::Running,
        }
    }

    pub(crate) fn check_login(
        self: &Arc<Self>,
        stamp: Stamp,
        id: String,
        proof: Option<Secret>,
        live: &dyn Fn() -> bool,
    ) -> Result<(), Failure> {
        if self.current()?.0 != stamp || !live() {
            return Err(Failure::Conflict);
        }
        self.accept_proof(proof)?;
        let password = sesame_app::application::reveal::item_field_in_state(
            &self.state,
            &self.presence,
            &id,
            "login",
            "password",
        )
        .map_err(crate::services::told)?;
        if !live() || self.state.session_epoch() != stamp.epoch {
            return Err(Failure::Conflict);
        }
        let core = self.clone();
        std::thread::Builder::new()
            .name("login-breach-check".into())
            .spawn(move || {
                let found = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .ok()
                    .and_then(|runtime| {
                        runtime
                            .block_on(sesame_app::network::breach::check_password_breach(
                                password.to_string(),
                            ))
                            .ok()
                    })
                    .map(|found| found.count);
                core.bridge
                    .send(sesame_native_ui::approval::Event::LoginChecked(
                        stamp.epoch,
                        id,
                        found,
                    ));
            })
            .map(|_| ())
            .map_err(|_| Failure::Storage)
    }

    pub(crate) fn breach_check(
        self: &Arc<Self>,
        stamp: Stamp,
        proof: Option<Secret>,
        live: &dyn Fn() -> bool,
    ) -> Result<(), Failure> {
        if self.current()?.0 != stamp || !live() {
            return Err(Failure::Conflict);
        }
        self.accept_proof(proof)?;
        if !live() || self.state.session_epoch() != stamp.epoch {
            return Err(Failure::Conflict);
        }
        let started = start_breach_scan_in_state(&self.state, &self.presence, &self.scan)
            .map_err(crate::services::told)?;
        let Some(run) = started.run else {
            return Ok(());
        };
        if !live() || started.epoch != stamp.epoch {
            self.scan.cancel();
            return Err(Failure::Conflict);
        }
        let core = self.clone();
        let task = std::thread::Builder::new()
            .name("breach-check".into())
            .spawn(move || {
                let BreachScanRun {
                    generation,
                    cancel,
                    logins,
                } = run;
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build();
                let outcome = match runtime {
                    Ok(runtime) => runtime.block_on(async {
                        if core.state.session_epoch() != stamp.epoch
                            || cancel.load(std::sync::atomic::Ordering::Acquire)
                        {
                            return ScanOutcome {
                                cancelled: true,
                                checks: vec![],
                            };
                        }
                        match HibpRangeFetcher::new() {
                            Ok(fetcher) => {
                                scan_logins(logins, &fetcher, &cancel, |checked, total| {
                                    report_breach_scan_progress(
                                        &core.scan,
                                        generation,
                                        checked,
                                        total,
                                        core.as_ref(),
                                    )
                                })
                                .await
                            }
                            Err(_) => unknown_scan_outcome(&logins),
                        }
                    }),
                    Err(_) => unknown_scan_outcome(&logins),
                };
                complete_breach_scan(
                    &core.scan,
                    generation,
                    core.state.session_epoch(),
                    outcome,
                    core.as_ref(),
                );
                if let Ok((now, snapshot)) = core.current()
                    && now == stamp
                {
                    let report = core.breach_summary(stamp.epoch, &snapshot);
                    core.bridge
                        .send(sesame_native_ui::approval::Event::ScanFinished(
                            stamp.epoch,
                            report,
                        ));
                }
            });
        if task.is_err() {
            self.scan.cancel();
            return Err(Failure::Storage);
        }
        Ok(())
    }
}
