use std::path::{Path, PathBuf};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use ed25519_dalek::{Signature, VerifyingKey};
use serde::{Deserialize, Serialize};

use crate::sync::floor::Version;
use crate::sync::state::{read_tagged, write_tagged};
use crate::vault::VaultResult;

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

#[derive(Clone, Serialize, ts_rs::TS)]
#[ts(export, optional_fields)]
#[serde(rename_all = "camelCase")]
pub struct UpdateFreshness {
    pub state: String,
    pub version: Option<String>,
    pub at: Option<u64>,
}

impl From<Standing> for UpdateFreshness {
    fn from(standing: Standing) -> Self {
        match standing {
            Standing::Current { at } => Self {
                state: "confirmed".to_string(),
                version: None,
                at: Some(at),
            },
            Standing::Newer { version } => Self {
                state: "newer_exists".to_string(),
                version: Some(version),
                at: None,
            },
            Standing::Stale { at } => Self {
                state: "unconfirmed".to_string(),
                version: None,
                at: Some(at),
            },
            Standing::Unknown => Self {
                state: "unconfirmed".to_string(),
                version: None,
                at: None,
            },
        }
    }
}

pub struct CheckedFreshness {
    pub freshness: UpdateFreshness,
    pub reached: bool,
    pub problem: Option<&'static str>,
    pub install_refusal: Option<&'static str>,
}

pub const UNREACHABLE: &str =
    "Sesame could not reach the signed update information. Check your connection and try again.";
pub const REFUSED: &str =
    "The update information Sesame received did not verify, so Sesame did not use it.";
pub const WRONG_CLOCK: &str = "The update information does not match this computer's clock. Check that the date and time are right.";
pub const ROLLED_BACK: &str = "The update information Sesame received is older than what it already knows, so Sesame did not use it.";
pub const TOO_OLD: &str = "The update information Sesame received is more than 30 days old by this computer's clock, so Sesame cannot confirm that no newer version exists. Check that the date and time are right.";

pub const NEWER_THAN_OFFERED: &str =
    "A newer version exists, so Sesame didn't install this one. Check for updates again.";
pub const NOT_A_RELEASE: &str = "This update isn't a regular release, so Sesame didn't install it.";
pub const CANNOT_CONFIRM: &str =
    "This build can't verify updates. Download the new version from the website.";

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

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

static CHECK_LOCK: std::sync::OnceLock<tauri::async_runtime::Mutex<()>> =
    std::sync::OnceLock::new();

pub(crate) async fn current(
    app: &tauri::AppHandle,
    manifest_newest: Option<&str>,
) -> Option<CheckedFreshness> {
    use tauri::Manager;

    let (endpoint, key, key_id) = super::public_updates::freshness_trust()?;
    let data_dir = app.path().app_local_data_dir().ok()?;
    let _one_check_at_a_time = CHECK_LOCK
        .get_or_init(|| tauri::async_runtime::Mutex::new(()))
        .lock()
        .await;
    let now = unix_now();
    let fetched = super::sync_floor::fetch_manifest(endpoint)
        .await
        .map(|value| verify_statement(&value, key, key_id));
    let stored = read_knowledge(&data_dir);
    let (known, checked) = decide(
        stored.clone(),
        fetched,
        env!("CARGO_PKG_VERSION"),
        manifest_newest,
        now,
    );
    if known != stored {
        if let Some(known) = known.as_ref() {
            let _ = record_knowledge(&data_dir, known);
        }
    }
    Some(checked)
}

