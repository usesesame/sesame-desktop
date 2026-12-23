use crate::host::HostCore;
use latticeui::secret::Secret;
use sesame_app::{
    application::breach_scan::*,
    network::breach::{HibpRangeFetcher, scan_logins},
    release::ReleasePresence,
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
        let titles: std::collections::HashMap<_, _> =
            snapshot.entries.iter().map(|r| (&r.id, &r.title)).collect();
        for row in report.results {
            match row.verdict {
                BreachVerdict::Breached => {
                    if let Some(title) = titles.get(&row.id) {
                        findings.push((title.to_string(), row.count))
                    }
                }
                BreachVerdict::Unknown => unknown += 1,
                BreachVerdict::Safe => {}
            }
        }
        let message = match report.phase {
            BreachScanPhase::Idle => "Check saved passwords against Have I Been Pwned.".into(),
            BreachScanPhase::Running => {
                format!("Checked {} of {} logins.", report.checked, report.total)
            }
            BreachScanPhase::Cancelled => "The breach check stopped.".into(),
            BreachScanPhase::Finished if report.total == 0 => "No saved passwords to check.".into(),
            BreachScanPhase::Finished if unknown > 0 => format!(
                "{} matches. Sesame could not check {unknown} logins.",
                findings.len()
            ),
            BreachScanPhase::Finished => {
                format!("{} matches across {} logins.", findings.len(), report.total)
            }
        };
        BreachSummary {
            message,
            findings,
            running: report.phase == BreachScanPhase::Running,
        }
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
        let Some(proof) = proof else {
            self.scan.cancel();
            return Ok(());
        };
        let presence = ReleasePresence::default();
        presence.set_strict_secret_presence(true);
        presence
            .grant_with_password_in(&self.state, proof.expose())
            .map_err(|_| Failure::Denied)?;
        drop(proof);
        if !live() || self.state.session_epoch() != stamp.epoch {
            return Err(Failure::Conflict);
        }
        let started = start_breach_scan_in_state(&self.state, &presence, &self.scan)
            .map_err(|_| Failure::Denied)?;
        presence.revoke();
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
