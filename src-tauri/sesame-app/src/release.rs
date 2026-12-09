use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::vault::crypto::unwrap_with_password;
use crate::vault::key_proof::SecretProof;
use crate::vault::{bytes_match, UnlockedVault, VaultResult, VaultState, WRAP_AAD};

pub const PRESENCE_TTL: Duration = Duration::from_secs(120);
pub const PRESENCE_REQUIRED: &str = "presenceRequired";
pub const SECRET_BURST_SHORT_WINDOW: Duration = Duration::from_secs(60);
pub const SECRET_BURST_SHORT_LIMIT: usize = 15;
pub const SECRET_BURST_LONG_WINDOW: Duration = Duration::from_secs(15 * 60);
pub const SECRET_BURST_LONG_LIMIT: usize = 40;
pub const VAULT_CHANGED_DURING_CHECK: &str =
    "The vault locked or changed while Sesame checked the master password. Try again.";
const WRONG_PASSWORD: &str = "That master password does not open this vault.";
const MAX_ATTEMPTS_BEFORE_COOLDOWN: u32 = 3;
const COOLDOWN_BASE: Duration = Duration::from_secs(5);
const COOLDOWN_MAX: Duration = Duration::from_secs(300);

#[derive(Default)]
pub struct ReleasePresence {
    checking: Mutex<()>,
    grant: Mutex<Option<Grant>>,
    failures: Mutex<u32>,
    cooldown_until: Mutex<Option<Instant>>,
    strict_secret_presence: AtomicBool,
    burst: Mutex<BurstGuard>,
}

#[derive(Default)]
struct BurstGuard {
    lock_generation: Option<u64>,
    timestamps: VecDeque<Instant>,
    tripped: bool,
}

impl BurstGuard {
    fn reset_if_new_generation(&mut self, lock_generation: u64) {
        if self.lock_generation != Some(lock_generation) {
            self.lock_generation = Some(lock_generation);
            self.timestamps.clear();
            self.tripped = false;
        }
    }

    fn prune(&mut self, now: Instant) {
        while let Some(&oldest) = self.timestamps.front() {
            if now.saturating_duration_since(oldest) > SECRET_BURST_LONG_WINDOW {
                self.timestamps.pop_front();
            } else {
                break;
            }
        }
    }

    fn would_trip(&self, now: Instant) -> bool {
        if self.tripped {
            return true;
        }
        let short_count = self
            .timestamps
            .iter()
            .filter(|&&at| now.saturating_duration_since(at) <= SECRET_BURST_SHORT_WINDOW)
            .count();
        short_count >= SECRET_BURST_SHORT_LIMIT || self.timestamps.len() >= SECRET_BURST_LONG_LIMIT
    }

    fn record_read_at(&mut self, lock_generation: u64, now: Instant) -> bool {
        self.reset_if_new_generation(lock_generation);
        self.prune(now);
        if self.would_trip(now) {
            self.tripped = true;
            return false;
        }
        self.timestamps.push_back(now);
        true
    }

    fn clear(&mut self) {
        self.timestamps.clear();
        self.tripped = false;
    }
}

struct Grant {
    epoch: u64,
    expires_at: Instant,
    password_checked_at: Option<Instant>,
}

impl ReleasePresence {
    pub fn strict_secret_presence(&self) -> bool {
        self.strict_secret_presence.load(Ordering::Acquire)
    }

    pub fn set_strict_secret_presence(&self, strict: bool) {
        self.strict_secret_presence.store(strict, Ordering::Release);
        if strict {
            self.revoke();
        }
    }

    pub fn require_everyday_release(&self, epoch: u64, lock_generation: u64) -> VaultResult<()> {
        self.require_everyday_release_at(epoch, lock_generation, Instant::now())
    }

    pub fn require_everyday_release_at(
        &self,
        epoch: u64,
        lock_generation: u64,
        now: Instant,
    ) -> VaultResult<()> {
        if self.strict_secret_presence() {
            return self.require(epoch);
        }
        let allowed = {
            let mut burst = self.burst.lock().map_err(|_| LOCK_ERROR.to_string())?;
            burst.record_read_at(lock_generation, now)
        };
        if allowed {
            Ok(())
        } else {
            self.drop_grant();
            Err(PRESENCE_REQUIRED.into())
        }
    }