pub(crate) async fn confirm_install(app: &tauri::AppHandle, candidate: &str) -> VaultResult<()> {
    use tauri::Manager;

    let (endpoint, key, key_id) = super::public_updates::freshness_trust().ok_or(CANNOT_CONFIRM)?;
    let data_dir = app
        .path()
        .app_local_data_dir()
        .map_err(|_| CANNOT_CONFIRM.to_string())?;
    let _one_check_at_a_time = CHECK_LOCK
        .get_or_init(|| tauri::async_runtime::Mutex::new(()))
        .lock()
        .await;
    let now = unix_now();
    let fetched = super::sync_floor::fetch_manifest(endpoint)
        .await
        .map(|value| verify_statement(&value, key, key_id));
    let stored = read_knowledge(&data_dir);
    let (known, outcome) = learn(stored.clone(), fetched, now);
    if known != stored {
        if let Some(known) = known.as_ref() {
            let _ = record_knowledge(&data_dir, known);
        }
    }
    install_gate(known.as_ref(), outcome, candidate, now).map_err(str::to_string)
}

pub fn decide(
    stored: Option<Knowledge>,
    fetched: Option<Result<Statement, StatementError>>,
    installed: &str,
    manifest_newest: Option<&str>,
    now: u64,
) -> (Option<Knowledge>, CheckedFreshness) {
    let (known, outcome) = learn(stored, fetched, now);
    let install_refusal = manifest_newest
        .and_then(|candidate| install_gate(known.as_ref(), outcome, candidate, now).err());
    let standing = standing(known.as_ref(), installed, manifest_newest, now);
    let problem = problem_for(outcome, &standing, now);
    let checked = CheckedFreshness {
        reached: outcome == Outcome::Decisive,
        problem,
        install_refusal,
        freshness: standing.into(),
    };
    (known, checked)
}

fn confirmation_path(data_dir: &Path) -> PathBuf {
    data_dir.join(FILE_NAME)
}

pub fn read_knowledge(data_dir: &Path) -> Option<Knowledge> {
    let body = read_tagged(&confirmation_path(data_dir), TAG_LABEL)?;
    serde_json::from_slice::<StoredConfirmation>(&body)
        .ok()
        .map(|stored| Knowledge {
            issued_at: stored.confirmed_at,
            latest_version: stored
                .latest_version
                .filter(|version| Version::parse_floor(version).is_some()),
        })
}

