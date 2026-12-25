use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use sesame_core::key_bytes::KeyBytes;
use sesame_core::types::{CipherBlob, KdfParams};
use sesame_core::VaultResult;

pub const STAGED_LIFETIME: Duration = Duration::from_secs(10 * 60);
const NOT_READY: &str = "Show and save the new recovery kit first.";
const EXPIRED: &str =
    "The new recovery kit was shown too long ago. Show it again before you continue.";
pub const KIT_REPLACED: &str =
    "The recovery kit you saved is no longer the one waiting. Nothing changed. Start again and save the new kit.";

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PreparedRecovery {
    pub wrap: CipherBlob,
    pub kdf: KdfParams,
}

struct Staged {
    key: KeyBytes,
    recovery: PreparedRecovery,
    kit: Option<Zeroizing<String>>,
    at: Instant,
}

impl Staged {
    fn shows(&self, shown: &str) -> bool {
        self.kit.as_ref().is_some_and(|kit| same_text(kit, shown))
    }
}

fn same_text(left: &str, right: &str) -> bool {
    left == right
}

pub struct TakenKeyChange {
    pub key: KeyBytes,
    pub recovery: PreparedRecovery,
    pub kit: Option<Zeroizing<String>>,
}

#[derive(Default)]
pub struct PreparedKeyChange {
    staged: Mutex<Option<Staged>>,
}

impl PreparedKeyChange {
    pub fn stage(&self, key: &[u8; 32], recovery: PreparedRecovery, now: Instant) {
        self.put(key, recovery, None, now);
    }

    pub fn stage_with_kit(
        &self,
        key: &[u8; 32],
        recovery: PreparedRecovery,
        kit: &str,
        now: Instant,
    ) {
        self.put(key, recovery, Some(Zeroizing::new(kit.to_string())), now);
    }

    pub fn put_back(&self, taken: TakenKeyChange, now: Instant) {
        self.put(&taken.key, taken.recovery, taken.kit, now);
    }

    fn put(
        &self,
        key: &[u8; 32],
        recovery: PreparedRecovery,
        kit: Option<Zeroizing<String>>,
        now: Instant,
    ) {
        if let Ok(mut guard) = self.staged.lock() {
            *guard = Some(Staged {
                key: KeyBytes::copy_of(key),
                recovery,
                kit,
                at: now,
            });
        }
    }

    pub fn take(&self, now: Instant) -> VaultResult<(KeyBytes, PreparedRecovery)> {
        let taken = self.take_all(now)?;
        Ok((taken.key, taken.recovery))
    }

    pub fn take_all(&self, now: Instant) -> VaultResult<TakenKeyChange> {
        self.take_all_shown(None, now)
    }

    pub fn take_all_shown(&self, shown: Option<&str>, now: Instant) -> VaultResult<TakenKeyChange> {
        let mut guard = self.staged.lock().map_err(|_| NOT_READY.to_string())?;
        if let (Some(shown), Some(staged)) = (shown, guard.as_ref()) {
            if !staged.shows(shown) {
                return Err(KIT_REPLACED.to_string());
            }
        }
        let staged = guard.take().ok_or_else(|| NOT_READY.to_string())?;
        drop(guard);
        if now.saturating_duration_since(staged.at) > STAGED_LIFETIME {
            return Err(EXPIRED.to_string());
        }
        Ok(TakenKeyChange {
            key: staged.key,
            recovery: staged.recovery,
            kit: staged.kit,
        })
    }

    pub fn staged_kit(&self, now: Instant) -> VaultResult<Zeroizing<String>> {
        let guard = self.staged.lock().map_err(|_| NOT_READY.to_string())?;
        let staged = guard.as_ref().ok_or_else(|| NOT_READY.to_string())?;
        if now.saturating_duration_since(staged.at) > STAGED_LIFETIME {
            return Err(EXPIRED.to_string());
        }
        staged.kit.clone().ok_or_else(|| NOT_READY.to_string())
    }

    pub fn staged_kit_shown(&self, shown: &str, now: Instant) -> VaultResult<Zeroizing<String>> {
        let kit = self.staged_kit(now)?;
        if !same_text(&kit, shown) {
            return Err(KIT_REPLACED.to_string());
        }
        Ok(kit)
    }

    pub fn still_shows(&self, shown: &str) -> bool {
        self.staged
            .lock()
            .is_ok_and(|guard| guard.as_ref().is_some_and(|staged| staged.shows(shown)))
    }

    pub fn discard(&self) {
        if let Ok(mut guard) = self.staged.lock() {
            *guard = None;
        }
    }

    #[cfg(any(test, feature = "test-util"))]
    pub fn is_staged(&self) -> bool {
        self.staged.lock().is_ok_and(|guard| guard.is_some())
    }
}

impl Drop for PreparedKeyChange {
    fn drop(&mut self) {
        self.discard();
    }
}

