use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine;
use ed25519_dalek::{Signer, SigningKey};
use serde_json::json;

use crate::vault::VaultResult;

use super::updater::{
    is_newer_release, updater_platform_for, valid_base64url_sha256, verify_candidate_receipt,
    verify_linux_package, InstallerSignature, ReceiptArtifact, UpdaterTrust,
    PINNED_MINISIGN_PUBKEY,
};
use super::updater_fixture::trust;

fn sign_payload(payload: &str) -> (String, String) {
    let signing_key = SigningKey::from_bytes(&[7_u8; 32]);
    (
        URL_SAFE_NO_PAD.encode(signing_key.sign(payload.as_bytes()).to_bytes()),
        URL_SAFE_NO_PAD.encode(signing_key.verifying_key().to_bytes()),
    )
}

fn signed_manifest() -> (serde_json::Value, String, String) {
    let artifact_sha256 = "a".repeat(64);
    let updater_signature = "s".repeat(64);
    let payload = [
        "sesame-release-set-candidate-v1".to_owned(),
        "1.2.3".to_owned(),
        "beta".to_owned(),
        "windows".to_owned(),
        "x86_64".to_owned(),
        "Windows 10,Windows 11".to_owned(),
        "https://example.invalid/releases/1.2.3".to_owned(),
        "b".repeat(64),
        "updater".to_owned(),
        "nsis".to_owned(),
        "x86_64".to_owned(),
        "https://downloads.example.invalid/Sesame.exe".to_owned(),
        "windows/1.2.3/Sesame.exe".to_owned(),
        artifact_sha256.clone(),
        "42".to_owned(),
        updater_signature.clone(),
        "fictional-updater-key".to_owned(),
    ]
    .join("\n");
    let (signature, public_key) = sign_payload(&payload);
    let manifest = json!({
        "url": "https://downloads.example.invalid/Sesame.exe",
        "candidateReceipt": {
            "payload": payload,
            "signingKeyId": "fictional-candidate-key",
            "signature": signature,
        }
    });
    (manifest, public_key, updater_signature)
}

#[test]
fn verifies_the_signed_updater_binding() {
    let (manifest, public_key, updater_signature) = signed_manifest();
    let artifact = verify_candidate_receipt(
        &manifest,
        "1.2.3",
        &updater_signature,
        &public_key,
        "fictional-candidate-key",
        "windows",
        "x86_64",
    )
    .expect("verify receipt");
    assert_eq!(artifact.sha256, "a".repeat(64));
    assert_eq!(artifact.bytes, 42);
}

#[test]
fn rejects_a_redirected_or_relabelled_updater() {
    let (mut manifest, public_key, updater_signature) = signed_manifest();
    manifest["url"] = json!("https://downloads.example.invalid/other.exe");
    assert!(verify_candidate_receipt(
        &manifest,
        "1.2.3",
        &updater_signature,
        &public_key,
        "fictional-candidate-key",
        "windows",
        "x86_64",
    )
    .is_err());
    let (manifest, _, _) = signed_manifest();
    assert!(verify_candidate_receipt(
        &manifest,
        "9.9.9",
        &updater_signature,
        &public_key,
        "fictional-candidate-key",
        "windows",
        "x86_64",
    )
    .is_err());
}

#[test]
fn rejects_a_candidate_for_another_platform_or_architecture() {
    for (manifest, public_key, updater_signature) in [signed_manifest(), signed_v3_manifest()] {
        for (platform, architecture) in [("linux", "x86_64"), ("windows", "aarch64")] {
            let error = verify_candidate_receipt(
                &manifest,
                "1.2.3",
                &updater_signature,
                &public_key,
                "fictional-candidate-key",
                platform,
                architecture,
            )
            .expect_err("another target");
            assert!(
                error.contains("did not match its signed release receipt"),
                "{error}"
            );
        }
    }
}

