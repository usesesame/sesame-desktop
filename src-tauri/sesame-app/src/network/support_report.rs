use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use std::path::{Path, PathBuf};

use super::account_service::{client_with_timeouts, read_limited, read_service_connection_at};
use super::site_pages::support_link_for;
use crate::diagnostics::{
    build_report_from, DiagnosticReportState, ReportContext, ReportLinkage,
    MAX_UNTIED_REPORT_EVENTS,
};
use crate::sync::client::SyncError;
use crate::sync::failure::transport_failure;
use crate::vault::{ServiceConnectionFile, VaultResult};

pub const DIAGNOSTICS_PATH: &str = "/v1/support/diagnostics";
pub const MAX_RESPONSE_BYTES: usize = 4 * 1024;
pub const MAX_RETRY_AFTER_SECS: u64 = 24 * 60 * 60;
pub const SECONDS_PER_DAY: i64 = 24 * 60 * 60;
pub const MAX_KEPT_DAYS: i64 = 31;
pub const REPORT_CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(6);
pub const REPORT_TOTAL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(12);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SupportSendFailure {
    NotConfigured,
    ConnectionChanged,
    ConnectionUnreadable,
    Refused,
    Suspended,
    RefusedUntiedLimit { events: usize },
    RateLimited { retry_after_secs: Option<u64> },
    ServerProblem,
    Unreachable,
    NoAnswer,
    CertificateUntrusted,
    Unrecognized,
    StoredWithoutReceipt,
}

fn wait_words(seconds: u64) -> String {
    match seconds {
        1 => "1 second".to_string(),
        2..=119 => format!("{seconds} seconds"),
        120..=7199 => format!("{} minutes", seconds.div_ceil(60)),
        _ => format!("{} hours", seconds.div_ceil(3600)),
    }
}

impl std::fmt::Display for SupportSendFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotConfigured => write!(formatter, "This build of Sesame has no address for Sesame support, so it sent nothing. You can still save the report to a file."),
            Self::ConnectionChanged => write!(formatter, "This desktop's account connection changed after the report was prepared, so Sesame sent nothing. Close this report and open it again."),
            Self::ConnectionUnreadable => write!(formatter, "Sesame could not read this desktop's account connection, so it sent nothing. You can still save the report to a file."),
            Self::Refused => write!(formatter, "Sesame support refused this report, so it was not stored. You can still save it to a file."),
            Self::Suspended => write!(formatter, "Your Sesame account is suspended, so Sesame support did not take this report. You can still save it to a file."),
            Self::RefusedUntiedLimit { events } => write!(formatter, "Sesame support refused this report. It has {events} events, and support takes at most {MAX_UNTIED_REPORT_EVENTS} from a desktop it can't match to an account. You can still save it to a file."),
            Self::RateLimited { retry_after_secs: Some(seconds) } => write!(formatter, "Sesame support has had too many reports from this connection or this account. Wait {}, then try again.", wait_words(*seconds)),
            Self::RateLimited { retry_after_secs: None } => write!(formatter, "Sesame support has had too many reports from this connection or this account. Wait a while, then try again."),
            Self::ServerProblem => write!(formatter, "Sesame support has a problem right now and did not store this report. Try again later, or save it to a file."),
            Self::Unreachable => write!(formatter, "Sesame could not reach Sesame support. Check this computer's internet connection, then try again."),
            Self::NoAnswer => write!(formatter, "Sesame sent the report, but no answer came back from Sesame support, so the report may have been stored. Sending it again may store a second copy."),
            Self::CertificateUntrusted => write!(formatter, "Sesame could not verify the certificate of Sesame support, so it sent nothing. Check the date and time on this computer. A network that inspects secure connections can also cause this."),
            Self::Unrecognized => write!(formatter, "Sesame support gave an answer this version of Sesame does not understand, so Sesame cannot say whether the report was stored."),
            Self::StoredWithoutReceipt => write!(formatter, "Sesame support stored this report, but Sesame could not read its answer, so it has no report code to show. Sending the report again would store a second copy."),
        }
    }
}

impl From<SupportSendFailure> for String {
    fn from(failure: SupportSendFailure) -> Self {
        failure.to_string()
    }
}

pub fn linkage_of(connection: Option<&ServiceConnectionFile>) -> ReportLinkage {
    match connection {
        None => ReportLinkage::Anonymous,
        Some(connection) if connection.custom_server.is_some() => ReportLinkage::OwnServer,
        Some(_) => ReportLinkage::Account,
    }
}

