//! Per-device Sync identity: separate Ed25519 signing and X25519 key-agreement pairs.
//! Secrets are DPAPI-protected under the Windows profile, zeroized after use, never exposed to the webview.

use std::path::{Path, PathBuf};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use ed25519_dalek::SigningKey;
use rand::rngs::SysRng;
use rand::TryRng;
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, Zeroizing};

use crate::keys::{EncryptionKeypair, X25519_KEY_BYTES};
use crate::xwing::SecretKey as HybridSecretKey;
use crate::DeviceProtector;
use sesame_core::VaultResult;

pub const IDENTITY_FILE_NAME: &str = "sync-identity.sesame";
const SIGNING_SEED_BYTES: usize = 32;
const HYBRID_PACKAGE_MIN_BYTES: usize = 512;
const WRITTEN_BY_NEWER_BUILD: &str = "These device keys were written by a newer Sesame.";
/// 16 random bytes, 22 base64url characters; the server accepts 16 to 128.
const OPAQUE_ID_BYTES: usize = 16;

/// Both secrets are DPAPI-protected before they reach disk.
#[derive(Serialize, Deserialize)]
struct StoredIdentity {
    version: u8,
    device_id: String,
    protected_signing_seed: String,
    protected_encryption_secret: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    protected_hybrid_seed: Option<String>,
}

pub struct DeviceIdentity {
    pub device_id: String,
    signing: SigningKey,
    encryption: EncryptionKeypair,
    hybrid: Option<HybridSecretKey>,
    pinned: Option<PinnedList>,
    unsealed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PinnedList {
    pub vault_id: String,
    pub index: u64,
    pub digest: String,
}

pub const LIST_NOT_PINNED: &str =
    "This device's Sync records do not match its keys. Turn Sync off here and join again with a code.";

impl DeviceIdentity {
    pub fn generate() -> VaultResult<Self> {
        let mut seed = [0u8; SIGNING_SEED_BYTES];
        SysRng
            .try_fill_bytes(&mut seed)
            .map_err(|_| "Sesame could not generate device keys.".to_string())?;
        let signing = SigningKey::from_bytes(&seed);
        seed.zeroize();
        Ok(Self {
            device_id: random_opaque_id()?,
            signing,
            encryption: EncryptionKeypair::generate()?,
            hybrid: Some(HybridSecretKey::generate()?),
            pinned: None,
            unsealed: false,
        })
    }

    pub fn signing_public_key(&self) -> [u8; 32] {
        self.signing.verifying_key().to_bytes()
    }

    #[cfg(test)]
    pub fn encryption_public_key(&self) -> [u8; X25519_KEY_BYTES] {
        self.encryption.public_key()
    }

    pub fn package_public_key(&self) -> Vec<u8> {
        match &self.hybrid {
            Some(hybrid) => hybrid.public_key().to_vec(),
            None => self.encryption.public_key().to_vec(),
        }
    }

    #[cfg(test)]
    pub fn has_hybrid_key(&self) -> bool {
        self.hybrid.is_some()
    }

    pub fn read_from_an_older_file(&self) -> bool {
        self.unsealed
    }

    pub fn pinned_list(&self) -> Option<&PinnedList> {
        self.pinned.as_ref()
    }

    pub fn pin_list(&mut self, list: &crate::devicelist::DeviceList) {
        self.pinned = Some(PinnedList {
            vault_id: list.vault_id().to_string(),
            index: list.head(),
            digest: list.head_digest().to_string(),
        });
    }

    pub fn require_pinned(&self, list: &crate::devicelist::DeviceList) -> VaultResult<()> {
        let pinned = self.pinned.as_ref().ok_or(LIST_NOT_PINNED)?;
        if list.vault_id() != pinned.vault_id
            || list.digest_at(pinned.index) != Some(pinned.digest.as_str())
        {
            return Err(LIST_NOT_PINNED.to_string());
        }
        Ok(())
    }

    pub fn with_hybrid_key(mut self) -> VaultResult<Self> {
        if self.hybrid.is_none() {
            self.hybrid = Some(HybridSecretKey::generate()?);
        }
        Ok(self)
    }

    #[cfg(any(test, feature = "test-util"))]
    pub fn without_hybrid_key(mut self) -> Self {
        self.hybrid = None;
        self
    }

    pub fn sign_entry(
        &self,
        entry: crate::devicelist::DeviceListEntry,
    ) -> crate::devicelist::DeviceListEntry {
        entry.sign(&self.signing)
    }

    pub fn sign_header(&self, header: crate::header::Header) -> crate::header::Header {
        header.sign(&self.signing)
    }

    pub fn sign_checkpoint(
        &self,
        checkpoint: crate::checkpoint::Checkpoint,
    ) -> crate::checkpoint::Checkpoint {
        checkpoint.sign(&self.signing)
    }

    pub fn sign_request(&self, request: &crate::request::RequestSignature<'_>) -> String {
        request.sign(&self.signing)
    }

    pub fn sign_key_package(
        &self,
        package: crate::request::KeyPackageV3,
    ) -> crate::request::KeyPackageV3 {
        package.sign(&self.signing)
    }

    pub fn open_key_package(
        &self,
        sealed: &[u8],
        vault_id: &str,
        epoch: u64,
    ) -> VaultResult<Vec<u8>> {
        if sealed.len() > HYBRID_PACKAGE_MIN_BYTES {
            let hybrid = self
                .hybrid
                .as_ref()
                .ok_or("This device key package could not be read.")?;
            return crate::keys::open_vault_key_hybrid(sealed, hybrid, vault_id, epoch);
        }
        crate::keys::open_vault_key(sealed, &self.encryption, vault_id)
    }