#[test]
fn rejects_a_v3_receipt_with_a_malformed_base64url_digest() {
    let mut claims = v3_claims(&"a".repeat(64), &"s".repeat(64));
    claims[18] = "not-a-base64url-digest".to_owned();
    let payload = claims.join("\n");
    let (signature, public_key) = sign_payload(&payload);
    let manifest = json!({
        "url": "https://downloads.example.invalid/Sesame.exe",
        "candidateReceipt": {
            "payload": payload,
            "signingKeyId": "fictional-candidate-key",
            "signature": signature,
        }
    });
    let error = verify_candidate_receipt(
        &manifest,
        "1.2.3",
        &"s".repeat(64),
        &public_key,
        "fictional-candidate-key",
        "windows",
        "x86_64",
    )
    .expect_err("malformed digest");
    assert!(
        error.contains("did not match its signed release receipt"),
        "{error}"
    );
    assert!(!valid_base64url_sha256("not-a-base64url-digest"));
    assert!(!valid_base64url_sha256(&"A".repeat(42)));
    assert!(valid_base64url_sha256(&"A".repeat(43)));
}

#[test]
fn updater_support_matches_the_release_pipeline() {
    assert_eq!(updater_platform_for("windows").ok(), Some("windows"));
    assert_eq!(updater_platform_for("linux").ok(), Some("linux"));
    assert!(updater_platform_for("macos").is_err());
}

fn v3_claims(artifact_sha256: &str, updater_signature: &str) -> Vec<String> {
    let sigstore_identity =
        "https://github.com/usesesame/sesame-desktop/.github/workflows/release-early-access.yml@refs/tags/v1.2.3";
    vec![
        "sesame-release-candidate-v3".to_owned(),
        "1.2.3".to_owned(),
        "beta".to_owned(),
        "windows".to_owned(),
        "x86_64".to_owned(),
        "Windows 10,Windows 11".to_owned(),
        "https://example.invalid/releases/1.2.3".to_owned(),
        "https://downloads.example.invalid/Sesame.exe".to_owned(),
        "windows/1.2.3/Sesame.exe".to_owned(),
        artifact_sha256.to_owned(),
        "42".to_owned(),
        updater_signature.to_owned(),
        "fictional-updater-key".to_owned(),
        "early_access".to_owned(),
        "true".to_owned(),
        "https://token.actions.githubusercontent.com".to_owned(),
        sigstore_identity.to_owned(),
        "c".repeat(64),
        "A".repeat(43),
        "false".to_owned(),
        String::new(),
        String::new(),
        String::new(),
    ]
}

fn signed_v3_manifest() -> (serde_json::Value, String, String) {
    let artifact_sha256 = "a".repeat(64);
    let updater_signature = "s".repeat(64);
    let payload = v3_claims(&artifact_sha256, &updater_signature).join("\n");
    let (signature, public_key) = sign_payload(&payload);
    let manifest = json!({
        "url": "https://downloads.example.invalid/Sesame.exe",
        "candidateReceipt": {
            "payload": payload,
            "signingKeyId": "fictional-candidate-key",
            "signature": signature,
        }
    });
    (manifest, public_key, updater_signature)
}

#[test]
fn verifies_a_v3_receipt_from_clients_before_0_2_3() {
    let (manifest, public_key, updater_signature) = signed_v3_manifest();
    let artifact = verify_candidate_receipt(
        &manifest,
        "1.2.3",
        &updater_signature,
        &public_key,
        "fictional-candidate-key",
        "windows",
        "x86_64",
    )
    .expect("verify v3 receipt");
    assert_eq!(artifact.sha256, "a".repeat(64));
    assert_eq!(artifact.bytes, 42);
}

#[test]
fn rejects_a_v3_receipt_bound_to_another_version_or_download() {
    let (manifest, public_key, updater_signature) = signed_v3_manifest();
    assert!(verify_candidate_receipt(
        &manifest,
        "9.9.9",
        &updater_signature,
        &public_key,
        "fictional-candidate-key",
        "windows",
        "x86_64",
    )
    .is_err());
    let (mut manifest, public_key, updater_signature) = signed_v3_manifest();
    manifest["url"] = json!("https://downloads.example.invalid/other.exe");
    assert!(verify_candidate_receipt(
        &manifest,
        "1.2.3",
        &updater_signature,
        &public_key,
        "fictional-candidate-key",
        "windows",
        "x86_64",
    )
    .is_err());
}

const RELEASE_SET_FIXTURE: &str =
    include_str!("../../../tests/fixtures/update-manifests/release-set-early-access.latest.json");
