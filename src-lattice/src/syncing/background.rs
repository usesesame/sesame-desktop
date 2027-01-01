use super::*;
use sesame_app::sync::coordinator::{Phase, Status, Trouble};
use sesame_native_ui::approval::Event;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

const INTERVAL: Duration = Duration::from_secs(5 * 60);
const FOCUS_GAP: Duration = Duration::from_secs(30);
const CHANGE_DELAY: Duration = Duration::from_millis(600);
const RECHECK: Duration = Duration::from_secs(30 * 60);
const BACKOFF_FIRST: Duration = Duration::from_secs(60);
const IN_USE: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Mark {
    unlock: u64,
    revision: u64,
}

#[derive(Default)]
struct Asked {
    vault: Option<Mark>,
    focused: bool,
    now: bool,
    devices: bool,
    editing: bool,
    woken: bool,
}

#[derive(Default)]
pub(crate) struct Background {
    asked: Mutex<Asked>,
    wake: Condvar,
}

impl Background {
    fn ask(&self, change: impl FnOnce(&mut Asked)) {
        if let Ok(mut asked) = self.asked.lock() {
            change(&mut asked);
            asked.woken = true;
            self.wake.notify_all();
        }
    }

    pub fn vault_is(&self, unlock: u64, revision: u64) {
        let seen = Some(Mark { unlock, revision });
        if self.asked.lock().is_ok_and(|asked| asked.vault == seen) {
            return;
        }
        self.ask(|asked| asked.vault = seen);
    }

    pub fn focused(&self) {
        self.ask(|asked| asked.focused = true);
    }

    pub fn soon(&self, devices: bool) {
        self.ask(|asked| {
            asked.now |= !devices;
            asked.devices |= devices;
        });
    }

    pub fn editing(&self, editing: bool) {
        self.ask(|asked| asked.editing = editing);
    }

    pub fn is_editing(&self) -> bool {
        self.asked.lock().is_ok_and(|asked| asked.editing)
    }

