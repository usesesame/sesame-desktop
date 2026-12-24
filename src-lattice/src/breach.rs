use crate::host::HostCore;
use latticeui::secret::Secret;
use sesame_app::{
    application::breach_scan::*,
    network::breach::{HibpRangeFetcher, scan_logins},
};
use sesame_native_ui::backend::{BreachSummary, Failure, Stamp};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

const STOPPED: &str = "The check stopped before it finished.";

pub(crate) struct LastScan {
    unlock: u64,
    results: Vec<LoginBreachCheck>,
    breached: HashMap<String, PasswordRange>,
}

fn breached_message(count: usize) -> String {
    if count == 1 {
        "1 password appears in known breaches. Replace it first.".into()
    } else {
        format!("{count} passwords appear in known breaches. Replace these first.")
    }
}

fn unanswered(count: usize) -> Option<String> {
    match count {
        0 => None,
        1 => Some("1 password could not be checked because the service did not answer.".into()),
        many => Some(format!(
            "{many} passwords could not be checked because the service did not answer."
        )),
    }
}

fn sentences(first: String, second: Option<String>) -> String {
    match second {
        Some(second) if first.is_empty() => second,
        Some(second) => format!("{first} {second}"),
        None => first,
    }
}

fn passwords_of(
    vault: &sesame_core::UnlockedVault,
    wanted: impl Fn(&str) -> bool,
) -> Option<HashMap<String, PasswordRange>> {
    let payload = vault.open_payload().ok()?;
    Some(
        payload
            .entries
            .iter()
            .filter(|entry| wanted(&entry.id))
            .map(|entry| (entry.id.clone(), password_range(&entry.password)))
            .collect(),
    )
}

impl HostCore {
    pub(crate) fn forget_last_scan(&self) {
        *self
            .last_scan
            .lock()
            .unwrap_or_else(|held| held.into_inner()) = None;
    }

    pub(crate) fn forget_scan_of_a_closed_vault(&self) {
        self.last_scan
            .lock()
            .unwrap_or_else(|held| held.into_inner())
            .take_if(|last| last.unlock != self.state.lock_generation());
    }

    fn keep_last_scan(&self, epoch: u64) -> Option<()> {
        let report = self.scan.report_for(epoch);
        if report.phase != BreachScanPhase::Finished {
            return None;
        }
        let session = self.state.session.lock().ok()?;
        let vault = session.as_ref()?;
        if self.state.session_epoch() != epoch {
            return None;
        }
        let found: HashSet<_> = report
            .results
            .iter()
            .filter(|row| row.verdict == BreachVerdict::Breached)
            .map(|row| row.id.as_str())
            .collect();
        let breached = passwords_of(vault, |id| found.contains(id))?;
        *self.last_scan.lock().ok()? = Some(Arc::new(LastScan {
            unlock: vault.opened_in_lock_generation(),
            results: report.results,
            breached,
        }));
        Some(())
    }

    pub(crate) fn finish_breach_check(&self, stamp: Stamp, generation: u64, outcome: ScanOutcome) {
        complete_breach_scan(
            &self.scan,
            generation,
            self.state.session_epoch(),
            outcome,
            self,
        );
        self.keep_last_scan(stamp.epoch);
        if let Ok((now, snapshot)) = self.current()
            && now == stamp
        {
            let summary = self.breach_summary(stamp.epoch, &snapshot);
            self.bridge
                .send(sesame_native_ui::approval::Event::ScanFinished(
                    stamp.epoch,
                    summary,
                ));
        }
    }

    fn earlier_breaches(&self, saved: &HashSet<&String>) -> Option<BreachSummary> {
        let last = self.last_scan.lock().ok()?.clone()?;
        let session = self.state.session.lock().ok()?;
        let vault = session
            .as_ref()
            .filter(|vault| vault.opened_in_lock_generation() == last.unlock)?;
        let now = passwords_of(vault, |id| last.breached.contains_key(id))?;
        drop(session);
        let same_password = |id: &String| {
            last.breached
                .get(id)
                .zip(now.get(id))
                .is_some_and(|(kept, now)| kept.prefix == now.prefix && kept.suffix == now.suffix)
        };
        let with = |verdict| {
            last.results
                .iter()
                .filter(move |row| row.verdict == verdict && saved.contains(&row.id))
        };
        let findings: Vec<_> = with(BreachVerdict::Breached)
            .filter(|row| same_password(&row.id))
            .map(|row| (row.id.clone(), row.count))
            .collect();
        let unknown = with(BreachVerdict::Unknown).count();
        let first = match findings.len() {
            0 if !last.breached.is_empty() => {
                "You replaced or removed every breached password the last check found. Check again to confirm.".into()
            }
            0 if unknown > 0 => String::new(),
            0 => "No saved password appeared in known breaches at the last check.".into(),
            many => breached_message(many),
        };
        Some(BreachSummary {
            message: sentences(first, unanswered(unknown)),
            findings,
            finished: true,
            running: false,
        })
    }

    pub(crate) fn breach_summary(
        &self,
        epoch: u64,
        snapshot: &sesame_core::VaultSnapshot,
    ) -> BreachSummary {
        let report = self.scan.report_for(epoch);
        let saved: HashSet<_> = snapshot.entries.iter().map(|row| &row.id).collect();
        if matches!(
            report.phase,
            BreachScanPhase::Idle | BreachScanPhase::Cancelled
        ) && let Some(mut earlier) = self.earlier_breaches(&saved)
        {
            if report.phase == BreachScanPhase::Cancelled {
                earlier.message = sentences(STOPPED.into(), Some(earlier.message));
            }
            return earlier;
        }
        let mut unknown = 0;
        let mut findings = Vec::new();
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
            BreachScanPhase::Cancelled => STOPPED.into(),
            BreachScanPhase::Finished if report.total == 0 => "No saved passwords to check.".into(),
            BreachScanPhase::Finished => match findings.len() {
                0 if unknown > 0 => String::new(),
                0 => "No saved password appears in known breaches.".into(),
                many => breached_message(many),
            },
        };
        if finished {
            message = sentences(message, unanswered(unknown));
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
                core.finish_breach_check(stamp, generation, outcome);
            });
        if task.is_err() {
            self.scan.cancel();
            return Err(Failure::Storage);
        }
        Ok(())
    }
}
