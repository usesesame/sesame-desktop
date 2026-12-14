use sesame_core::loader::LoadFailure;
use sesame_sync::canonical::{ProofError, ProofKind, MAX_CIPHERTEXT_BYTES};
use sesame_sync::capabilities::CapabilityError;
use sesame_sync::coordinator::{Halt, Outcome, Trouble};
use sesame_sync::floor::FloorRefusal;
use sesame_sync::server_trust::ServerFailure;
use sesame_sync::wire::{
    SyncError, RATE_LIMITED_DEFAULT_SECS, RETRY_AFTER_MAX_SECS, RETRY_AFTER_MIN_SECS, SERVER_CLOCK,
    SERVER_IDENTITY, SERVER_OUTDATED_CUSTOM, SERVER_OUTDATED_HOSTED,
};

pub const NEWER_VAULT: &str = "This device can't read the vault another device saved. It may have been saved with a newer version of Sesame, so update Sesame here, then choose Sync now. Your vault on this device was not changed.";
pub const LOCAL_TROUBLE: &str = "Sesame could not finish syncing on this device.";
pub const LOCKED: &str = "Unlock Sesame before syncing.";
pub const FORK_PREFIX: &str = "sync_fork:";
pub const NOT_APPROVED: &str = "This device is not approved to sync.";
pub const NOT_ACTIVATED: &str =
    "This device has not taken the new vault key yet. Open Sync and take it.";
pub const SERVER_KEY_CHANGED: &str = "This server now uses a different key than the one this desktop pinned. Disconnect, then pair again only if you expect the change.";
pub const TOO_LARGE_PREFIX: &str = "sync_too_large:";
pub const BUSY_PREFIX: &str = "sync_busy:";
pub const NO_ANSWER_PREFIX: &str = "sync_no_answer:";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncFailure {
    Service(SyncError),
    Stopped { halt: Halt, message: String },
    Retry { trouble: Trouble, message: String },
    Fork(String),
    Local(String),
}

impl SyncFailure {
    pub fn stopped(halt: Halt, message: impl Into<String>) -> Self {
        Self::Stopped {
            halt,
            message: message.into(),
        }
    }

    pub fn local(message: impl Into<String>) -> Self {
        Self::Local(message.into())
    }

    pub fn locked() -> Self {
        Self::stopped(Halt::Locked, LOCKED)
    }

    pub fn not_approved() -> Self {
        Self::stopped(Halt::Revoked, NOT_APPROVED)
    }

    pub fn not_activated() -> Self {
        Self::stopped(Halt::NeedsNewKey, NOT_ACTIVATED)
    }

    pub fn newer_vault() -> Self {
        Self::stopped(Halt::NewerVault, NEWER_VAULT)
    }

    pub fn too_large(vault_bytes: u64, limit_bytes: u64) -> Self {
        Self::stopped(
            Halt::TooLarge {
                vault_bytes,
                limit_bytes,
            },
            too_large_message(vault_bytes, limit_bytes),
        )
    }

    pub fn conflict(server_revision: u64) -> Self {
        Self::stopped(
            Halt::Conflict {
                server_revision: i64::try_from(server_revision).unwrap_or(i64::MAX),
            },
            String::new(),
        )
    }

    pub fn from_proof(error: ProofError) -> Self {
        match error.kind {
            ProofKind::Invalid => Self::Retry {
                trouble: Trouble::Unrecognized,
                message: error.to_string(),
            },
            ProofKind::HistoryNotKept => Self::stopped(
                Halt::HistoryNotKept,
                crate::application::sync::HISTORY_NOT_KEPT,
            ),
            ProofKind::OlderKey => Self::stopped(
                Halt::WaitingForNewKey,
                crate::application::sync::OLDER_KEY_HEAD,
            ),
            ProofKind::DeviceList | ProofKind::History => Self::Fork(error.to_string()),
        }
    }

    pub fn from_device_keys(message: String) -> Self {
        if message == sesame_sync::identity::OLDER_KEYS
            || message == sesame_sync::identity::LIST_NOT_PINNED
        {
            return Self::stopped(Halt::SetUpAgain, message);
        }
        Self::Local(message)
    }

