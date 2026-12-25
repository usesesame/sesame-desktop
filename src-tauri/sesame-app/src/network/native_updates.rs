use crate::{
    application::updater::{self, ReceiptArtifact},
    vault::VaultResult,
};
use reqwest::{redirect, ClientBuilder};
use serde_json::Value;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

mod freshness {
    include!("freshness.rs");
}
include!("update_transport.rs");

const LIMIT: u64 = 512 * 1024 * 1024;
const INVALID: &str = "Sesame could not verify the native update.";
const UNAVAILABLE: &str = "This build has no native update channel.";

fn endpoint(value: Option<&str>) -> VaultResult<url::Url> {
    manifest_endpoint(value.ok_or(UNAVAILABLE)?, false)
}

pub fn configured() -> bool {
    endpoint(option_env!("SESAME_NATIVE_UPDATE_FRESHNESS_URL")).is_ok()
        && configured_value("freshness-key").is_some()
        && configured_value("freshness-key-id").is_some()
        && (!cfg!(windows)
            || (endpoint(option_env!("SESAME_NATIVE_UPDATE_MANIFEST_URL")).is_ok()
                && updater::updater_trust().is_ok()))
}

async fn get(url: url::Url, timeout: Duration) -> VaultResult<reqwest::Response> {
    super::ensure_crypto_provider();
    let client = bounded_client(reqwest::Client::builder(), TRANSFER_LIMITS)
        .https_only(true)
        .timeout(timeout)
        .build()
        .map_err(|_| freshness::UNREACHABLE)?;
    client
        .get(url)
        .send()
        .await
        .ok()
        .filter(|response| response.status().is_success())
        .ok_or_else(|| freshness::UNREACHABLE.into())
}

async fn metadata(url: url::Url) -> VaultResult<Value> {
    let response = get(url, TRANSFER_LIMITS.manifest_total).await?;
    let body = super::account_service::read_limited(response, 64 * 1024)
        .await
        .ok_or(INVALID)?;
    serde_json::from_slice(&body).map_err(|_| INVALID.into())
}

pub async fn latest(profile: &Path, installed: &str) -> VaultResult<Option<String>> {
    use freshness::*;
    if !configured() {
        return Err(UNAVAILABLE.into());
    }
    let url = endpoint(option_env!("SESAME_NATIVE_UPDATE_FRESHNESS_URL"))?;
    let fetched = metadata(url).await?;
    let statement = verify_statement(
        &fetched,
        configured_value("freshness-key").ok_or(UNAVAILABLE)?,
        configured_value("freshness-key-id").ok_or(UNAVAILABLE)?,
    )
    .map_err(|_| REFUSED)?;
    let candidate = statement.latest_version.clone();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| WRONG_CLOCK)?
        .as_secs();
    let stored = read_knowledge(profile);
    let (known, outcome) = learn(stored.clone(), Some(Ok(statement)), now);
    let state = standing(known.as_ref(), installed, None, now);
    if let Some(problem) = problem_for(outcome, &state, now) {
        return Err(problem.into());
    }
    if outcome != Outcome::Decisive {
        return Err(REFUSED.into());
    }
    install_gate(known.as_ref(), outcome, &candidate, now)?;
    if known != stored {
        record_knowledge(profile, known.as_ref().ok_or(REFUSED)?)?;
    }
    match state {
        Standing::Current { .. } => Ok(None),
        Standing::Newer { version } if version == candidate => Ok(Some(version)),
        _ => Err(REFUSED.into()),
    }
}

pub fn confirmed(profile: &Path) -> Option<u64> {
    freshness::read_knowledge(profile).map(|known| known.issued_at)
}

const MOST_NOTES: usize = 280;

