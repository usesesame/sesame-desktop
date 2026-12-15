use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use rand::{Rng, TryRng};
use std::collections::HashMap;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use zeroize::Zeroizing;

use crate::VaultResult;

/// Bounded read for every vault, backup, import, and auxiliary file; `NotFound` and `InvalidData` are distinguished.
pub fn read_file_with_limit(path: &Path, max_bytes: u64) -> std::io::Result<Vec<u8>> {
    let metadata = std::fs::metadata(path)?;
    if metadata.len() == 0 || metadata.len() > max_bytes {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "file size outside safe bounds",
        ));
    }
    std::fs::read(path)
}

pub fn read_failure_is_damage(path: &Path, error: &std::io::Error) -> bool {
    error.kind() == std::io::ErrorKind::InvalidData
        && std::fs::metadata(path).is_ok_and(|metadata| metadata.is_file())
}

pub fn require_file_with_limit(
    path: &Path,
    max_bytes: u64,
    error_message: &str,
) -> VaultResult<Vec<u8>> {
    read_file_with_limit(path, max_bytes).map_err(|error| match error.kind() {
        std::io::ErrorKind::NotFound => error_message.to_string(),
        std::io::ErrorKind::InvalidData => "That file has an unexpected size.".to_string(),
        std::io::ErrorKind::PermissionDenied => {
            "Sesame could not read that file because access was denied.".to_string()
        }
        _ => error_message.to_string(),
    })
}

pub fn nfc(value: &str) -> Zeroizing<String> {
    use unicode_normalization::UnicodeNormalization;
    let mut normalized = Zeroizing::new(String::with_capacity(value.len().saturating_mul(3)));
    normalized.extend(value.nfc());
    normalized
}

pub fn random_id() -> String {
    let mut bytes = [0_u8; 12];
    fill_random(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}

pub fn fill_random(bytes: &mut [u8]) {
    rand::rng().fill_bytes(bytes)
}

pub fn fill_secret(bytes: &mut [u8]) -> VaultResult<()> {
    rand::rngs::SysRng
        .try_fill_bytes(bytes)
        .map_err(|_| "Sesame could not read the system random source.".to_string())
}

pub fn unix_timestamp() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub fn non_empty(value: String) -> Option<String> {
    (!value.trim().is_empty()).then(|| value.trim().to_string())
}

pub fn normalise_header(value: &str) -> String {
    value
        .chars()
        .filter(|character| character.is_ascii_alphanumeric())
        .flat_map(|character| character.to_lowercase())
        .collect()
}

pub fn has_url_scheme(value: &str) -> bool {
    value.trim().split_once("://").is_some_and(|(prefix, _)| {
        prefix
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphabetic)
            && prefix
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.'))
    })
}

fn parse_address(value: &str) -> Option<url::Url> {
    let value = value.trim();
    if value.is_empty() || value.chars().any(char::is_control) {
        return None;
    }
    let parsed = if has_url_scheme(value) {
        url::Url::parse(value)
    } else {
        url::Url::parse(&format!("https://{value}"))
    }
    .ok()?;
    (matches!(parsed.scheme(), "http" | "https") && parsed.host().is_some()).then_some(parsed)
}

pub fn saved_web_url(value: &str) -> Option<url::Url> {
    parse_address(value).filter(|url| url.username().is_empty() && url.password().is_none())
}

pub fn normalise_url(value: &str) -> String {
    let value = value.trim();
    let Some(url) = saved_web_url(value) else {
        return value.into();
    };
    if url.path() == "/"
        && url.query().is_none()
        && url.fragment().is_none()
        && !value.ends_with('/')
    {
        return url[..url::Position::BeforePath].to_string();
    }
    url.into()
}

pub fn domain_from_url(value: &str) -> String {
    saved_web_url(value)
        .map(|url| url[url::Position::BeforeHost..url::Position::AfterPort].to_owned())
        .unwrap_or_else(|| "No website saved".into())
}

pub fn initials_for(value: &str) -> String {
    let initials: String = value
        .split_whitespace()
        .filter_map(|word| word.chars().next())
        .take(2)
        .collect();
    if initials.is_empty() {
        "?".into()
    } else {
        initials.to_uppercase()
    }
}

pub fn split_backup_codes(value: &str) -> Vec<String> {
    value
        .lines()
        .flat_map(|line| line.split(','))
        .map(str::trim)
        .filter(|code| !code.is_empty())
        .map(str::to_string)
        .collect()
}

pub fn generate_recovery_kit() -> VaultResult<String> {
    const ALPHABET: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let mut bytes = [0_u8; 25];
    fill_secret(&mut bytes)?;
    Ok(bytes
        .iter()
        .enumerate()
        .fold(String::with_capacity(29), |mut kit, (index, byte)| {
            if index > 0 && index % 5 == 0 {
                kit.push('-');
            }
            kit.push(ALPHABET[(byte & 31) as usize] as char);
            kit
        }))
}

pub fn record_value(
    record: &csv::StringRecord,
    headers: &HashMap<String, usize>,
    names: &[&str],
) -> String {
    names
        .iter()
        .find_map(|name| headers.get(*name).and_then(|index| record.get(*index)))
        .unwrap_or_default()
        .trim()
        .to_string()
}

// A password is stored exactly as it was exported. Trimming it would change
// the secret and lock the owner out of the account it belongs to.
pub fn record_secret(
    record: &csv::StringRecord,
    headers: &HashMap<String, usize>,
    names: &[&str],
) -> String {
    names
        .iter()
        .find_map(|name| headers.get(*name).and_then(|index| record.get(*index)))
        .unwrap_or_default()
        .to_string()
}

pub fn backup_file_name(path: &std::path::Path) -> VaultResult<String> {
    path.file_name()
        .and_then(|name| name.to_str())
        .map(str::to_string)
        .ok_or("Sesame could not read the backup file name.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_system_random_helper_fills_each_buffer() {
        let mut first = [0_u8; 32];
        let mut second = [0_u8; 32];
        fill_secret(&mut first).expect("first fill");
        fill_secret(&mut second).expect("second fill");
        assert_ne!(first, second);
        assert!(first.iter().any(|byte| *byte != 0));
        assert!(second.iter().any(|byte| *byte != 0));
    }

    #[test]
    fn a_recovery_kit_is_issued_in_groups_of_five() {
        let kit = generate_recovery_kit().expect("kit");
        assert_eq!(kit.len(), 29);
        assert!(kit
            .chars()
            .all(|character| character == '-' || character.is_ascii_alphanumeric()));
        assert_eq!(kit.matches('-').count(), 4);
    }
}

#[cfg(test)]
mod read_failure_tests {
    use super::*;

    #[test]
    fn only_a_regular_file_of_the_wrong_size_counts_as_damage() {
        let directory = std::env::temp_dir().join(format!("sesame-read-failure-{}", random_id()));
        std::fs::create_dir_all(&directory).expect("directory");
        let empty = directory.join("empty.sesame");
        std::fs::write(&empty, b"").expect("empty file");
        let size = std::io::Error::new(std::io::ErrorKind::InvalidData, "size");
        let denied = std::io::Error::new(std::io::ErrorKind::PermissionDenied, "denied");

        assert!(read_failure_is_damage(&empty, &size));
        assert!(!read_failure_is_damage(&empty, &denied));
        assert!(!read_failure_is_damage(&directory, &size));
        assert!(!read_failure_is_damage(
            &directory.join("missing.sesame"),
            &size
        ));

        let _ = std::fs::remove_dir_all(&directory);
    }
}
