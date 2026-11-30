use std::sync::Mutex;
use std::time::{Duration, Instant};

use zeroize::Zeroize;

use crate::vault::crypto::unwrap_with_password;
use crate::vault::key_proof::SecretProof;
use crate::vault::{bytes_match, UnlockedVault, VaultResult, VaultState, WRAP_AAD};

pub const PRESENCE_TTL: Duration = Duration::from_secs(120);
pub const PRESENCE_REQUIRED: &str = "presenceRequired";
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
}

struct Grant {
    epoch: u64,
    expires_at: Instant,
    password_checked_at: Option<Instant>,
}

impl ReleasePresence {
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
        } else {
            self.record_failure()?;
        }
        verified
    }

    pub fn grant_with_password_in(&self, state: &VaultState, secret: &str) -> VaultResult<()> {
        self.grant_checked(state, secret, || {})
    }

    fn grant_checked(
        &self,
        state: &VaultState,
        secret: &str,
        during_check: impl FnOnce(),
    ) -> VaultResult<()> {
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
        let mut candidate = unwrapped?;
        let session = state.session.lock().map_err(|_| LOCK_ERROR.to_string())?;
        let unchanged = session.as_ref().is_some_and(|session| {
            state.session_epoch() == epoch
                && same_json(&session.kdf, &kdf)
                && same_json(&session.key_wrap, &key_wrap)
        });
        let Some(session) = session.as_ref().filter(|_| unchanged) else {
            candidate.zeroize();
            return Err(VAULT_CHANGED_DURING_CHECK.into());
        };
        let matched = match candidate.as_ref() {
            Some(candidate) => session.expose_vault_key(|key| Ok(bytes_match(candidate, key)))?,
            None => false,
        };
        candidate.zeroize();
        if !matched {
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
        Ok(())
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
        if let Ok(mut grant) = self.grant.lock() {
            *grant = None;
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
    let mut candidate = unwrap_with_password(secret, &session.kdf, &session.key_wrap, WRAP_AAD)?
        .ok_or("That master password does not open this vault.")?;
    let matched = session.expose_vault_key(|key| Ok(bytes_match(&candidate, key)))?;
    candidate.zeroize();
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
}
