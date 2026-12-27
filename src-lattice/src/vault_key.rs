use crate::host::HostCore;
use crate::services::{told, when};
use latticeui::secret::Secret;
use sesame_app::application::recovery_replacement::{
    TrustedTime, begin_recovery_replacement_completion_in_state,
    begin_recovery_replacement_request_in_state, cancel_recovery_replacement_in_state,
    complete_recovery_replacement_in_state, pending_recovery_replacement_in_state,
    recovery_replacement_status, write_recovery_replacement_request_in_state,
};
use sesame_app::application::unlock::change_master_password_in_state;
use sesame_app::desktop_settings::{
    require_password_for_secrets_at, screen_capture_allowed_at,
    set_require_password_for_secrets_at, set_screen_capture_allowed_at,
};
use sesame_app::network::{desktop_sync::linked_time_source, trusted_time::trusted_time};
use sesame_app::vault::ChangeMasterPasswordRequest;
use sesame_native_ui::approval::Event;
use sesame_native_ui::backend::{Failure, KeyChange, KitRequest, NewKit, Stamp};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

const TIME_KEPT: Duration = Duration::from_secs(10 * 60);
const VERSION: &str = env!("CARGO_PKG_VERSION");
const KEY_REPLACED: &str =
    "Your old kit no longer opens this vault, and PIN and Windows Hello are off.";
const KEY_KEPT: &str = "Your old kit no longer opens this vault, and PIN and Windows Hello are off. If someone may have your old password or kit, also change the vault key in Sync settings.";

pub(crate) struct HeldKit {
    shown: NewKit,
    generation: Option<u64>,
}

#[derive(Default)]
pub(crate) struct KitClock {
    asking: AtomicBool,
    confirmed: std::sync::Mutex<Option<(Instant, Option<TrustedTime>)>>,
}

fn backup_warning(old: &str, remaining: Option<usize>) -> Option<String> {
    match remaining {
        Some(0) => None,
        Some(1) => Some(format!(
            "Sesame could not remove one local backup. It still opens with your old {old}."
        )),
        Some(count) => Some(format!(
            "Sesame could not remove {count} local backups. They still open with your old {old}."
        )),
        None => Some(format!(
            "Sesame could not check the local backups. Any that remain still open with your old {old}."
        )),
    }
}

impl HostCore {
    pub(crate) fn hold_new_kit(
        &self,
        kit: Secret,
        note: &str,
        warning: Option<String>,
        generation: Option<u64>,
    ) -> Result<(), Failure> {
        *self.new_kit.lock().map_err(|_| Failure::Storage)? = Some(HeldKit {
            shown: NewKit {
                kit,
                note: note.to_owned(),
                warning,
            },
            generation,
        });
        self.note_unsaved_kit();
        Ok(())
    }

    pub(crate) fn drop_new_kit(&self) {
        if let Ok(mut held) = self.new_kit.lock() {
            *held = None;
        }
        self.state.forget_new_kits();
    }

    pub(crate) fn held_kit(&self) -> Option<NewKit> {
        self.new_kit
            .lock()
            .ok()?
            .as_ref()
            .map(|kit| kit.shown.clone())
    }

    pub(crate) fn asks_for_password(&self) -> bool {
        require_password_for_secrets_at(&self.paths().desktop_settings_path())
    }

    pub(crate) fn screen_capture(&self) -> Option<bool> {
        cfg!(windows).then(|| screen_capture_allowed_at(&self.paths().desktop_settings_path()))
    }

    pub(crate) fn protect_windows(&self) {
        if let Some(allowed) = self.screen_capture()
            && !sesame_platform::screen_capture::set_capture_allowed(allowed)
        {
            self.record_event("ui", "failed");
        }
    }

    pub(crate) fn kit_request(&self) -> Option<KitRequest> {
        let requested_at = pending_recovery_replacement_in_state(&self.state, self)
            .ok()
            .flatten()?;
        let confirmed = self
            .kit_clock
            .confirmed
            .lock()
            .ok()
            .and_then(|saved| *saved)
            .and_then(|(at, time)| Some((at, time?)))
            .map(|(at, time)| {
                let passed = at.elapsed().as_secs();
                TrustedTime {
                    earliest: time.earliest.saturating_add(passed),
                    latest: time.latest.saturating_add(passed),
                }
            });
        let status = recovery_replacement_status(Some(requested_at), confirmed);
        Some(KitRequest {
            requested: when(requested_at),
            ready_on: when(status.available_at?),
            ready: status.ready,
            time_confirmed: status.time_confirmed,
        })
    }

    pub(crate) fn confirm_kit_time(self: &Arc<Self>) {
        if !self.bridge.bound() || self.kit_request().is_none() {
            return;
        }
        let clock = &self.kit_clock;
        let recent = clock.confirmed.lock().is_ok_and(|saved| {
            saved.is_some_and(|(at, time)| {
                at.elapsed()
                    < if time.is_some() {
                        TIME_KEPT
                    } else {
                        Duration::from_secs(60)
                    }
            })
        });
        if recent || clock.asking.swap(true, Ordering::AcqRel) {
            return;
        }
        let core = self.clone();
        let started = std::thread::Builder::new()
            .name("recovery-time".into())
            .spawn(move || {
                let time = core.trusted_time().ok();
                if let Ok(mut saved) = core.kit_clock.confirmed.lock() {
                    *saved = Some((Instant::now(), time));
                }
                core.kit_clock.asking.store(false, Ordering::Release);
                if time.is_some() {
                    core.bridge.send(Event::Refresh);
                }
            });
        if started.is_err() {
            clock.asking.store(false, Ordering::Release);
        }
    }