    #[cfg(any(test, feature = "test-util"))]
    pub fn save_with(&self, path: &Path, protector: &dyn DeviceProtector) -> VaultResult<()> {
        protector.ensure_available()?;
        let mut signing_seed = self.signing.to_bytes();
        let protected_signing = protector.protect(&signing_seed);
        signing_seed.zeroize();

        let mut encryption_secret = self.encryption.secret_bytes();
        let protected_encryption = protector.protect(&encryption_secret);
        encryption_secret.zeroize();

        let protected_hybrid_seed = match &self.hybrid {
            Some(hybrid) => {
                let mut seed = hybrid.seed_bytes();
                let protected = protector.protect(&seed);
                seed.zeroize();
                Some(URL_SAFE_NO_PAD.encode(protected?))
            }
            None => None,
        };
        let stored = StoredIdentity {
            version: if protected_hybrid_seed.is_some() {
                2
            } else {
                1
            },
            device_id: self.device_id.clone(),
            protected_signing_seed: URL_SAFE_NO_PAD.encode(protected_signing?),
            protected_encryption_secret: URL_SAFE_NO_PAD.encode(protected_encryption?),
            protected_hybrid_seed,
        };
        let body = serde_json::to_vec(&stored)
            .map_err(|_| "Sesame could not save the device keys.".to_string())?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|_| "Sesame could not save the device keys.".to_string())?;
        }
        // Atomic write: a crash must not destroy the only copy of these approved keys.
        sesame_core::storage::atomic_replace(path, &body)
            .map_err(|_| "Sesame could not save the device keys.".to_string())
    }

    #[cfg(any(test, feature = "test-util"))]
    pub fn load_with(path: &Path, protector: &dyn DeviceProtector) -> VaultResult<Self> {
        let body = std::fs::read(path)
            .map_err(|_| "Sesame could not read the device keys.".to_string())?;
        Self::load_legacy(&body, protector)
    }

    fn load_legacy(body: &[u8], protector: &dyn DeviceProtector) -> VaultResult<Self> {
        #[derive(Deserialize)]
        struct StoredVersion {
            version: u8,
        }
        let probe: StoredVersion = serde_json::from_slice(body)
            .map_err(|_| "Sesame could not read the device keys.".to_string())?;
        if probe.version == SEALED_VERSION {
            return Err(NEEDS_THE_VAULT_KEY.to_string());
        }
        if probe.version != 1 && probe.version != 2 {
            return Err(WRITTEN_BY_NEWER_BUILD.to_string());
        }
        let stored: StoredIdentity = serde_json::from_slice(body)
            .map_err(|_| "Sesame could not read the device keys.".to_string())?;

        let mut signing_seed = protector.unprotect(
            &URL_SAFE_NO_PAD
                .decode(&stored.protected_signing_seed)
                .map_err(|_| "Sesame could not read the device keys.".to_string())?,
        )?;
        let signing_array: [u8; SIGNING_SEED_BYTES] = signing_seed
            .as_slice()
            .try_into()
            .map_err(|_| "Sesame could not read the device keys.".to_string())?;
        let signing = SigningKey::from_bytes(&signing_array);
        signing_seed.zeroize();

        let mut encryption_secret = protector.unprotect(
            &URL_SAFE_NO_PAD
                .decode(&stored.protected_encryption_secret)
                .map_err(|_| "Sesame could not read the device keys.".to_string())?,
        )?;
        let encryption_array: [u8; X25519_KEY_BYTES] = encryption_secret
            .as_slice()
            .try_into()
            .map_err(|_| "Sesame could not read the device keys.".to_string())?;
        let encryption = EncryptionKeypair::from_secret_bytes(encryption_array);
        encryption_secret.zeroize();

        let hybrid = match (&stored.protected_hybrid_seed, stored.version) {
            (Some(encoded), 2) => {
                let mut seed = protector.unprotect(
                    &URL_SAFE_NO_PAD
                        .decode(encoded)
                        .map_err(|_| "Sesame could not read the device keys.".to_string())?,
                )?;
                let array: [u8; crate::xwing::SEED_BYTES] = seed
                    .as_slice()
                    .try_into()
                    .map_err(|_| "Sesame could not read the device keys.".to_string())?;
                seed.zeroize();
                Some(HybridSecretKey::from_seed(array))
            }
            (None, 1) => None,
            _ => return Err("Sesame could not read the device keys.".to_string()),
        };

        Ok(Self {
            device_id: stored.device_id,
            signing,
            encryption,
            hybrid,
            pinned: None,
            unsealed: true,
        })
    }
    fn secret_bytes(&self) -> Zeroizing<Vec<u8>> {
        let mut bytes = Zeroizing::new(Vec::with_capacity(SIGNING_SEED_BYTES * 3));
        let mut signing = self.signing.to_bytes();
        bytes.extend_from_slice(&signing);
        signing.zeroize();
        let mut encryption = self.encryption.secret_bytes();
        bytes.extend_from_slice(&encryption);
        encryption.zeroize();
        if let Some(hybrid) = &self.hybrid {
            let mut seed = hybrid.seed_bytes();
            bytes.extend_from_slice(&seed);
            seed.zeroize();
        }
        bytes
    }

    fn from_secret_bytes(device_id: String, bytes: &[u8], hybrid: bool) -> VaultResult<Self> {
        const DAMAGED: &str = crate::seal::SEAL_DAMAGED;
        let expected = if hybrid {
            SIGNING_SEED_BYTES + X25519_KEY_BYTES + crate::xwing::SEED_BYTES
        } else {
            SIGNING_SEED_BYTES + X25519_KEY_BYTES
        };
        if bytes.len() != expected {
            return Err(DAMAGED.to_string());
        }
        let mut signing_seed: [u8; SIGNING_SEED_BYTES] = bytes[..SIGNING_SEED_BYTES]
            .try_into()
            .map_err(|_| DAMAGED.to_string())?;
        let signing = SigningKey::from_bytes(&signing_seed);
        signing_seed.zeroize();
        let mut encryption_secret: [u8; X25519_KEY_BYTES] = bytes
            [SIGNING_SEED_BYTES..SIGNING_SEED_BYTES + X25519_KEY_BYTES]
            .try_into()
            .map_err(|_| DAMAGED.to_string())?;
        let encryption = EncryptionKeypair::from_secret_bytes(encryption_secret);
        encryption_secret.zeroize();
        let hybrid = if hybrid {
            let mut seed: [u8; crate::xwing::SEED_BYTES] = bytes
                [SIGNING_SEED_BYTES + X25519_KEY_BYTES..]
                .try_into()
                .map_err(|_| DAMAGED.to_string())?;
            let key = HybridSecretKey::from_seed(seed);
            seed.zeroize();
            Some(key)
        } else {
            None
        };
        Ok(Self {
            device_id,
            signing,
            encryption,
            hybrid,
            pinned: None,
            unsealed: false,
        })
    }

    fn public_part(&self) -> PublicPart {
        PublicPart {
            device_id: self.device_id.clone(),
            signing_key: URL_SAFE_NO_PAD.encode(self.signing_public_key()),
            package_key: URL_SAFE_NO_PAD.encode(self.package_public_key()),
            hybrid: self.hybrid.is_some(),
            pinned: self.pinned.clone(),
        }
    }

    pub fn save_sealed(
        &self,
        path: &Path,
        protector: &dyn DeviceProtector,
        vault_key: &[u8; 32],
    ) -> VaultResult<()> {
        let public = self.public_part();
        let sealed =
            crate::seal::seal(vault_key, SEAL_PURPOSE, &public.aad(), &self.secret_bytes())?;
        write_sealed(path, protector, &public, &[sealed])
    }

    pub fn load_sealed(
        path: &Path,
        protector: &dyn DeviceProtector,
        vault_key: &[u8; 32],
    ) -> VaultResult<Self> {
        let body = std::fs::read(path)
            .map_err(|_| "Sesame could not read the device keys.".to_string())?;
        match read_sealed(&body, protector)? {
            Some((public, seals)) => open_sealed(public, &seals, vault_key),
            None => Self::load_legacy(&body, protector),
        }
    }
}

