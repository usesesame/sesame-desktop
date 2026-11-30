use std::{
    fs,
    io::{Read, Seek, SeekFrom},
    path::Path,
    sync::Mutex,
};

use serde::{Deserialize, Serialize};

use super::{
    allowed_browser_host_code, allowed_code, allowed_operation, allowed_terminal_code,
    ensure_not_link, severity, DiagnosticResult,
};

pub const REPORT_FORMAT: &str = "sesame-diagnostics-v1";
pub const MAX_REPORT_BYTES: usize = 256 * 1024;
pub const MAX_REPORT_EVENTS: usize = 2000;
pub const MAX_UNTIED_REPORT_EVENTS: usize = 500;
const MAX_REPORTED_DROPS: u64 = 100_000;
const EARLIEST_REPORT_TIMESTAMP: u64 = 1_767_225_600;
pub const REPORT_WINDOW_SECS: u64 = 30 * 24 * 60 * 60;
pub const REPORT_FUTURE_MARGIN_SECS: u64 = 5 * 60;
pub const MAX_CRASH_SITES: usize = 16;
const MAX_LOG_READ_BYTES: u64 = 4 * 1024 * 1024;
const MAX_NAME_BYTES: usize = 48;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReportContext<'a> {
    pub app_version: &'a str,
    pub platform: &'a str,
    pub sync_state: Option<&'a str>,
    pub now: u64,
    pub max_events: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuiltReport {
    pub text: String,
    pub event_count: usize,
    pub dropped_lines: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct LoggedEvent {
    timestamp: u64,
    version: String,
    platform: String,
    session: String,
    operation: String,
    code: String,
    level: String,
    #[serde(default)]
    crash_site: Option<u64>,
}

struct CheckedEvent {
    timestamp: u64,
    session: String,
    operation: String,
    code: String,
    crash_site: Option<u64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ReportEvent<'a> {
    timestamp: u64,
    session: &'a str,
    operation: &'a str,
    code: &'a str,
    level: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    crash_site: Option<u64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ReportDocument<'a> {
    format: &'static str,
    app_version: &'a str,
    platform: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    sync_state: Option<&'a str>,
    dropped_lines: u64,
    events: Vec<ReportEvent<'a>>,
}

pub fn reportable(operation: &str, code: &str) -> bool {
    match operation {
        "browser_host" => allowed_browser_host_code(code) || allowed_code(code),
        "terminal" => allowed_terminal_code(code),
        _ => allowed_operation(operation) && allowed_code(code),
    }
}

pub fn server_accepts_name(value: &str) -> bool {
    let bytes = value.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= MAX_NAME_BYTES
        && matches!(bytes[0], b'a'..=b'z' | b'0'..=b'9')
        && bytes
            .iter()
            .all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'.' | b':' | b'-'))
        && !looks_secret(value)
}

pub fn server_accepts_session(value: &str) -> bool {
    (8..=32).contains(&value.len())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
        && !looks_secret(value)
}

pub fn server_accepts_sync_state(value: &str) -> bool {
    (1..=32).contains(&value.len())
        && value.bytes().all(|byte| matches!(byte, b'a'..=b'z' | b'_'))
        && !looks_secret(value)
}

pub fn server_accepts_version(value: &str) -> bool {
    let parts: Vec<&str> = value.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|part| (1..=3).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_digit()))
}

pub fn server_accepts_platform(value: &str) -> bool {
    matches!(value, "linux" | "windows" | "macos")
}

const SECRET_WORDS: &[&str] = &[
    "pin",
    "password",
    "passwd",
    "pwd",
    "passphrase",
    "totp",
    "otp",
    "seed",
    "secret",
    "token",
    "apikey",
    "api key",
    "api_key",
    "api-key",
    "backupcode",
    "backup code",
    "backup_code",
    "backup-code",
    "recoverycode",
    "recovery code",
    "recovery_code",
    "recovery-code",
    "privatekey",
    "private key",
    "private_key",
    "private-key",
];

pub fn looks_secret(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    secret_assignment(&lower)
        || lower.contains("otpauth:")
        || lower.contains("-----begin")
        || value.contains("SESAME-")
        || pin_number(&lower)
        || longest_run(value, |b| b.is_ascii_hexdigit()) >= 32
        || base32_run(value)
        || longest_run(value, |b| {
            b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'_' | b'-')
        }) >= 31
        || recovery_kit_shape(value)
}

fn secret_assignment(lower: &str) -> bool {
    SECRET_WORDS.iter().any(|word| {
        lower.match_indices(word).any(|(index, _)| {
            let rest = lower[index + word.len()..].trim_start();
            rest.starts_with(':') || rest.starts_with('=') || rest.starts_with('\u{ff1a}')
        })
    })
}

fn pin_number(lower: &str) -> bool {
    lower.match_indices("pin").any(|(index, _)| {
        let rest = lower[index + 3..].trim_start_matches([' ', '\t', ':', '=']);
        rest.bytes().take_while(u8::is_ascii_digit).count() >= 4
    })
}

