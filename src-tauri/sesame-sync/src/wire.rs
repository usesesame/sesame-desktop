use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::checkpoint::Checkpoint;
use crate::devicelist::DeviceListEntry;
use crate::engine::{ServedCheckpoint, ServedHeader};
use crate::header::Header;
use crate::identity::DeviceIdentity;
use crate::request::{KeyPackageV3, RequestSignature};
use crate::xwing::PUBLIC_KEY_BYTES;

pub const MAX_RESPONSE_BYTES: usize = 16 * 1024 * 1024;
pub const HEADER_PAGE_SIZE: usize = 500;
pub const MAX_HEADERS: usize = 20_000;
pub const SERVER_NEEDS_UPDATE: &str = "This Sync server does not accept the newer device keys yet. If you run the server yourself, update it and try again. Otherwise try again later.";

pub const PATH_STATE: &str = "/v1/sync/state";
pub const PATH_VAULT: &str = "/v1/sync/vault";
pub const PATH_DEVICE_LIST: &str = "/v1/sync/device-list";
pub const PATH_DEVICES: &str = "/v1/sync/devices";
pub const PATH_DEVICES_REMOVE: &str = "/v1/sync/devices/remove";
pub const PATH_DEVICES_KEY: &str = "/v1/sync/devices/key";
pub const PATH_DEVICES_ROTATE: &str = "/v1/sync/devices/rotate";
pub const PATH_PAIRINGS: &str = "/v1/sync/pairings";
pub const PATH_PAIRING_MINE: &str = "/v1/sync/pairings/mine";
pub const PATH_PAIRING_CONFIRM: &str = "/v1/sync/pairings/mine/confirm";
pub const PATH_KEY_PACKAGE: &str = "/v1/sync/key-package";
pub const PATH_ACTIVATE: &str = "/v1/sync/activate";
pub const PATH_SNAPSHOTS: &str = "/v1/sync/snapshots";
pub const PATH_SNAPSHOT: &str = "/v1/sync/snapshot";
pub const PATH_HEADERS: &str = "/v1/sync/headers";
pub const PATH_CHECKPOINTS: &str = "/v1/sync/checkpoints";
pub const PATH_RESET: &str = "/v1/sync/reset";

pub fn device_list_path(after: u64) -> String {
    format!("{PATH_DEVICE_LIST}?after={after}")
}

pub fn headers_path(after: u64) -> String {
    format!("{PATH_HEADERS}?after={after}&limit={HEADER_PAGE_SIZE}")
}

pub fn pairing_answer_path(device_id: &str) -> String {
    format!("{PATH_PAIRINGS}/{device_id}/answer")
}

pub fn pairing_cancel_path(device_id: &str) -> String {
    format!("{PATH_PAIRINGS}/{device_id}")
}

