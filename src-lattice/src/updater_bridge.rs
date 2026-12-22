use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use sesame_app::application::updater as app_updater;
use sesame_native_ui::updater::{
    self, Ed25519Verifier, MinisignPublicKey, UpdateError, UpdateTransport, VerifiedUpdatePackage,
};

pub const PINNED_MINISIGN_PUBKEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IEM0MTgyNTgwRUM5RDMwQTUKUldTbE1KM3NnQ1VZeEdPYTE0SENEMlFYZnFIN3ZvRzVndGVEWUpCY2ZYSTZvVlNDNkRLdmtSWGsK";

pub struct DalekEd25519Verifier;

impl Ed25519Verifier for DalekEd25519Verifier {
    fn verify(&self, public_key: &[u8; 32], message: &[u8], signature: &[u8; 64]) -> bool {
        let Ok(verifying_key) = VerifyingKey::from_bytes(public_key) else {
            return false;
        };
        let sig = Signature::from_bytes(signature);
        verifying_key.verify(message, &sig).is_ok()
    }
}

pub fn pinned_release_pubkey() -> Result<MinisignPublicKey, UpdateError> {
    updater::parse_minisign_pubkey(PINNED_MINISIGN_PUBKEY)
}

pub fn verify_update_for_host(
    os: &str,
    arch: &str,
    current_version: &str,
    pubkey: &MinisignPublicKey,
    transport: &mut impl UpdateTransport,
    relaunch_args: &[String],
) -> Result<VerifiedUpdatePackage, UpdateError> {
    app_updater::updater_platform_for(os).map_err(|_| {
        UpdateError::UnsupportedPlatform("In-app updates are disabled on this platform.")
    })?;
    let verified = updater::check_and_verify_update(
        os,
        arch,
        current_version,
        pubkey,
        transport,
        &DalekEd25519Verifier,
        relaunch_args,
    )?;
    let actual_digest = updater::sha256_hex(&verified.bytes);
    let receipt = app_updater::ReceiptArtifact {
        sha256: actual_digest.clone(),
        bytes: verified.bytes.len() as u64,
    };
    app_updater::verify_artifact_digest(&actual_digest, &receipt)
        .map_err(|_| UpdateError::DigestMismatch)?;
    Ok(verified)
}