const SEALED_VERSION: u8 = 3;
const SEAL_PURPOSE: &str = "identity";
const SEAL_AAD_LABEL: &str = "sesame-sync-v3-device-keys";
const NEEDS_THE_VAULT_KEY: &str = "Unlock Sesame to use this device's Sync keys.";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SealedIdentity {
    version: u8,
    device_id: String,
    signing_key: String,
    package_key: String,
    hybrid: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pinned: Option<PinnedList>,
    protected_seals: String,
}

#[derive(Clone)]
struct PublicPart {
    device_id: String,
    signing_key: String,
    package_key: String,
    hybrid: bool,
    pinned: Option<PinnedList>,
}

impl PublicPart {
    fn aad(&self) -> Vec<u8> {
        let mut aad = crate::canonical::Canonical::new(SEAL_AAD_LABEL);
        aad.text(&self.device_id)
            .text(&self.signing_key)
            .text(&self.package_key)
            .number(u64::from(self.hybrid));
        match &self.pinned {
            Some(pinned) => aad
                .number(1)
                .text(&pinned.vault_id)
                .number(pinned.index)
                .text(&pinned.digest),
            None => aad.number(0),
        };
        aad.bytes()
    }
}

fn read_sealed(
    body: &[u8],
    protector: &dyn DeviceProtector,
) -> VaultResult<Option<(PublicPart, Vec<crate::seal::Sealed>)>> {
    #[derive(Deserialize)]
    struct StoredVersion {
        version: u8,
    }
    let probe: StoredVersion = serde_json::from_slice(body)
        .map_err(|_| "Sesame could not read the device keys.".to_string())?;
    if probe.version != SEALED_VERSION {
        if probe.version > SEALED_VERSION {
            return Err(WRITTEN_BY_NEWER_BUILD.to_string());
        }
        return Ok(None);
    }
    let stored: SealedIdentity =
        serde_json::from_slice(body).map_err(|_| crate::seal::SEAL_DAMAGED.to_string())?;
    let protected = URL_SAFE_NO_PAD
        .decode(&stored.protected_seals)
        .map_err(|_| crate::seal::SEAL_DAMAGED.to_string())?;
    let opened = Zeroizing::new(protector.unprotect(&protected)?);
    let seals: Vec<crate::seal::Sealed> =
        serde_json::from_slice(&opened).map_err(|_| crate::seal::SEAL_DAMAGED.to_string())?;
    Ok(Some((
        PublicPart {
            device_id: stored.device_id,
            signing_key: stored.signing_key,
            package_key: stored.package_key,
            hybrid: stored.hybrid,
            pinned: stored.pinned,
        },
        seals,
    )))
}

fn open_sealed(
    public: PublicPart,
    seals: &[crate::seal::Sealed],
    vault_key: &[u8; 32],
) -> VaultResult<DeviceIdentity> {
    let secrets = crate::seal::open(seals, vault_key, SEAL_PURPOSE, &public.aad())?;
    let mut identity =
        DeviceIdentity::from_secret_bytes(public.device_id.clone(), &secrets, public.hybrid)?;
    identity.pinned = public.pinned.clone();
    let derived = identity.public_part();
    if derived.signing_key != public.signing_key || derived.package_key != public.package_key {
        return Err(crate::seal::SEAL_DAMAGED.to_string());
    }
    Ok(identity)
}