pub const SYNC_TURNED_OFF: &str = "Sesame Sync is turned off on this server, so this device cannot sync. Your vault on this device still works. If you run the server, turn Sync on in the server console. Otherwise ask whoever runs it to turn Sync on.";
pub const SYNC_NOT_OPEN: &str = "Sesame Sync is not open for this account yet, or Sesame has switched it off for now. Your vault on this device still works, and Sesame checks again when you choose Sync now.";
pub const LINK_ENDED: &str = "Sesame Sync no longer accepts this desktop's link. If your account still exists, link this desktop again in Settings, under Sync, with a new one-time code. If you deleted the account, turn Sync off on this device. Your vault on this device still works.";
pub const STORAGE_FULL: &str = "The Sync server has no more space for this vault. Remove large attachments to make it smaller, then try again.";
pub const SERVER_FULL_HOSTED: &str = "The Sesame Sync server cannot store new data right now. Your vault on this device still works, and Sesame checks again when you choose Sync now.";
pub const SERVER_FULL_CUSTOM: &str = "This Sync server cannot store new data because its disk is full. Your vault on this device still works. If you run the server, free some space on it, then choose Sync now.";
pub const SERVER_CLOCK: &str = "This computer's clock and the Sync server's clock disagree, so Sesame could not check the server. Check the date and time on this computer.";
pub const SERVER_IDENTITY: &str = "Sesame could not confirm that this is the Sync server this device was linked to, so it sent nothing. Check the server address, or ask whoever runs the server.";
pub const SERVER_OUTDATED_HOSTED: &str = "Sesame needs to update the Sync service before this version of Sesame can use it. Your vault on this device still works. Try again later.";
pub const SERVER_OUTDATED_CUSTOM: &str = "This Sync server is older than this version of Sesame supports. Your vault on this device still works. If you run the server, update it, then choose Sync now. Otherwise ask whoever runs it.";
pub const PAYMENT_DUE: &str = "Sesame Sync is paused because the last payment for your plan did not go through. Update your payment method on the Sync plan page of your Sesame account. This device can still download the synced vault, but it cannot upload changes or add a device until the payment goes through.";
pub const PAYMENT_DUE_JOIN: &str = "This device cannot join the synced vault because the last payment for your Sesame Sync plan did not go through. Update your payment method on the Sync plan page of your Sesame account, then try again.";
pub const PAYMENT_DUE_CREATE: &str = "Sesame cannot turn Sync on because the last payment for your Sesame Sync plan did not go through. Update your payment method on the Sync plan page of your Sesame account, then try again.";
pub const SUSPENDED_HOSTED: &str = "Your Sesame account is suspended, so Sync is paused. Your vault on this device still works. Contact Sesame support to restore the account.";
pub const SUSPENDED_CUSTOM: &str = "Your account on this Sync server is suspended, so Sync is paused. Your vault on this device still works. Ask whoever runs the server to restore the account.";
pub const UNREACHABLE: &str = "Sesame could not reach the Sync server. Check this computer's connection, and if you run the server, check that it is running.";
pub const NO_ANSWER: &str = "The Sync server did not answer, so it may have taken this change. Sesame checks on the next sync.";
pub const CERTIFICATE_UNTRUSTED: &str = "Sesame could not verify the Sync server's certificate, so it sent nothing. Check the date and time on this computer. If you run the server yourself, check its certificate.";
pub const SERVER_ERROR: &str =
    "The Sync server ran into a problem and could not finish the request. Try again in a few minutes.";
pub const UNRECOGNIZED: &str = "The Sync server gave an answer this version of Sesame does not understand. Check for a Sesame update, then try again.";
pub const SIGNATURE_REFUSED: &str = "The service did not accept this device's signature. Check that the date and time on this computer are correct.";
pub const BUSY_DEFAULT_SECS: u64 = 5;
pub const RATE_LIMITED_DEFAULT_SECS: u64 = 30;
pub const RETRY_AFTER_MIN_SECS: u64 = 1;
pub const RETRY_AFTER_MAX_SECS: u64 = 300;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncError {
    SyncOff { hosted: bool },
    Conflict,
    NotApproved,
    NotActivated,
    NotEntitled,
    PaymentDue,
    NotFound,
    StorageFull,
    ServerFull { hosted: bool },
    AccountSuspended { hosted: bool },
    TooLarge,
    Busy { retry_after_secs: u64 },
    RateLimited { retry_after_secs: u64 },
    LinkEnded,
    Unreachable,
    NoAnswer,
    CertificateUntrusted,
    ServerError,
    Unrecognized,
    SignatureRefused,
    Replayed,
    Rejected,
    ServerNeedsUpdate,
    Failed(String),
}

pub fn wait_phrase(seconds: u64) -> String {
    match seconds {
        0 | 1 => "1 second".to_string(),
        2..=59 => format!("{seconds} seconds"),
        _ => match seconds.div_ceil(60) {
            1 => "1 minute".to_string(),
            minutes => format!("{minutes} minutes"),
        },
    }
}

