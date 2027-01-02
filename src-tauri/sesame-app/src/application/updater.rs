use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine;
use ed25519_dalek::{Signature, VerifyingKey};

use sha2::{Digest, Sha256};

use crate::sync::floor::Version;
use crate::vault::VaultResult;

#[derive(Debug, PartialEq, Eq)]
pub struct ReceiptArtifact {
    pub sha256: String,
    pub bytes: u64,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct CandidateReceipt {
    payload: String,
    signing_key_id: String,
    signature: String,
}

pub struct UpdaterTrust {
    platform: &'static str,
    candidate_public_key: &'static str,
    candidate_key_id: &'static str,
}

#[cfg(any(test, feature = "test-support"))]
impl UpdaterTrust {
    pub fn fictional(platform: &'static str, public_key: &'static str) -> Self {
        Self {
            platform,
            candidate_public_key: public_key,
            candidate_key_id: "fictional-candidate-key",
        }
    }
}

pub fn updater_trust() -> VaultResult<UpdaterTrust> {
    let platform = updater_platform()?;
    if platform == "windows"
        && option_env!("SESAME_UPDATER_PUBLIC_KEY").is_none_or(|key| key.trim().is_empty())
    {
        return Err("This Sesame build does not include an updater public key.".into());
    }
    let candidate_public_key = option_env!("SESAME_RELEASE_CANDIDATE_PUBLIC_KEY")
        .filter(|key| !key.trim().is_empty())
        .ok_or("This Sesame build does not include a release-candidate public key.")?;
    let candidate_key_id = option_env!("SESAME_RELEASE_CANDIDATE_KEY_ID")
        .filter(|key| !key.trim().is_empty())
        .ok_or("This Sesame build does not include a release-candidate key ID.")?;
    Ok(UpdaterTrust {
        platform,
        candidate_public_key,
        candidate_key_id,
    })
}

pub fn verify_update_manifest(
    trust: &UpdaterTrust,
    manifest: &serde_json::Value,
    announced_version: &str,
    updater_signature: &str,
) -> VaultResult<ReceiptArtifact> {
    verify_candidate_receipt(
        manifest,
        announced_version,
        updater_signature,
        trust.candidate_public_key,
        trust.candidate_key_id,
        trust.platform,
        updater_architecture()?,
    )
}

const UNTRUSTED_PACKAGE: &str =
    "Sesame rejected an update whose package did not match its signed release receipt.";
const PACKAGE_LIST_HEADER_LINES: usize = 7;
const PACKAGE_RECORD_LINES: usize = 20;

#[derive(Debug, PartialEq, Eq)]
pub struct LinuxPackage {
    pub version: String,
    pub url: String,
    pub artifact: ReceiptArtifact,
}

pub fn verify_linux_package(
    trust: &UpdaterTrust,
    manifest: &serde_json::Value,
    format: &str,
) -> VaultResult<LinuxPackage> {
    let payload =
        verified_receipt_payload(manifest, trust.candidate_public_key, trust.candidate_key_id)?;
    let claims: Vec<&str> = payload.split('\n').collect();
    let list = manifest
        .get("packages")
        .and_then(serde_json::Value::as_str)
        .ok_or(UNTRUSTED_PACKAGE)?;
    let lines: Vec<&str> = list.split('\n').collect();
    let architecture = updater_architecture()?;
    if trust.platform != "linux"
        || claims.len() != 17
        || claims[0] != "sesame-release-set-candidate-v1"
        || claims[3] != trust.platform
        || claims[4] != architecture
        || claims[7] != sha256_hex(list.as_bytes())
        || lines.len() < PACKAGE_LIST_HEADER_LINES
        || lines[0] != "sesame-release-set-digest-v1"
        || lines[1] != claims[1]
        || lines[3] != claims[3]
        || lines[4] != claims[4]
    {
        return Err(UNTRUSTED_PACKAGE.into());
    }
    let version = claims[1];
    let folder =
        format!("https://github.com/usesesame/sesame-desktop/releases/download/v{version}/");
    let package = lines[PACKAGE_LIST_HEADER_LINES..]
        .chunks(PACKAGE_RECORD_LINES)
        .find(|record| {
            record.len() == PACKAGE_RECORD_LINES
                && record[0] == "artifact"
                && record[1] == format
                && record[2] == architecture
        })
        .ok_or(UNTRUSTED_PACKAGE)?;
    if !package[3]
        .strip_prefix(&folder)
        .is_some_and(|name| !name.is_empty() && !name.contains('/'))
        || !valid_sha256(package[5])
    {
        return Err(UNTRUSTED_PACKAGE.into());
    }
    Ok(LinuxPackage {
        version: version.to_owned(),
        url: package[3].to_owned(),
        artifact: receipt_artifact(package[5], package[6])?,
    })
}

pub fn is_newer_release(installed: &str, offered: &str) -> bool {
    Version::parse_floor(offered)
        .zip(Version::parse_build(installed))
        .is_some_and(|(offered, installed)| offered > installed)
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub fn matches_receipt(bytes: &[u8], artifact: &ReceiptArtifact) -> bool {
    bytes.len() as u64 == artifact.bytes && sha256_hex(bytes) == artifact.sha256
}

pub(super) const PINNED_MINISIGN_PUBKEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IEM0MTgyNTgwRUM5RDMwQTUKUldTbE1KM3NnQ1VZeEdPYTE0SENEMlFYZnFIN3ZvRzVndGVEWUpCY2ZYSTZvVlNDNkRLdmtSWGsK";
const INSTALLER_REFUSED: &str = "Sesame could not verify the native installer.";

pub struct InstallerSignature {
    key: minisign_verify::PublicKey,
    signature: minisign_verify::Signature,
}

impl InstallerSignature {
    pub fn read(encoded: &str) -> VaultResult<Self> {
        let built_in = option_env!("SESAME_UPDATER_PUBLIC_KEY").ok_or(INSTALLER_REFUSED)?;
        Self::made_with(PINNED_MINISIGN_PUBKEY, built_in, encoded)
    }

    pub(super) fn made_with(pinned: &str, built_in: &str, encoded: &str) -> VaultResult<Self> {
        let key = installer_key(pinned)?;
        if installer_key(built_in)? != key {
            return Err(INSTALLER_REFUSED.into());
        }
        let signature = minisign_verify::Signature::decode(&minisign_text(encoded)?)
            .map_err(|_| INSTALLER_REFUSED)?;
        key.verify_stream(&signature)
            .map_err(|_| INSTALLER_REFUSED)?;
        Ok(Self { key, signature })
    }

    pub fn verify(&self, installer: &[u8]) -> VaultResult<()> {
        self.key
            .verify(installer, &self.signature, false)
            .map_err(|_| INSTALLER_REFUSED.into())
    }
}

fn minisign_text(encoded: &str) -> VaultResult<String> {
    STANDARD
        .decode(encoded.trim())
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .ok_or_else(|| INSTALLER_REFUSED.into())
}

fn installer_key(encoded: &str) -> VaultResult<minisign_verify::PublicKey> {
    let text = minisign_text(encoded)?;
    let line = text.lines().nth(1).ok_or(INSTALLER_REFUSED)?;
    minisign_verify::PublicKey::from_base64(line.trim()).map_err(|_| INSTALLER_REFUSED.into())
}

fn updater_architecture() -> VaultResult<&'static str> {
    match std::env::consts::ARCH {
        "x86_64" => Ok("x86_64"),
        "aarch64" => Ok("aarch64"),
        _ => Err("This architecture is not supported by the Sesame updater.".into()),
    }
}

fn updater_platform() -> VaultResult<&'static str> {
    updater_platform_for(std::env::consts::OS)
}