    pub fn check_everyday_release(&self, epoch: u64, lock_generation: u64) -> VaultResult<()> {
        self.check_everyday_release_at(epoch, lock_generation, Instant::now())
    }

    pub fn check_everyday_release_at(
        &self,
        epoch: u64,
        lock_generation: u64,
        now: Instant,
    ) -> VaultResult<()> {
        if self.strict_secret_presence() {
            return self.require(epoch);
        }
        let mut burst = self.burst.lock().map_err(|_| LOCK_ERROR.to_string())?;
        burst.reset_if_new_generation(lock_generation);
        burst.prune(now);
        if burst.would_trip(now) {
            Err(PRESENCE_REQUIRED.into())
        } else {
            Ok(())
        }
    }

    pub fn require(&self, epoch: u64) -> VaultResult<()> {
        let grant = self.grant.lock().map_err(|_| LOCK_ERROR.to_string())?;
        match grant.as_ref() {
            Some(grant) if grant.epoch == epoch && grant.expires_at > Instant::now() => Ok(()),
            _ => Err(PRESENCE_REQUIRED.into()),
        }
    }

    pub fn require_password_since(&self, epoch: u64, since: Instant) -> VaultResult<()> {
        let grant = self.grant.lock().map_err(|_| LOCK_ERROR.to_string())?;
        match grant.as_ref() {
            Some(grant)
                if grant.epoch == epoch
                    && grant.expires_at > Instant::now()
                    && grant
                        .password_checked_at
                        .is_some_and(|checked| checked >= since) =>
            {
                Ok(())
            }
            _ => Err(PRESENCE_REQUIRED.into()),
        }
    }

    pub fn ready_for_password(&self) -> VaultResult<()> {
        self.await_cooldown()
    }