pub fn record_knowledge(data_dir: &Path, known: &Knowledge) -> VaultResult<()> {
    let body = serde_json::to_vec(&StoredConfirmation {
        confirmed_at: known.issued_at,
        latest_version: known.latest_version.clone(),
    })
    .map_err(|_| "Sesame could not record the update check.".to_string())?;
    write_tagged(&confirmation_path(data_dir), TAG_LABEL, &body)
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StoredConfirmation {
    confirmed_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    latest_version: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};
    use serde_json::json;

    const KEY_ID: &str = "fictional-freshness-key";
    const NOW: u64 = 1_800_000_000;
    const DAY: u64 = 24 * 60 * 60;

    fn signing_key() -> SigningKey {
        SigningKey::from_bytes(&[4_u8; 32])
    }

    fn public_key() -> String {
        URL_SAFE_NO_PAD.encode(signing_key().verifying_key().to_bytes())
    }

    fn statement_json(payload: &str) -> serde_json::Value {
        json!({
            "payload": payload,
            "signingKeyId": KEY_ID,
            "signature": URL_SAFE_NO_PAD.encode(signing_key().sign(payload.as_bytes()).to_bytes()),
        })
    }

    fn payload(version: &str, issued_at: u64) -> String {
        format!("{PAYLOAD_LABEL}\n{version}\n{issued_at}")
    }

    fn statement(version: &str, issued_at: u64) -> Statement {
        Statement {
            latest_version: version.to_string(),
            issued_at,
        }
    }

    #[test]
    fn the_statement_the_signing_tool_made_verifies_here() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../../tests/fixtures/update-freshness/statement.json"
        ))
        .expect("fixture");
        let public_key = fixture["publicKey"].as_str().expect("public key");
        let statement = &fixture["statement"];
        assert_eq!(
            verify_statement(statement, public_key, "fictional-freshness-key"),
            Ok(Statement {
                latest_version: "0.4.4".to_string(),
                issued_at: 1_800_000_000,
            })
        );
        let mut edited = statement.clone();
        edited["payload"] = serde_json::json!("sesame-update-freshness-v1\n0.4.5\n1800000000");
        assert_eq!(
            verify_statement(&edited, public_key, "fictional-freshness-key"),
            Err(StatementError::Signature)
        );
    }

    #[test]
    fn a_signed_statement_is_accepted() {
        let value = statement_json(&payload("0.4.4", NOW));
        assert_eq!(
            verify_statement(&value, &public_key(), KEY_ID),
            Ok(statement("0.4.4", NOW))
        );
    }

    #[test]
    fn a_statement_signed_by_another_key_or_naming_another_key_id_is_refused() {
        let mut value = statement_json(&payload("0.4.4", NOW));
        let other = SigningKey::from_bytes(&[5_u8; 32]);
        value["signature"] =
            json!(URL_SAFE_NO_PAD.encode(other.sign(payload("0.4.4", NOW).as_bytes()).to_bytes()));
        assert_eq!(
            verify_statement(&value, &public_key(), KEY_ID),
            Err(StatementError::Signature)
        );
        let value = statement_json(&payload("0.4.4", NOW));
        assert_eq!(
            verify_statement(&value, &public_key(), "another-key"),
            Err(StatementError::KeyId)
        );
    }

    #[test]
    fn an_edited_version_or_time_fails_the_signature() {
        let mut value = statement_json(&payload("0.4.4", NOW));
        value["payload"] = json!(payload("0.4.5", NOW));
        assert_eq!(
            verify_statement(&value, &public_key(), KEY_ID),
            Err(StatementError::Signature)
        );
        let mut value = statement_json(&payload("0.4.4", NOW));
        value["payload"] = json!(payload("0.4.4", NOW + 1));
        assert_eq!(
            verify_statement(&value, &public_key(), KEY_ID),
            Err(StatementError::Signature)
        );
    }

    #[test]
    fn a_signed_payload_in_another_shape_is_refused() {
        for text in [
            format!("{PAYLOAD_LABEL}\n0.4.4"),
            format!("{PAYLOAD_LABEL}\n0.4.4\n{NOW}\nextra"),
            format!("another-label\n0.4.4\n{NOW}"),
            format!("{PAYLOAD_LABEL}\n0.4.4-beta.1\n{NOW}"),
            format!("{PAYLOAD_LABEL}\nnot-a-version\n{NOW}"),
            format!("{PAYLOAD_LABEL}\n0.4.4\n0{NOW}"),
            format!("{PAYLOAD_LABEL}\n0.4.4\n-1"),
        ] {
            assert_eq!(
                verify_statement(&statement_json(&text), &public_key(), KEY_ID),
                Err(StatementError::Malformed),
                "{text:?}"
            );
        }
    }

    #[test]
    fn missing_or_mistyped_fields_are_refused() {
        for value in [
            json!({}),
            json!({"payload": 1}),
            json!({"payload": "x", "signingKeyId": KEY_ID}),
        ] {
            assert!(verify_statement(&value, &public_key(), KEY_ID).is_err());
        }
    }

    fn known(version: &str, issued_at: u64) -> Knowledge {
        Knowledge {
            issued_at,
            latest_version: Some(version.to_string()),
        }
    }

    #[test]
    fn an_install_needs_a_statement_this_computer_has_learned() {
        assert_eq!(
            install_gate(None, Outcome::Unreachable, "0.7.0", NOW),
            Err(UNREACHABLE)
        );
        assert_eq!(
            install_gate(None, Outcome::Refused, "0.7.0", NOW),
            Err(REFUSED)
        );
    }

    #[test]
    fn an_install_is_refused_when_the_newest_statement_is_too_old_or_from_the_future() {
        let old = known("0.7.0", NOW - MAX_STATEMENT_AGE_SECONDS - 1);
        assert_eq!(
            install_gate(Some(&old), Outcome::TooOld, "0.7.0", NOW),
            Err(TOO_OLD)
        );
        let edge = known("0.7.0", NOW - MAX_STATEMENT_AGE_SECONDS);
        assert_eq!(
            install_gate(Some(&edge), Outcome::Decisive, "0.7.0", NOW),
            Ok(())
        );
        let ahead = known("0.7.0", NOW + MAX_FUTURE_SKEW_SECONDS + 1);
        assert_eq!(
            install_gate(Some(&ahead), Outcome::FromFuture, "0.7.0", NOW),
            Err(WRONG_CLOCK)
        );
    }

    #[test]
    fn a_bad_or_older_fetch_cannot_make_a_stale_statement_count() {
        let stale = Some(known("0.7.0", NOW - 40 * DAY));
        for (fetched, reason) in [
            (Some(Err(StatementError::Signature)), REFUSED),
            (Some(Ok(statement("0.7.0", NOW - 50 * DAY))), TOO_OLD),
            (None, UNREACHABLE),
        ] {
            let (kept, outcome) = learn(stale.clone(), fetched, NOW);
            assert_eq!(
                install_gate(kept.as_ref(), outcome, "0.7.0", NOW),
                Err(reason)
            );
        }
    }

    #[test]
    fn an_offered_update_older_than_the_named_version_is_a_replay() {
        let current = known("0.7.1", NOW - DAY);
        assert_eq!(
            install_gate(Some(&current), Outcome::Decisive, "0.7.0", NOW),
            Err(NEWER_THAN_OFFERED)
        );
        assert_eq!(
            install_gate(Some(&current), Outcome::Decisive, "0.7.1", NOW),
            Ok(())
        );
        assert_eq!(
            install_gate(Some(&current), Outcome::Unreachable, "0.7.2", NOW),
            Ok(())
        );
    }

    #[test]
    fn a_future_statement_with_nothing_stored_blames_the_clock() {
        let (known, outcome) = learn(None, Some(Ok(statement("0.7.0", NOW + 2 * DAY))), NOW);
        assert_eq!(
            install_gate(known.as_ref(), outcome, "0.7.0", NOW),
            Err(WRONG_CLOCK)
        );
    }

    #[test]
    fn a_prerelease_or_build_suffix_is_never_installed() {
        let current = known("0.7.1", NOW - DAY);
        for candidate in ["0.8.0-rc.1", "0.7.1-beta", "0.7.2+build.5"] {
            assert_eq!(
                install_gate(Some(&current), Outcome::Decisive, candidate, NOW),
                Err(NOT_A_RELEASE),
                "{candidate}"
            );
        }
    }

    #[test]
    fn the_check_reports_the_same_refusal_the_install_would_give() {
        let stale = Some(known("0.7.1", NOW - 40 * DAY));
        let (_, checked) = decide(stale.clone(), None, "0.7.0", Some("0.7.1"), NOW);
        assert_eq!(checked.install_refusal, Some(UNREACHABLE));
        let (_, old) = decide(
            stale.clone(),
            Some(Ok(statement("0.7.1", NOW - 50 * DAY))),
            "0.7.0",
            Some("0.7.1"),
            NOW,
        );
        assert_eq!(old.install_refusal, Some(TOO_OLD));
        let fresh = Some(known("0.7.1", NOW - DAY));
        let (_, ready) = decide(fresh, None, "0.7.0", Some("0.7.1"), NOW);
        assert_eq!(ready.install_refusal, None);
        let (_, replay) = decide(
            Some(known("0.7.2", NOW - DAY)),
            None,
            "0.7.0",
            Some("0.7.1"),
            NOW,
        );
        assert_eq!(replay.install_refusal, Some(NEWER_THAN_OFFERED));
        let (_, nothing_offered) = decide(stale, None, "0.7.0", None, NOW);
        assert_eq!(nothing_offered.install_refusal, None);
    }

    #[test]
    fn an_unreadable_version_is_refused() {
        let current = known("0.7.1", NOW - DAY);
        assert_eq!(
            install_gate(Some(&current), Outcome::Decisive, "seven", NOW),
            Err(NOT_A_RELEASE)
        );
        let unnamed = Knowledge {
            issued_at: NOW - DAY,
            latest_version: None,
        };
        assert_eq!(
            install_gate(Some(&unnamed), Outcome::Decisive, "0.7.1", NOW),
            Err(REFUSED)
        );
    }

    #[test]
    fn a_fresh_statement_is_decisive_and_becomes_what_is_known() {
        let (known, outcome) = learn(None, Some(Ok(statement("0.6.0", NOW - DAY))), NOW);
        assert_eq!(outcome, Outcome::Decisive);
        assert_eq!(known, Some(self::known("0.6.0", NOW - DAY)));
        assert_eq!(
            standing(known.as_ref(), "0.6.0", None, NOW),
            Standing::Current { at: NOW - DAY }
        );
    }

    #[test]
    fn a_newer_version_stays_known_after_a_check_that_reached_nothing() {
        let (stored, _) = learn(None, Some(Ok(statement("0.7.1", NOW - DAY))), NOW);
        let (known, outcome) = learn(stored, None, NOW + 3 * DAY);
        assert_eq!(outcome, Outcome::Unreachable);
        assert_eq!(
            standing(known.as_ref(), "0.6.0", None, NOW + 3 * DAY),
            Standing::Newer {
                version: "0.7.1".into()
            }
        );
        assert_eq!(
            standing(known.as_ref(), "0.7.1", None, NOW + 3 * DAY),
            Standing::Current { at: NOW - DAY }
        );
    }

    #[test]
    fn an_older_statement_than_the_one_known_is_a_rollback_and_changes_nothing() {
        let stored = Some(known("0.6.1", NOW - DAY));
        let (known, outcome) = learn(
            stored.clone(),
            Some(Ok(statement("0.6.0", NOW - 4 * DAY))),
            NOW,
        );
        assert_eq!(outcome, Outcome::Rollback);
        assert_eq!(known, stored);
        assert_eq!(
            standing(known.as_ref(), "0.6.0", None, NOW),
            Standing::Newer {
                version: "0.6.1".into()
            }
        );
    }

    #[test]
    fn a_statement_older_than_30_days_is_learned_but_not_decisive() {
        let (known, outcome) = learn(None, Some(Ok(statement("0.6.1", NOW - 60 * DAY))), NOW);
        assert_eq!(outcome, Outcome::TooOld);
        assert_eq!(
            standing(known.as_ref(), "0.6.0", None, NOW),
            Standing::Newer {
                version: "0.6.1".into()
            }
        );
        let (current, outcome) = learn(None, Some(Ok(statement("0.6.0", NOW - 60 * DAY))), NOW);
        assert_eq!(outcome, Outcome::TooOld);
        assert_eq!(
            standing(current.as_ref(), "0.6.0", None, NOW),
            Standing::Stale { at: NOW - 60 * DAY }
        );
    }

    #[test]
    fn a_statement_from_the_far_future_is_not_learned() {
        let stored = Some(known("0.6.0", NOW - DAY));
        let (known, outcome) = learn(
            stored.clone(),
            Some(Ok(statement("0.7.1", NOW + 3 * DAY))),
            NOW,
        );
        assert_eq!(outcome, Outcome::FromFuture);
        assert_eq!(known, stored);
        assert_eq!(
            problem_for(outcome, &standing(known.as_ref(), "0.6.0", None, NOW), NOW),
            Some(WRONG_CLOCK)
        );
    }

    #[test]
    fn a_refused_or_missing_statement_leaves_what_is_known() {
        let stored = Some(known("0.6.0", NOW - DAY));
        assert_eq!(
            learn(stored.clone(), Some(Err(StatementError::Signature)), NOW),
            (stored.clone(), Outcome::Refused)
        );
        assert_eq!(
            learn(stored.clone(), None, NOW),
            (stored, Outcome::Unreachable)
        );
        assert_eq!(learn(None, None, NOW), (None, Outcome::Unreachable));
    }

    #[test]
    fn what_is_known_goes_stale_after_30_days_and_a_clock_set_back_is_named() {
        let stored = known("0.6.0", NOW - DAY);
        assert_eq!(
            standing(Some(&stored), "0.6.0", None, NOW + 29 * DAY),
            Standing::Current { at: NOW - DAY }
        );
        assert_eq!(
            standing(Some(&stored), "0.6.0", None, NOW + 31 * DAY),
            Standing::Stale { at: NOW - DAY }
        );
        let back = standing(Some(&stored), "0.6.0", None, NOW - 10 * DAY);
        assert_eq!(back, Standing::Stale { at: NOW - DAY });
        assert!(clock_looks_wrong(&back, NOW - 10 * DAY));
        assert_eq!(
            problem_for(Outcome::Unreachable, &back, NOW - 10 * DAY),
            Some(WRONG_CLOCK)
        );
        assert_eq!(standing(None, "0.6.0", None, NOW), Standing::Unknown);
    }

    #[test]
    fn each_outcome_names_its_own_problem() {
        let current = Standing::Current { at: NOW - DAY };
        assert_eq!(problem_for(Outcome::Decisive, &current, NOW), None);
        assert_eq!(
            problem_for(Outcome::Unreachable, &current, NOW),
            Some(UNREACHABLE)
        );
        assert_eq!(problem_for(Outcome::Refused, &current, NOW), Some(REFUSED));
        assert_eq!(
            problem_for(Outcome::Rollback, &current, NOW),
            Some(ROLLED_BACK)
        );
        assert_eq!(problem_for(Outcome::TooOld, &current, NOW), Some(TOO_OLD));
    }

    #[test]
    fn a_manifest_that_already_shows_the_announced_release_does_not_repeat_it() {
        let stored = known("0.7.1", NOW - DAY);
        assert_eq!(
            standing(Some(&stored), "0.6.0", Some("0.7.1"), NOW),
            Standing::Current { at: NOW - DAY }
        );
        assert_eq!(
            standing(Some(&stored), "0.6.0", Some("0.7.0"), NOW),
            Standing::Newer {
                version: "0.7.1".into()
            }
        );
    }

    #[test]
    fn a_prerelease_build_is_compared_by_its_core_version() {
        let stored = known("0.7.0", NOW - DAY);
        assert_eq!(
            standing(Some(&stored), "0.7.0-rc.1", None, NOW),
            Standing::Newer {
                version: "0.7.0".into()
            }
        );
        assert_eq!(
            standing(Some(&stored), "0.7.0", None, NOW),
            Standing::Current { at: NOW - DAY }
        );
    }

    #[test]
    fn what_is_known_is_stored_an_old_file_still_reads_and_an_edited_file_is_not_trusted() {
        let folder = std::env::temp_dir().join(format!("sesame-knowledge-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let dir = folder.as_path();
        assert_eq!(read_knowledge(dir), None);
        record_knowledge(dir, &known("0.7.1", 123)).unwrap();
        assert_eq!(read_knowledge(dir), Some(known("0.7.1", 123)));
        write_tagged(
            &confirmation_path(dir),
            TAG_LABEL,
            br#"{"confirmedAt":456}"#,
        )
        .unwrap();
        assert_eq!(
            read_knowledge(dir),
            Some(Knowledge {
                issued_at: 456,
                latest_version: None
            })
        );
        write_tagged(
            &confirmation_path(dir),
            TAG_LABEL,
            br#"{"confirmedAt":456,"latestVersion":"not a version"}"#,
        )
        .unwrap();
        assert_eq!(
            read_knowledge(dir).and_then(|known| known.latest_version),
            None
        );
        record_knowledge(dir, &known("0.7.1", 123)).unwrap();
        let path = confirmation_path(dir);
        let body = std::fs::read_to_string(&path).unwrap();
        std::fs::write(&path, body.replace("0.7.1", "0.6.0")).unwrap();
        assert_eq!(read_knowledge(dir), None);
        let _ = std::fs::remove_dir_all(&folder);
    }

    fn state_of(checked: &CheckedFreshness) -> (&str, Option<&str>, bool, Option<&'static str>) {
        (
            checked.freshness.state.as_str(),
            checked.freshness.version.as_deref(),
            checked.reached,
            checked.problem,
        )
    }

    #[test]
    fn a_restart_offline_after_a_newer_version_still_shows_it() {
        let (stored, first) = decide(
            None,
            Some(Ok(statement("0.7.1", NOW - DAY))),
            "0.6.0",
            None,
            NOW,
        );
        assert_eq!(
            state_of(&first),
            ("newer_exists", Some("0.7.1"), true, None)
        );
        let (_, offline) = decide(stored, None, "0.6.0", None, NOW + DAY);
        assert_eq!(
            state_of(&offline),
            ("newer_exists", Some("0.7.1"), false, Some(UNREACHABLE))
        );
    }

    #[test]
    fn a_replayed_older_statement_never_reads_as_current_or_reached() {
        let (stored, _) = decide(
            None,
            Some(Ok(statement("0.6.1", NOW - DAY))),
            "0.6.0",
            None,
            NOW,
        );
        let (_, replay) = decide(
            stored,
            Some(Ok(statement("0.6.0", NOW - 4 * DAY))),
            "0.6.0",
            None,
            NOW,
        );
        assert_eq!(
            state_of(&replay),
            ("newer_exists", Some("0.6.1"), false, Some(ROLLED_BACK))
        );
    }

    #[test]
    fn a_blocked_channel_reads_as_unconfirmed_at_once_and_after_30_days() {
        let (_, never) = decide(None, None, "0.6.0", None, NOW);
        assert_eq!(
            state_of(&never),
            ("unconfirmed", None, false, Some(UNREACHABLE))
        );
        let stored = Some(Knowledge {
            issued_at: NOW - 31 * DAY,
            latest_version: Some("0.6.0".into()),
        });
        let (_, month) = decide(stored, None, "0.6.0", None, NOW);
        assert_eq!(
            state_of(&month),
            ("unconfirmed", None, false, Some(UNREACHABLE))
        );
    }

    #[test]
    fn a_fresh_current_statement_is_the_only_way_to_read_as_reached_and_current() {
        let (_, fresh) = decide(
            None,
            Some(Ok(statement("0.6.0", NOW - DAY))),
            "0.6.0",
            None,
            NOW,
        );
        assert_eq!(state_of(&fresh), ("confirmed", None, true, None));
        let stored = Some(Knowledge {
            issued_at: NOW + 40 * DAY,
            latest_version: Some("0.6.0".into()),
        });
        let (_, clock) = decide(
            stored,
            Some(Ok(statement("0.6.0", NOW - DAY))),
            "0.6.0",
            None,
            NOW,
        );
        assert_eq!(
            state_of(&clock),
            ("unconfirmed", None, false, Some(WRONG_CLOCK))
        );
    }

    #[test]
    fn a_stored_time_with_no_version_backs_no_confirmation() {
        let old = Knowledge {
            issued_at: NOW - DAY,
            latest_version: None,
        };
        assert_eq!(
            standing(Some(&old), "0.7.0", None, NOW),
            Standing::Stale { at: NOW - DAY }
        );
        let (known, outcome) = learn(Some(old), Some(Ok(statement("0.7.0", NOW))), NOW);
        assert_eq!(outcome, Outcome::Decisive);
        assert_eq!(
            standing(known.as_ref(), "0.7.0", None, NOW),
            Standing::Current { at: NOW }
        );
    }

    #[test]
    fn the_too_old_text_names_the_clock_and_claims_nothing_was_discarded() {
        assert!(TOO_OLD.contains("by this computer's clock"));
        assert!(!TOO_OLD.contains("did not use"));
    }
}