fn longest_run(value: &str, member: impl Fn(u8) -> bool) -> usize {
    let mut longest = 0;
    let mut current = 0;
    for byte in value.bytes() {
        if member(byte) {
            current += 1;
            longest = longest.max(current);
        } else {
            current = 0;
        }
    }
    longest
}

fn base32_run(value: &str) -> bool {
    value
        .split(|c: char| !matches!(c, 'A'..='Z' | '2'..='7'))
        .any(|run| run.len() >= 16 && run.bytes().any(|b| matches!(b, b'2'..=b'7')))
}

fn recovery_kit_shape(value: &str) -> bool {
    let bytes = value.as_bytes();
    (0..bytes.len()).any(|start| {
        let mut position = start;
        for group in 0..5 {
            if group > 0 {
                if bytes.get(position) != Some(&b'-') {
                    return false;
                }
                position += 1;
                while bytes.get(position).is_some_and(u8::is_ascii_whitespace) {
                    position += 1;
                }
            }
            let end = position + 5;
            if end > bytes.len() || !bytes[position..end].iter().all(u8::is_ascii_alphanumeric) {
                return false;
            }
            position = end;
        }
        true
    })
}

fn check_line(line: &[u8], context: &ReportContext<'_>) -> Option<CheckedEvent> {
    let event: LoggedEvent = serde_json::from_slice(line).ok()?;
    let latest = context.now.saturating_add(REPORT_FUTURE_MARGIN_SECS);
    let oldest = context
        .now
        .saturating_sub(REPORT_WINDOW_SECS)
        .max(EARLIEST_REPORT_TIMESTAMP);
    let crash_site_fits = match event.crash_site {
        Some(_) => event.operation == "runtime" && event.code == "panic",
        None => true,
    };
    let keep = (oldest..=latest).contains(&event.timestamp)
        && server_accepts_version(&event.version)
        && server_accepts_platform(&event.platform)
        && server_accepts_session(&event.session)
        && reportable(&event.operation, &event.code)
        && server_accepts_name(&event.operation)
        && server_accepts_name(&event.code)
        && event.level == severity(&event.code)
        && crash_site_fits;
    keep.then_some(CheckedEvent {
        timestamp: event.timestamp - event.timestamp % 60,
        session: event.session,
        operation: event.operation,
        code: event.code,
        crash_site: event.crash_site,
    })
}

fn session_label(index: usize) -> String {
    format!("session-{:04}", index + 1)
}

fn render(events: &[CheckedEvent], dropped: u64, context: &ReportContext<'_>) -> String {
    let mut labels: Vec<(&str, String)> = Vec::new();
    for event in events {
        if !labels.iter().any(|(session, _)| *session == event.session) {
            labels.push((event.session.as_str(), session_label(labels.len())));
        }
    }
    let mut sites: Vec<u64> = Vec::new();
    for site in events.iter().filter_map(|event| event.crash_site) {
        if !sites.contains(&site) {
            sites.push(site);
        }
    }
    let site_label = |site: Option<u64>| {
        site.and_then(|site| sites.iter().position(|known| *known == site))
            .map(|index| index as u64 + 1)
    };
    let label_of = |session: &str| {
        labels
            .iter()
            .find(|(known, _)| *known == session)
            .map(|(_, label)| label.as_str())
            .unwrap_or("session-0000")
    };
    let document = ReportDocument {
        format: REPORT_FORMAT,
        app_version: context.app_version,
        platform: context.platform,
        sync_state: context.sync_state,
        dropped_lines: dropped.min(MAX_REPORTED_DROPS),
        events: events
            .iter()
            .map(|event| ReportEvent {
                timestamp: event.timestamp,
                session: label_of(&event.session),
                operation: &event.operation,
                code: &event.code,
                level: severity(&event.code),
                crash_site: site_label(event.crash_site),
            })
            .collect(),
    };
    let mut text = serde_json::to_string_pretty(&document).unwrap_or_default();
    text.push('\n');
    text
}

#[cfg(test)]
pub fn build_report(log: &[u8], context: &ReportContext<'_>) -> BuiltReport {
    build_report_with(log, context, 0)
}