const V3_EARLY_ACCESS_FIXTURE: &str =
    include_str!("../../../tests/fixtures/update-manifests/v3-early-access.latest.json");
const V3_PRODUCTION_FIXTURE: &str =
    include_str!("../../../tests/fixtures/update-manifests/v3-production.latest.json");
const RECEIPT_KEY_FIXTURE: &str =
    include_str!("../../../tests/fixtures/update-manifests/receipt-key.json");
const TOOL_FIXTURES: [&str; 3] = [
    RELEASE_SET_FIXTURE,
    V3_EARLY_ACCESS_FIXTURE,
    V3_PRODUCTION_FIXTURE,
];

struct ToolManifest {
    manifest: serde_json::Value,
    public_key: String,
    key_id: String,
}

impl ToolManifest {
    fn load(source: &str) -> Self {
        let key: serde_json::Value =
            serde_json::from_str(RECEIPT_KEY_FIXTURE).expect("receipt key fixture");
        Self {
            manifest: serde_json::from_str(source).expect("manifest fixture"),
            public_key: key["publicKey"].as_str().expect("public key").to_owned(),
            key_id: key["keyId"].as_str().expect("key id").to_owned(),
        }
    }

    fn updater_signature(&self) -> String {
        self.manifest["platforms"]["windows-x86_64-nsis"]["signature"]
            .as_str()
            .expect("updater signature")
            .to_owned()
    }

    fn verify(
        &self,
        version: &str,
        platform: &str,
        architecture: &str,
    ) -> VaultResult<ReceiptArtifact> {
        verify_candidate_receipt(
            &self.manifest,
            version,
            &self.updater_signature(),
            &self.public_key,
            &self.key_id,
            platform,
            architecture,
        )
    }
}

#[test]
fn accepts_every_receipt_layout_the_release_tool_writes() {
    for source in TOOL_FIXTURES {
        let fixture = ToolManifest::load(source);
        let artifact = fixture
            .verify("1.2.3", "windows", "x86_64")
            .expect("verify tool manifest");
        assert_eq!(artifact.sha256, "a".repeat(64));
        assert_eq!(artifact.bytes, 42);
    }
}

#[test]
fn rejects_a_tool_manifest_without_its_top_level_download_url() {
    for source in TOOL_FIXTURES {
        let mut fixture = ToolManifest::load(source);
        fixture
            .manifest
            .as_object_mut()
            .expect("object")
            .remove("url");
        assert!(fixture.verify("1.2.3", "windows", "x86_64").is_err());
    }
}

#[test]
fn rejects_a_tool_manifest_for_another_version_platform_or_download() {
    for source in TOOL_FIXTURES {
        let fixture = ToolManifest::load(source);
        assert!(fixture.verify("1.2.4", "windows", "x86_64").is_err());
        assert!(fixture.verify("1.2.2", "windows", "x86_64").is_err());
        assert!(fixture.verify("1.2.3", "linux", "x86_64").is_err());
        assert!(fixture.verify("1.2.3", "windows", "aarch64").is_err());
        let mut redirected = ToolManifest::load(source);
        redirected.manifest["url"] = json!("https://downloads.example.test/v1.2.3/other.exe");
        assert!(redirected.verify("1.2.3", "windows", "x86_64").is_err());
        let mut relabelled = ToolManifest::load(source);
        relabelled.manifest["platforms"]["windows-x86_64-nsis"]["signature"] =
            json!("B".repeat(64));
        assert!(relabelled.verify("1.2.3", "windows", "x86_64").is_err());
    }
}

#[test]
fn rejects_a_stale_receipt_attached_to_a_newer_manifest() {
    let stale = ToolManifest::load(V3_EARLY_ACCESS_FIXTURE);
    let mut newer = ToolManifest::load(V3_EARLY_ACCESS_FIXTURE);
    newer.manifest["version"] = json!("1.2.4");
    newer.manifest["candidateReceipt"] = stale.manifest["candidateReceipt"].clone();
    assert!(newer.verify("1.2.4", "windows", "x86_64").is_err());
}