impl std::fmt::Display for SyncError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SyncOff { hosted: true } => write!(formatter, "{SYNC_NOT_OPEN}"),
            Self::SyncOff { hosted: false } => write!(formatter, "{SYNC_TURNED_OFF}"),
            Self::Failed(message) => write!(formatter, "{message}"),
            Self::Conflict => write!(
                formatter,
                "Another device changed this vault. Review the difference before syncing."
            ),
            Self::NotApproved => write!(formatter, "This device is not approved to sync."),
            Self::NotActivated => write!(
                formatter,
                "This device has not taken the new vault key yet."
            ),
            Self::NotEntitled => write!(
                formatter,
                "This account's subscription does not include Sesame Sync."
            ),
            Self::PaymentDue => write!(formatter, "{PAYMENT_DUE}"),
            Self::NotFound => write!(formatter, "That Sync record does not exist."),
            Self::StorageFull => write!(formatter, "{STORAGE_FULL}"),
            Self::ServerFull { hosted: true } => write!(formatter, "{SERVER_FULL_HOSTED}"),
            Self::ServerFull { hosted: false } => write!(formatter, "{SERVER_FULL_CUSTOM}"),
            Self::AccountSuspended { hosted: true } => write!(formatter, "{SUSPENDED_HOSTED}"),
            Self::AccountSuspended { hosted: false } => write!(formatter, "{SUSPENDED_CUSTOM}"),
            Self::TooLarge => write!(formatter, "This vault is too large for Sesame Sync."),
            Self::Busy { .. } => write!(
                formatter,
                "Sesame Sync is busy right now. Try again in a few seconds."
            ),
            Self::RateLimited { retry_after_secs } => write!(
                formatter,
                "This device sent Sesame Sync too many requests. Wait {}, then try again.",
                wait_phrase(*retry_after_secs)
            ),
            Self::LinkEnded => write!(formatter, "{LINK_ENDED}"),
            Self::Unreachable => write!(formatter, "{UNREACHABLE}"),
            Self::NoAnswer => write!(formatter, "{NO_ANSWER}"),
            Self::CertificateUntrusted => write!(formatter, "{CERTIFICATE_UNTRUSTED}"),
            Self::ServerError => write!(formatter, "{SERVER_ERROR}"),
            Self::Unrecognized => write!(formatter, "{UNRECOGNIZED}"),
            Self::SignatureRefused => write!(formatter, "{SIGNATURE_REFUSED}"),
            Self::Replayed => write!(formatter, "The service saw that request twice. Try again."),
            Self::Rejected => write!(formatter, "Sesame Sync could not complete that request."),
            Self::ServerNeedsUpdate => write!(formatter, "{SERVER_NEEDS_UPDATE}"),
        }
    }
}

impl From<SyncError> for String {
    fn from(error: SyncError) -> Self {
        error.to_string()
    }
}

pub type SyncResult<T> = Result<T, SyncError>;

pub fn is_hybrid_package_key(encoded: &str) -> bool {
    URL_SAFE_NO_PAD
        .decode(encoded)
        .is_ok_and(|bytes| bytes.len() == PUBLIC_KEY_BYTES)
}

pub fn name_the_server_without_the_route(error: SyncError) -> SyncError {
    match error {
        SyncError::Rejected | SyncError::NotFound => SyncError::ServerNeedsUpdate,
        other => other,
    }
}

pub fn name_the_old_server(error: SyncError, package_key: &str) -> SyncError {
    match error {
        SyncError::Rejected if is_hybrid_package_key(package_key) => SyncError::ServerNeedsUpdate,
        other => other,
    }
}

pub fn retry_after_secs(header: Option<&str>, default: u64) -> u64 {
    header
        .map(str::trim)
        .filter(|value| !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit()))
        .map(|value| value.parse::<u64>().unwrap_or(u64::MAX))
        .unwrap_or(default)
        .clamp(RETRY_AFTER_MIN_SECS, RETRY_AFTER_MAX_SECS)
}

pub fn classify(status: u16, retry_after: Option<&str>, body: &[u8], hosted: bool) -> SyncError {
    let parsed: Option<ErrorEnvelope> = serde_json::from_slice(body).ok();
    let code = parsed
        .as_ref()
        .and_then(|envelope| envelope.error.as_ref())
        .map(|error| error.code.as_str())
        .unwrap_or_default();
    match (status, code) {
        (503, _) => SyncError::Busy {
            retry_after_secs: retry_after_secs(retry_after, BUSY_DEFAULT_SECS),
        },
        (429, _) => SyncError::RateLimited {
            retry_after_secs: retry_after_secs(retry_after, RATE_LIMITED_DEFAULT_SECS),
        },
        (413, "sync_storage_limit_reached") => SyncError::StorageFull,
        (413, _) => SyncError::TooLarge,
        (507, _) => SyncError::ServerFull { hosted },
        (423, "account_suspended") => SyncError::AccountSuspended { hosted },
        (401, "sync_signature_invalid") => SyncError::SignatureRefused,
        (401, _) => SyncError::LinkEnded,
        (_, "sync_unavailable") => SyncError::SyncOff { hosted },
        (_, "sync_not_entitled") if hosted => SyncError::NotEntitled,
        (_, "sync_not_entitled") => SyncError::SyncOff { hosted },
        (_, "sync_payment_due") if hosted => SyncError::PaymentDue,
        (_, "sync_payment_due") => SyncError::SyncOff { hosted },
        (_, "sync_not_activated") => SyncError::NotActivated,
        (_, "sync_forbidden") => SyncError::NotApproved,
        (_, "sync_vault_not_found" | "sync_not_found") => SyncError::NotFound,
        (_, "sync_conflict" | "sync_vault_exists") => SyncError::Conflict,
        (_, "sync_storage_limit_reached") => SyncError::StorageFull,
        (_, "sync_server_full") => SyncError::ServerFull { hosted },
        (_, "account_suspended") => SyncError::AccountSuspended { hosted },
        (_, "sync_invalid") => SyncError::Rejected,
        (_, "sync_signature_invalid") => SyncError::SignatureRefused,
        (_, "sync_replayed") => SyncError::Replayed,
        (404, _) => SyncError::NotFound,
        (500..=599, _) => SyncError::ServerError,
        _ => SyncError::Unrecognized,
    }
}