fn short_notes(manifest: &Value) -> String {
    let notes = manifest.get("notes").and_then(Value::as_str).unwrap_or("");
    let plain: String = notes
        .chars()
        .map(|c| match c {
            '\u{61c}'
            | '\u{200b}'..='\u{200f}'
            | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}'
            | '\u{feff}' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let mut short = String::new();
    for word in plain.split_whitespace() {
        if short.chars().count() + word.chars().count() >= MOST_NOTES {
            short.push('…');
            break;
        }
        if !short.is_empty() {
            short.push(' ');
        }
        short.push_str(word);
    }
    short
}

pub struct NativeOffer {
    pub notes: String,
    pub artifact: ReceiptArtifact,
    pub signature: String,
    url: String,
    pub version: String,
}

pub async fn offer(version: &str, installer: &str) -> VaultResult<NativeOffer> {
    let trust = updater::updater_trust()?;
    let manifest = metadata(endpoint(option_env!("SESAME_NATIVE_UPDATE_MANIFEST_URL"))?).await?;
    verified_offer(version, installer, &manifest, &trust)
}

fn verified_offer(
    version: &str,
    installer: &str,
    manifest: &Value,
    trust: &updater::UpdaterTrust,
) -> VaultResult<NativeOffer> {
    let arch = std::env::consts::ARCH;
    let target = format!("windows-{arch}-nsis");
    let entry = manifest
        .get("platforms")
        .and_then(|v| v.get(&target))
        .ok_or(INVALID)?;
    let signature = entry
        .get("signature")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or(INVALID)?;
    let url = format!(
        "https://github.com/usesesame/sesame-desktop/releases/download/v{version}/{installer}"
    );
    if manifest.get("version").and_then(Value::as_str) != Some(version)
        || manifest.get("url").and_then(Value::as_str) != Some(url.as_str())
        || entry.get("url").and_then(Value::as_str) != Some(url.as_str())
    {
        return Err(INVALID.into());
    }
    let artifact = updater::verify_update_manifest(trust, manifest, version, signature)?;
    if artifact.bytes == 0 || artifact.bytes > LIMIT {
        return Err(INVALID.into());
    }
    Ok(NativeOffer {
        notes: short_notes(manifest),
        artifact,
        signature: signature.into(),
        url,
        version: version.into(),
    })
}

impl NativeOffer {
    pub fn url(&self) -> &str {
        &self.url
    }
    pub async fn download(
        &self,
        live: &dyn Fn() -> bool,
        received: &dyn Fn(u64),
    ) -> VaultResult<Vec<u8>> {
        let expected = usize::try_from(self.artifact.bytes).map_err(|_| INVALID)?;
        if !live() || self.artifact.bytes > LIMIT || expected == 0 {
            return Err(INVALID.into());
        }
        let mut response = get(endpoint(Some(&self.url))?, TRANSFER_LIMITS.download_total).await?;
        if response
            .content_length()
            .is_some_and(|len| len != self.artifact.bytes)
        {
            return Err(INVALID.into());
        }
        let mut result = Vec::new();
        result.try_reserve_exact(expected).map_err(|_| INVALID)?;
        while let Some(chunk) = response.chunk().await.map_err(|_| INVALID)? {
            if !live() || chunk.len() > expected - result.len() {
                return Err(INVALID.into());
            }
            result.extend_from_slice(&chunk);
            received(result.len() as u64);
        }
        if result.len() != expected || !live() {
            return Err(INVALID.into());
        }
        Ok(result)
    }
}

#[cfg(test)]
#[test]
fn native_offers_require_the_named_installer_and_a_matching_signed_receipt() {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
    use ed25519_dalek::{Signer, SigningKey};
    use serde_json::json;
    let key = SigningKey::from_bytes(&[7; 32]);
    let public = URL_SAFE_NO_PAD.encode(key.verifying_key().to_bytes());
    static PUBLIC: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    let trust = updater::UpdaterTrust::fictional_windows(PUBLIC.get_or_init(|| public));
    let arch = std::env::consts::ARCH;
    let target = format!("windows-{arch}-nsis");
    let signed = |filename: &str| {
        let url = format!(
            "https://github.com/usesesame/sesame-desktop/releases/download/v1.2.3/{filename}"
        );
        let local = format!("windows/1.2.3/{filename}");
        let signature = "s".repeat(64);
        let claims = [
            "sesame-release-set-candidate-v1",
            "1.2.3",
            "beta",
            "windows",
            arch,
            "Windows 10,Windows 11",
            "https://example.invalid/releases/1.2.3",
            &"b".repeat(64),
            "updater",
            "nsis",
            arch,
            &url,
            &local,
            &"a".repeat(64),
            "42",
            &signature,
            "fictional-updater-key",
        ]
        .join("\n");
        json!({"url":url,"version":"1.2.3","platforms":{(target.as_str()):{"url":url,"signature":signature}},
            "candidateReceipt":{"payload":claims,"signingKeyId":"fictional-candidate-key",
            "signature":URL_SAFE_NO_PAD.encode(key.sign(claims.as_bytes()).to_bytes())}})
    };
    let name = format!("Sesame-Native-{arch}-setup.exe");
    let mut native = signed(&name);
    let offer = verified_offer("1.2.3", &name, &native, &trust).unwrap();
    assert_eq!(offer.artifact.bytes, 42);
    assert_eq!(offer.url(), native["url"]);
    assert!(verified_offer("1.2.4", &name, &native, &trust).is_err());
    assert_eq!(offer.notes, "");
    native["notes"] = "Faster\r\n\u{202e}search.\u{7} <b>Bold</b>".into();
    let noted = verified_offer("1.2.3", &name, &native, &trust).unwrap();
    assert_eq!(noted.notes, "Faster search. <b>Bold</b>");
    native["notes"] = "word ".repeat(400).into();
    let long = verified_offer("1.2.3", &name, &native, &trust).unwrap();
    assert!(long.notes.chars().count() <= MOST_NOTES && long.notes.ends_with("word…"));
    native["notes"] = json!({"html": "no"});
    let odd = verified_offer("1.2.3", &name, &native, &trust).unwrap();
    assert_eq!(odd.notes, "");
    let shared = "Sesame_1.2.3_x64-setup.exe";
    let other = signed(shared);
    assert!(verified_offer("1.2.3", shared, &other, &trust).is_ok());
    assert!(verified_offer("1.2.3", shared, &native, &trust).is_err());
    assert!(verified_offer("1.2.3", &name, &other, &trust).is_err());
    native["platforms"][&target]["url"] = other["url"].clone();
    assert!(verified_offer("1.2.3", &name, &native, &trust).is_err());
    native["platforms"][&target]["url"] = native["url"].clone();
    native["candidateReceipt"] = other["candidateReceipt"].clone();
    assert!(verified_offer("1.2.3", &name, &native, &trust).is_err());
}

#[cfg(test)]
#[test]
fn the_last_confirmation_is_read_from_the_stored_statement() {
    let profile = std::env::temp_dir().join(format!(
        "sesame-native-confirmed-{}",
        crate::vault::random_id()
    ));
    std::fs::create_dir(&profile).unwrap();
    assert_eq!(confirmed(&profile), None);
    let known = freshness::Knowledge {
        issued_at: 1_798_000_000,
        latest_version: Some("9.9.9".into()),
    };
    freshness::record_knowledge(&profile, &known).unwrap();
    assert_eq!(confirmed(&profile), Some(1_798_000_000));
    std::fs::remove_dir_all(profile).unwrap();
}
