use std::path::{Path, PathBuf};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use ed25519_dalek::{Signature, VerifyingKey};
use serde::{Deserialize, Serialize};

use crate::sync::floor::Version;
use crate::sync::state::{find_tagged_with, write_tagged_with};
use crate::vault::VaultResult;
use sesame_sync::DeviceProtector;

pub const PAYLOAD_LABEL: &str = "sesame-update-freshness-v1";
pub const MAX_STATEMENT_AGE_SECONDS: u64 = 30 * 24 * 60 * 60;
pub const MAX_FUTURE_SKEW_SECONDS: u64 = 24 * 60 * 60;
const FILE_NAME: &str = "update-freshness.json";
const TAG_LABEL: &[u8] = b"sesame-update-freshness-tag-v1";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Statement {
    pub latest_version: String,
    pub issued_at: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StatementError {
    Malformed,
    KeyId,
    Signature,
}

pub fn verify_statement(
    value: &serde_json::Value,
    encoded_public_key: &str,
    expected_key_id: &str,
) -> Result<Statement, StatementError> {
    let payload = value
        .get("payload")
        .and_then(serde_json::Value::as_str)
        .ok_or(StatementError::Malformed)?;
    let key_id = value
        .get("signingKeyId")
        .and_then(serde_json::Value::as_str)
        .ok_or(StatementError::Malformed)?;
    let signature = value
        .get("signature")
        .and_then(serde_json::Value::as_str)
        .ok_or(StatementError::Malformed)?;
    if key_id != expected_key_id {
        return Err(StatementError::KeyId);
    }
    let key_bytes: [u8; 32] = URL_SAFE_NO_PAD
        .decode(encoded_public_key)
        .ok()
        .and_then(|bytes| bytes.try_into().ok())
        .ok_or(StatementError::Malformed)?;
    let signature_bytes: [u8; 64] = URL_SAFE_NO_PAD
        .decode(signature)
        .ok()
        .and_then(|bytes| bytes.try_into().ok())
        .ok_or(StatementError::Malformed)?;
    let key = VerifyingKey::from_bytes(&key_bytes).map_err(|_| StatementError::Malformed)?;
    key.verify_strict(payload.as_bytes(), &Signature::from_bytes(&signature_bytes))
        .map_err(|_| StatementError::Signature)?;
    let lines: Vec<&str> = payload.split('\n').collect();
    let [label, version, issued_at] = lines.as_slice() else {
        return Err(StatementError::Malformed);
    };
    if *label != PAYLOAD_LABEL || Version::parse_floor(version).is_none() {
        return Err(StatementError::Malformed);
    }
    let canonical = issued_at
        .parse::<u64>()
        .map_err(|_| StatementError::Malformed)?;
    if canonical.to_string() != *issued_at {
        return Err(StatementError::Malformed);
    }
    Ok(Statement {
        latest_version: (*version).to_string(),
        issued_at: canonical,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Knowledge {
    pub issued_at: u64,
    pub latest_version: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Unreachable,
    Refused,
    FromFuture,
    Rollback,
    TooOld,
    Decisive,
}

pub fn learn(
    stored: Option<Knowledge>,
    fetched: Option<Result<Statement, StatementError>>,
    now: u64,
) -> (Option<Knowledge>, Outcome) {
    let statement = match fetched {
        None => return (stored, Outcome::Unreachable),
        Some(Err(_)) => return (stored, Outcome::Refused),
        Some(Ok(statement)) => statement,
    };
    if statement.issued_at > now.saturating_add(MAX_FUTURE_SKEW_SECONDS) {
        return (stored, Outcome::FromFuture);
    }
    if stored
        .as_ref()
        .is_some_and(|known| statement.issued_at < known.issued_at)
    {
        return (stored, Outcome::Rollback);
    }
    let outcome = if now.saturating_sub(statement.issued_at) <= MAX_STATEMENT_AGE_SECONDS {
        Outcome::Decisive
    } else {
        Outcome::TooOld
    };
    (
        Some(Knowledge {
            issued_at: statement.issued_at,
            latest_version: Some(statement.latest_version),
        }),
        outcome,
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Standing {
    Unknown,
    Current { at: u64 },
    Newer { version: String },
    Stale { at: u64 },
}

pub fn standing(
    knowledge: Option<&Knowledge>,
    installed: &str,
    manifest_newest: Option<&str>,
    now: u64,
) -> Standing {
    let Some(known) = knowledge else {
        return Standing::Unknown;
    };
    let announced = known
        .latest_version
        .as_deref()
        .and_then(Version::parse_floor);
    let installed = Version::parse_build(installed);
    let shown = manifest_newest.and_then(Version::parse_build);
    if let (Some(announced), Some(installed), Some(version)) =
        (announced, installed, known.latest_version.as_ref())
    {
        let manifest_shows_it = shown.is_some_and(|shown| shown >= announced);
        if announced > installed && !manifest_shows_it {
            return Standing::Newer {
                version: version.clone(),
            };
        }
    }
    let at = known.issued_at;
    if known.latest_version.is_some()
        && at <= now.saturating_add(MAX_FUTURE_SKEW_SECONDS)
        && now.saturating_sub(at) <= MAX_STATEMENT_AGE_SECONDS
    {
        Standing::Current { at }
    } else {
        Standing::Stale { at }
    }
}

pub fn clock_looks_wrong(standing: &Standing, now: u64) -> bool {
    matches!(standing, Standing::Stale { at } if *at > now.saturating_add(MAX_FUTURE_SKEW_SECONDS))
}

pub const UNREACHABLE: &str =
    "Sesame could not reach the signed update information. Check your connection and try again.";
pub const REFUSED: &str =
    "The update information Sesame received did not verify, so Sesame did not use it.";
pub const WRONG_CLOCK: &str = "The update information does not match this computer's clock. Check that the date and time are right.";
pub const ROLLED_BACK: &str = "The update information Sesame received is older than what it already knows, so Sesame did not use it.";
pub const TOO_OLD: &str = "The update information Sesame received is more than 30 days old by this computer's clock, so Sesame cannot confirm that no newer version exists. Check that the date and time are right.";

pub const UNREADABLE: &str = if cfg!(windows) {
    "Sesame could not read its last update check. Restart your computer and try again. If it still fails, close Sesame and delete update-freshness.json and update-freshness.json.tag from its data folder."
} else {
    "Sesame could not read its last update check. Unlock your system wallet and try again. If it still fails, close Sesame and delete update-freshness.json and update-freshness.json.tag from its data folder."
};
pub const NEWER_THAN_OFFERED: &str =
    "A newer version exists, so Sesame didn't install this one. Check for updates again.";
pub const NOT_A_RELEASE: &str = "This update isn't a regular release, so Sesame didn't install it.";

pub fn install_gate(
    known: Option<&Knowledge>,
    outcome: Outcome,
    candidate: &str,
    now: u64,
) -> Result<(), &'static str> {
    let Some(known) = known else {
        return Err(match outcome {
            Outcome::Refused => REFUSED,
            Outcome::FromFuture => WRONG_CLOCK,
            _ => UNREACHABLE,
        });
    };
    if known.issued_at > now.saturating_add(MAX_FUTURE_SKEW_SECONDS) {
        return Err(WRONG_CLOCK);
    }
    if now.saturating_sub(known.issued_at) > MAX_STATEMENT_AGE_SECONDS {
        return Err(match outcome {
            Outcome::Unreachable => UNREACHABLE,
            Outcome::Refused => REFUSED,
            _ => TOO_OLD,
        });
    }
    let named = known
        .latest_version
        .as_deref()
        .and_then(Version::parse_floor)
        .ok_or(REFUSED)?;
    let offered = Version::parse_floor(candidate).ok_or(NOT_A_RELEASE)?;
    if offered < named {
        return Err(NEWER_THAN_OFFERED);
    }
    Ok(())
}

pub fn problem_for(outcome: Outcome, standing: &Standing, now: u64) -> Option<&'static str> {
    if clock_looks_wrong(standing, now) {
        return Some(WRONG_CLOCK);
    }
    match outcome {
        Outcome::Decisive => None,
        Outcome::Unreachable => Some(UNREACHABLE),
        Outcome::Refused => Some(REFUSED),
        Outcome::FromFuture => Some(WRONG_CLOCK),
        Outcome::Rollback => Some(ROLLED_BACK),
        Outcome::TooOld => Some(TOO_OLD),
    }
}

fn confirmation_path(data_dir: &Path) -> PathBuf {
    data_dir.join(FILE_NAME)
}

pub fn read_knowledge(
    data_dir: &Path,
    protector: &dyn DeviceProtector,
) -> VaultResult<Option<Knowledge>> {
    let Some(body) = find_tagged_with(&confirmation_path(data_dir), TAG_LABEL, protector)? else {
        return Ok(None);
    };
    let stored: StoredConfirmation = serde_json::from_slice(&body).map_err(|_| UNREADABLE)?;
    Ok(Some(Knowledge {
        issued_at: stored.confirmed_at,
        latest_version: stored
            .latest_version
            .filter(|version| Version::parse_floor(version).is_some()),
    }))
}

pub fn record_knowledge(
    data_dir: &Path,
    known: &Knowledge,
    protector: &dyn DeviceProtector,
) -> VaultResult<()> {
    let body = serde_json::to_vec(&StoredConfirmation {
        confirmed_at: known.issued_at,
        latest_version: known.latest_version.clone(),
    })
    .map_err(|_| "Sesame could not record the update check.".to_string())?;
    write_tagged_with(&confirmation_path(data_dir), TAG_LABEL, &body, protector)
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StoredConfirmation {
    confirmed_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    latest_version: Option<String>,
}

#[cfg(test)]
#[path = "freshness_tests.rs"]
mod tests;