pub fn updater_platform_for(os: &str) -> VaultResult<&'static str> {
    match os {
        "windows" => Ok("windows"),
        "linux" => Ok("linux"),
        _ => Err("This operating system is not supported by the Sesame updater.".into()),
    }
}

fn verified_receipt_payload(
    manifest: &serde_json::Value,
    encoded_public_key: &str,
    expected_key_id: &str,
) -> VaultResult<String> {
    let receipt: CandidateReceipt = serde_json::from_value(
        manifest
            .get("candidateReceipt")
            .cloned()
            .ok_or("The update manifest did not include its signed release receipt.")?,
    )
    .map_err(|_| "The update manifest contained an invalid release receipt.".to_string())?;
    if receipt.signing_key_id != expected_key_id {
        return Err("The update manifest used an unexpected release-candidate key.".into());
    }

    let public_key_bytes = URL_SAFE_NO_PAD
        .decode(encoded_public_key)
        .map_err(|_| "The embedded release-candidate public key is invalid.".to_string())?;
    let public_key_array: [u8; 32] = public_key_bytes
        .try_into()
        .map_err(|_| "The embedded release-candidate public key is invalid.".to_string())?;
    let public_key = VerifyingKey::from_bytes(&public_key_array)
        .map_err(|_| "The embedded release-candidate public key is invalid.".to_string())?;
    let signature_bytes = URL_SAFE_NO_PAD
        .decode(&receipt.signature)
        .map_err(|_| "The release-candidate signature is invalid.".to_string())?;
    let signature = Signature::from_slice(&signature_bytes)
        .map_err(|_| "The release-candidate signature is invalid.".to_string())?;
    public_key
        .verify_strict(receipt.payload.as_bytes(), &signature)
        .map_err(|_| "Sesame rejected an update with an invalid release receipt.".to_string())?;
    Ok(receipt.payload)
}