    pub fn begin_secret_check(&self) -> VaultResult<std::sync::MutexGuard<'_, ()>> {
        let checking = self.checking.lock().map_err(|_| LOCK_ERROR.to_string())?;
        self.await_cooldown()?;
        Ok(checking)
    }

    pub fn count_wrong_secret(&self) -> VaultResult<()> {
        self.record_failure()
    }

    pub fn count_right_secret(&self) -> VaultResult<()> {
        let mut failures = self.failures.lock().map_err(|_| LOCK_ERROR.to_string())?;
        *failures = 0;
        Ok(())
    }

    pub fn grant_with_proof(
        &self,
        state: &VaultState,
        proof: &SecretProof,
        locked: &str,
    ) -> VaultResult<()> {
        let _checking = self.begin_secret_check()?;
        let session = state.session.lock().map_err(|_| LOCK_ERROR.to_string())?;
        let session = session.as_ref().ok_or(locked)?;
        let epoch = state.session_epoch();
        if !proof.opens(session)? {
            self.record_failure()?;
            return Err(WRONG_PASSWORD.into());
        }
        let mut grant = self.grant.lock().map_err(|_| LOCK_ERROR.to_string())?;
        let now = Instant::now();
        *grant = Some(Grant {
            epoch,
            expires_at: now + PRESENCE_TTL,
            password_checked_at: Some(now),
        });
        let mut failures = self.failures.lock().map_err(|_| LOCK_ERROR.to_string())?;
        *failures = 0;
        drop(failures);
        drop(grant);
        self.clear_burst();
        Ok(())
    }

    pub fn grant_with_password(
        &self,
        session: &UnlockedVault,
        epoch: u64,
        secret: &str,
    ) -> VaultResult<()> {
        let _checking = self.begin_secret_check()?;
        let verified = verify_master_password(session, secret);
        if verified.is_ok() {
            let mut grant = self.grant.lock().map_err(|_| LOCK_ERROR.to_string())?;
            let now = Instant::now();
            *grant = Some(Grant {
                epoch,
                expires_at: now + PRESENCE_TTL,
                password_checked_at: Some(now),
            });
            let mut failures = self.failures.lock().map_err(|_| LOCK_ERROR.to_string())?;
            *failures = 0;
            drop(failures);
            drop(grant);
            self.clear_burst();
        } else {
            self.record_failure()?;
        }
        verified
    }

    pub fn grant_with_password_in(&self, state: &VaultState, secret: &str) -> VaultResult<()> {
        self.grant_checked(state, secret, || {})
    }

    pub fn verify_password_and_commit_in<T>(
        &self,
        state: &VaultState,
        secret: &str,
        commit: impl FnOnce() -> VaultResult<T>,
    ) -> VaultResult<T> {
        self.verify_and_commit_checked(state, secret, || {}, commit)
    }

    fn verify_and_commit_checked<T>(
        &self,
        state: &VaultState,
        secret: &str,
        during_check: impl FnOnce(),
        commit: impl FnOnce() -> VaultResult<T>,
    ) -> VaultResult<T> {
        let _checking = self.checking.lock().map_err(|_| LOCK_ERROR.to_string())?;
        self.await_cooldown()?;
        let (epoch, kdf, key_wrap) = {
            let session = state.session.lock().map_err(|_| LOCK_ERROR.to_string())?;
            let session = session.as_ref().ok_or("Unlock your vault first.")?;
            (
                state.session_epoch(),
                session.kdf.clone(),
                session.key_wrap.clone(),
            )
        };
        let unwrapped = unwrap_with_password(secret, &kdf, &key_wrap, WRAP_AAD);
        during_check();
        let candidate = unwrapped?;
        let session = state.session.lock().map_err(|_| LOCK_ERROR.to_string())?;
        let unchanged = session.as_ref().is_some_and(|session| {
            state.session_epoch() == epoch
                && same_json(&session.kdf, &kdf)
                && same_json(&session.key_wrap, &key_wrap)
        });
        let Some(session) = session.as_ref().filter(|_| unchanged) else {
            return Err(VAULT_CHANGED_DURING_CHECK.into());
        };
        let matched = match candidate.as_deref() {
            Some(candidate) => session.expose_vault_key(|key| Ok(bytes_match(candidate, key)))?,
            None => false,
        };
        drop(candidate);
        if !matched {
            self.record_failure()?;
            return Err(WRONG_PASSWORD.into());
        }
        let mut failures = self.failures.lock().map_err(|_| LOCK_ERROR.to_string())?;
        *failures = 0;
        drop(failures);
        commit()
    }

    fn grant_checked(
        &self,
        state: &VaultState,
        secret: &str,
        during_check: impl FnOnce(),
    ) -> VaultResult<()> {
        self.verify_and_commit_checked(state, secret, during_check, || {
            let epoch = state.session_epoch();
            let mut grant = self.grant.lock().map_err(|_| LOCK_ERROR.to_string())?;
            let now = Instant::now();
            *grant = Some(Grant {
                epoch,
                expires_at: now + PRESENCE_TTL,
                password_checked_at: Some(now),
            });
            drop(grant);
            self.clear_burst();
            Ok(())
        })
    }

    pub fn grant_after_unlock(&self, epoch: u64) {
        if let Ok(mut grant) = self.grant.lock() {
            *grant = Some(Grant {
                epoch,
                expires_at: Instant::now() + PRESENCE_TTL,
                password_checked_at: None,
            });
        }
        if let Ok(mut failures) = self.failures.lock() {
            *failures = 0;
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn grant_until(&self, epoch: u64, expires_at: Instant) {
        *self.grant.lock().expect("grant lock") = Some(Grant {
            epoch,
            expires_at,
            password_checked_at: Some(Instant::now()),
        });
    }

    pub fn revoke(&self) {
        self.drop_grant();
    }

    fn drop_grant(&self) {
        if let Ok(mut grant) = self.grant.lock() {
            *grant = None;
        }
    }

    fn clear_burst(&self) {
        if let Ok(mut burst) = self.burst.lock() {
            burst.clear();
        }
    }

    fn await_cooldown(&self) -> VaultResult<()> {
        let until = *self
            .cooldown_until
            .lock()
            .map_err(|_| LOCK_ERROR.to_string())?;
        match until {
            Some(until) if until > Instant::now() => {
                Err("Too many attempts. Wait a moment and try again.".into())
            }
            _ => Ok(()),
        }
    }

    fn record_failure(&self) -> VaultResult<()> {
        let mut failures = self.failures.lock().map_err(|_| LOCK_ERROR.to_string())?;
        *failures = failures.saturating_add(1);
        if *failures >= MAX_ATTEMPTS_BEFORE_COOLDOWN {
            let over = (*failures - MAX_ATTEMPTS_BEFORE_COOLDOWN).min(6);
            let cooldown = COOLDOWN_BASE * (1_u32 << over);
            let mut until = self
                .cooldown_until
                .lock()
                .map_err(|_| LOCK_ERROR.to_string())?;
            *until = Some(Instant::now() + cooldown.min(COOLDOWN_MAX));
        }
        Ok(())
    }
}

fn verify_master_password(session: &UnlockedVault, secret: &str) -> VaultResult<()> {
    let candidate = unwrap_with_password(secret, &session.kdf, &session.key_wrap, WRAP_AAD)?
        .ok_or("That master password does not open this vault.")?;
    let matched = session.expose_vault_key(|key| Ok(bytes_match(&candidate, key)))?;
    drop(candidate);
    if matched {
        Ok(())
    } else {
        Err("That master password does not open this vault.".into())
    }
}

fn same_json<T: serde::Serialize>(left: &T, right: &T) -> bool {
    match (serde_json::to_vec(left), serde_json::to_vec(right)) {
        (Ok(left), Ok(right)) => left == right,
        _ => false,
    }
}

const LOCK_ERROR: &str = "Sesame could not read the vault session.";

#[cfg(test)]
mod tests {
    use super::*;
    use sesame_core::api::create_vault;

    fn session() -> UnlockedVault {
        let (opened, _) =
            create_vault("fictional master password", "Fictional vault").expect("created vault");
        let path =
            std::env::temp_dir().join(format!("sesame-release-{}", crate::vault::random_id()));
        UnlockedVault::from_opened(path, &opened).expect("unlocked vault")
    }

    #[test]
    fn without_a_grant_presence_is_required() {
        let presence = ReleasePresence::default();
        assert_eq!(presence.require(7), Err(PRESENCE_REQUIRED.to_string()));
    }

    #[test]
    fn an_expired_grant_presence_is_required() {
        let presence = ReleasePresence::default();
        *presence.grant.lock().expect("grant lock") = Some(Grant {
            epoch: 7,
            expires_at: Instant::now() - Duration::from_secs(1),
            password_checked_at: None,
        });
        assert_eq!(presence.require(7), Err(PRESENCE_REQUIRED.to_string()));
    }

    #[test]
    fn only_a_password_check_after_the_given_moment_counts_as_fresh() {
        let opened = session();
        let presence = ReleasePresence::default();
        presence.grant_after_unlock(7);
        let since = Instant::now();
        assert!(presence.require(7).is_ok());
        assert_eq!(
            presence.require_password_since(7, since),
            Err(PRESENCE_REQUIRED.to_string())
        );
        presence
            .grant_with_password(&opened, 7, "fictional master password")
            .expect("password accepted");
        assert!(presence.require_password_since(7, since).is_ok());
        assert_eq!(
            presence.require_password_since(8, since),
            Err(PRESENCE_REQUIRED.to_string())
        );
        assert_eq!(
            presence.require_password_since(7, Instant::now() + Duration::from_secs(1)),
            Err(PRESENCE_REQUIRED.to_string())
        );
        presence.grant_after_unlock(7);
        assert_eq!(
            presence.require_password_since(7, since),
            Err(PRESENCE_REQUIRED.to_string())
        );
    }

    fn vault() -> crate::test_support::TestVault {
        crate::test_support::TestVault::with_login("fictional-login", "https://northwind.example")
    }

    #[test]
    fn the_master_password_check_leaves_the_session_free_and_grants_the_epoch_it_checked() {
        let vault = vault();
        let presence = ReleasePresence::default();
        let epoch = vault.state.session_epoch();
        let mut session_was_free = false;
        presence
            .grant_checked(&vault.state, "fictional master password", || {
                session_was_free = vault.state.session.try_lock().is_ok();
            })
            .expect("password accepted");
        assert!(session_was_free);
        assert!(presence.require(epoch).is_ok());
        assert_eq!(
            presence.require(epoch + 1),
            Err(PRESENCE_REQUIRED.to_string())
        );
    }

    #[test]
    fn a_lock_or_a_new_session_during_the_check_gets_no_grant() {
        let vault = vault();
        let presence = ReleasePresence::default();
        let first = vault.state.session_epoch();
        assert_eq!(
            presence.grant_checked(&vault.state, "fictional master password", || {
                vault.state.lock_for_lifecycle().expect("locked");
            }),
            Err(VAULT_CHANGED_DURING_CHECK.to_string())
        );
        assert_eq!(presence.require(first), Err(PRESENCE_REQUIRED.to_string()));

        vault.reopen();
        let reopened = vault.state.session_epoch();
        assert_eq!(
            presence.grant_checked(&vault.state, "fictional master password", || {
                vault.reopen();
            }),
            Err(VAULT_CHANGED_DURING_CHECK.to_string())
        );
        for epoch in [reopened, vault.state.session_epoch()] {
            assert_eq!(presence.require(epoch), Err(PRESENCE_REQUIRED.to_string()));
        }
    }

    #[test]
    fn checks_run_one_at_a_time_so_wrong_passwords_still_reach_the_cooldown() {
        let vault = vault();
        let presence = ReleasePresence::default();
        let mut overlapped = false;
        let _ = presence.grant_checked(&vault.state, "fictional wrong password", || {
            overlapped = presence.checking.try_lock().is_ok();
        });
        assert!(!overlapped);
        for _ in 1..MAX_ATTEMPTS_BEFORE_COOLDOWN {
            let _ = presence.grant_with_password_in(&vault.state, "fictional wrong password");
        }
        assert_eq!(
            presence.grant_with_password_in(&vault.state, "fictional master password"),
            Err("Too many attempts. Wait a moment and try again.".to_string())
        );
        assert_eq!(
            presence.require(vault.state.session_epoch()),
            Err(PRESENCE_REQUIRED.to_string())
        );
    }

    #[test]
    fn an_unlock_grant_covers_its_epoch_and_ends_when_revoked() {
        let presence = ReleasePresence::default();
        presence.grant_after_unlock(7);
        assert!(presence.require(7).is_ok());
        assert_eq!(presence.require(8), Err(PRESENCE_REQUIRED.to_string()));
        presence.revoke();
        assert_eq!(presence.require(7), Err(PRESENCE_REQUIRED.to_string()));
    }

    #[test]
    fn an_unlock_grant_replaces_an_expired_one_and_clears_failures() {
        let presence = ReleasePresence::default();
        presence.grant_until(7, Instant::now() - Duration::from_secs(1));
        *presence.failures.lock().expect("failures lock") = 2;
        assert_eq!(presence.require(7), Err(PRESENCE_REQUIRED.to_string()));

        presence.grant_after_unlock(7);

        assert!(presence.require(7).is_ok());
        assert_eq!(*presence.failures.lock().expect("failures lock"), 0);
    }

    #[test]
    fn a_grant_covers_its_epoch_only() {
        let presence = ReleasePresence::default();
        let vault = session();
        presence
            .grant_with_password(&vault, 7, "fictional master password")
            .expect("granted");
        assert!(presence.require(7).is_ok());
        assert_eq!(presence.require(8), Err(PRESENCE_REQUIRED.to_string()));
    }

    #[test]
    fn a_wrong_password_grants_nothing_and_earns_a_cooldown() {
        let presence = ReleasePresence::default();
        let vault = session();
        for _ in 0..MAX_ATTEMPTS_BEFORE_COOLDOWN {
            assert!(presence
                .grant_with_password(&vault, 7, "fictional wrong password")
                .is_err());
        }
        assert_eq!(
            presence.grant_with_password(&vault, 7, "fictional master password"),
            Err("Too many attempts. Wait a moment and try again.".to_string())
        );
        assert_eq!(presence.require(7), Err(PRESENCE_REQUIRED.to_string()));
    }

    #[test]
    fn a_correct_password_after_failures_resets_the_cooldown() {
        let presence = ReleasePresence::default();
        let vault = session();
        for _ in 0..MAX_ATTEMPTS_BEFORE_COOLDOWN - 1 {
            assert!(presence
                .grant_with_password(&vault, 7, "fictional wrong password")
                .is_err());
        }
        assert!(presence
            .grant_with_password(&vault, 7, "fictional master password")
            .is_ok());
        assert!(presence.require(7).is_ok());
    }

    #[test]
    fn revoking_drops_the_grant() {
        let presence = ReleasePresence::default();
        let vault = session();
        presence
            .grant_with_password(&vault, 7, "fictional master password")
            .expect("granted");
        presence.revoke();
        assert_eq!(presence.require(7), Err(PRESENCE_REQUIRED.to_string()));
    }

    #[test]
    fn short_burst_limit_trips_even_with_unlock_grant_and_revokes_it() {
        let presence = ReleasePresence::default();
        let now = Instant::now();
        presence.grant_after_unlock(7);
        assert!(presence.require(7).is_ok());

        for i in 0..SECRET_BURST_SHORT_LIMIT {
            assert!(
                presence
                    .require_everyday_release_at(
                        7 + i as u64,
                        1,
                        now + Duration::from_millis(i as u64)
                    )
                    .is_ok(),
                "read {i} should succeed"
            );
        }

        assert_eq!(
            presence.check_everyday_release_at(99, 1, now + Duration::from_secs(1)),
            Err(PRESENCE_REQUIRED.to_string())
        );
        assert_eq!(
            presence.require_everyday_release_at(99, 1, now + Duration::from_secs(1)),
            Err(PRESENCE_REQUIRED.to_string())
        );
        assert_eq!(presence.require(7), Err(PRESENCE_REQUIRED.to_string()));

        assert_eq!(
            presence.require_everyday_release_at(
                100,
                1,
                now + SECRET_BURST_SHORT_WINDOW + Duration::from_secs(30)
            ),
            Err(PRESENCE_REQUIRED.to_string())
        );
    }

    #[test]
    fn sustained_window_burst_limit_trips_on_slow_scraping() {
        let presence = ReleasePresence::default();
        let base = Instant::now();
        for i in 0..SECRET_BURST_LONG_LIMIT {
            let at = base + Duration::from_secs((i as u64) * 20);
            assert!(
                presence.require_everyday_release_at(7, 1, at).is_ok(),
                "sustained read {i} should succeed"
            );
        }
        let at = base + Duration::from_secs((SECRET_BURST_LONG_LIMIT as u64) * 20);
        assert_eq!(
            presence.require_everyday_release_at(7, 1, at),
            Err(PRESENCE_REQUIRED.to_string())
        );
    }

    #[test]
    fn master_password_confirmation_or_new_lock_generation_resets_a_tripped_burst() {
        let presence = ReleasePresence::default();
        let opened = session();
        let now = Instant::now();

        for _ in 0..SECRET_BURST_SHORT_LIMIT {
            presence
                .require_everyday_release_at(7, 1, now)
                .expect("within limit");
        }
        assert_eq!(
            presence.require_everyday_release_at(7, 1, now),
            Err(PRESENCE_REQUIRED.to_string())
        );

        presence
            .grant_with_password(&opened, 7, "fictional master password")
            .expect("confirmed");
        for _ in 0..SECRET_BURST_SHORT_LIMIT {
            presence
                .require_everyday_release_at(7, 1, now)
                .expect("fresh budget after password");
        }
        assert_eq!(
            presence.require_everyday_release_at(7, 1, now),
            Err(PRESENCE_REQUIRED.to_string())
        );

        assert!(presence.require_everyday_release_at(8, 2, now).is_ok());
    }

    #[test]
    fn the_window_prompt_and_a_proof_reset_a_tripped_burst_too() {
        let vault = vault();
        let epoch = vault.state.session_epoch();
        let now = Instant::now();
        let trip = |presence: &ReleasePresence| {
            for _ in 0..SECRET_BURST_SHORT_LIMIT {
                let _ = presence.require_everyday_release_at(epoch, 1, now);
            }
            assert_eq!(
                presence.require_everyday_release_at(epoch, 1, now),
                Err(PRESENCE_REQUIRED.to_string())
            );
        };

        let prompted = ReleasePresence::default();
        trip(&prompted);
        prompted
            .grant_with_password_in(&vault.state, "fictional master password")
            .expect("confirmed in the window");
        assert!(prompted.require_everyday_release_at(epoch, 1, now).is_ok());

        let proved = ReleasePresence::default();
        trip(&proved);
        let settings = {
            let session = vault.state.session.lock().expect("session lock");
            crate::vault::key_proof::KeySettings::of(session.as_ref().expect("session"))
        };
        let proof =
            SecretProof::master_password(&settings, "fictional master password").expect("derived");
        proved
            .grant_with_proof(&vault.state, &proof, "locked")
            .expect("confirmed with a proof");
        assert!(proved.require_everyday_release_at(epoch, 1, now).is_ok());
    }

    #[test]
    fn ending_a_grant_keeps_the_read_count() {
        let presence = ReleasePresence::default();
        let now = Instant::now();
        for _ in 0..SECRET_BURST_SHORT_LIMIT {
            presence
                .require_everyday_release_at(7, 1, now)
                .expect("within limit");
        }
        presence.revoke();
        assert_eq!(
            presence.require_everyday_release_at(7, 1, now),
            Err(PRESENCE_REQUIRED.to_string())
        );
    }

    #[test]
    fn a_tripped_burst_stays_tripped_after_every_read_ages_out() {
        let presence = ReleasePresence::default();
        let now = Instant::now();
        for _ in 0..SECRET_BURST_SHORT_LIMIT {
            presence
                .require_everyday_release_at(7, 1, now)
                .expect("within limit");
        }
        assert_eq!(
            presence.require_everyday_release_at(7, 1, now),
            Err(PRESENCE_REQUIRED.to_string())
        );
        for later in [
            SECRET_BURST_LONG_WINDOW + Duration::from_secs(1),
            Duration::from_secs(24 * 60 * 60),
        ] {
            assert_eq!(
                presence.check_everyday_release_at(7, 1, now + later),
                Err(PRESENCE_REQUIRED.to_string())
            );
            assert_eq!(
                presence.require_everyday_release_at(7, 1, now + later),
                Err(PRESENCE_REQUIRED.to_string())
            );
        }
    }

    #[test]
    fn a_grant_ends_when_it_was_set_to_however_often_it_is_used() {
        let presence = ReleasePresence::default();
        let expires_at = Instant::now() + Duration::from_secs(60);
        presence.grant_until(7, expires_at);
        for _ in 0..3 {
            assert!(presence.require(7).is_ok());
        }
        let kept = presence
            .grant
            .lock()
            .expect("grant lock")
            .as_ref()
            .map(|grant| grant.expires_at);
        assert_eq!(kept, Some(expires_at));
        presence.grant_until(7, Instant::now());
        assert_eq!(presence.require(7), Err(PRESENCE_REQUIRED.to_string()));
    }

    #[test]
    fn concurrent_secret_reads_cannot_exceed_the_burst_limit() {
        let presence = std::sync::Arc::new(ReleasePresence::default());
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(32));
        let mut handles = Vec::new();
        for _ in 0..32 {
            let presence = std::sync::Arc::clone(&presence);
            let barrier = std::sync::Arc::clone(&barrier);
            handles.push(std::thread::spawn(move || {
                barrier.wait();
                presence.require_everyday_release(7, 1).is_ok()
            }));
        }
        let allowed = handles
            .into_iter()
            .filter_map(|handle| handle.join().expect("thread joined").then_some(()))
            .count();
        assert_eq!(allowed, SECRET_BURST_SHORT_LIMIT);
    }

    #[test]
    fn verify_and_commit_refuses_when_vault_locks_or_reopens_during_check() {
        let vault = vault();
        let presence = ReleasePresence::default();
        let mut committed = false;
        assert_eq!(
            presence.verify_and_commit_checked(
                &vault.state,
                "fictional master password",
                || {
                    vault.state.lock_for_lifecycle().expect("locked");
                },
                || {
                    committed = true;
                    Ok(())
                }
            ),
            Err(VAULT_CHANGED_DURING_CHECK.to_string())
        );
        assert!(!committed);

        vault.reopen();
        assert_eq!(
            presence.verify_and_commit_checked(
                &vault.state,
                "fictional master password",
                || {
                    vault.reopen();
                },
                || {
                    committed = true;
                    Ok(())
                }
            ),
            Err(VAULT_CHANGED_DURING_CHECK.to_string())
        );
        assert!(!committed);
    }

    #[test]
    fn enabling_strict_mode_immediately_drops_existing_grants() {
        let presence = ReleasePresence::default();
        presence.grant_after_unlock(7);
        assert!(presence.require(7).is_ok());

        presence.set_strict_secret_presence(true);
        assert!(presence.strict_secret_presence());
        assert_eq!(
            presence.require_everyday_release(7, 1),
            Err(PRESENCE_REQUIRED.to_string())
        );
        assert_eq!(
            presence.check_everyday_release(7, 1),
            Err(PRESENCE_REQUIRED.to_string())
        );
    }
}
