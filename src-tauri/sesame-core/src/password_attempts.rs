use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::VaultResult;

pub const MAX_ATTEMPTS_BEFORE_COOLDOWN: u32 = 3;

#[derive(Default)]
pub struct PasswordAttempts(Mutex<Attempts>);

#[derive(Default)]
pub struct Attempts {
    failures: u32,
    until: Option<Instant>,
}

impl PasswordAttempts {
    #[cfg(feature = "test-util")]
    pub fn check_in_progress(&self) -> bool {
        self.0.try_lock().is_err()
    }

    pub fn begin(&self) -> VaultResult<MutexGuard<'_, Attempts>> {
        let guard = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.check_at(Instant::now())?;
        Ok(guard)
    }
}

impl Attempts {
    fn check_at(&self, now: Instant) -> VaultResult<()> {
        if let Some(remaining) = self.until.and_then(|end| end.checked_duration_since(now)) {
            let seconds = remaining.as_secs() + u64::from(remaining.subsec_nanos() > 0);
            if seconds == 1 {
                return Err("Too many attempts. Try again in 1 second.".into());
            }
            if seconds > 0 {
                return Err(format!(
                    "Too many attempts. Try again in {seconds} seconds."
                ));
            }
        }
        Ok(())
    }

    pub fn failed(&mut self) {
        self.failed_at(Instant::now());
    }

    fn failed_at(&mut self, now: Instant) {
        self.failures = self.failures.saturating_add(1);
        if self.failures >= MAX_ATTEMPTS_BEFORE_COOLDOWN {
            let over = (self.failures - MAX_ATTEMPTS_BEFORE_COOLDOWN).min(6);
            self.until = Some(now + Duration::from_secs((5_u64 << over).min(300)));
        }
    }

    pub fn succeeded(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_interrupted_check_preserves_the_previous_count() {
        let attempts = PasswordAttempts::default();
        for _ in 0..2 {
            attempts.begin().expect("allowed").failed();
        }
        assert!(std::panic::catch_unwind(|| {
            let _guard = attempts.begin().expect("available");
            panic!("interrupted check");
        })
        .is_err());
        attempts.begin().expect("still available").failed();
        assert!(attempts
            .begin()
            .err()
            .expect("blocked")
            .starts_with("Too many attempts."));
    }

    #[test]
    fn only_a_new_failure_after_expiry_can_extend_the_wait() {
        let mut now = Instant::now();
        let mut attempts = Attempts::default();
        for delay in [0, 0, 5, 10, 20, 40, 80, 160, 300, 300] {
            attempts.check_at(now).expect("available");
            attempts.failed_at(now);
            if delay > 0 {
                let end = now + Duration::from_secs(delay);
                for _ in 0..3 {
                    assert!(attempts
                        .check_at(now)
                        .expect_err("cooldown")
                        .contains(&format!("{delay} seconds")));
                    assert!(attempts
                        .check_at(end - Duration::from_millis(1))
                        .expect_err("remaining")
                        .contains("1 second."));
                }
                now = end;
            }
        }
        attempts.check_at(now).expect("expires");
        attempts.succeeded();
        attempts.failed_at(now);
        attempts.check_at(now).expect("fresh attempts");
    }
}