pub fn link_fingerprint(connection: Option<&ServiceConnectionFile>) -> String {
    use sha2::{Digest, Sha256};
    let Some(connection) = connection else {
        return String::new();
    };
    let mut hasher = Sha256::new();
    hasher.update(b"sesame-report-link-v1\n");
    hasher.update(connection.api_base_url.as_bytes());
    hasher.update(b"\n");
    hasher.update(connection.device_id.as_bytes());
    hasher
        .finalize()
        .iter()
        .take(8)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub fn read_link(
    path: &std::path::Path,
    official_base_url: Option<&str>,
) -> (ReportLinkage, Option<ServiceConnectionFile>) {
    match std::fs::symlink_metadata(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return (ReportLinkage::Anonymous, None)
        }
        Err(_) => return (ReportLinkage::Unknown, None),
        Ok(_) => {}
    }
    match read_service_connection_at(path, official_base_url) {
        Ok(connection) => (linkage_of(Some(&connection)), Some(connection)),
        Err(_) => (ReportLinkage::Unknown, None),
    }
}

pub fn explain_refusal(
    failure: SupportSendFailure,
    linkage: ReportLinkage,
    events: usize,
) -> SupportSendFailure {
    match failure {
        SupportSendFailure::Refused
            if linkage == ReportLinkage::Account && events > MAX_UNTIED_REPORT_EVENTS =>
        {
            SupportSendFailure::RefusedUntiedLimit { events }
        }
        other => other,
    }
}

pub struct Destination {
    base_url: String,
    token: Option<Zeroizing<String>>,
}

impl Destination {
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    pub fn carries_token(&self) -> bool {
        self.token.is_some()
    }
}

pub fn destination_for(
    official_base_url: Option<&str>,
    held: ReportLinkage,
    current: ReportLinkage,
    connection: Option<&ServiceConnectionFile>,
    read_token: impl FnOnce(&ServiceConnectionFile) -> VaultResult<String>,
) -> Result<Destination, SupportSendFailure> {
    let base_url = official_base_url.ok_or(SupportSendFailure::NotConfigured)?;
    if current != held || (current != ReportLinkage::Unknown && linkage_of(connection) != held) {
        return Err(SupportSendFailure::ConnectionChanged);
    }
    let token = match (held, connection) {
        (ReportLinkage::Account, Some(connection)) => {
            if connection.api_base_url != base_url {
                return Err(SupportSendFailure::ConnectionChanged);
            }
            let token = Zeroizing::new(
                read_token(connection).map_err(|_| SupportSendFailure::ConnectionUnreadable)?,
            );
            if token.is_empty() {
                return Err(SupportSendFailure::ConnectionUnreadable);
            }
            Some(token)
        }
        _ => None,
    };
    Ok(Destination {
        base_url: base_url.to_string(),
        token,
    })
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SentReport {
    pub report_code: String,
    pub expires_at: Option<i64>,
    pub kept_days: Option<u32>,
    pub tied: Option<String>,
    pub support_url: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReceiptBody {
    report_code: String,
    expires_at: String,
    #[serde(default)]
    tied: Option<serde_json::Value>,
}

pub fn report_code_shape(code: &str) -> bool {
    let bytes = code.as_bytes();
    bytes.len() == 14
        && code.starts_with("SD-")
        && bytes[8] == b'-'
        && bytes[3..8]
            .iter()
            .chain(&bytes[9..])
            .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit())
}

pub fn parse_receipt(body: &[u8], now: i64) -> Result<SentReport, SupportSendFailure> {
    let receipt: ReceiptBody =
        serde_json::from_slice(body).map_err(|_| SupportSendFailure::Unrecognized)?;
    if !report_code_shape(&receipt.report_code) {
        return Err(SupportSendFailure::Unrecognized);
    }
    let expires_at = time::OffsetDateTime::parse(
        &receipt.expires_at,
        &time::format_description::well_known::Rfc3339,
    )
    .map_err(|_| SupportSendFailure::Unrecognized)?
    .unix_timestamp();
    let remaining = expires_at.saturating_sub(now);
    let kept_days =
        (remaining / SECONDS_PER_DAY + i64::from(remaining % SECONDS_PER_DAY != 0)).max(1);
    let believable = remaining > 0 && remaining <= MAX_KEPT_DAYS * SECONDS_PER_DAY;
    Ok(SentReport {
        report_code: receipt.report_code,
        expires_at: believable.then_some(expires_at),
        kept_days: believable.then(|| u32::try_from(kept_days).ok()).flatten(),
        tied: receipt
            .tied
            .as_ref()
            .and_then(serde_json::Value::as_str)
            .filter(|value| matches!(*value, "account" | "none"))
            .map(str::to_string),
        support_url: None,
    })
}

fn retry_after(response: &reqwest::Response) -> Option<u64> {
    response
        .headers()
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().parse::<u64>().ok())
        .filter(|seconds| (1..=MAX_RETRY_AFTER_SECS).contains(seconds))
}