fn build_report_with(log: &[u8], context: &ReportContext<'_>, skipped: u64) -> BuiltReport {
    let sync_state = context
        .sync_state
        .filter(|value| server_accepts_sync_state(value));
    let context = ReportContext {
        app_version: if server_accepts_version(context.app_version) {
            context.app_version
        } else {
            "0.0.0"
        },
        platform: if server_accepts_platform(context.platform) {
            context.platform
        } else {
            "linux"
        },
        sync_state,
        now: context.now,
        max_events: context.max_events.min(MAX_REPORT_EVENTS),
    };
    let mut dropped: u64 = skipped;
    let mut events: Vec<CheckedEvent> = Vec::new();
    for line in log.split(|byte| *byte == b'\n') {
        if line.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        match check_line(line, &context) {
            Some(event) => events.push(event),
            None => dropped += 1,
        }
    }
    events.sort_by_key(|event| event.timestamp);
    events.reverse();
    let mut sites: Vec<u64> = Vec::new();
    events.retain(|event| match event.crash_site {
        None => true,
        Some(site) if sites.contains(&site) => true,
        Some(site) if sites.len() < MAX_CRASH_SITES => {
            sites.push(site);
            true
        }
        Some(_) => {
            dropped += 1;
            false
        }
    });
    events.reverse();
    if events.len() > context.max_events {
        let excess = events.len() - context.max_events;
        events.drain(..excess);
        dropped += excess as u64;
    }
    let mut text = render(&events, dropped, &context);
    while text.len() > MAX_REPORT_BYTES && !events.is_empty() {
        let per_event = (text.len() / events.len()).max(1);
        let remove = ((text.len() - MAX_REPORT_BYTES) / per_event + 1).min(events.len());
        events.drain(..remove);
        dropped += remove as u64;
        text = render(&events, dropped, &context);
    }
    BuiltReport {
        text,
        event_count: events.len(),
        dropped_lines: dropped.min(MAX_REPORTED_DROPS),
    }
}

pub fn read_log_tail(path: &Path) -> DiagnosticResult<(Vec<u8>, u64)> {
    ensure_not_link(path)?;
    let mut file = match fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok((Vec::new(), 0));
        }
        Err(_) => return Err("Sesame could not read its local diagnostic log.".into()),
    };
    let length = file.metadata().map(|metadata| metadata.len()).unwrap_or(0);
    let mut skipped = 0;
    if length > MAX_LOG_READ_BYTES {
        file.seek(SeekFrom::Start(length - MAX_LOG_READ_BYTES))
            .map_err(|_| "Sesame could not read its local diagnostic log.".to_string())?;
        skipped = 1;
    }
    let mut bytes = Vec::new();
    file.take(MAX_LOG_READ_BYTES)
        .read_to_end(&mut bytes)
        .map_err(|_| "Sesame could not read its local diagnostic log.".to_string())?;
    if skipped > 0 {
        let start = bytes
            .iter()
            .position(|byte| *byte == b'\n')
            .map_or(bytes.len(), |index| index + 1);
        bytes.drain(..start);
    }
    Ok((bytes, skipped))
}

pub fn build_report_from(
    path: &Path,
    context: &ReportContext<'_>,
) -> DiagnosticResult<BuiltReport> {
    let (bytes, skipped) = read_log_tail(path)?;
    Ok(build_report_with(&bytes, context, skipped))
}

pub fn write_report(destination: &Path, text: &str) -> DiagnosticResult<()> {
    if destination.extension().and_then(|value| value.to_str()) != Some("json") {
        return Err("Save the diagnostics report with a .json extension.".into());
    }
    fs::write(destination, text.as_bytes())
        .map_err(|_| "Sesame could not save the diagnostics report.".to_string())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, ts_rs::TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub enum ReportLinkage {
    Account,
    Anonymous,
    OwnServer,
    Unknown,
}

impl ReportLinkage {
    pub fn max_events(self) -> usize {
        match self {
            Self::Account => MAX_REPORT_EVENTS,
            Self::Anonymous | Self::OwnServer | Self::Unknown => MAX_UNTIED_REPORT_EVENTS,
        }
    }
}

pub const REPORT_CHANGED: &str =
    "This report changed after it was shown, so Sesame did not use it. Close this report and open it again.";
const NOTHING_HELD: &str = "Open the diagnostics report again before you send or save it.";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeldReport {
    pub id: String,
    pub text: String,
    pub linkage: ReportLinkage,
    pub event_count: usize,
    pub link_id: String,
}

#[derive(Default)]
pub struct DiagnosticReportState {
    held: Mutex<Option<HeldReport>>,
}

impl DiagnosticReportState {
    pub fn hold(
        &self,
        text: String,
        linkage: ReportLinkage,
        event_count: usize,
        link_id: String,
    ) -> DiagnosticResult<String> {
        let mut held = self
            .held
            .lock()
            .map_err(|_| "Sesame could not hold the diagnostics report.".to_string())?;
        let id = super::random_id();
        *held = Some(HeldReport {
            id: id.clone(),
            text,
            linkage,
            event_count,
            link_id,
        });
        Ok(id)
    }

    pub fn held_for(&self, id: &str) -> DiagnosticResult<HeldReport> {
        let held = self
            .held
            .lock()
            .map_err(|_| "Sesame could not read the diagnostics report.".to_string())?;
        match held.as_ref() {
            None => Err(NOTHING_HELD.into()),
            Some(report) if report.id != id => Err(REPORT_CHANGED.into()),
            Some(report) => Ok(report.clone()),
        }
    }

    pub fn release_for(&self, id: &str) {
        if let Ok(mut held) = self.held.lock() {
            if held.as_ref().is_some_and(|report| report.id == id) {
                *held = None;
            }
        }
    }

    pub fn release(&self) {
        if let Ok(mut held) = self.held.lock() {
            *held = None;
        }
    }
}