pub fn parse<T: DeserializeOwned>(bytes: &[u8]) -> SyncResult<T> {
    serde_json::from_slice(bytes).map_err(|_| SyncError::Unrecognized)
}

pub fn encode<T: Serialize + ?Sized>(value: &T) -> SyncResult<Vec<u8>> {
    serde_json::to_vec(value)
        .map_err(|_| SyncError::Failed("Sesame could not prepare the request.".into()))
}

pub fn request_signature_header(
    identity: &DeviceIdentity,
    method: &str,
    target: &str,
    body: &[u8],
    token: &str,
    timestamp: u64,
    nonce: &str,
) -> String {
    let signature = identity.sign_request(&RequestSignature {
        method,
        target,
        body,
        token,
        timestamp,
        nonce,
    });
    format!("{timestamp}.{nonce}.{signature}")
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct StateView {
    pub vault_id: String,
    pub vault_epoch: u64,
    pub current_revision: u64,
    pub device_state: String,
    pub activated_epoch: u64,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PairingRecord {
    pub device_id: String,
    pub signing_key: String,
    pub package_key: String,
    pub state: String,
    pub offer: String,
    #[serde(default, deserialize_with = "empty_as_none")]
    pub confirm: Option<String>,
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
pub struct DevicesView {
    pub pairings: Vec<PairingRecord>,
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PairingStatus {
    pub state: String,
    #[serde(default, deserialize_with = "empty_as_none")]
    pub answer: Option<String>,
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Accepted {
    pub revision: u64,
    pub digest: String,
    pub receipt: String,
    pub accepted_at: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServedSnapshot {
    pub header: Header,
    pub accepted_at: String,
    pub ciphertext: String,
}

fn empty_as_none<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    let value = Option::<String>::deserialize(deserializer)?;
    Ok(value.filter(|text| !text.is_empty()))
}

#[derive(Deserialize)]
pub struct Entries {
    pub entries: Vec<DeviceListEntry>,
}

#[derive(Deserialize)]
pub struct Headers {
    pub headers: Vec<ServedHeader>,
}

#[derive(Deserialize)]
pub struct Checkpoints {
    pub checkpoints: Vec<ServedCheckpoint>,
}

#[derive(Serialize)]
pub struct CheckpointBody<'a> {
    pub checkpoint: &'a Checkpoint,
}

#[derive(Deserialize)]
pub struct PackageBody {
    pub package: KeyPackageV3,
}

#[derive(Serialize)]
pub struct CreateVaultBody<'a> {
    pub entry: &'a DeviceListEntry,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BeginPairingBody<'a> {
    pub device_id: &'a str,
    pub signing_key: &'a str,
    pub package_key: &'a str,
    pub message: &'a str,
}

#[derive(Serialize)]
pub struct MessageBody<'a> {
    pub message: &'a str,
}

#[derive(Serialize)]
pub struct ApproveBody<'a> {
    pub entry: &'a DeviceListEntry,
    pub package: &'a KeyPackageV3,
}

#[derive(Serialize)]
pub struct UpgradeKeyBody<'a> {
    pub entry: &'a DeviceListEntry,
}

#[derive(Serialize)]
pub struct RemoveBody<'a> {
    pub entry: &'a DeviceListEntry,
    pub packages: &'a [KeyPackageV3],
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActivateBody<'a> {
    pub package_digest: &'a str,
}