    pub fn leaves_evidence(&self) -> bool {
        matches!(
            self,
            Self::Fork(_)
                | Self::Stopped {
                    halt: Halt::HistoryNotKept,
                    ..
                }
        )
    }

    pub fn from_snapshot(error: LoadFailure) -> Self {
        match error {
            LoadFailure::RecoveryRequired { .. } | LoadFailure::NewerFormat { .. } => {
                Self::newer_vault()
            }
            other => Self::Local(other.to_string()),
        }
    }

    pub fn from_floor(refusal: FloorRefusal) -> Self {
        let halt = match refusal {
            FloorRefusal::TooOld => Halt::Incompatible,
            FloorRefusal::Damaged => Halt::FloorDamaged,
        };
        Self::stopped(halt, refusal.message())
    }

    pub fn from_capability(error: CapabilityError, hosted: bool) -> Self {
        let trouble = match &error {
            CapabilityError::SyncOff => {
                return Self::Service(SyncError::SyncOff { hosted });
            }
            CapabilityError::DesktopTooOld => {
                let message = String::from(error);
                return Self::stopped(Halt::Incompatible, message);
            }
            CapabilityError::Unreachable => Trouble::Unreachable,
            CapabilityError::CertificateUntrusted => Trouble::CertificateUntrusted,
            CapabilityError::ClockDifference => {
                return Self::retry_with_reason(Trouble::ServerClock);
            }
            CapabilityError::Untrusted => {
                return Self::retry_with_reason(Trouble::ServerIdentity);
            }
            CapabilityError::Refused { status: 429 } => {
                return Self::Service(SyncError::RateLimited {
                    retry_after_secs: RATE_LIMITED_DEFAULT_SECS,
                });
            }
            CapabilityError::Refused { status } if *status >= 500 => Trouble::ServerError,
            CapabilityError::Refused { .. } | CapabilityError::Unavailable(_) => {
                Trouble::Unrecognized
            }
        };
        Self::Retry {
            trouble,
            message: String::from(error),
        }
    }

    fn retry_with_reason(trouble: Trouble) -> Self {
        Self::Retry {
            trouble,
            message: trouble_reason(trouble),
        }
    }

    pub fn from_server(failure: ServerFailure) -> Self {
        let message = failure.message();
        let trouble = match failure {
            ServerFailure::KeyChanged => {
                return Self::stopped(Halt::ServerKeyChanged, message);
            }
            ServerFailure::Incompatible(_) => {
                return Self::stopped(Halt::Incompatible, message);
            }
            ServerFailure::ServerOutdated(_) => {
                return Self::stopped(Halt::ServerOutdated { hosted: false }, message);
            }
            ServerFailure::RateLimited { retry_after_secs } => {
                return Self::Service(SyncError::RateLimited { retry_after_secs });
            }
            ServerFailure::Unreachable => Trouble::Unreachable,
            ServerFailure::CertificateUntrusted => Trouble::CertificateUntrusted,
            ServerFailure::ServerError => Trouble::ServerError,
            ServerFailure::Unrecognized => Trouble::Unrecognized,
            ServerFailure::ClockDifference(_) => Trouble::ServerClock,
            ServerFailure::Invalid(_) | ServerFailure::LinkMismatch => Trouble::ServerIdentity,
        };
        Self::Retry { trouble, message }
    }

    pub fn outcome(&self) -> Outcome {
        match self {
            Self::Service(error) => service_outcome(error),
            Self::Stopped { halt, .. } => Outcome::Halt(halt.clone()),
            Self::Retry { trouble, .. } => Outcome::Transient(*trouble),
            Self::Fork(_) => Outcome::Halt(Halt::Fork),
            Self::Local(_) => Outcome::Transient(Trouble::Local),
        }
    }
}