#[cfg(any(test, feature = "test-util"))]
pub fn fictional_recovery() -> PreparedRecovery {
    PreparedRecovery {
        wrap: CipherBlob {
            nonce: "fictional-nonce".to_string(),
            ciphertext: "fictional-ciphertext".to_string(),
        },
        kdf: KdfParams {
            algorithm: "argon2id".to_string(),
            salt: "fictional-salt".to_string(),
            memory_kib: 19_456,
            iterations: 2,
            parallelism: 1,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_staged_key_is_handed_over_once_and_never_twice() {
        let staged = PreparedKeyChange::default();
        let now = Instant::now();
        assert!(staged.take(now).is_err());
        staged.stage(&[4u8; 32], fictional_recovery(), now);
        assert!(staged.is_staged());
        let (key, recovery) = staged.take(now).expect("taken");
        assert_eq!(*key, [4u8; 32]);
        assert_eq!(recovery.wrap.nonce, "fictional-nonce");
        assert!(!staged.is_staged());
        assert_eq!(staged.take(now).err().expect("refused"), NOT_READY);
    }

    #[test]
    fn a_staged_key_expires_and_is_gone_after_the_refusal() {
        let staged = PreparedKeyChange::default();
        let now = Instant::now();
        staged.stage(&[4u8; 32], fictional_recovery(), now);
        let late = now + STAGED_LIFETIME + Duration::from_secs(1);
        assert_eq!(staged.take(late).err().expect("refused"), EXPIRED);
        assert!(!staged.is_staged());
        assert!(staged.take(late).is_err());
    }

    #[test]
    fn a_kit_that_was_replaced_is_refused_and_the_newer_one_stays_staged() {
        let staged = PreparedKeyChange::default();
        let now = Instant::now();
        staged.stage_with_kit(&[1u8; 32], fictional_recovery(), "FICTIONAL-KIT-A", now);
        assert!(staged.still_shows("FICTIONAL-KIT-A"));
        assert_eq!(
            staged
                .staged_kit_shown("FICTIONAL-KIT-A", now)
                .expect("shown")
                .as_str(),
            "FICTIONAL-KIT-A"
        );
        staged.stage_with_kit(&[2u8; 32], fictional_recovery(), "FICTIONAL-KIT-B", now);
        assert!(!staged.still_shows("FICTIONAL-KIT-A"));
        assert_eq!(
            staged.staged_kit_shown("FICTIONAL-KIT-A", now).err(),
            Some(KIT_REPLACED.to_string())
        );
        assert_eq!(
            staged.take_all_shown(Some("FICTIONAL-KIT-A"), now).err(),
            Some(KIT_REPLACED.to_string())
        );
        assert!(staged.is_staged(), "a refusal keeps the newer kit");
        let taken = staged
            .take_all_shown(Some("FICTIONAL-KIT-B"), now)
            .expect("taken");
        assert_eq!(*taken.key, [2u8; 32]);
        staged.stage(&[3u8; 32], fictional_recovery(), now);
        assert_eq!(
            staged.take_all_shown(Some("FICTIONAL-KIT-B"), now).err(),
            Some(KIT_REPLACED.to_string()),
            "a staged key with no kit matches no shown kit"
        );
    }

    #[test]
    fn a_new_kit_replaces_the_one_before_and_cancel_forgets_it() {
        let staged = PreparedKeyChange::default();
        let now = Instant::now();
        staged.stage(&[1u8; 32], fictional_recovery(), now);
        staged.stage(&[2u8; 32], fictional_recovery(), now);
        assert_eq!(*staged.take(now).expect("taken").0, [2u8; 32]);
        staged.stage(&[3u8; 32], fictional_recovery(), now);
        staged.discard();
        assert!(staged.take(now).is_err());
    }

    #[test]
    fn a_staged_key_is_taken_right_at_the_end_of_its_lifetime() {
        let staged = PreparedKeyChange::default();
        let now = Instant::now();
        staged.stage(&[5u8; 32], fictional_recovery(), now);
        assert!(staged.take(now + STAGED_LIFETIME).is_ok());
    }

    #[test]
    fn a_staged_kit_can_be_read_without_taking_it_and_is_put_back_after_a_refusal() {
        let staged = PreparedKeyChange::default();
        let now = Instant::now();
        staged.stage(&[4u8; 32], fictional_recovery(), now);
        assert!(staged.staged_kit(now).is_err(), "staged without a kit");

        staged.stage_with_kit(&[4u8; 32], fictional_recovery(), "FICTIONAL-KIT", now);
        assert_eq!(
            staged.staged_kit(now).expect("kit").as_str(),
            "FICTIONAL-KIT"
        );
        assert!(staged.is_staged(), "reading the kit takes nothing");
        assert!(staged
            .staged_kit(now + STAGED_LIFETIME + Duration::from_secs(1))
            .is_err());

        let taken = staged.take_all(now).expect("taken");
        assert!(!staged.is_staged());
        assert!(staged.staged_kit(now).is_err());
        staged.put_back(taken, now);
        assert_eq!(
            staged.staged_kit(now).expect("kit").as_str(),
            "FICTIONAL-KIT"
        );
        let (key, _) = staged.take(now).expect("the same key");
        assert_eq!(*key, [4u8; 32]);
    }
}