#[derive(Serialize)]
pub struct UploadBody<'a> {
    pub header: &'a Header,
    pub ciphertext: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResetBody {
    pub vault_epoch: u64,
}

#[derive(Deserialize)]
struct ErrorEnvelope {
    #[serde(default)]
    error: Option<ErrorBody>,
}

#[derive(Deserialize)]
struct ErrorBody {
    #[serde(default)]
    code: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::{
        ActivateBody, BeginPairingBody, CheckpointBody, CreateVaultBody, MessageBody, RemoveBody,
        ResetBody, UploadBody,
    };
    use serde_json::json;

    fn answer(status: u16, code: &str, hosted: bool) -> SyncError {
        let body = serde_json::to_vec(&json!({"error":{"code":code}})).unwrap();
        classify(status, Some("5"), &body, hosted)
    }

    #[test]
    fn every_status_and_code_maps_to_one_kind() {
        let cases = [
            (400, "sync_invalid", SyncError::Rejected),
            (401, "sync_signature_invalid", SyncError::SignatureRefused),
            (401, "not_authenticated", SyncError::LinkEnded),
            (401, "fictional_unknown_code", SyncError::LinkEnded),
            (403, "sync_forbidden", SyncError::NotApproved),
            (403, "sync_not_activated", SyncError::NotActivated),
            (403, "sync_unavailable", SyncError::SyncOff { hosted: true }),
            (400, "sync_unavailable", SyncError::SyncOff { hosted: true }),
            (402, "sync_not_entitled", SyncError::NotEntitled),
            (402, "sync_payment_due", SyncError::PaymentDue),
            (404, "sync_vault_not_found", SyncError::NotFound),
            (404, "sync_not_found", SyncError::NotFound),
            (409, "sync_conflict", SyncError::Conflict),
            (409, "sync_replayed", SyncError::Replayed),
            (409, "sync_vault_exists", SyncError::Conflict),
            (413, "sync_storage_limit_reached", SyncError::StorageFull),
            (413, "sync_too_large", SyncError::TooLarge),
            (
                423,
                "account_suspended",
                SyncError::AccountSuspended { hosted: true },
            ),
            (
                429,
                "too_many_attempts",
                SyncError::RateLimited {
                    retry_after_secs: 5,
                },
            ),
            (
                503,
                "sync_unavailable",
                SyncError::Busy {
                    retry_after_secs: 5,
                },
            ),
            (
                503,
                "rate_limit_unavailable",
                SyncError::Busy {
                    retry_after_secs: 5,
                },
            ),
            (
                507,
                "sync_server_full",
                SyncError::ServerFull { hosted: true },
            ),
            (500, "fictional_unknown_code", SyncError::ServerError),
            (502, "", SyncError::ServerError),
            (403, "fictional_unknown_code", SyncError::Unrecognized),
            (418, "fictional_unknown_code", SyncError::Unrecognized),
            (423, "fictional_unknown_code", SyncError::Unrecognized),
            (200, "fictional_unknown_code", SyncError::Unrecognized),
        ];
        for (status, code, expected) in cases {
            assert_eq!(answer(status, code, true), expected, "{status} {code}");
        }
        assert_eq!(classify(400, None, b"{}", true), SyncError::Unrecognized);
        assert_eq!(classify(404, None, b"{}", true), SyncError::NotFound);
        assert_eq!(classify(413, None, b"not json", true), SyncError::TooLarge);
    }

    #[test]
    fn a_custom_server_gets_its_own_kind_wherever_the_wording_differs() {
        assert_eq!(
            answer(403, "sync_unavailable", false),
            SyncError::SyncOff { hosted: false }
        );
        assert_eq!(
            answer(402, "sync_not_entitled", false),
            SyncError::SyncOff { hosted: false }
        );
        assert_eq!(
            answer(423, "account_suspended", false),
            SyncError::AccountSuspended { hosted: false }
        );
        assert_eq!(
            answer(507, "sync_server_full", false),
            SyncError::ServerFull { hosted: false }
        );
    }