fn service_outcome(error: &SyncError) -> Outcome {
    match error {
        SyncError::Conflict => Outcome::Halt(Halt::Conflict { server_revision: 0 }),
        SyncError::NotApproved => Outcome::Halt(Halt::Revoked),
        SyncError::NotActivated => Outcome::Halt(Halt::NeedsNewKey),
        SyncError::NotEntitled => Outcome::Halt(Halt::NotEntitled),
        SyncError::PaymentDue => Outcome::Halt(Halt::PaymentDue),
        SyncError::StorageFull => Outcome::Halt(Halt::StorageFull),
        SyncError::ServerFull { hosted } => Outcome::Halt(Halt::ServerFull { hosted: *hosted }),
        SyncError::AccountSuspended { hosted } => {
            Outcome::Halt(Halt::AccountSuspended { hosted: *hosted })
        }
        SyncError::SyncOff { hosted } => Outcome::Halt(Halt::SyncOff { hosted: *hosted }),
        SyncError::TooLarge => Outcome::Halt(Halt::TooLarge {
            vault_bytes: 0,
            limit_bytes: MAX_CIPHERTEXT_BYTES,
        }),
        SyncError::LinkEnded => Outcome::Halt(Halt::LinkEnded),
        SyncError::Busy { retry_after_secs } | SyncError::RateLimited { retry_after_secs } => {
            Outcome::Busy {
                retry_after_secs: (*retry_after_secs)
                    .clamp(RETRY_AFTER_MIN_SECS, RETRY_AFTER_MAX_SECS),
            }
        }
        SyncError::Unreachable => Outcome::Transient(Trouble::Unreachable),
        SyncError::NoAnswer => Outcome::Transient(Trouble::NoAnswer),
        SyncError::CertificateUntrusted => Outcome::Transient(Trouble::CertificateUntrusted),
        SyncError::ServerError | SyncError::Replayed => Outcome::Transient(Trouble::ServerError),
        SyncError::SignatureRefused => Outcome::Transient(Trouble::Clock),
        SyncError::Unrecognized
        | SyncError::NotFound
        | SyncError::Rejected
        | SyncError::ServerNeedsUpdate => Outcome::Transient(Trouble::Unrecognized),
        SyncError::ServerProof(failure) => SyncFailure::from_server(failure.clone()).outcome(),
        SyncError::Failed(_) => Outcome::Transient(Trouble::Local),
    }
}

pub fn too_large_message(vault_bytes: u64, limit_bytes: u64) -> String {
    format!("{TOO_LARGE_PREFIX}{vault_bytes}:{limit_bytes}:This vault is too large to sync. Remove large attachments to make it smaller, then try again.")
}

pub fn present(error: SyncError) -> String {
    let text = error.to_string();
    match error {
        SyncError::NotEntitled => format!("sync_not_entitled:{text}"),
        SyncError::Conflict => "sync_conflict:0".to_string(),
        SyncError::Busy { retry_after_secs } | SyncError::RateLimited { retry_after_secs } => {
            format!("{BUSY_PREFIX}{retry_after_secs}:{text}")
        }
        SyncError::TooLarge => too_large_message(0, MAX_CIPHERTEXT_BYTES),
        SyncError::NoAnswer => format!("{NO_ANSWER_PREFIX}{text}"),
        _ => text,
    }
}

pub fn present_for_join(error: SyncError) -> String {
    match error {
        SyncError::PaymentDue => sesame_sync::wire::PAYMENT_DUE_JOIN.to_string(),
        other => present(other),
    }
}

pub fn present_for_create(error: SyncError) -> String {
    match error {
        SyncError::PaymentDue => sesame_sync::wire::PAYMENT_DUE_CREATE.to_string(),
        other => present(other),
    }
}

impl From<SyncFailure> for String {
    fn from(failure: SyncFailure) -> Self {
        match failure {
            SyncFailure::Service(error) => present(error),
            SyncFailure::Stopped {
                halt: Halt::Conflict { server_revision },
                ..
            } => format!("sync_conflict:{server_revision}"),
            SyncFailure::Stopped { message, .. }
            | SyncFailure::Retry { message, .. }
            | SyncFailure::Local(message) => message,
            SyncFailure::Fork(message) => format!("{FORK_PREFIX}{message}"),
        }
    }
}