pub async fn post_report(
    destination: &Destination,
    body: &[u8],
    now: i64,
) -> Result<SentReport, SupportSendFailure> {
    post_report_within(
        destination,
        body,
        now,
        REPORT_CONNECT_TIMEOUT,
        REPORT_TOTAL_TIMEOUT,
    )
    .await
}

pub async fn post_report_within(
    destination: &Destination,
    body: &[u8],
    now: i64,
    connect: std::time::Duration,
    total: std::time::Duration,
) -> Result<SentReport, SupportSendFailure> {
    let client = client_with_timeouts(&destination.base_url, Some(connect), total)
        .map_err(|_| SupportSendFailure::NotConfigured)?;
    let mut request = client
        .post(format!("{}{DIAGNOSTICS_PATH}", destination.base_url))
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .body(body.to_vec());
    if let Some(token) = &destination.token {
        let value = Zeroizing::new(format!("Sesame {}", token.as_str()));
        request = request.header(reqwest::header::AUTHORIZATION, value.as_str());
    }
    let response = request
        .send()
        .await
        .map_err(|error| match transport_failure(&error) {
            SyncError::CertificateUntrusted => SupportSendFailure::CertificateUntrusted,
            _ if error.is_connect() => SupportSendFailure::Unreachable,
            _ => SupportSendFailure::NoAnswer,
        })?;
    match response.status().as_u16() {
        201 => {}
        400 | 413 | 415 => return Err(SupportSendFailure::Refused),
        423 => return Err(SupportSendFailure::Suspended),
        429 => {
            return Err(SupportSendFailure::RateLimited {
                retry_after_secs: retry_after(&response),
            })
        }
        500..=599 => return Err(SupportSendFailure::ServerProblem),
        _ => return Err(SupportSendFailure::Unrecognized),
    }
    let body = read_limited(response, MAX_RESPONSE_BYTES)
        .await
        .ok_or(SupportSendFailure::StoredWithoutReceipt)?;
    parse_receipt(&body, now).map_err(|_| SupportSendFailure::StoredWithoutReceipt)
}

pub struct ReportSources {
    pub log: PathBuf,
    pub local_data: Option<PathBuf>,
    pub connection: PathBuf,
    pub official_base_url: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticsReportView {
    pub report_id: String,
    pub link_id: String,
    pub text: String,
    pub event_count: usize,
    pub dropped_lines: u64,
    pub linkage: ReportLinkage,
    pub can_send: bool,
}

pub fn sync_state_name_at(local_data: &Path) -> Option<String> {
    let store = crate::application::sync::SyncStore::new(local_data.to_path_buf());
    let state = store.load_state().ok()?;
    Some(
        crate::application::sync::local_status_for(state.as_ref(), store.identity_present(), false)
            .state,
    )
}

fn unix_now() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}

pub fn prepare(
    version: &str,
    sources: &ReportSources,
    held: &DiagnosticReportState,
) -> VaultResult<DiagnosticsReportView> {
    let sync_state = sources.local_data.as_deref().and_then(sync_state_name_at);
    let (linkage, connection) =
        read_link(&sources.connection, sources.official_base_url.as_deref());
    let link_id = link_fingerprint(connection.as_ref());
    let built = build_report_from(
        &sources.log,
        &ReportContext {
            app_version: version,
            platform: std::env::consts::OS,
            sync_state: sync_state.as_deref(),
            now: crate::diagnostics::log::unix_now(),
            max_events: linkage.max_events(),
        },
    )?;
    let report_id = held.hold(
        built.text.clone(),
        linkage,
        built.event_count,
        link_id.clone(),
    )?;
    Ok(DiagnosticsReportView {
        report_id,
        link_id,
        text: built.text,
        event_count: built.event_count,
        dropped_lines: built.dropped_lines,
        linkage,
        can_send: sources.official_base_url.is_some(),
    })
}

pub async fn send(
    site_origin: Option<&str>,
    sources: &ReportSources,
    held: &DiagnosticReportState,
    report_id: &str,
    read_token: impl FnOnce(&ServiceConnectionFile) -> VaultResult<String>,
) -> VaultResult<SentReport> {
    let report = held.held_for(report_id)?;
    let (current, connection) =
        read_link(&sources.connection, sources.official_base_url.as_deref());
    if link_fingerprint(connection.as_ref()) != report.link_id {
        return Err(SupportSendFailure::ConnectionChanged.into());
    }
    let destination = destination_for(
        sources.official_base_url.as_deref(),
        report.linkage,
        current,
        connection.as_ref(),
        read_token,
    )?;
    let mut sent = post_report(&destination, report.text.as_bytes(), unix_now())
        .await
        .map_err(|failure| explain_refusal(failure, report.linkage, report.event_count))?;
    sent.support_url = support_link_for(&sent.report_code, site_origin);
    Ok(sent)
}

#[cfg(test)]
#[path = "support_report_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "support_report_flow_tests.rs"]
mod flow_tests;