    fn trusted_time(&self) -> Result<TrustedTime, Failure> {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| Failure::Storage)?
            .block_on(trusted_time(
                linked_time_source(self.paths().data_dir()),
                VERSION,
            ))
            .map_err(told)
    }

    pub(crate) fn change_key(
        &self,
        stamp: Stamp,
        change: KeyChange,
        live: &dyn Fn() -> bool,
    ) -> Result<(), Failure> {
        self.change_key_at(stamp, change, live, &|| self.trusted_time())
    }

    pub(crate) fn change_key_at(
        &self,
        stamp: Stamp,
        change: KeyChange,
        live: &dyn Fn() -> bool,
        clock: &dyn Fn() -> Result<TrustedTime, Failure>,
    ) -> Result<(), Failure> {
        if self.current()?.0 != stamp || !live() {
            return Err(Failure::Conflict);
        }
        let settings = self.paths().desktop_settings_path();
        let result = match change {
            KeyChange::Password { current, kit, next } => {
                let request = ChangeMasterPasswordRequest {
                    current_password: (!current.is_empty()).then(|| current.expose().to_owned()),
                    recovery_kit: (!kit.is_empty())
                        .then(|| kit.expose().trim().to_ascii_uppercase()),
                    new_password: next.expose().to_owned(),
                };
                change_master_password_in_state(&self.state, &self.presence, self, request)
                    .map_err(told)
                    .and_then(|made| {
                        self.hold_new_kit(
                            made.recovery_kit.into(),
                            if made.key_changed {
                                KEY_REPLACED
                            } else {
                                KEY_KEPT
                            },
                            backup_warning("password", made.backups_remaining),
                            None,
                        )
                    })
            }
            KeyChange::RequestKit(proof) => self.accept_proof(Some(proof)).and_then(|()| {
                let (pending, epoch) =
                    begin_recovery_replacement_request_in_state(&self.state, &self.presence, self)
                        .map_err(told)?;
                if pending.is_some() {
                    return Ok(());
                }
                let time = clock()?;
                if !live() {
                    return Err(Failure::Conflict);
                }
                write_recovery_replacement_request_in_state(&self.state, self, time.latest, epoch)
                    .map_err(told)?;
                *self
                    .kit_clock
                    .confirmed
                    .lock()
                    .map_err(|_| Failure::Storage)? = Some((Instant::now(), Some(time)));
                Ok(())
            }),
            KeyChange::CancelRequest => {
                cancel_recovery_replacement_in_state(&self.state, self).map_err(told)
            }
            KeyChange::IssueKit { proof, prune } => self.issue_kit(proof, prune, live, clock),
            KeyChange::KitSaved => {
                let forgotten = self.forget_unsaved_kit();
                let held = self.new_kit.lock().map_err(|_| Failure::Storage)?.take();
                let Some(held) = held else {
                    return forgotten.map_err(|_| Failure::Storage);
                };
                if let Some(generation) = held.generation {
                    self.state.confirm_new_kit(generation);
                }
                return Ok(());
            }
            KeyChange::AskPassword(enabled, proof) => {
                return set_require_password_for_secrets_at(
                    &settings,
                    enabled,
                    Some(proof.expose()),
                    &self.state,
                    &self.presence,
                )
                .map_err(told);
            }
            KeyChange::AllowCapture(allowed) => {
                let Some(previous) = self.screen_capture() else {
                    return Err(Failure::Unsupported);
                };
                if !sesame_platform::screen_capture::set_capture_allowed(allowed) {
                    sesame_platform::screen_capture::set_capture_allowed(previous);
                    return Err(Failure::Said(
                        "Windows did not change the screen capture setting.".into(),
                    ));
                }
                return set_screen_capture_allowed_at(&settings, allowed).map_err(|error| {
                    sesame_platform::screen_capture::set_capture_allowed(previous);
                    told(error)
                });
            }
        };
        self.presence.revoke();
        result
    }

    fn issue_kit(
        &self,
        proof: Secret,
        prune: bool,
        live: &dyn Fn() -> bool,
        clock: &dyn Fn() -> Result<TrustedTime, Failure>,
    ) -> Result<(), Failure> {
        let password = Zeroizing::new(proof.expose().to_owned());
        self.accept_proof(Some(proof))?;
        begin_recovery_replacement_completion_in_state(&self.state, &self.presence, self)
            .map_err(told)?;
        let now = clock()?.earliest;
        if !live() {
            return Err(Failure::Conflict);
        }
        let made = complete_recovery_replacement_in_state(
            &self.state,
            &self.presence,
            self,
            password,
            now,
            prune,
        )
        .map_err(told)?;
        let warning = if prune {
            backup_warning("kit", made.backups_remaining)
        } else {
            Some(
                "Earlier backups still open with your old kit. Delete them or keep them offline."
                    .into(),
            )
        };
        self.hold_new_kit(
            made.recovery_kit.into(),
            if made.key_changed {
                KEY_REPLACED
            } else {
                KEY_KEPT
            },
            warning,
            None,
        )
    }
}
