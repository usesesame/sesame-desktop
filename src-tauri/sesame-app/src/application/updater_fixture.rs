use std::sync::OnceLock;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use ed25519_dalek::{Signer, SigningKey};
use serde_json::{json, Value};

use super::updater::{sha256_hex, UpdaterTrust};

fn signer() -> SigningKey {
    SigningKey::from_bytes(&[7; 32])
}

pub fn trust() -> UpdaterTrust {
    static KEY: OnceLock<String> = OnceLock::new();
    UpdaterTrust::fictional(
        "linux",
        KEY.get_or_init(|| URL_SAFE_NO_PAD.encode(signer().verifying_key().as_bytes())),
    )
}

pub fn manifest(version: &str, format: &str, package: &[u8]) -> Value {
    let arch = std::env::consts::ARCH;
    let url = format!(
        "https://github.com/usesesame/sesame-desktop/releases/download/v{version}/Sesame.{format}"
    );
    let digest = sha256_hex(package);
    let bytes = package.len().to_string();
    let header = [
        "sesame-release-set-digest-v1",
        version,
        "beta",
        "linux",
        arch,
        "",
        "notes",
    ];
    let record = ["artifact", format, arch, &url, "key", &digest, &bytes];
    let list = [&header[..], &record, &[""; 13]].concat().join("\n");
    let set = sha256_hex(list.as_bytes());
    let claims = [
        "sesame-release-set-candidate-v1",
        version,
        "beta",
        "linux",
        arch,
        "",
        "notes",
        &set,
        "updater",
    ];
    let payload = [&claims[..], &[""; 8]].concat().join("\n");
    json!({
        "version": version,
        "packages": list,
        "candidateReceipt": {
            "payload": payload,
            "signingKeyId": "fictional-candidate-key",
            "signature": URL_SAFE_NO_PAD.encode(signer().sign(payload.as_bytes()).to_bytes()),
        },
    })
}