    #[test]
    fn hosted_and_custom_wording_name_who_can_turn_sync_on() {
        let hosted = SyncError::SyncOff { hosted: true }.to_string();
        let custom = SyncError::SyncOff { hosted: false }.to_string();
        assert!(hosted.contains("not open for this account yet"));
        assert!(hosted.contains("Sesame has switched it off"));
        assert!(!hosted.contains("console"));
        assert!(!hosted.contains("whoever runs"));
        assert!(custom.contains("turn Sync on in the server console"));
        assert!(SyncError::AccountSuspended { hosted: true }
            .to_string()
            .contains("Contact Sesame support"));
        assert!(SyncError::AccountSuspended { hosted: false }
            .to_string()
            .contains("whoever runs the server"));
        assert!(SyncError::ServerFull { hosted: false }
            .to_string()
            .contains("free some space"));
    }

    #[test]
    fn an_ended_link_says_what_to_do_whether_or_not_the_account_still_exists() {
        let text = SyncError::LinkEnded.to_string();
        assert!(text.contains(
            "If your account still exists, link this desktop again in Settings, under Sync"
        ));
        assert!(text.contains("If you deleted the account, turn Sync off on this device"));
    }

    #[test]
    fn a_rate_limit_names_the_wait_the_server_asked_for() {
        assert_eq!(
            SyncError::RateLimited {
                retry_after_secs: 45
            }
            .to_string(),
            "This device sent Sesame Sync too many requests. Wait 45 seconds, then try again."
        );
        assert_eq!(wait_phrase(1), "1 second");
        assert_eq!(wait_phrase(59), "59 seconds");
        assert_eq!(wait_phrase(60), "1 minute");
        assert_eq!(wait_phrase(61), "2 minutes");
        assert_eq!(wait_phrase(RETRY_AFTER_MAX_SECS), "5 minutes");
        assert!(classify(429, Some("86400"), b"{}", true)
            .to_string()
            .contains("Wait 5 minutes"));
    }

    #[test]
    fn no_server_text_reaches_what_the_desktop_says() {
        const MARKER: &str = "FICTIONAL-SERVER-MARKER-7Q";
        let codes = [
            "sync_invalid",
            "sync_signature_invalid",
            "not_authenticated",
            "sync_forbidden",
            "sync_not_activated",
            "sync_unavailable",
            "sync_not_entitled",
            "sync_vault_not_found",
            "sync_not_found",
            "sync_conflict",
            "sync_replayed",
            "sync_vault_exists",
            "sync_storage_limit_reached",
            "sync_too_large",
            "sync_server_full",
            "account_suspended",
            "too_many_attempts",
            MARKER,
        ];
        let statuses = [
            200, 400, 401, 402, 403, 404, 409, 413, 418, 423, 429, 500, 502, 503, 507,
        ];
        for hosted in [true, false] {
            for status in statuses {
                for code in codes {
                    let body = serde_json::to_vec(&json!({
                        "error": {"code": code, "message": MARKER, "detail": MARKER}
                    }))
                    .unwrap();
                    let error = classify(status, Some(MARKER), &body, hosted);
                    assert!(!error.to_string().contains(MARKER), "{status} {code}");
                    assert!(!format!("{error:?}").contains(MARKER), "{status} {code}");
                }
            }
        }
    }