fn write_sealed(
    path: &Path,
    protector: &dyn DeviceProtector,
    public: &PublicPart,
    seals: &[crate::seal::Sealed],
) -> VaultResult<()> {
    protector.ensure_available()?;
    let listed = Zeroizing::new(
        serde_json::to_vec(seals)
            .map_err(|_| "Sesame could not save the device keys.".to_string())?,
    );
    let stored = SealedIdentity {
        version: SEALED_VERSION,
        device_id: public.device_id.clone(),
        signing_key: public.signing_key.clone(),
        package_key: public.package_key.clone(),
        hybrid: public.hybrid,
        pinned: public.pinned.clone(),
        protected_seals: URL_SAFE_NO_PAD.encode(protector.protect(&listed)?),
    };
    let body = serde_json::to_vec(&stored)
        .map_err(|_| "Sesame could not save the device keys.".to_string())?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|_| "Sesame could not save the device keys.".to_string())?;
    }
    sesame_core::storage::atomic_replace(path, &body)
        .map_err(|_| "Sesame could not save the device keys.".to_string())
}

pub fn add_seal(
    path: &Path,
    protector: &dyn DeviceProtector,
    current_key: &[u8; 32],
    next_key: &[u8; 32],
) -> VaultResult<()> {
    let body =
        std::fs::read(path).map_err(|_| "Sesame could not read the device keys.".to_string())?;
    let Some((stored, stored_seals)) = read_sealed(&body, protector)? else {
        return Ok(());
    };
    let identity = open_sealed(stored, &stored_seals, current_key)?;
    let public = identity.public_part();
    let secrets = identity.secret_bytes();
    let aad = public.aad();
    let mut seals = vec![crate::seal::seal(
        current_key,
        SEAL_PURPOSE,
        &aad,
        &secrets,
    )?];
    if crate::seal::seal_id(next_key) != crate::seal::seal_id(current_key) {
        seals.push(crate::seal::seal(next_key, SEAL_PURPOSE, &aad, &secrets)?);
    }
    write_sealed(path, protector, &public, &seals)
}

pub fn keep_seal_for(
    path: &Path,
    protector: &dyn DeviceProtector,
    vault_key: &[u8; 32],
) -> VaultResult<()> {
    let body = match std::fs::read(path) {
        Ok(body) => body,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(_) => return Err("Sesame could not read the device keys.".to_string()),
    };
    let Some((public, mut seals)) = read_sealed(&body, protector)? else {
        return Ok(());
    };
    if seals.len() < 2 || !crate::seal::holds(&seals, vault_key) {
        return Ok(());
    }
    open_sealed(public.clone(), &seals, vault_key)?;
    crate::seal::keep_only(&mut seals, vault_key);
    write_sealed(path, protector, &public, &seals)
}

pub fn pin_list(
    path: &Path,
    protector: &dyn DeviceProtector,
    vault_key: &[u8; 32],
    list: &crate::devicelist::DeviceList,
) -> VaultResult<bool> {
    let body =
        std::fs::read(path).map_err(|_| "Sesame could not read the device keys.".to_string())?;
    let Some((public, seals)) = read_sealed(&body, protector)? else {
        return Ok(false);
    };
    if seals.len() != 1 {
        return Ok(false);
    }
    let mut identity = open_sealed(public, &seals, vault_key)?;
    identity.pin_list(list);
    identity.save_sealed(path, protector, vault_key)?;
    Ok(true)
}

pub fn migrate(
    path: &Path,
    protector: &dyn DeviceProtector,
    vault_key: &[u8; 32],
    list: Option<&crate::devicelist::DeviceList>,
) -> VaultResult<bool> {
    let body = match std::fs::read(path) {
        Ok(body) => body,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(_) => return Err("Sesame could not read the device keys.".to_string()),
    };
    if read_sealed(&body, protector)?.is_some() {
        keep_seal_for(path, protector, vault_key)?;
        return Ok(false);
    }
    let mut legacy = DeviceIdentity::load_legacy(&body, protector)?;
    if let Some(list) = list {
        legacy.pin_list(list);
    }
    legacy.save_sealed(path, protector, vault_key)?;
    let sealed = DeviceIdentity::load_sealed(path, protector, vault_key)?;
    if sealed.public_part().package_key != legacy.public_part().package_key
        || sealed.public_part().signing_key != legacy.public_part().signing_key
    {
        return Err(crate::seal::SEAL_DAMAGED.to_string());
    }
    Ok(true)
}

pub fn load_or_create_sealed(
    path: &Path,
    protector: &dyn DeviceProtector,
    vault_key: &[u8; 32],
) -> VaultResult<DeviceIdentity> {
    if path.exists() {
        return DeviceIdentity::load_sealed(path, protector, vault_key);
    }
    let generated = DeviceIdentity::generate()?;
    generated.save_sealed(path, protector, vault_key)?;
    Ok(generated)
}

/// The keys are useless after revocation and must not linger.
pub fn forget(path: &Path) -> VaultResult<()> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err("Sesame could not remove the device keys.".to_string()),
    }
}

pub fn identity_path(app_local_data_dir: &Path) -> PathBuf {
    app_local_data_dir.join(IDENTITY_FILE_NAME)
}

