use std::{
    collections::hash_map::DefaultHasher,
    fs,
    hash::{Hash, Hasher},
    io::Write,
    path::{Path, PathBuf},
    sync::OnceLock,
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use sesame_core::{
    create_private_dir, open_private_append, open_private_file, random_id, replace_file,
};

use super::{ensure_not_link, server_accepts_session, severity, DiagnosticResult};

pub const DIAGNOSTIC_FILE: &str = "sesame-diagnostics.jsonl";
pub const MAX_DIAGNOSTIC_BYTES: u64 = 1024 * 1024;
// Routine events expire; error events stay until exported or cleared.
pub const DIAGNOSTIC_RETENTION_SECS: u64 = 24 * 60 * 60;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DiagnosticEvent<'a> {
    timestamp: u64,
    version: &'a str,
    platform: &'a str,
    session: &'a str,
    operation: &'a str,
    code: &'a str,
    level: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    crash_site: Option<u64>,
}

/// Parsed loosely so current and older log lines classify the same way.
#[derive(Deserialize)]
pub struct StoredEvent {
    #[serde(default)]
    pub timestamp: u64,
    #[serde(default)]
    pub code: String,
    #[serde(default)]
    pub level: Option<String>,
}

impl StoredEvent {
    pub fn is_error(&self) -> bool {
        self.level
            .as_deref()
            .map(|level| level == "error")
            .unwrap_or_else(|| severity(&self.code) == "error")
    }
}

pub fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// Per-process correlation tag, never an identifier of machine, user, or vault.
pub fn session_id() -> &'static str {
    static SESSION_ID: OnceLock<String> = OnceLock::new();
    SESSION_ID.get_or_init(new_session_id)
}

pub fn new_session_id() -> String {
    loop {
        let candidate = random_id();
        if server_accepts_session(&candidate) {
            return candidate;
        }
    }
}

pub fn install_panic_hook_at(panic_path: PathBuf, version: &'static str) {
    std::panic::set_hook(Box::new(move |info| {
        let crash_site = info.location().map(|location| {
            let mut hasher = DefaultHasher::new();
            location.file().hash(&mut hasher);
            location.line().hash(&mut hasher);
            location.column().hash(&mut hasher);
            hasher.finish()
        });
        let _ = append_event_with_site(&panic_path, version, "runtime", "panic", crash_site);
    }));
}

pub fn prune_stale_at(path: &Path, now: u64) -> DiagnosticResult<()> {
    ensure_not_link(path)?;
    let content = match bounded_log(path) {
        Ok(content) => content,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(_) => return Err("Sesame could not read its local diagnostic log.".into()),
    };
    let cutoff = now.saturating_sub(DIAGNOSTIC_RETENTION_SECS);
    let mut kept = String::new();
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let keep = match serde_json::from_str::<StoredEvent>(trimmed) {
            Ok(event) => event.is_error() || event.timestamp >= cutoff,
            // Keep anything that cannot be parsed rather than lose a record.
            Err(_) => true,
        };
        if keep {
            kept.push_str(line);
            kept.push('\n');
        }
    }
    if kept.is_empty() {
        return match fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(_) => Err("Sesame could not clear the local diagnostic log.".into()),
        };
    }
    rewrite_log(path, &kept)
        .map_err(|_| "Sesame could not tidy its local diagnostic log.".to_string())
}

pub fn prepare_directory(directory: &Path) -> DiagnosticResult<()> {
    create_private_dir(directory)
        .map_err(|_| "Sesame could not create its local diagnostic folder.".to_string())
}

pub fn rewrite_log(path: &Path, content: &str) -> DiagnosticResult<()> {
    let directory = path
        .parent()
        .ok_or_else(|| "Sesame could not find its local diagnostic folder.".to_string())?;
    let temporary = directory.join(format!(".{DIAGNOSTIC_FILE}.{}.tmp", random_id()));
    let written = open_private_file(&temporary).and_then(|mut file| {
        file.write_all(content.as_bytes())
            .and_then(|_| file.sync_all())
            .map_err(|_| "Sesame could not write its local diagnostic log.".to_string())
    });
    let replaced = written.and_then(|_| replace_file(&temporary, path));
    if replaced.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    replaced
}

pub fn append_event(
    path: &Path,
    version: &str,
    operation: &str,
    code: &str,
) -> DiagnosticResult<()> {
    append_event_with_site(path, version, operation, code, None)
}

fn append_event_with_site(
    path: &Path,
    version: &str,
    operation: &str,
    code: &str,
    crash_site: Option<u64>,
) -> DiagnosticResult<()> {
    ensure_not_link(path)?;
    if fs::metadata(path)
        .map(|metadata| metadata.len())
        .unwrap_or(0)
        >= MAX_DIAGNOSTIC_BYTES
    {
        // Keep the most recent half rather than discarding all history at the cap.
        if let Ok(content) = bounded_log(path) {
            let lines: Vec<&str> = content
                .lines()
                .filter(|line| !line.trim().is_empty())
                .collect();
            let tail: String = lines[lines.len() / 2..]
                .iter()
                .map(|line| format!("{line}\n"))
                .collect();
            rewrite_log(path, &tail)
                .map_err(|_| "Sesame could not rotate its local diagnostic log.".to_string())?;
        }
    }
    let event = DiagnosticEvent {
        timestamp: unix_now(),
        version,
        platform: std::env::consts::OS,
        session: session_id(),
        operation,
        code,
        level: severity(code),
        crash_site,
    };
    let line = serde_json::to_string(&event)
        .map_err(|_| "Sesame could not prepare a diagnostic event.".to_string())?;
    let mut file = open_private_append(path)
        .map_err(|_| "Sesame could not write its local diagnostic log.".to_string())?;
    writeln!(file, "{line}")
        .map_err(|_| "Sesame could not write its local diagnostic log.".to_string())
}

pub fn bounded_log(path: &Path) -> std::io::Result<String> {
    let bytes = sesame_core::read_file_with_limit(path, MAX_DIAGNOSTIC_BYTES * 2)?;
    String::from_utf8(bytes).map_err(std::io::Error::other)
}

#[cfg(test)]
#[path = "log_tests.rs"]
mod tests;