    #[test]
    fn a_payment_that_did_not_go_through_is_named_with_what_still_works() {
        assert_eq!(
            classify(402, None, br#"{"error":{"code":"sync_payment_due"}}"#, true),
            SyncError::PaymentDue
        );
        assert_ne!(
            classify(
                402,
                None,
                br#"{"error":{"code":"sync_payment_due"}}"#,
                false
            ),
            SyncError::PaymentDue
        );
        let text = SyncError::PaymentDue.to_string();
        assert_eq!(text, PAYMENT_DUE);
        assert!(text.contains("the last payment for your plan did not go through"));
        assert!(text.contains("Sync plan page"));
        assert!(text.contains("can still download"));
        assert!(text.contains("cannot upload changes or add a device"));
        assert!(!text.contains("does not understand"));
    }

    #[test]
    fn the_unreachable_words_fit_a_server_the_person_runs_as_well_as_sesame() {
        assert!(!UNREACHABLE.contains("internet"));
        assert!(UNREACHABLE.contains("the Sync server"));
        assert!(UNREACHABLE.contains("if you run the server, check that it is running"));
        assert!(!UNREACHABLE.contains("Sesame Sync."));
    }

    #[test]
    fn only_an_answer_with_no_http_reply_is_called_unreachable() {
        let reached = UNREACHABLE;
        for status in [200, 400, 403, 418, 423, 500, 502, 507] {
            for body in [&b"{}"[..], b"not json", br#"{"error":{"code":"x"}}"#] {
                assert_ne!(
                    classify(status, None, body, true).to_string(),
                    reached,
                    "{status}"
                );
            }
        }
        assert!(matches!(
            parse::<StateView>(b"{"),
            Err(SyncError::Unrecognized)
        ));
    }

    #[test]
    fn a_busy_answer_waits_as_told_within_safe_bounds() {
        let busy = |header: Option<&str>| match classify(503, header, b"", false) {
            SyncError::Busy { retry_after_secs } => retry_after_secs,
            _ => 0,
        };
        assert_eq!(busy(Some("5")), 5);
        assert_eq!(busy(Some(" 42 ")), 42);
        assert_eq!(busy(None), BUSY_DEFAULT_SECS);
        assert_eq!(busy(Some("")), BUSY_DEFAULT_SECS);
        assert_eq!(busy(Some("soon")), BUSY_DEFAULT_SECS);
        assert_eq!(busy(Some("-5")), BUSY_DEFAULT_SECS);
        assert_eq!(busy(Some("2.5")), BUSY_DEFAULT_SECS);
        assert_eq!(
            busy(Some("Wed, 21 Oct 2026 07:28:00 GMT")),
            BUSY_DEFAULT_SECS
        );
        assert_eq!(busy(Some("0")), RETRY_AFTER_MIN_SECS);
        assert_eq!(busy(Some("86400")), RETRY_AFTER_MAX_SECS);
        assert_eq!(
            busy(Some("99999999999999999999999999")),
            RETRY_AFTER_MAX_SECS
        );
    }

    #[test]
    fn a_rate_limit_without_a_usable_wait_falls_back_to_its_own_default() {
        for header in [None, Some("later"), Some("")] {
            assert!(matches!(
                classify(429, header, b"{}", false),
                SyncError::RateLimited {
                    retry_after_secs: RATE_LIMITED_DEFAULT_SECS
                }
            ));
        }
        assert!(matches!(
            classify(429, Some("12"), b"{}", false),
            SyncError::RateLimited {
                retry_after_secs: 12
            }
        ));
    }

    #[test]
    fn the_signature_header_is_the_timestamp_nonce_and_signature() {
        let identity = DeviceIdentity::generate().expect("identity");
        let header = request_signature_header(
            &identity,
            "POST",
            "/v1/sync/snapshots",
            b"{\"a\":1}",
            "fictional-token",
            1_800_000_000,
            "fictional-nonce",
        );
        let parts: Vec<&str> = header.split('.').collect();
        assert_eq!(parts.len(), 3);
        assert_eq!(parts[0], "1800000000");
        assert_eq!(parts[1], "fictional-nonce");
        let payload = RequestSignature {
            method: "POST",
            target: "/v1/sync/snapshots",
            body: b"{\"a\":1}",
            token: "fictional-token",
            timestamp: 1_800_000_000,
            nonce: "fictional-nonce",
        }
        .signing_payload();
        let signature = URL_SAFE_NO_PAD.decode(parts[2]).expect("signature");
        let signature = ed25519_dalek::Signature::from_slice(&signature).expect("signature");
        ed25519_dalek::VerifyingKey::from_bytes(&identity.signing_public_key())
            .expect("key")
            .verify_strict(&payload, &signature)
            .expect("verified");
    }

    #[test]
    fn a_hybrid_package_key_is_recognised_only_at_its_exact_length() {
        assert!(is_hybrid_package_key(
            &URL_SAFE_NO_PAD.encode([7u8; PUBLIC_KEY_BYTES])
        ));
        assert!(!is_hybrid_package_key(
            &URL_SAFE_NO_PAD.encode([7u8; PUBLIC_KEY_BYTES - 1])
        ));
        assert!(!is_hybrid_package_key(&URL_SAFE_NO_PAD.encode([7u8; 32])));
        assert!(!is_hybrid_package_key("not base64!"));
    }

    #[test]
    fn an_old_server_rejection_names_the_update_only_for_hybrid_keys() {
        let hybrid = URL_SAFE_NO_PAD.encode([5u8; PUBLIC_KEY_BYTES]);
        let classical = URL_SAFE_NO_PAD.encode([5u8; 32]);
        assert!(matches!(
            name_the_old_server(SyncError::Rejected, &hybrid),
            SyncError::ServerNeedsUpdate
        ));
        assert!(matches!(
            name_the_old_server(SyncError::Rejected, &classical),
            SyncError::Rejected
        ));
        assert!(matches!(
            name_the_server_without_the_route(SyncError::NotFound),
            SyncError::ServerNeedsUpdate
        ));
    }

    #[test]
    fn the_wire_paths_carry_their_query_and_device_id() {
        assert_eq!(device_list_path(7), "/v1/sync/device-list?after=7");
        assert_eq!(headers_path(3), "/v1/sync/headers?after=3&limit=500");
        assert_eq!(
            pairing_answer_path("deviceAAAAAAAAAAAAAA01"),
            "/v1/sync/pairings/deviceAAAAAAAAAAAAAA01/answer"
        );
        assert_eq!(
            pairing_cancel_path("deviceAAAAAAAAAAAAAA01"),
            "/v1/sync/pairings/deviceAAAAAAAAAAAAAA01"
        );
    }

    #[test]
    fn request_body_fields_match_the_wire_names() {
        let value = serde_json::to_value(BeginPairingBody {
            device_id: "deviceAAAAAAAAAAAAAA01",
            signing_key: "signing",
            package_key: "package",
            message: "message",
        })
        .unwrap();
        assert!(value.get("deviceId").is_some());
        assert!(value.get("signingKey").is_some());
        assert!(value.get("packageKey").is_some());
        let activate = serde_json::to_value(ActivateBody {
            package_digest: "digest",
        })
        .unwrap();
        assert_eq!(activate["packageDigest"], "digest");
        let reset = serde_json::to_value(ResetBody { vault_epoch: 2 }).unwrap();
        assert_eq!(reset["vaultEpoch"], 2);
        let _ = serde_json::to_value(MessageBody { message: "m" }).unwrap();
        let _ = serde_json::to_value(CheckpointBody {
            checkpoint: &fictional_checkpoint(),
        })
        .unwrap();
        let _ = serde_json::to_value(CreateVaultBody {
            entry: &fictional_entry(),
        })
        .unwrap();
        let _ = serde_json::to_value(UploadBody {
            header: &fictional_header(),
            ciphertext: "ciphertext",
        })
        .unwrap();
        let _ = serde_json::to_value(RemoveBody {
            entry: &fictional_entry(),
            packages: &[],
        })
        .unwrap();
    }

    fn fictional_checkpoint() -> Checkpoint {
        Checkpoint {
            version: 3,
            vault_id: "vaultAAAAAAAAAAAA01".into(),
            device_id: "deviceAAAAAAAAAAAAAA01".into(),
            device_list_index: 1,
            device_list_digest: "listdigest".into(),
            header_revision: 1,
            header_digest: "headerdigest".into(),
            observed_at: 1_800_000_000,
            signature: "signature".into(),
        }
    }

    fn fictional_entry() -> DeviceListEntry {
        DeviceListEntry {
            vault_id: "vaultAAAAAAAAAAAA01".into(),
            index: 1,
            previous_digest: String::new(),
            kind: crate::devicelist::ENTRY_CREATE.into(),
            signer_device_id: "deviceAAAAAAAAAAAAAA01".into(),
            subject_device_id: "deviceAAAAAAAAAAAAAA01".into(),
            subject_signing_key: "signing".into(),
            subject_package_key: "package".into(),
            sealed_label: "label".into(),
            epoch_after: 1,
            snapshot_floor: 0,
            signature: "signature".into(),
        }
    }

    fn fictional_header() -> Header {
        Header {
            version: 3,
            vault_id: "vaultAAAAAAAAAAAA01".into(),
            device_id: "deviceAAAAAAAAAAAAAA01".into(),
            revision: 1,
            vault_epoch: 1,
            device_list_index: 1,
            device_list_digest: "listdigest".into(),
            previous_digest: String::new(),
            ciphertext_digest: "ciphertextdigest".into(),
            ciphertext_length: 10,
            nonce: "nonce".into(),
            signature: "signature".into(),
        }
    }

    #[test]
    fn malformed_response_bytes_are_an_answer_sesame_does_not_understand() {
        assert!(matches!(
            parse::<StateView>(b"{"),
            Err(SyncError::Unrecognized)
        ));
        assert!(matches!(
            parse::<StateView>(b"null"),
            Err(SyncError::Unrecognized)
        ));
    }
}
