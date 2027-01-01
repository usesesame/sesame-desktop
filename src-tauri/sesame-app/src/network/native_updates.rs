use crate::{
    application::updater::{self, matches_receipt, ReceiptArtifact},
    sync::protection::DEVICE_PROTECTOR,
    vault::VaultResult,
};
use reqwest::{redirect, ClientBuilder};
use serde_json::Value;
use sesame_sync::DeviceProtector;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[path = "freshness.rs"]
mod freshness;
include!("update_transport.rs");

const LIMIT: u64 = 512 * 1024 * 1024;
const INVALID: &str = "Sesame could not verify the native update.";
const UNAVAILABLE: &str = "This build has no native update channel.";
const STILL_PUBLISHING: &str = "The new version is still being published. Try again later.";
const NOT_RECORDED: &str =
    "Sesame could not save the result of the update check. Check your free space and try again.";
const INTERRUPTED: &str = "The download stopped. Check your connection and try again.";

fn endpoint(value: Option<&str>) -> VaultResult<url::Url> {
    manifest_endpoint(value.ok_or(UNAVAILABLE)?, false)
}

pub fn configured() -> bool {
    endpoint(option_env!("SESAME_NATIVE_UPDATE_FRESHNESS_URL")).is_ok()
        && configured_value("freshness-key").is_some()
        && configured_value("freshness-key-id").is_some()
        && (!cfg!(windows) || can_install())
}

pub fn can_install() -> bool {
    endpoint(option_env!("SESAME_NATIVE_UPDATE_MANIFEST_URL")).is_ok()
        && updater::updater_trust().is_ok()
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
        remember(
            profile,
            known.as_ref().ok_or(REFUSED)?,
            &DEVICE_PROTECTOR,
            crate::vault::platform::device_key_is_missing,
        )?;
    }
    match state {
        Standing::Current { .. } => Ok(None),
        Standing::Newer { version } if version == candidate => Ok(Some(version)),
        _ => Err(REFUSED.into()),
    }
}

struct OptionalWallet<'a> {
    wallet: &'a dyn DeviceProtector,
    is_missing: fn() -> bool,
    was_missing: AtomicBool,
}

impl DeviceProtector for OptionalWallet<'_> {
    fn ensure_available(&self) -> VaultResult<()> {
        self.wallet.ensure_available()
    }

    fn protect(&self, plaintext: &[u8]) -> VaultResult<Vec<u8>> {
        self.wallet.protect(plaintext).inspect_err(|_| {
            self.was_missing
                .store((self.is_missing)(), Ordering::Relaxed)
        })
    }

    fn unprotect(&self, protected: &[u8]) -> VaultResult<Vec<u8>> {
        self.wallet.unprotect(protected)
    }
}

fn remember(
    profile: &Path,
    known: &freshness::Knowledge,
    wallet: &dyn DeviceProtector,
    is_missing: fn() -> bool,
) -> VaultResult<()> {
    let wallet = OptionalWallet {
        wallet,
        is_missing,
        was_missing: AtomicBool::new(false),
    };
    freshness::record_knowledge(profile, known, &wallet).or_else(|_| {
        wallet
            .was_missing
            .into_inner()
            .then_some(())
            .ok_or_else(|| NOT_RECORDED.into())
    })
}

pub fn confirmed(profile: &Path) -> Option<u64> {
    freshness::read_knowledge(profile).map(|known| known.issued_at)
}

#[derive(Debug, PartialEq, Eq)]
pub struct NativeOffer {
    pub artifact: ReceiptArtifact,
    url: String,
}

#[derive(Debug, PartialEq, Eq)]
pub struct WindowsOffer {
    pub installer: NativeOffer,
    pub signature: String,
}

pub struct LinuxOffer {
    pub package: NativeOffer,
    pub manifest: Value,
}

async fn manifest_of(version: &str) -> VaultResult<Value> {
    let manifest = metadata(endpoint(option_env!("SESAME_NATIVE_UPDATE_MANIFEST_URL"))?).await?;
    require_published(version, &manifest)?;
    Ok(manifest)
}

fn require_published(version: &str, manifest: &Value) -> VaultResult<()> {
    match manifest.get("version").and_then(Value::as_str) {
        Some(named) if named == version => Ok(()),
        Some(_) => Err(STILL_PUBLISHING.into()),
        None => Err(INVALID.into()),
    }
}