#[test]
fn rejects_a_truncated_or_tampered_tool_receipt() {
    for source in TOOL_FIXTURES {
        let mut truncated = ToolManifest::load(source);
        let payload = truncated.manifest["candidateReceipt"]["payload"]
            .as_str()
            .expect("payload")
            .to_owned();
        let cut = payload.rfind('\n').expect("claim separator");
        truncated.manifest["candidateReceipt"]["payload"] = json!(&payload[..cut]);
        assert!(truncated.verify("1.2.3", "windows", "x86_64").is_err());

        let mut forged_signature = ToolManifest::load(source);
        let signature = forged_signature.manifest["candidateReceipt"]["signature"]
            .as_str()
            .expect("signature")
            .to_owned();
        let flipped = if signature.starts_with('A') { 'B' } else { 'A' };
        forged_signature.manifest["candidateReceipt"]["signature"] =
            json!(format!("{flipped}{}", &signature[1..]));
        assert!(forged_signature
            .verify("1.2.3", "windows", "x86_64")
            .is_err());

        let mut other_key = ToolManifest::load(source);
        other_key.key_id = "another-key".to_owned();
        assert!(other_key.verify("1.2.3", "windows", "x86_64").is_err());

        let mut other_public_key = ToolManifest::load(source);
        other_public_key.public_key = URL_SAFE_NO_PAD.encode(
            SigningKey::from_bytes(&[9_u8; 32])
                .verifying_key()
                .to_bytes(),
        );
        assert!(other_public_key
            .verify("1.2.3", "windows", "x86_64")
            .is_err());

        let mut missing = ToolManifest::load(source);
        missing
            .manifest
            .as_object_mut()
            .expect("object")
            .remove("candidateReceipt");
        assert!(missing.verify("1.2.3", "windows", "x86_64").is_err());
    }
}

#[test]
fn the_production_receipt_carries_the_publisher_signature_claims() {
    let production = ToolManifest::load(V3_PRODUCTION_FIXTURE);
    let payload = production.manifest["candidateReceipt"]["payload"]
        .as_str()
        .expect("payload");
    let claims: Vec<&str> = payload.split('\n').collect();
    assert_eq!(claims[13], "production");
    assert_eq!(claims[19], "true");
    assert!(!claims[20].is_empty() && !claims[21].is_empty());
}

const LINUX_FIXTURE: &str =
    include_str!("../../../tests/fixtures/update-manifests/latest-linux.json");

fn linux_manifest() -> serde_json::Value {
    serde_json::from_str(LINUX_FIXTURE).expect("fixture")
}

fn signed_again(mut manifest: serde_json::Value, packages: &str) -> serde_json::Value {
    let digest = super::updater::sha256_hex(packages.as_bytes());
    let payload = manifest["candidateReceipt"]["payload"]
        .as_str()
        .expect("payload")
        .to_owned();
    let mut claims: Vec<&str> = payload.split('\n').collect();
    claims[7] = &digest;
    let payload = claims.join("\n");
    manifest["candidateReceipt"]["signature"] = json!(sign_payload(&payload).0);
    manifest["candidateReceipt"]["payload"] = json!(payload);
    manifest["packages"] = json!(packages);
    manifest
}

#[cfg(target_arch = "x86_64")]
#[test]
fn every_linux_package_the_release_tool_signs_is_found() {
    let manifest = linux_manifest();
    for (format, name, letter) in [
        ("appimage", "Sesame_1.2.3_amd64.AppImage", "a"),
        ("deb", "Sesame_1.2.3_amd64.deb", "b"),
        ("rpm", "Sesame-1.2.3-1.x86_64.rpm", "c"),
    ] {
        let package = verify_linux_package(&trust(), &manifest, format).expect("signed package");
        assert_eq!(package.version, "1.2.3");
        assert_eq!(package.artifact.sha256, letter.repeat(64));
        assert_eq!(package.artifact.bytes, 42);
        assert_eq!(
            package.url,
            format!("https://github.com/usesesame/sesame-desktop/releases/download/v1.2.3/{name}")
        );
    }
    assert!(verify_linux_package(&trust(), &manifest, "nsis").is_err());
    assert!(
        verify_linux_package(&UpdaterTrust::fictional("windows", ""), &manifest, "deb").is_err()
    );
}