/// Opaque 16-byte identifier; the service must not relate it to the vault.
pub fn random_opaque_id() -> VaultResult<String> {
    let mut raw = [0u8; OPAQUE_ID_BYTES];
    SysRng
        .try_fill_bytes(&mut raw)
        .map_err(|_| "Sesame could not generate a device identifier.".to_string())?;
    Ok(URL_SAFE_NO_PAD.encode(raw))
}

#[cfg(test)]
mod hybrid_tests {
    use super::*;
    use crate::keys::{seal_vault_key, seal_vault_key_hybrid};
    use crate::test_support::{scratch_dir, TestProtector};
    use crate::xwing::PUBLIC_KEY_BYTES;

    const KEY: [u8; 32] = [21u8; 32];

    fn scratch(name: &str) -> PathBuf {
        identity_path(&scratch_dir("sesame-identity", name))
    }

    #[test]
    fn a_new_identity_publishes_its_hybrid_key() {
        let identity = DeviceIdentity::generate().expect("identity");
        assert_eq!(identity.package_public_key().len(), PUBLIC_KEY_BYTES);
        assert!(identity.has_hybrid_key());
    }

    #[test]
    fn a_saved_hybrid_identity_loads_with_the_same_public_key_and_opens_packages() {
        let path = scratch("round-trip");
        let identity = DeviceIdentity::generate().expect("identity");
        identity.save_with(&path, &TestProtector).expect("saved");
        let loaded = DeviceIdentity::load_with(&path, &TestProtector).expect("loaded");
        assert_eq!(loaded.package_public_key(), identity.package_public_key());
        let sealed = seal_vault_key_hybrid(
            &[9u8; 32],
            &identity.package_public_key(),
            "vaultAAAAAAAAAAAA01",
            3,
        )
        .expect("sealed");
        assert_eq!(
            loaded
                .open_key_package(&sealed, "vaultAAAAAAAAAAAA01", 3)
                .expect("opened"),
            vec![9u8; 32]
        );
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn an_older_identity_file_without_a_hybrid_key_still_loads_and_publishes_its_classical_key() {
        let path = scratch("older");
        let identity = DeviceIdentity::generate()
            .expect("identity")
            .without_hybrid_key();
        identity.save_with(&path, &TestProtector).expect("saved");
        let body: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(body["version"], 1);
        assert!(body.get("protected_hybrid_seed").is_none());
        let loaded = DeviceIdentity::load_with(&path, &TestProtector).expect("loaded");
        assert!(!loaded.has_hybrid_key());
        assert_eq!(loaded.package_public_key().len(), X25519_KEY_BYTES);
        let sealed = seal_vault_key(
            &[9u8; 32],
            &loaded.encryption_public_key(),
            "vaultAAAAAAAAAAAA01",
        )
        .expect("sealed");
        assert_eq!(
            loaded
                .open_key_package(&sealed, "vaultAAAAAAAAAAAA01", 3)
                .expect("opened"),
            vec![9u8; 32]
        );
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_hybrid_identity_file_is_marked_with_a_newer_version_that_an_older_build_refuses() {
        let path = scratch("version");
        DeviceIdentity::generate()
            .expect("identity")
            .save_with(&path, &TestProtector)
            .expect("saved");
        let body: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(body["version"], 2);
        assert!(body.get("protected_hybrid_seed").is_some());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_classical_only_identity_refuses_a_hybrid_package_and_a_hybrid_one_still_reads_a_classical_one(
    ) {
        let classical_only = DeviceIdentity::generate()
            .expect("identity")
            .without_hybrid_key();
        let hybrid = DeviceIdentity::generate().expect("identity");
        let sealed = seal_vault_key_hybrid(
            &[9u8; 32],
            &hybrid.package_public_key(),
            "vaultAAAAAAAAAAAA01",
            1,
        )
        .expect("sealed");
        assert!(classical_only
            .open_key_package(&sealed, "vaultAAAAAAAAAAAA01", 1)
            .is_err());
        let classical = seal_vault_key(
            &[9u8; 32],
            &hybrid.encryption_public_key(),
            "vaultAAAAAAAAAAAA01",
        )
        .expect("sealed");
        assert!(hybrid
            .open_key_package(&classical, "vaultAAAAAAAAAAAA01", 1)
            .is_ok());
    }

    #[test]
    fn a_hybrid_package_for_the_wrong_epoch_does_not_open() {
        let identity = DeviceIdentity::generate().expect("identity");
        let sealed = seal_vault_key_hybrid(
            &[9u8; 32],
            &identity.package_public_key(),
            "vaultAAAAAAAAAAAA01",
            2,
        )
        .expect("sealed");
        assert!(identity
            .open_key_package(&sealed, "vaultAAAAAAAAAAAA01", 3)
            .is_err());
    }

    fn rewritten(path: &Path, change: impl FnOnce(&mut serde_json::Value)) {
        let mut body: serde_json::Value =
            serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        change(&mut body);
        std::fs::write(path, serde_json::to_vec(&body).unwrap()).unwrap();
    }

    #[test]
    fn an_identity_file_this_build_does_not_understand_is_refused_and_left_untouched() {
        let path = scratch("unknown");
        DeviceIdentity::generate()
            .expect("identity")
            .save_with(&path, &TestProtector)
            .expect("saved");
        rewritten(&path, |body| body["version"] = serde_json::json!(4));
        let before = std::fs::read(&path).unwrap();
        assert!(DeviceIdentity::load_with(&path, &TestProtector).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), before);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn the_version_and_the_hybrid_seed_must_agree() {
        let path = scratch("agree");
        DeviceIdentity::generate()
            .expect("identity")
            .save_with(&path, &TestProtector)
            .expect("saved");
        rewritten(&path, |body| {
            body.as_object_mut()
                .unwrap()
                .remove("protected_hybrid_seed");
        });
        assert!(
            DeviceIdentity::load_with(&path, &TestProtector).is_err(),
            "version 2 without a seed"
        );

        DeviceIdentity::generate()
            .expect("identity")
            .save_with(&path, &TestProtector)
            .expect("saved");
        rewritten(&path, |body| body["version"] = serde_json::json!(1));
        assert!(
            DeviceIdentity::load_with(&path, &TestProtector).is_err(),
            "version 1 with a seed"
        );

        DeviceIdentity::generate()
            .expect("identity")
            .save_with(&path, &TestProtector)
            .expect("saved");
        for seed in ["", "AAAA", "not base64!"] {
            rewritten(&path, |body| {
                body["protected_hybrid_seed"] = serde_json::json!(seed)
            });
            assert!(
                DeviceIdentity::load_with(&path, &TestProtector).is_err(),
                "seed {seed:?}"
            );
        }
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_copied_identity_file_restores_the_same_device_and_keys() {
        let path = scratch("restore");
        let identity = DeviceIdentity::generate().expect("identity");
        identity.save_with(&path, &TestProtector).expect("saved");
        let restored = path.with_file_name("restored.sesame");
        std::fs::copy(&path, &restored).unwrap();
        forget(&path).expect("forgotten");
        assert!(DeviceIdentity::load_with(&path, &TestProtector).is_err());
        let loaded = DeviceIdentity::load_with(&restored, &TestProtector).expect("restored");
        assert_eq!(loaded.device_id, identity.device_id);
        assert_eq!(loaded.package_public_key(), identity.package_public_key());
        assert_eq!(loaded.signing_public_key(), identity.signing_public_key());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_device_that_forgot_its_keys_and_pairs_again_gets_a_new_device_and_a_new_hybrid_key() {
        let path = scratch("forget");
        let first = DeviceIdentity::generate()
            .expect("identity")
            .without_hybrid_key();
        first.save_with(&path, &TestProtector).expect("saved");
        assert_eq!(
            DeviceIdentity::load_with(&path, &TestProtector)
                .expect("loaded")
                .package_public_key()
                .len(),
            X25519_KEY_BYTES
        );
        forget(&path).expect("forgotten");
        forget(&path).expect("forgetting twice is fine");
        assert!(!path.exists());
        let second = DeviceIdentity::generate().expect("identity");
        second.save_with(&path, &TestProtector).expect("saved");
        let loaded = DeviceIdentity::load_with(&path, &TestProtector).expect("loaded");
        assert_ne!(loaded.device_id, first.device_id);
        assert_ne!(loaded.signing_public_key(), first.signing_public_key());
        assert_eq!(loaded.package_public_key().len(), PUBLIC_KEY_BYTES);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn setup_keeps_every_existing_file_and_creates_keys_only_where_there_are_none() {
        let path = scratch("load-or-create");
        let created = load_or_create_sealed(&path, &TestProtector, &KEY).expect("created");
        assert!(created.has_hybrid_key());
        assert_eq!(
            load_or_create_sealed(&path, &TestProtector, &KEY)
                .expect("loaded")
                .device_id,
            created.device_id
        );

        rewritten(&path, |body| body["version"] = serde_json::json!(4));
        let before = std::fs::read(&path).unwrap();
        assert_eq!(
            load_or_create_sealed(&path, &TestProtector, &KEY)
                .err()
                .as_deref(),
            Some(WRITTEN_BY_NEWER_BUILD)
        );
        assert_eq!(std::fs::read(&path).unwrap(), before);

        std::fs::write(&path, b"damaged").unwrap();
        let before = std::fs::read(&path).unwrap();
        assert!(load_or_create_sealed(&path, &TestProtector, &KEY).is_err());
        assert_eq!(
            std::fs::read(&path).unwrap(),
            before,
            "a damaged file is kept"
        );
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn an_older_identity_gains_a_hybrid_key_once_keeps_its_older_key_and_saves_as_version_two() {
        let path = scratch("upgrade");
        let older = DeviceIdentity::generate()
            .expect("identity")
            .without_hybrid_key();
        let classical_public = older.package_public_key();
        older.save_with(&path, &TestProtector).expect("saved");
        let loaded = DeviceIdentity::load_with(&path, &TestProtector).expect("loaded");
        let upgraded = loaded.with_hybrid_key().expect("hybrid");
        let hybrid_public = upgraded.package_public_key();
        assert_eq!(hybrid_public.len(), PUBLIC_KEY_BYTES);
        let again = upgraded.with_hybrid_key().expect("hybrid");
        assert_eq!(again.package_public_key(), hybrid_public);
        again.save_with(&path, &TestProtector).expect("saved");

        let body: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(body["version"], 2);
        let reloaded = DeviceIdentity::load_with(&path, &TestProtector).expect("reloaded");
        assert_eq!(reloaded.package_public_key(), hybrid_public);
        assert_eq!(reloaded.device_id, older.device_id);
        assert_eq!(reloaded.signing_public_key(), older.signing_public_key());

        let sealed_before = seal_vault_key(
            &[9u8; 32],
            &classical_public.as_slice().try_into().unwrap(),
            "vaultAAAAAAAAAAAA01",
        )
        .expect("sealed");
        assert_eq!(
            reloaded
                .open_key_package(&sealed_before, "vaultAAAAAAAAAAAA01", 1)
                .expect("a package sealed to the older key still opens"),
            vec![9u8; 32]
        );
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}

#[cfg(test)]
mod sealed_tests {
    use super::*;
    use crate::keys::seal_vault_key_hybrid;
    use crate::test_support::{scratch_dir, TestProtector};

    const OLD: [u8; 32] = [31u8; 32];
    const NEW: [u8; 32] = [32u8; 32];
    const VAULT: &str = "vaultAAAAAAAAAAAA01";

    fn scratch(name: &str) -> PathBuf {
        identity_path(&scratch_dir("sesame-sealed-identity", name))
    }

    fn contains(haystack: &[u8], needle: &[u8]) -> bool {
        haystack
            .windows(needle.len())
            .any(|window| window == needle)
    }

    fn opens_packages(identity: &DeviceIdentity, original: &DeviceIdentity) {
        let sealed =
            seal_vault_key_hybrid(&[9u8; 32], &original.package_public_key(), VAULT, 2).unwrap();
        assert_eq!(
            identity
                .open_key_package(&sealed, VAULT, 2)
                .expect("opened"),
            vec![9u8; 32]
        );
        let entry = crate::engine::create_entry(identity, VAULT, "label");
        let check = crate::engine::create_entry(original, VAULT, "label");
        assert_eq!(entry.signature, check.signature, "the same signing key");
    }

    #[test]
    fn a_sealed_identity_keeps_no_secret_that_the_device_protector_alone_opens() {
        let path = scratch("no-secret");
        let identity = DeviceIdentity::generate().expect("identity");
        identity
            .save_sealed(&path, &TestProtector, &OLD)
            .expect("saved");
        let body: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(body["version"], 3);
        let unprotected = TestProtector
            .unprotect(
                &URL_SAFE_NO_PAD
                    .decode(body["protected_seals"].as_str().unwrap())
                    .unwrap(),
            )
            .unwrap();
        let seals: Vec<crate::seal::Sealed> = serde_json::from_slice(&unprotected).unwrap();
        let mut whole = [std::fs::read(&path).unwrap(), unprotected].concat();
        for sealed in &seals {
            whole.extend(URL_SAFE_NO_PAD.decode(&sealed.ciphertext).unwrap());
        }
        for secret in identity.secret_bytes().chunks(32) {
            assert!(!contains(&whole, secret), "a secret is readable");
            assert!(
                !contains(&whole, URL_SAFE_NO_PAD.encode(secret).as_bytes()),
                "a secret is readable as text"
            );
        }
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_sealed_identity_opens_with_its_vault_key_and_works_as_before() {
        let path = scratch("opens");
        let identity = DeviceIdentity::generate().expect("identity");
        identity
            .save_sealed(&path, &TestProtector, &OLD)
            .expect("saved");
        let loaded = DeviceIdentity::load_sealed(&path, &TestProtector, &OLD).expect("loaded");
        assert_eq!(loaded.device_id, identity.device_id);
        assert_eq!(loaded.package_public_key(), identity.package_public_key());
        assert_eq!(loaded.signing_public_key(), identity.signing_public_key());
        opens_packages(&loaded, &identity);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn another_vault_key_is_refused_and_the_file_is_kept() {
        let path = scratch("other-key");
        DeviceIdentity::generate()
            .expect("identity")
            .save_sealed(&path, &TestProtector, &OLD)
            .expect("saved");
        let before = std::fs::read(&path).unwrap();
        assert_eq!(
            DeviceIdentity::load_sealed(&path, &TestProtector, &NEW)
                .err()
                .as_deref(),
            Some(crate::seal::SEALED_FOR_ANOTHER_KEY)
        );
        assert_eq!(
            load_or_create_sealed(&path, &TestProtector, &NEW)
                .err()
                .as_deref(),
            Some(crate::seal::SEALED_FOR_ANOTHER_KEY)
        );
        assert_eq!(std::fs::read(&path).unwrap(), before);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    fn rewritten(path: &Path, change: impl FnOnce(&mut serde_json::Value)) {
        let mut body: serde_json::Value =
            serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        change(&mut body);
        std::fs::write(path, serde_json::to_vec(&body).unwrap()).unwrap();
    }

    #[test]
    fn a_changed_seal_or_public_key_is_refused_and_nothing_is_made_in_its_place() {
        let path = scratch("changed");
        let identity = DeviceIdentity::generate().expect("identity");
        let other = DeviceIdentity::generate().expect("other");
        for change in [
            Box::new(|body: &mut serde_json::Value| {
                body["signing_key"] =
                    serde_json::json!(URL_SAFE_NO_PAD.encode(other.signing_public_key()))
            }) as Box<dyn Fn(&mut serde_json::Value)>,
            Box::new(|body: &mut serde_json::Value| {
                body["package_key"] =
                    serde_json::json!(URL_SAFE_NO_PAD.encode(other.package_public_key()))
            }),
            Box::new(|body: &mut serde_json::Value| {
                body["device_id"] = serde_json::json!("deviceZZZZZZZZZZZZ99")
            }),
            Box::new(|body: &mut serde_json::Value| body["hybrid"] = serde_json::json!(false)),
            Box::new(|body: &mut serde_json::Value| {
                body["protected_seals"] = serde_json::json!("AAAA")
            }),
        ] {
            identity
                .save_sealed(&path, &TestProtector, &OLD)
                .expect("saved");
            rewritten(&path, |body| change(body));
            let before = std::fs::read(&path).unwrap();
            assert!(DeviceIdentity::load_sealed(&path, &TestProtector, &OLD).is_err());
            assert!(load_or_create_sealed(&path, &TestProtector, &OLD).is_err());
            assert_eq!(std::fs::read(&path).unwrap(), before);
        }
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_seal_whose_keys_do_not_match_its_public_keys_is_refused() {
        let path = scratch("mismatch");
        let identity = DeviceIdentity::generate().expect("identity");
        let other = DeviceIdentity::generate().expect("other");
        let public = PublicPart {
            device_id: identity.device_id.clone(),
            ..other.public_part()
        };
        let seals =
            vec![
                crate::seal::seal(&OLD, SEAL_PURPOSE, &public.aad(), &identity.secret_bytes())
                    .expect("sealed"),
            ];
        write_sealed(&path, &TestProtector, &public, &seals).expect("written");
        let before = std::fs::read(&path).unwrap();
        assert_eq!(
            DeviceIdentity::load_sealed(&path, &TestProtector, &OLD)
                .err()
                .as_deref(),
            Some(crate::seal::SEAL_DAMAGED)
        );
        assert!(load_or_create_sealed(&path, &TestProtector, &OLD).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), before);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn the_device_id_and_public_keys_read_without_any_key() {
        let path = scratch("public");
        let identity = DeviceIdentity::generate().expect("identity");
        identity
            .save_sealed(&path, &TestProtector, &OLD)
            .expect("saved");
        let body: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(body["device_id"], identity.device_id.as_str());
        assert_eq!(
            body["signing_key"],
            URL_SAFE_NO_PAD
                .encode(identity.signing_public_key())
                .as_str()
        );
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_second_seal_opens_with_the_next_key_and_the_old_one_goes_once_the_next_is_in_use() {
        let path = scratch("reseal");
        let identity = DeviceIdentity::generate().expect("identity");
        identity
            .save_sealed(&path, &TestProtector, &OLD)
            .expect("saved");

        add_seal(&path, &TestProtector, &OLD, &NEW).expect("second seal");
        assert!(DeviceIdentity::load_sealed(&path, &TestProtector, &OLD).is_ok());
        let next = DeviceIdentity::load_sealed(&path, &TestProtector, &NEW).expect("next key");
        opens_packages(&next, &identity);

        keep_seal_for(&path, &TestProtector, &NEW).expect("cleaned");
        assert!(DeviceIdentity::load_sealed(&path, &TestProtector, &NEW).is_ok());
        assert_eq!(
            DeviceIdentity::load_sealed(&path, &TestProtector, &OLD)
                .err()
                .as_deref(),
            Some(crate::seal::SEALED_FOR_ANOTHER_KEY)
        );
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_key_change_that_never_committed_leaves_the_old_seal_and_drops_the_extra_one() {
        let path = scratch("uncommitted");
        DeviceIdentity::generate()
            .expect("identity")
            .save_sealed(&path, &TestProtector, &OLD)
            .expect("saved");
        add_seal(&path, &TestProtector, &OLD, &NEW).expect("second seal");

        migrate(&path, &TestProtector, &OLD, None).expect("next unlock");

        assert!(DeviceIdentity::load_sealed(&path, &TestProtector, &OLD).is_ok());
        assert!(DeviceIdentity::load_sealed(&path, &TestProtector, &NEW).is_err());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_version_two_identity_moves_to_a_seal_with_the_same_keys() {
        let path = scratch("migrate-two");
        let identity = DeviceIdentity::generate().expect("identity");
        identity.save_with(&path, &TestProtector).expect("legacy");
        assert!(DeviceIdentity::load_sealed(&path, &TestProtector, &OLD).is_ok());

        assert_eq!(migrate(&path, &TestProtector, &OLD, None), Ok(true));

        let body: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(body["version"], 3);
        let loaded = DeviceIdentity::load_sealed(&path, &TestProtector, &OLD).expect("loaded");
        opens_packages(&loaded, &identity);
        assert_eq!(loaded.device_id, identity.device_id);
        assert_eq!(migrate(&path, &TestProtector, &OLD, None), Ok(false));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_version_one_identity_moves_over_and_still_has_no_hybrid_key() {
        let path = scratch("migrate-one");
        let identity = DeviceIdentity::generate()
            .expect("identity")
            .without_hybrid_key();
        identity.save_with(&path, &TestProtector).expect("legacy");

        assert_eq!(migrate(&path, &TestProtector, &OLD, None), Ok(true));

        let loaded = DeviceIdentity::load_sealed(&path, &TestProtector, &OLD).expect("loaded");
        assert!(!loaded.has_hybrid_key());
        assert_eq!(loaded.package_public_key(), identity.package_public_key());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_migration_that_cannot_write_keeps_the_old_file_for_the_next_unlock() {
        let directory = scratch_dir("sesame-sealed-identity", "blocked");
        let path = identity_path(&directory);
        let identity = DeviceIdentity::generate().expect("identity");
        identity.save_with(&path, &TestProtector).expect("legacy");
        let before = std::fs::read(&path).unwrap();
        let blocked = directory.join("blocked");
        std::fs::create_dir_all(&blocked).unwrap();
        let moved = blocked.join(IDENTITY_FILE_NAME);
        std::fs::copy(&path, &moved).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&blocked, std::fs::Permissions::from_mode(0o555)).unwrap();
        }
        let refused = migrate(&moved, &TestProtector, &OLD, None);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&blocked, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        assert!(refused.is_err());
        assert_eq!(std::fs::read(&moved).unwrap(), before);
        assert!(DeviceIdentity::load_sealed(&moved, &TestProtector, &OLD).is_ok());
        assert_eq!(migrate(&moved, &TestProtector, &OLD, None), Ok(true));
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn the_sealed_file_carries_a_version_the_older_loader_refuses() {
        let path = scratch("older-build");
        DeviceIdentity::generate()
            .expect("identity")
            .save_sealed(&path, &TestProtector, &OLD)
            .expect("saved");
        let body: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let version = body["version"].as_u64().unwrap();
        assert!(version != 1 && version != 2);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}