impl From<SyncError> for SyncFailure {
    fn from(error: SyncError) -> Self {
        Self::Service(error)
    }
}

pub fn halt_reason(halt: &Halt) -> Option<String> {
    let text = match halt {
        Halt::LinkEnded => SyncError::LinkEnded.to_string(),
        Halt::SyncOff { hosted } => SyncError::SyncOff { hosted: *hosted }.to_string(),
        Halt::AccountSuspended { hosted } => {
            SyncError::AccountSuspended { hosted: *hosted }.to_string()
        }
        Halt::StorageFull => SyncError::StorageFull.to_string(),
        Halt::ServerFull { hosted } => SyncError::ServerFull { hosted: *hosted }.to_string(),
        Halt::NewerVault => NEWER_VAULT.to_string(),
        Halt::ServerKeyChanged => SERVER_KEY_CHANGED.to_string(),
        Halt::ServerOutdated { hosted: true } => SERVER_OUTDATED_HOSTED.to_string(),
        Halt::ServerOutdated { hosted: false } => SERVER_OUTDATED_CUSTOM.to_string(),
        Halt::NotLinked => crate::network::account_service::NOT_LINKED.to_string(),
        Halt::PaymentDue => sesame_sync::wire::PAYMENT_DUE.to_string(),
        Halt::WaitingForNewKey => crate::application::sync::OLDER_KEY_HEAD.to_string(),
        Halt::Revoked
        | Halt::NotEntitled
        | Halt::Incompatible
        | Halt::FloorDamaged
        | Halt::Fork
        | Halt::HistoryNotKept
        | Halt::SetUpAgain
        | Halt::Conflict { .. }
        | Halt::NeedsNewKey
        | Halt::Locked
        | Halt::TooLarge { .. } => return None,
    };
    Some(text)
}

pub fn trouble_reason(trouble: Trouble) -> String {
    match trouble {
        Trouble::Unreachable => SyncError::Unreachable.to_string(),
        Trouble::NoAnswer => SyncError::NoAnswer.to_string(),
        Trouble::CertificateUntrusted => SyncError::CertificateUntrusted.to_string(),
        Trouble::ServerError => SyncError::ServerError.to_string(),
        Trouble::Unrecognized => SyncError::Unrecognized.to_string(),
        Trouble::Clock => SyncError::SignatureRefused.to_string(),
        Trouble::ServerClock => SERVER_CLOCK.to_string(),
        Trouble::ServerIdentity => SERVER_IDENTITY.to_string(),
        Trouble::Local => LOCAL_TROUBLE.to_string(),
    }
}

pub fn trouble_name(trouble: Trouble) -> &'static str {
    match trouble {
        Trouble::Unreachable => "unreachable",
        Trouble::NoAnswer => "no_answer",
        Trouble::CertificateUntrusted => "certificate",
        Trouble::ServerError => "server_error",
        Trouble::Unrecognized => "unrecognized",
        Trouble::Clock => "clock",
        Trouble::ServerClock => "server_clock",
        Trouble::ServerIdentity => "server_identity",
        Trouble::Local => "local",
    }
}

pub fn transport_failure(error: &(dyn std::error::Error + 'static)) -> SyncError {
    let mut pending: Vec<&(dyn std::error::Error + 'static)> = vec![error];
    while let Some(current) = pending.pop() {
        if let Some(tls) = current.downcast_ref::<rustls::Error>() {
            if matches!(
                tls,
                rustls::Error::InvalidCertificate(_) | rustls::Error::NoCertificatesPresented
            ) {
                return SyncError::CertificateUntrusted;
            }
        }
        if let Some(inner) = current
            .downcast_ref::<std::io::Error>()
            .and_then(std::io::Error::get_ref)
        {
            pending.push(inner);
        }
        if let Some(source) = current.source() {
            pending.push(source);
        }
    }
    SyncError::Unreachable
}