#[test]
fn a_changed_linux_package_list_or_signature_is_refused() {
    let list = linux_manifest()["packages"]
        .as_str()
        .expect("list")
        .to_owned();
    let refused =
        |manifest: &serde_json::Value| verify_linux_package(&trust(), manifest, "deb").is_err();
    for changed in [
        list.replace(&"b".repeat(64), &"d".repeat(64)),
        list.replace("\n42\n", "\n43\n"),
        list.replace("1.2.3", "1.2.4"),
        String::new(),
    ] {
        let mut manifest = linux_manifest();
        manifest["packages"] = json!(changed);
        assert!(refused(&manifest));
    }
    let mut unsigned = linux_manifest();
    unsigned["candidateReceipt"]["signature"] = json!(sign_payload("something else").0);
    assert!(refused(&unsigned));
    let mut renamed = linux_manifest();
    renamed["candidateReceipt"]["signingKeyId"] = json!("another-key");
    assert!(refused(&renamed));
    let mut listless = linux_manifest();
    listless.as_object_mut().expect("object").remove("packages");
    assert!(refused(&listless));
}

#[test]
fn a_signed_linux_list_for_something_else_is_refused() {
    let list = linux_manifest()["packages"]
        .as_str()
        .expect("list")
        .to_owned();
    let refused = |packages: &str| {
        let manifest = signed_again(linux_manifest(), packages);
        verify_linux_package(&trust(), &manifest, "deb").is_err()
    };
    if cfg!(target_arch = "x86_64") {
        assert!(!refused(&list));
    }
    for (from, to) in [
        (
            "sesame-release-set-digest-v1\n1.2.3",
            "sesame-release-set-digest-v1\n1.2.2",
        ),
        ("\nbeta\nlinux\n", "\nbeta\nwindows\n"),
        ("\nlinux\nx86_64\n", "\nlinux\naarch64\n"),
        (
            "usesesame/sesame-desktop/releases/download/v1.2.3/Sesame_1.2.3_amd64.deb",
            "example-org/sesame-desktop/releases/download/v1.2.3/Sesame_1.2.3_amd64.deb",
        ),
        (
            "releases/download/v1.2.3/Sesame_1.2.3_amd64.deb",
            "releases/download/v1.2.3/../v1.0.0/old.deb",
        ),
    ] {
        let changed = list.replace(from, to);
        assert_ne!(changed, list, "{from}");
        assert!(refused(&changed), "{to}");
    }
    assert!(refused(list.split("\nartifact\n").next().expect("header")));
}

#[test]
fn only_a_higher_release_replaces_the_installed_one() {
    assert!(is_newer_release("0.9.1", "0.10.0"));
    for offered in ["0.9.1", "0.9.0", "0.10.0-beta", "", "latest"] {
        assert!(!is_newer_release("0.9.1", offered), "{offered}");
    }
}

const INSTALLER: &[u8] = b"abc";
const BLAKE2B_OF_ABC: &str = "ba80a53f981c4d0d6a2797b69f12f6e94c212f14685ac4b74b12bb6fdbffa2d17d87c5392aab792dc252d5de4533cc9518d38aa8dbf1925ab92386edd4009923";
const KEY_ID: [u8; 8] = [0x11; 8];

fn installer_signer() -> SigningKey {
    SigningKey::from_bytes(&[0x37; 32])
}

fn wrapped(comment: &str, line: &[u8], rest: &str) -> String {
    let line = STANDARD.encode(line);
    STANDARD.encode(format!("untrusted comment: {comment}\n{line}\n{rest}"))
}

fn public_installer_key(signer: &SigningKey, key_id: [u8; 8], comment: &str) -> String {
    let public = signer.verifying_key().to_bytes();
    wrapped(comment, &[&b"Ed"[..], &key_id, &public].concat(), "")
}

fn sign_installer(
    signer: &SigningKey,
    key_id: [u8; 8],
    kind: &[u8; 2],
    signed_comment: &str,
    shown_comment: &str,
) -> String {
    let digest: Vec<u8> = (0..64)
        .map(|at| u8::from_str_radix(&BLAKE2B_OF_ABC[at * 2..at * 2 + 2], 16).expect("hex"))
        .collect();
    let content = if kind == b"ED" { &digest } else { INSTALLER };
    let signature = signer.sign(content).to_bytes();
    let whole = signer.sign(&[&signature[..], signed_comment.as_bytes()].concat());
    let rest = format!(
        "trusted comment: {shown_comment}\n{}\n",
        STANDARD.encode(whole.to_bytes())
    );
    wrapped(
        "fictional signature",
        &[&kind[..], &key_id, &signature].concat(),
        &rest,
    )
}