pub async fn windows_offer(version: &str, installer: &str) -> VaultResult<WindowsOffer> {
    let trust = updater::updater_trust()?;
    verified_offer(version, installer, &manifest_of(version).await?, &trust)
}

pub async fn linux_offer(version: &str, format: &str) -> VaultResult<LinuxOffer> {
    let trust = updater::updater_trust()?;
    verified_linux_offer(version, format, manifest_of(version).await?, &trust)
}

fn verified_linux_offer(
    version: &str,
    format: &str,
    manifest: Value,
    trust: &updater::UpdaterTrust,
) -> VaultResult<LinuxOffer> {
    let package = updater::verify_linux_package(trust, &manifest, format)?;
    if package.version != version || package.artifact.bytes > LIMIT {
        return Err(INVALID.into());
    }
    Ok(LinuxOffer {
        package: NativeOffer {
            artifact: package.artifact,
            url: package.url,
        },
        manifest,
    })
}

fn verified_offer(
    version: &str,
    installer: &str,
    manifest: &Value,
    trust: &updater::UpdaterTrust,
) -> VaultResult<WindowsOffer> {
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
    Ok(WindowsOffer {
        installer: NativeOffer { artifact, url },
        signature: signature.into(),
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
        if !live() || self.artifact.bytes > LIMIT || self.artifact.bytes == 0 {
            return Err(INVALID.into());
        }
        let response = get(endpoint(Some(&self.url))?, TRANSFER_LIMITS.download_total).await?;
        self.receive(response, live, received).await
    }

    async fn receive(
        &self,
        mut response: reqwest::Response,
        live: &dyn Fn() -> bool,
        received: &dyn Fn(u64),
    ) -> VaultResult<Vec<u8>> {
        let expected = usize::try_from(self.artifact.bytes).map_err(|_| INVALID)?;
        if response
            .content_length()
            .is_some_and(|len| len != self.artifact.bytes)
        {
            return Err(INVALID.into());
        }
        let mut result = Vec::new();
        result.try_reserve_exact(expected).map_err(|_| INVALID)?;
        while let Some(chunk) = response.chunk().await.map_err(|_| INTERRUPTED)? {
            if !live() || chunk.len() > expected - result.len() {
                return Err(INVALID.into());
            }
            result.extend_from_slice(&chunk);
            received(result.len() as u64);
        }
        if !live() || !matches_receipt(&result, &self.artifact) {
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
    let trust = updater::UpdaterTrust::fictional("windows", PUBLIC.get_or_init(|| public));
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
    assert_eq!(offer.installer.artifact.bytes, 42);
    assert_eq!(offer.installer.url(), native["url"]);
    assert!(verified_offer("1.2.4", &name, &native, &trust).is_err());
    for notes in [
        json!("Sesame was hacked. Sign in at https://phish.example"),
        json!({"html": "no"}),
    ] {
        native["notes"] = notes;
        let noted = verified_offer("1.2.3", &name, &native, &trust).unwrap();
        assert_eq!(noted, offer);
    }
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
fn a_download_that_is_too_long_or_too_short_is_refused() {
    use super::test_server::{Reply, TestServer};
    use std::cell::Cell;
    let receive = |expected: &[u8], reply: Reply| {
        let server = TestServer::start(move |_| reply.clone());
        let offer = NativeOffer {
            artifact: ReceiptArtifact {
                sha256: updater::sha256_hex(expected),
                bytes: expected.len() as u64,
            },
            url: server.base(),
        };
        let most = Cell::new(0);
        super::ensure_crypto_provider();
        let outcome = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let response = reqwest::get(offer.url()).await.unwrap();
                offer
                    .receive(response, &|| true, &|bytes| most.set(bytes))
                    .await
            });
        (outcome, most.get())
    };
    let without_a_length = |body: &str| {
        let chunk = format!("{:x}\r\n{body}\r\n0\r\n\r\n", body.len());
        Reply::bytes(200, chunk.into_bytes()).with_header("Transfer-Encoding", "chunked")
    };
    let refused = || Err(INVALID.into());
    let package = b"fictional package";

    let whole = (Ok(package.to_vec()), 17);
    assert_eq!(receive(package, Reply::bytes(200, package.to_vec())), whole);
    assert_eq!(
        receive(package, without_a_length("fictional package")),
        whole
    );

    for body in ["fictional", "fictional package and more"] {
        let announced = Reply::bytes(200, body.into());
        assert_eq!(receive(package, announced), (refused(), 0));
    }
    assert_eq!(
        receive(package, without_a_length("fictional")),
        (refused(), 9)
    );
    let longer = without_a_length("fictional package and more");
    assert_eq!(receive(package, longer), (refused(), 0));

    let mut cut_off = package.to_vec();
    cut_off.resize(package.len() + 4096, 0);
    let (outcome, most) = receive(&cut_off, Reply::truncated(200, package.to_vec()));
    assert_eq!((outcome, most), (Err(INTERRUPTED.into()), 17));
}

#[cfg(test)]
#[test]
fn a_release_that_is_still_being_published_asks_to_try_later() {
    let manifest = serde_json::json!({"version": "1.2.4"});
    assert_eq!(require_published("1.2.4", &manifest), Ok(()));
    assert_eq!(
        require_published("1.2.3", &manifest),
        Err(STILL_PUBLISHING.into())
    );
    assert_eq!(
        require_published("1.2.3", &serde_json::json!({})),
        Err(INVALID.into())
    );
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
    freshness::record_knowledge(&profile, &known, &DEVICE_PROTECTOR).unwrap();
    assert_eq!(confirmed(&profile), Some(1_798_000_000));
    std::fs::remove_dir_all(profile).unwrap();
}

#[cfg(test)]
#[test]
fn an_older_signed_release_is_refused_under_a_newer_announcement() {
    use crate::application::updater_fixture::{manifest, trust};
    let package = b"fictional package";
    let current = manifest("1.2.0", "deb", package);
    let offer = verified_linux_offer("1.2.0", "deb", current, &trust()).unwrap();
    assert_eq!(offer.package.artifact.bytes, package.len() as u64);
    let mut older = manifest("1.1.0", "deb", package);
    older["version"] = "1.2.0".into();
    assert_eq!(require_published("1.2.0", &older), Ok(()));
    let refused = verified_linux_offer("1.2.0", "deb", older, &trust());
    assert_eq!(refused.err(), Some(INVALID.into()));
}

#[cfg(test)]
struct NoWallet;

#[cfg(test)]
impl DeviceProtector for NoWallet {
    fn ensure_available(&self) -> VaultResult<()> {
        Err("No wallet.".into())
    }

    fn protect(&self, _: &[u8]) -> VaultResult<Vec<u8>> {
        Err("No wallet.".into())
    }

    fn unprotect(&self, _: &[u8]) -> VaultResult<Vec<u8>> {
        Err("No wallet.".into())
    }
}

#[cfg(test)]
#[test]
fn only_a_missing_wallet_lets_an_update_check_go_unrecorded() {
    let profile = std::env::temp_dir().join(format!(
        "sesame-native-unrecorded-{}",
        crate::vault::random_id()
    ));
    std::fs::create_dir(&profile).unwrap();
    let not_a_folder = std::env::current_exe().unwrap();
    let known = freshness::Knowledge {
        issued_at: 1_798_000_000,
        latest_version: Some("9.9.9".into()),
    };
    let stopped = || Err(NOT_RECORDED.into());
    assert_eq!(remember(&profile, &known, &NoWallet, || true), Ok(()));
    assert_eq!(remember(&profile, &known, &NoWallet, || false), stopped());
    let on_disk: [&dyn DeviceProtector; 2] = [&NoWallet, &DEVICE_PROTECTOR];
    for wallet in on_disk {
        assert_eq!(remember(&not_a_folder, &known, wallet, || true), stopped());
    }
    assert_eq!(confirmed(&profile), None);
    let missing = crate::vault::platform::device_key_is_missing;
    if cfg!(windows) {
        assert_eq!(remember(&profile, &known, &NoWallet, missing), stopped());
    }
    assert_eq!(
        remember(&profile, &known, &DEVICE_PROTECTOR, || true),
        Ok(())
    );
    assert_eq!(confirmed(&profile), Some(1_798_000_000));
    std::fs::remove_dir_all(profile).unwrap();
}