    fn take(&self, wait: Duration) -> Asked {
        let Ok(asked) = self.asked.lock() else {
            std::thread::sleep(wait);
            return Asked::default();
        };
        let Ok((mut asked, _)) = self
            .wake
            .wait_timeout_while(asked, wait, |asked| !asked.woken)
        else {
            return Asked::default();
        };
        asked.woken = false;
        Asked {
            vault: asked.vault,
            focused: std::mem::take(&mut asked.focused),
            now: std::mem::take(&mut asked.now),
            devices: std::mem::take(&mut asked.devices),
            editing: asked.editing,
            woken: false,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Next {
    Run { recheck: bool },
    Wait(Duration),
}

#[derive(Default)]
struct Pace {
    vault: Option<Mark>,
    started: bool,
    changed_at: Option<Instant>,
    asked: bool,
    focused: bool,
    devices: bool,
    last: Option<Instant>,
    busy_until: Option<Instant>,
}

struct Seen {
    ready: bool,
    editing: bool,
    unsynced: bool,
    status: Status,
}

fn backoff(failures: u32) -> Duration {
    if failures == 0 {
        return Duration::ZERO;
    }
    BACKOFF_FIRST
        .saturating_mul(1 << (failures - 1).min(5))
        .min(RECHECK)
}

impl Pace {
    fn note(&mut self, asked: Asked, now: Instant) {
        self.asked |= asked.now;
        self.devices |= asked.devices;
        self.focused |= asked.focused;
        let before = self.vault;
        self.vault = asked.vault;
        match (before, self.vault) {
            (Some(held), Some(current)) if held.unlock == current.unlock => {
                if before != self.vault {
                    self.changed_at = Some(now);
                }
            }
            (_, Some(_)) => {
                *self = Self {
                    vault: self.vault,
                    devices: asked.devices,
                    started: true,
                    ..Self::default()
                };
            }
            _ => {}
        }
    }

    fn next(&self, seen: &Seen, now: Instant) -> Next {
        if !seen.ready || seen.editing {
            return Next::Wait(INTERVAL);
        }
        let until = |at: Instant| Next::Wait(at.saturating_duration_since(now));
        let since = |gap: Duration| self.last.map_or(now, |last| last + gap);
        if let Phase::Halted(halt) = &seen.status.phase {
            if !halt.fixable_elsewhere() {
                return Next::Wait(INTERVAL);
            }
            if self.started || since(RECHECK) <= now {
                return Next::Run { recheck: true };
            }
            if let (sesame_app::sync::coordinator::Halt::TooLarge { .. }, Some(changed)) =
                (halt, self.changed_at)
            {
                let at = changed + CHANGE_DELAY;
                return if at <= now {
                    Next::Run { recheck: false }
                } else {
                    until(at)
                };
            }
            return until(since(RECHECK));
        }
        if self.started {
            return Next::Run { recheck: true };
        }
        if let Some(at) = self.busy_until {
            return if at <= now {
                Next::Run { recheck: false }
            } else {
                until(at)
            };
        }
        let failures = seen.status.consecutive_failures;
        let due = if self.asked {
            now
        } else if failures > 0 {
            since(match seen.status.trouble {
                Some(Trouble::Unreachable) => BACKOFF_FIRST,
                _ => backoff(failures),
            })
        } else {
            let mut due = since(INTERVAL);
            if let Some(changed) = self.changed_at.filter(|_| seen.unsynced) {
                due = due.min(changed + CHANGE_DELAY);
            }
            if self.focused {
                due = due.min(since(FOCUS_GAP));
            }
            due
        };
        if due <= now {
            Next::Run { recheck: false }
        } else {
            until(due)
        }
    }

    fn ran(&mut self, status: &Status, now: Instant) {
        self.started = false;
        self.asked = false;
        self.focused = false;
        self.changed_at = None;
        self.last = Some(now);
        self.busy_until = match status.phase {
            Phase::Waiting { retry_after_secs } => {
                Some(now + Duration::from_secs(retry_after_secs.max(1)))
            }
            _ => None,
        };
    }
}

pub(crate) fn start(core: &Arc<HostCore>) -> Result<(), String> {
    let core = Arc::downgrade(core);
    std::thread::Builder::new()
        .name("background-sync".into())
        .spawn(move || {
            let mut pace = Pace::default();
            let mut wait = Duration::ZERO;
            while let Some(core) = core.upgrade() {
                wait = core.background_sync(&mut pace, wait);
            }
        })
        .map(|_| ())
        .map_err(|_| "Sesame could not start Sync.".into())
}

impl HostCore {
    fn background_sync(&self, pace: &mut Pace, wait: Duration) -> Duration {
        let asked = self.background.take(wait);
        let editing = asked.editing;
        pace.note(asked, Instant::now());
        let Some(unlock) = pace.vault.map(|vault| vault.unlock) else {
            return INTERVAL;
        };
        let live = || self.epoch_in(unlock).is_some();
        if !live() {
            return INTERVAL;
        }
        let Ok(details) = self.sync_details_now() else {
            return INTERVAL;
        };
        if pace.devices && details.linked.is_some() {
            match self.load_devices(unlock) {
                Some(()) => {
                    pace.devices = false;
                    self.tell_sync(unlock);
                }
                None => return IN_USE,
            }
        }
        let seen = Seen {
            ready: details.linked.is_some()
                && details.enrolled
                && !details.needs_key
                && !details.fork
                && details.rollback.is_none(),
            editing,
            unsynced: details.unsynced,
            status: self.coordinator.status(),
        };
        let recheck = match pace.next(&seen, Instant::now()) {
            Next::Wait(wait) => return wait.max(Duration::from_millis(20)),
            Next::Run { recheck } => recheck,
        };
        if recheck {
            self.coordinator.recheck_stop();
        }
        if !self.begin_transfer() {
            return IN_USE;
        }
        self.tell_sync(unlock);
        self.transfer(&live);
        let status = self.coordinator.status();
        pace.ran(&status, Instant::now());
        if live() {
            if status.downloads_applied != seen.status.downloads_applied {
                pace.devices |= self.devices.lock().is_ok_and(|held| held.is_some());
                self.bridge.send(Event::Refresh);
            }
            self.tell_sync(unlock);
        }
        Duration::ZERO
    }

    fn tell_sync(&self, unlock: u64) {
        if let Ok((stamp, _)) = self.current()
            && let Ok(details) = self.sync_details(stamp)
            && self.epoch_in(unlock) == Some(stamp.epoch)
        {
            self.bridge
                .send(Event::Sync(stamp.epoch, Box::new(details)));
        }
    }

    fn load_devices(&self, unlock: u64) -> Option<()> {
        let _manual = self.coordinator.begin_manual()?;
        let store = SyncStore::new(self.paths().data_dir().to_owned());
        let result = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| "Sesame could not start Sync.".to_owned())
            .and_then(|runtime| {
                runtime.block_on(async {
                    let mut work = std::pin::pin!(self.fetch_status(&store));
                    while self.epoch_in(unlock).is_some() {
                        if let Ok(result) =
                            tokio::time::timeout(Duration::from_millis(100), work.as_mut()).await
                        {
                            return result;
                        }
                    }
                    Err(sesame_app::sync::failure::LOCKED.to_owned())
                })
            });
        if let Some(epoch) = self.epoch_in(unlock)
            && let Ok(mut devices) = self.devices.lock()
        {
            match result {
                Ok(view) => *devices = Some(Membership::from_status(epoch, view)),
                Err(message) => {
                    let held = devices.take().filter(|held| held.epoch == epoch);
                    *devices = Some(Membership::unreachable(epoch, held, &message));
                }
            }
        }
        Some(())
    }
}

#[cfg(test)]
mod transfers;

#[cfg(test)]
mod tests {
    use super::*;
    use sesame_app::sync::coordinator::Halt;

    pub(super) fn seen(phase: Phase, failures: u32) -> Seen {
        Seen {
            ready: true,
            editing: false,
            unsynced: true,
            status: Status {
                phase,
                consecutive_failures: failures,
                ..Default::default()
            },
        }
    }

    fn opened(now: Instant) -> Pace {
        let mut pace = Pace::default();
        pace.note(
            Asked {
                vault: Some(Mark {
                    unlock: 3,
                    revision: 10,
                }),
                ..Default::default()
            },
            now,
        );
        pace
    }

    fn changed(pace: &mut Pace, revision: u64, now: Instant) {
        pace.note(
            Asked {
                vault: Some(Mark {
                    unlock: 3,
                    revision,
                }),
                ..Default::default()
            },
            now,
        );
    }

    const RUN: Next = Next::Run { recheck: false };
    const FRESH: Next = Next::Run { recheck: true };

    #[test]
    fn syncs_at_unlock_then_after_a_change_and_every_five_minutes() {
        let start = Instant::now();
        let mut pace = opened(start);
        let idle = seen(Phase::Idle, 0);
        assert_eq!(pace.next(&idle, start), FRESH);
        pace.ran(&idle.status, start);
        assert_eq!(pace.next(&idle, start), Next::Wait(INTERVAL));
        let later = start + Duration::from_secs(10);
        changed(&mut pace, 11, later);
        assert_eq!(pace.next(&idle, later), Next::Wait(CHANGE_DELAY));
        assert_eq!(pace.next(&idle, later + CHANGE_DELAY), RUN);
        pace.ran(&idle.status, later);
        assert_eq!(pace.next(&idle, later + INTERVAL), RUN);
        changed(&mut pace, 12, later);
        let downloaded = Seen {
            unsynced: false,
            ..seen(Phase::Idle, 0)
        };
        assert_eq!(pace.next(&downloaded, later), Next::Wait(INTERVAL));
    }

    #[test]
    fn stops_while_locked_editing_or_waiting_for_a_decision() {
        let now = Instant::now();
        let pace = opened(now);
        let mut blocked = seen(Phase::Idle, 0);
        blocked.ready = false;
        assert_eq!(pace.next(&blocked, now), Next::Wait(INTERVAL));
        let mut editing = seen(Phase::Idle, 0);
        editing.editing = true;
        assert_eq!(pace.next(&editing, now), Next::Wait(INTERVAL));
        for halt in [
            Halt::Fork,
            Halt::Conflict { server_revision: 2 },
            Halt::Revoked,
        ] {
            let halted = seen(Phase::Halted(halt), 0);
            assert_eq!(pace.next(&halted, now), Next::Wait(INTERVAL));
            assert_eq!(pace.next(&halted, now + RECHECK * 3), Next::Wait(INTERVAL));
        }
    }

    #[test]
    fn a_fixable_stop_is_rechecked_every_half_hour() {
        let start = Instant::now();
        let mut pace = opened(start);
        let unpaid = seen(Phase::Halted(Halt::PaymentDue), 0);
        assert_eq!(pace.next(&unpaid, start), FRESH);
        pace.ran(&unpaid.status, start);
        changed(&mut pace, 11, start);
        assert_eq!(pace.next(&unpaid, start), Next::Wait(RECHECK));
        assert_eq!(pace.next(&unpaid, start + RECHECK), FRESH);
        let large = seen(
            Phase::Halted(Halt::TooLarge {
                vault_bytes: 9,
                limit_bytes: 8,
            }),
            0,
        );
        assert_eq!(pace.next(&large, start + CHANGE_DELAY), RUN);
    }

    #[test]
    fn failures_back_off_and_a_change_or_focus_does_not_skip_the_wait() {
        let start = Instant::now();
        let mut pace = opened(start);
        let failing = seen(Phase::Retrying { attempt: 3 }, 3);
        pace.ran(&failing.status, start);
        changed(&mut pace, 11, start);
        pace.focused = true;
        assert_eq!(pace.next(&failing, start), Next::Wait(backoff(3)));
        assert_eq!(pace.next(&failing, start + backoff(3)), RUN);
        assert_eq!(backoff(1), Duration::from_secs(60));
        assert_eq!(backoff(3), Duration::from_secs(240));
        assert_eq!(backoff(6), RECHECK);
        assert_eq!(backoff(u32::MAX), RECHECK);
    }

    #[test]
    fn a_server_out_of_reach_never_waits_longer_than_a_minute() {
        let start = Instant::now();
        let mut pace = opened(start);
        for failures in [1, 5, 6, 400] {
            let mut failing = seen(Phase::GaveUp, failures);
            failing.status.trouble = Some(Trouble::Unreachable);
            pace.ran(&failing.status, start);
            assert_eq!(pace.next(&failing, start), Next::Wait(BACKOFF_FIRST));
            assert_eq!(pace.next(&failing, start + BACKOFF_FIRST), RUN);
            for trouble in [Trouble::ServerError, Trouble::CertificateUntrusted] {
                failing.status.trouble = Some(trouble);
                assert_eq!(pace.next(&failing, start), Next::Wait(backoff(failures)));
            }
        }
    }

    #[test]
    fn a_busy_server_sets_the_next_try() {
        let start = Instant::now();
        let mut pace = opened(start);
        let busy = seen(
            Phase::Waiting {
                retry_after_secs: 12,
            },
            0,
        );
        pace.ran(&busy.status, start);
        assert_eq!(pace.next(&busy, start), Next::Wait(Duration::from_secs(12)));
        assert_eq!(pace.next(&busy, start + Duration::from_secs(12)), RUN);
    }

    #[test]
    fn a_new_unlock_forgets_the_last_session() {
        let start = Instant::now();
        let mut pace = opened(start);
        let idle = seen(Phase::Idle, 0);
        pace.ran(&idle.status, start);
        pace.note(
            Asked {
                vault: Some(Mark {
                    unlock: 4,
                    revision: 10,
                }),
                ..Default::default()
            },
            start,
        );
        assert_eq!(pace.next(&idle, start), FRESH);
    }

    #[test]
    fn focus_syncs_at_most_twice_a_minute() {
        let start = Instant::now();
        let mut pace = opened(start);
        let idle = seen(Phase::Idle, 0);
        pace.ran(&idle.status, start);
        pace.focused = true;
        assert_eq!(pace.next(&idle, start), Next::Wait(FOCUS_GAP));
        assert_eq!(pace.next(&idle, start + FOCUS_GAP), RUN);
    }
}