pub fn verify_candidate_receipt(
    manifest: &serde_json::Value,
    announced_version: &str,
    updater_signature: &str,
    encoded_public_key: &str,
    expected_key_id: &str,
    expected_platform: &str,
    expected_architecture: &str,
) -> VaultResult<ReceiptArtifact> {
    let payload = verified_receipt_payload(manifest, encoded_public_key, expected_key_id)?;
    let manifest_url = manifest
        .get("url")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default();
    let expected_format = match expected_platform {
        "windows" => "nsis",
        "linux" => "appimage",
        _ => "",
    };
    let claims: Vec<&str> = payload.split('\n').collect();
    match claims.first().copied() {
        // Clients before 0.2.3 verify only the v3 receipt layout and 0.2.3
        // verifies only the release-set layout, so both are accepted until the
        // installed base is past the release that understands both.
        Some("sesame-release-set-candidate-v1") => {
            verify_set_candidate_claims(
                &claims,
                announced_version,
                expected_platform,
                expected_architecture,
                expected_format,
                manifest_url,
                updater_signature,
            )?;
            receipt_artifact(claims[13], claims[14])
        }
        Some("sesame-release-candidate-v3") => {
            verify_v3_candidate_claims(
                &claims,
                announced_version,
                expected_platform,
                expected_architecture,
                manifest_url,
                updater_signature,
            )?;
            receipt_artifact(claims[9], claims[10])
        }
        _ => Err(
            "Sesame rejected an update whose manifest did not match its signed release receipt."
                .into(),
        ),
    }
}

fn receipt_artifact(sha256: &str, bytes: &str) -> VaultResult<ReceiptArtifact> {
    let bytes = bytes
        .parse::<u64>()
        .ok()
        .filter(|bytes| *bytes > 0)
        .ok_or("The update manifest contained an invalid release receipt.")?;
    Ok(ReceiptArtifact {
        sha256: sha256.to_owned(),
        bytes,
    })
}

fn verify_set_candidate_claims(
    claims: &[&str],
    announced_version: &str,
    expected_platform: &str,
    expected_architecture: &str,
    expected_format: &str,
    manifest_url: &str,
    updater_signature: &str,
) -> VaultResult<()> {
    // Claim 11 is the download URL the publisher signed. Comparing it to the URL
    // this manifest actually points at is what stops a tampered manifest from
    // redirecting an otherwise genuine receipt at a different file.
    if claims.len() != 17
        || claims[1] != announced_version
        || claims[3] != expected_platform
        || claims[4] != expected_architecture
        || !valid_sha256(claims[7])
        || claims[8] != "updater"
        || claims[9] != expected_format
        || claims[10] != expected_architecture
        || claims[11].is_empty()
        || claims[11] != manifest_url
        || claims[12].is_empty()
        || !valid_sha256(claims[13])
        || claims[14]
            .parse::<u64>()
            .ok()
            .is_none_or(|bytes| bytes == 0)
        || claims[15] != updater_signature
        || claims[16].is_empty()
    {
        return Err(
            "Sesame rejected an update whose manifest did not match its signed release receipt."
                .into(),
        );
    }
    Ok(())
}

fn verify_v3_candidate_claims(
    claims: &[&str],
    announced_version: &str,
    expected_platform: &str,
    expected_architecture: &str,
    manifest_url: &str,
    updater_signature: &str,
) -> VaultResult<()> {
    let expected_sigstore_identity = format!(
        "https://github.com/usesesame/sesame-desktop/.github/workflows/release-early-access.yml@refs/tags/v{announced_version}"
    );
    // Claim 7 is the download URL the publisher signed. Comparing it to the URL
    // this manifest actually points at is what stops a tampered manifest from
    // redirecting an otherwise genuine receipt at a different file.
    if claims.len() != 23
        || claims[1] != announced_version
        || claims[3] != expected_platform
        || claims[4] != expected_architecture
        || claims[7].is_empty()
        || claims[7] != manifest_url
        || claims[8].is_empty()
        || !valid_sha256(claims[9])
        || claims[10]
            .parse::<u64>()
            .ok()
            .is_none_or(|bytes| bytes == 0)
        || claims[11] != updater_signature
        || claims[12].is_empty()
        || (claims[13] != "early_access" && claims[13] != "production")
        || claims[14] != "true"
        || claims[15] != "https://token.actions.githubusercontent.com"
        || claims[16] != expected_sigstore_identity
        || !valid_sha256(claims[17])
        || !valid_base64url_sha256(claims[18])
        || (claims[19] != "true" && claims[19] != "false")
        || (claims[13] == "early_access" && claims[19] != "false")
        || (claims[13] == "production" && claims[19] != "true")
        || (claims[19] == "true" && (claims[20].is_empty() || claims[21].is_empty()))
        || (claims[19] == "true" && !valid_base64url_sha256(claims[22]))
        || (claims[19] == "false" && !claims[22].is_empty())
    {
        return Err(
            "Sesame rejected an update whose manifest did not match its signed release receipt."
                .into(),
        );
    }
    Ok(())
}

fn valid_sha256(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

pub fn valid_base64url_sha256(value: &str) -> bool {
    URL_SAFE_NO_PAD
        .decode(value)
        .is_ok_and(|decoded| decoded.len() == 32)
}

#[cfg(any(windows, target_os = "linux"))]
pub fn staging_name(suffix: &str) -> String {
    use rand::Rng;
    let mut bytes = [0_u8; 16];
    rand::rng().fill_bytes(&mut bytes);
    let name = bytes
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    format!("sesame-update-{name}{suffix}")
}