#[test]
fn an_installer_signed_with_the_pinned_key_is_accepted_and_a_changed_one_refused() {
    let signer = installer_signer();
    let key = public_installer_key(&signer, KEY_ID, "pinned");
    let signed = sign_installer(&signer, KEY_ID, b"ED", "file:setup.exe", "file:setup.exe");
    let signature = InstallerSignature::made_with(&key, &key, &signed).expect("signature");
    assert!(signature.verify(INSTALLER).is_ok());
    assert!(signature.verify(b"abd").is_err());
    assert!(signature.verify(b"").is_err());

    let renamed = sign_installer(&signer, KEY_ID, b"ED", "file:setup.exe", "file:other.exe");
    let renamed = InstallerSignature::made_with(&key, &key, &renamed).expect("signature");
    assert!(renamed.verify(INSTALLER).is_err());
}

#[test]
fn a_signature_from_another_key_is_refused() {
    let signer = installer_signer();
    let key = public_installer_key(&signer, KEY_ID, "pinned");
    let stranger = SigningKey::from_bytes(&[0x38; 32]);
    let named = sign_installer(&stranger, [0x22; 8], b"ED", "file", "file");
    assert!(InstallerSignature::made_with(&key, &key, &named).is_err());
    let posing = sign_installer(&stranger, KEY_ID, b"ED", "file", "file");
    let posing = InstallerSignature::made_with(&key, &key, &posing).expect("signature");
    assert!(posing.verify(INSTALLER).is_err());
}

#[test]
fn a_signature_over_the_whole_file_is_refused_before_the_download() {
    let signer = installer_signer();
    let key = public_installer_key(&signer, KEY_ID, "pinned");
    let whole_file = sign_installer(&signer, KEY_ID, b"Ed", "file", "file");
    assert!(InstallerSignature::made_with(&key, &key, &whole_file).is_err());
}

#[test]
fn a_build_with_another_update_key_refuses_every_installer() {
    let signer = installer_signer();
    let pinned = public_installer_key(&signer, KEY_ID, "pinned");
    let signed = sign_installer(&signer, KEY_ID, b"ED", "file", "file");
    let stranger = SigningKey::from_bytes(&[0x38; 32]);
    for built_in in [
        public_installer_key(&stranger, KEY_ID, "pinned"),
        public_installer_key(&signer, [0x22; 8], "pinned"),
        String::new(),
    ] {
        assert!(InstallerSignature::made_with(&pinned, &built_in, &signed).is_err());
    }
    let same_key = public_installer_key(&signer, KEY_ID, "another comment");
    assert!(InstallerSignature::made_with(&pinned, &same_key, &signed).is_ok());
}

#[test]
fn damaged_keys_and_signatures_are_refused() {
    let signer = installer_signer();
    let key = public_installer_key(&signer, KEY_ID, "pinned");
    let signed = sign_installer(&signer, KEY_ID, b"ED", "file", "file");
    for damaged in [
        "",
        "not base64",
        &STANDARD.encode("untrusted comment: nothing else"),
        &wrapped("short", b"ED", "trusted comment: file\n"),
        &signed[..signed.len() / 2],
    ] {
        assert!(InstallerSignature::made_with(&key, &key, damaged).is_err());
        assert!(InstallerSignature::made_with(damaged, damaged, &signed).is_err());
    }
}

#[test]
fn the_pinned_installer_key_can_be_read() {
    let signed = sign_installer(
        &installer_signer(),
        [0xA5, 0x30, 0x9D, 0xEC, 0x80, 0x25, 0x18, 0xC4],
        b"ED",
        "file",
        "file",
    );
    let signature =
        InstallerSignature::made_with(PINNED_MINISIGN_PUBKEY, PINNED_MINISIGN_PUBKEY, &signed);
    assert!(signature.expect("pinned key").verify(INSTALLER).is_err());
}
