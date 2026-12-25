use std::path::{Path, PathBuf};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use serde::{Deserialize, Serialize};
#[cfg(any(test, feature = "test-util"))]
use zeroize::Zeroize;
use zeroize::Zeroizing;

use super::devicelist::{DeviceList, DeviceListEntry};
use super::key_change::PreparedRecovery;
use super::request::KeyPackageV3;
use crate::DeviceProtector;
use sesame_core::key_bytes::KeyBytes;
use sesame_core::VaultResult;

pub const JOURNAL_FILE_NAME: &str = "sync-rekey-journal.sesame";
#[cfg(any(test, feature = "test-util"))]
const JOURNAL_VERSION: u8 = 1;
const SEALED_JOURNAL_VERSION: u8 = 2;
const PURPOSE_ADOPTION: &str = "adoption";
const PURPOSE_JOIN: &str = "join";
const SEAL_PURPOSE: &str = "journal";
const SEAL_AAD_LABEL: &str = "sesame-sync-v3-journal";
const UNREADABLE: &str = "Sesame could not read the saved vault key change.";

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StoredJournal {
    version: u8,
    vault_id: String,
    entry_index: u64,
    entry_digest: String,
    base_head_digest: String,
    epoch_after: u64,
    created_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    protected_key: Option<String>,
    #[serde(default)]
    recovery: Option<PreparedRecovery>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    purpose: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    package_digest: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    adopted_payload_digest: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    prospective_payload_digest: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    protected_recovery_kit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    protected_seals: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Adopt,
    Discard,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    Rekey,
    Adoption,
    Join,
}

pub struct Journal {
    pub vault_id: String,
    pub entry_index: u64,
    pub entry_digest: String,
    pub base_head_digest: String,
    pub epoch_after: u64,
    pub created_at: u64,
    pub recovery: Option<PreparedRecovery>,
    pub purpose: Purpose,
    pub package_digest: Option<String>,
    pub adopted_payload_digest: Option<String>,
    pub prospective_payload_digest: Option<String>,
    recovery_kit: Option<Zeroizing<String>>,
    key: KeyBytes,
}

pub fn journal_path(app_local_data_dir: &Path) -> PathBuf {
    app_local_data_dir.join(JOURNAL_FILE_NAME)
}

pub fn is_pending(path: &Path) -> bool {
    path.exists()
}

pub fn forget(path: &Path) -> VaultResult<()> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err("Sesame could not remove the saved vault key change.".to_string()),
    }
}

impl Journal {
    pub fn new(
        entry: &DeviceListEntry,
        base_head_digest: &str,
        key: &[u8; 32],
        recovery: PreparedRecovery,
        created_at: u64,
    ) -> Self {
        Self {
            vault_id: entry.vault_id.clone(),
            entry_index: entry.index,
            entry_digest: entry.digest(),
            base_head_digest: base_head_digest.to_string(),
            epoch_after: entry.epoch_after,
            created_at,
            recovery: Some(recovery),
            purpose: Purpose::Rekey,
            package_digest: None,
            adopted_payload_digest: None,
            prospective_payload_digest: None,
            recovery_kit: None,
            key: KeyBytes::copy_of(key),
        }
    }

    pub fn for_adoption(
        package: &KeyPackageV3,
        list: &DeviceList,
        key: &[u8; 32],
        recovery: PreparedRecovery,
        recovery_kit: String,
        prospective_payload_digest: Option<&str>,
        created_at: u64,
    ) -> VaultResult<Self> {
        let entry_index = list
            .index_of_digest(&package.entry_digest)
            .ok_or_else(|| "Sesame could not save the vault key change.".to_string())?;
        Ok(Self {
            vault_id: package.vault_id.clone(),
            entry_index,
            entry_digest: package.entry_digest.clone(),
            base_head_digest: list.head_digest().to_string(),
            epoch_after: package.vault_epoch,
            created_at,
            recovery: Some(recovery),
            purpose: Purpose::Adoption,
            package_digest: Some(package.digest()),
            adopted_payload_digest: None,
            prospective_payload_digest: prospective_payload_digest.map(str::to_string),
            recovery_kit: Some(Zeroizing::new(recovery_kit)),
            key: KeyBytes::copy_of(key),
        })
    }

    pub fn for_join(
        package: &KeyPackageV3,
        list: &DeviceList,
        key: &[u8; 32],
        recovery: PreparedRecovery,
        recovery_kit: String,
        created_at: u64,
    ) -> VaultResult<Self> {
        let mut journal =
            Self::for_adoption(package, list, key, recovery, recovery_kit, None, created_at)?;
        journal.purpose = Purpose::Join;
        Ok(journal)
    }

    fn purpose_text(&self) -> Option<&'static str> {
        match self.purpose {
            Purpose::Rekey => None,
            Purpose::Adoption => Some(PURPOSE_ADOPTION),
            Purpose::Join => Some(PURPOSE_JOIN),
        }
    }

    fn seal_aad(stored: &StoredJournal) -> Vec<u8> {
        let mut aad = crate::canonical::Canonical::new(SEAL_AAD_LABEL);
        aad.text(&stored.vault_id)
            .text(&stored.entry_digest)
            .number(stored.epoch_after)
            .text(stored.purpose.as_deref().unwrap_or_default())
            .number(stored.entry_index)
            .text(&stored.base_head_digest)
            .text(stored.package_digest.as_deref().unwrap_or_default());
        match &stored.recovery {
            Some(recovery) => aad
                .number(1)
                .text(&recovery.wrap.nonce)
                .text(&recovery.wrap.ciphertext)
                .text(&recovery.kdf.algorithm)
                .text(&recovery.kdf.salt)
                .number(u64::from(recovery.kdf.memory_kib))
                .number(u64::from(recovery.kdf.iterations))
                .number(u64::from(recovery.kdf.parallelism)),
            None => aad.number(0),
        };
        aad.bytes()
    }

    fn sealed_secrets(&self) -> Zeroizing<Vec<u8>> {
        let mut bytes = Zeroizing::new(Vec::with_capacity(64));
        bytes.extend_from_slice(self.key.as_slice());
        if let Some(kit) = &self.recovery_kit {
            bytes.extend_from_slice(kit.as_bytes());
        }
        bytes
    }

    fn stored_facts(&self) -> StoredJournal {
        StoredJournal {
            version: SEALED_JOURNAL_VERSION,
            vault_id: self.vault_id.clone(),
            entry_index: self.entry_index,
            entry_digest: self.entry_digest.clone(),
            base_head_digest: self.base_head_digest.clone(),
            epoch_after: self.epoch_after,
            created_at: self.created_at,
            protected_key: None,
            recovery: self.recovery.clone(),
            purpose: self.purpose_text().map(str::to_string),
            package_digest: self.package_digest.clone(),
            adopted_payload_digest: self.adopted_payload_digest.clone(),
            prospective_payload_digest: self.prospective_payload_digest.clone(),
            protected_recovery_kit: None,
            protected_seals: None,
        }
    }

    pub fn save_sealed_with(
        &self,
        path: &Path,
        protector: &dyn DeviceProtector,
        session_key: &[u8; 32],
    ) -> VaultResult<()> {
        protector.ensure_available()?;
        let mut stored = self.stored_facts();
        let aad = Self::seal_aad(&stored);
        let secrets = self.sealed_secrets();
        let mut seals = vec![crate::seal::seal(
            session_key,
            SEAL_PURPOSE,
            &aad,
            &secrets,
        )?];
        if crate::seal::seal_id(&self.key) != crate::seal::seal_id(session_key) {
            seals.push(crate::seal::seal(&self.key, SEAL_PURPOSE, &aad, &secrets)?);
        }
        let listed = Zeroizing::new(
            serde_json::to_vec(&seals)
                .map_err(|_| "Sesame could not save the vault key change.".to_string())?,
        );
        stored.protected_seals = Some(URL_SAFE_NO_PAD.encode(protector.protect(&listed)?));
        let body = serde_json::to_vec(&stored)
            .map_err(|_| "Sesame could not save the vault key change.".to_string())?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|_| "Sesame could not save the vault key change.".to_string())?;
        }
        sesame_core::storage::atomic_replace(path, &body)
            .map_err(|_| "Sesame could not save the vault key change.".to_string())
    }

    pub fn load_sealed_with(
        path: &Path,
        protector: &dyn DeviceProtector,
        session_key: &[u8; 32],
    ) -> VaultResult<Self> {
        let body = std::fs::read(path).map_err(|_| UNREADABLE.to_string())?;
        let stored: StoredJournal =
            serde_json::from_slice(&body).map_err(|_| UNREADABLE.to_string())?;
        if stored.version != SEALED_JOURNAL_VERSION
            || stored.protected_key.is_some()
            || stored.protected_recovery_kit.is_some()
        {
            return Err(UNREADABLE.to_string());
        }
        let purpose = Self::checked_purpose(&stored)?;
        let protected = URL_SAFE_NO_PAD
            .decode(stored.protected_seals.as_deref().ok_or(UNREADABLE)?)
            .map_err(|_| UNREADABLE.to_string())?;
        let listed = Zeroizing::new(
            protector
                .unprotect(&protected)
                .map_err(|_| UNREADABLE.to_string())?,
        );
        let seals: Vec<crate::seal::Sealed> =
            serde_json::from_slice(&listed).map_err(|_| UNREADABLE.to_string())?;
        let aad = Self::seal_aad(&stored);
        let secrets = crate::seal::open(&seals, session_key, SEAL_PURPOSE, &aad)?;
        if secrets.len() < 32 {
            return Err(UNREADABLE.to_string());
        }
        let key = KeyBytes::from_slice(&secrets[..32]).ok_or_else(|| UNREADABLE.to_string())?;
        let recovery_kit = if secrets.len() > 32 {
            let text = std::str::from_utf8(&secrets[32..]).map_err(|_| UNREADABLE.to_string())?;
            Some(Zeroizing::new(text.to_string()))
        } else {
            None
        };
        if purpose != Purpose::Rekey && recovery_kit.is_none() {
            return Err(UNREADABLE.to_string());
        }
        Ok(Self {
            vault_id: stored.vault_id,
            entry_index: stored.entry_index,
            entry_digest: stored.entry_digest,
            base_head_digest: stored.base_head_digest,
            epoch_after: stored.epoch_after,
            created_at: stored.created_at,
            recovery: stored.recovery,
            purpose,
            package_digest: stored.package_digest,
            adopted_payload_digest: stored.adopted_payload_digest,
            prospective_payload_digest: stored.prospective_payload_digest,
            recovery_kit,
            key,
        })
    }

    fn checked_purpose(stored: &StoredJournal) -> VaultResult<Purpose> {
        let purpose = match stored.purpose.as_deref() {
            None => Purpose::Rekey,
            Some(PURPOSE_ADOPTION) => Purpose::Adoption,
            Some(PURPOSE_JOIN) => Purpose::Join,
            Some(_) => return Err(UNREADABLE.to_string()),
        };
        let lowest_epoch = if purpose == Purpose::Join { 1 } else { 2 };
        if stored.vault_id.is_empty()
            || stored.entry_index < 2
            || stored.epoch_after < lowest_epoch
            || stored.entry_digest.is_empty()
        {
            return Err(UNREADABLE.to_string());
        }
        if purpose != Purpose::Rekey
            && (stored.recovery.is_none() || stored.package_digest.is_none())
        {
            return Err(UNREADABLE.to_string());
        }
        Ok(purpose)
    }

    pub fn key(&self) -> &[u8; 32] {
        &self.key
    }

    pub fn recovery_kit(&self) -> Option<String> {
        self.recovery_kit.as_ref().map(|kit| kit.to_string())
    }

    pub fn adoption_digests(&self) -> [Option<&str>; 2] {
        [
            self.adopted_payload_digest.as_deref(),
            self.prospective_payload_digest.as_deref(),
        ]
    }

    #[cfg(any(test, feature = "test-util"))]
    pub fn save_with(&self, path: &Path, protector: &dyn DeviceProtector) -> VaultResult<()> {
        protector.ensure_available()?;
        let mut protected = protector.protect(self.key.as_slice())?;
        let protected_recovery_kit = match &self.recovery_kit {
            Some(kit) => {
                let mut bytes = kit.as_bytes().to_vec();
                let protected = protector.protect(&bytes);
                bytes.zeroize();
                Some(URL_SAFE_NO_PAD.encode(protected?))
            }
            None => None,
        };
        let stored = StoredJournal {
            version: JOURNAL_VERSION,
            vault_id: self.vault_id.clone(),
            entry_index: self.entry_index,
            entry_digest: self.entry_digest.clone(),
            base_head_digest: self.base_head_digest.clone(),
            epoch_after: self.epoch_after,
            created_at: self.created_at,
            protected_key: Some(URL_SAFE_NO_PAD.encode(&protected)),
            recovery: self.recovery.clone(),
            purpose: self.purpose_text().map(str::to_string),
            package_digest: self.package_digest.clone(),
            adopted_payload_digest: self.adopted_payload_digest.clone(),
            prospective_payload_digest: self.prospective_payload_digest.clone(),
            protected_recovery_kit,
            protected_seals: None,
        };
        protected.zeroize();
        let body = serde_json::to_vec(&stored)
            .map_err(|_| "Sesame could not save the vault key change.".to_string())?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|_| "Sesame could not save the vault key change.".to_string())?;
        }
        sesame_core::storage::atomic_replace(path, &body)
            .map_err(|_| "Sesame could not save the vault key change.".to_string())
    }

    #[cfg(any(test, feature = "test-util"))]
    pub fn load_with(path: &Path, protector: &dyn DeviceProtector) -> VaultResult<Self> {
        let body = std::fs::read(path).map_err(|_| UNREADABLE.to_string())?;
        let stored: StoredJournal =
            serde_json::from_slice(&body).map_err(|_| UNREADABLE.to_string())?;
        if stored.version != JOURNAL_VERSION {
            return Err(UNREADABLE.to_string());
        }
        Self::from_legacy(stored, protector)
    }

    #[cfg(any(test, feature = "test-util"))]
    fn from_legacy(stored: StoredJournal, protector: &dyn DeviceProtector) -> VaultResult<Self> {
        if stored.version != JOURNAL_VERSION || stored.protected_seals.is_some() {
            return Err(UNREADABLE.to_string());
        }
        let purpose = Self::checked_purpose(&stored)?;
        if purpose == Purpose::Join
            || (purpose == Purpose::Adoption && stored.protected_recovery_kit.is_none())
        {
            return Err(UNREADABLE.to_string());
        }
        let mut protected = URL_SAFE_NO_PAD
            .decode(stored.protected_key.as_deref().ok_or(UNREADABLE)?)
            .map_err(|_| UNREADABLE.to_string())?;
        let opened = protector.unprotect(&protected);
        protected.zeroize();
        let mut bytes = opened.map_err(|_| UNREADABLE.to_string())?;
        let key = KeyBytes::from_slice(&bytes);
        bytes.zeroize();
        let key = key.ok_or_else(|| UNREADABLE.to_string())?;
        let recovery_kit = match stored.protected_recovery_kit {
            Some(encoded) => {
                let mut protected = URL_SAFE_NO_PAD
                    .decode(&encoded)
                    .map_err(|_| UNREADABLE.to_string())?;
                let opened = protector.unprotect(&protected);
                protected.zeroize();
                let mut bytes = opened.map_err(|_| UNREADABLE.to_string())?;
                let text = match String::from_utf8(std::mem::take(&mut bytes)) {
                    Ok(text) => text,
                    Err(error) => {
                        let mut rejected = error.into_bytes();
                        rejected.zeroize();
                        return Err(UNREADABLE.to_string());
                    }
                };
                bytes.zeroize();
                Some(Zeroizing::new(text))
            }
            None => None,
        };
        Ok(Self {
            vault_id: stored.vault_id,
            entry_index: stored.entry_index,
            entry_digest: stored.entry_digest,
            base_head_digest: stored.base_head_digest,
            epoch_after: stored.epoch_after,
            created_at: stored.created_at,
            recovery: stored.recovery,
            purpose,
            package_digest: stored.package_digest,
            adopted_payload_digest: stored.adopted_payload_digest,
            prospective_payload_digest: stored.prospective_payload_digest,
            recovery_kit,
            key,
        })
    }

    pub fn outcome(&self, list: &DeviceList) -> Outcome {
        let adopt = list.vault_id() == self.vault_id
            && list.digest_at(self.entry_index) == Some(self.entry_digest.as_str())
            && list.epoch() == self.epoch_after;
        if adopt {
            Outcome::Adopt
        } else {
            Outcome::Discard
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{add_entry, create_entry, remove_entry, seal_label, NewDevice};
    use crate::identity::DeviceIdentity;
    use crate::key_change::fictional_recovery;
    use crate::stack_probe::StackLeftovers;
    use crate::test_support::{scratch_dir, TestProtector};

    const VAULT: &str = "vaultAAAAAAAAAAAA01";

    struct World {
        creator: DeviceIdentity,
        first: DeviceIdentity,
        second: DeviceIdentity,
        base: DeviceList,
    }

    fn world() -> World {
        let creator = DeviceIdentity::generate().expect("identity");
        let first = DeviceIdentity::generate().expect("identity");
        let second = DeviceIdentity::generate().expect("identity");
        let label = |device: &DeviceIdentity| {
            seal_label(&[9u8; 32], VAULT, &device.device_id, "Device").expect("label")
        };
        let mut list =
            DeviceList::verify(&[create_entry(&creator, VAULT, &label(&creator))]).expect("list");
        for joiner in [&first, &second] {
            let entry = add_entry(
                &creator,
                &list,
                &NewDevice {
                    device_id: &joiner.device_id,
                    signing_key: &URL_SAFE_NO_PAD.encode(joiner.signing_public_key()),
                    package_key: &URL_SAFE_NO_PAD.encode(joiner.package_public_key()),
                },
                &label(joiner),
                0,
            )
            .expect("add");
            list.extend(&entry).expect("extend");
        }
        World {
            creator,
            first,
            second,
            base: list,
        }
    }

    fn removal(world: &World, list: &DeviceList, subject: &DeviceIdentity) -> DeviceListEntry {
        remove_entry(&world.creator, list, &subject.device_id).expect("removal")
    }

    fn extended(list: &DeviceList, entry: &DeviceListEntry) -> DeviceList {
        let mut next = list.clone();
        next.extend(entry).expect("extend");
        next
    }

    fn scratch(name: &str) -> PathBuf {
        journal_path(&scratch_dir("sesame-journal", name))
    }

    fn rewritten(path: &Path, change: impl FnOnce(&mut serde_json::Value)) {
        let mut body: serde_json::Value =
            serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        change(&mut body);
        std::fs::write(path, serde_json::to_vec(&body).unwrap()).unwrap();
    }

    fn saved(world: &World, name: &str) -> (PathBuf, DeviceListEntry) {
        let entry = removal(world, &world.base, &world.second);
        let path = scratch(name);
        Journal::new(
            &entry,
            world.base.head_digest(),
            &[4u8; 32],
            fictional_recovery(),
            1_700_000_000,
        )
        .save_with(&path, &TestProtector)
        .expect("saved");
        (path, entry)
    }

    #[test]
    fn a_key_change_leaves_no_vault_key_on_the_stack() {
        let world = world();
        let entry = removal(&world, &world.base, &world.second);
        let path = scratch("stack-copies");
        let key = KeyBytes::random().expect("key");
        let recipient = crate::xwing::SecretKey::generate().expect("recipient");
        let public = recipient.public_key();

        let leftovers = StackLeftovers::after(|| {
            let package =
                crate::keys::seal_vault_key_hybrid(&*key, &public, VAULT, 2).expect("package");
            let mut opened = crate::keys::open_vault_key_hybrid(&package, &recipient, VAULT, 2)
                .expect("opened package");
            opened.zeroize();
            Journal::new(
                &entry,
                world.base.head_digest(),
                &key,
                fictional_recovery(),
                1_700_000_000,
            )
            .save_with(&path, &TestProtector)
            .expect("saved");
            drop(Journal::load_with(&path, &TestProtector).expect("loaded"));
            let sealed = crate::seal::seal(&key, "fictional", b"", b"fictional").expect("sealed");
            drop(crate::seal::open(&[sealed], &key, "fictional", b"").expect("opened"));
        });

        assert!(!leftovers.contain_part_of(&key));
    }

    #[test]
    fn a_saved_journal_loads_with_the_same_key_and_facts() {
        let world = world();
        let (path, entry) = saved(&world, "round-trip");
        assert!(is_pending(&path));
        let loaded = Journal::load_with(&path, &TestProtector).expect("loaded");
        assert_eq!(*loaded.key(), [4u8; 32]);
        assert_eq!(loaded.vault_id, VAULT);
        assert_eq!(loaded.entry_index, entry.index);
        assert_eq!(loaded.entry_digest, entry.digest());
        assert_eq!(loaded.epoch_after, entry.epoch_after);
        assert_eq!(loaded.base_head_digest, world.base.head_digest());
        let recovery = loaded.recovery.as_ref().expect("recovery");
        assert_eq!(recovery.wrap.nonce, "fictional-nonce");
        assert_eq!(recovery.kdf.salt, "fictional-salt");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_journal_from_a_build_that_kept_no_recovery_wrap_still_loads_without_one() {
        let world = world();
        let (path, _) = saved(&world, "no-recovery");
        rewritten(&path, |body| {
            body.as_object_mut().unwrap().remove("recovery");
        });
        let loaded = Journal::load_with(&path, &TestProtector).expect("loaded");
        assert!(loaded.recovery.is_none());
        assert_eq!(*loaded.key(), [4u8; 32]);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn adoption_digests_are_optional_and_round_trip_separately() {
        let world = world();
        let (path, _) = saved(&world, "digests");
        rewritten(&path, |body| {
            body["adoptedPayloadDigest"] = serde_json::json!("digest-committed");
            body["prospectivePayloadDigest"] = serde_json::json!("digest-prospective");
        });
        let loaded = Journal::load_with(&path, &TestProtector).expect("loaded");
        assert_eq!(
            loaded.adoption_digests(),
            [Some("digest-committed"), Some("digest-prospective")]
        );
        rewritten(&path, |body| {
            body.as_object_mut().unwrap().remove("adoptedPayloadDigest");
            body.as_object_mut()
                .unwrap()
                .remove("prospectivePayloadDigest");
        });
        let loaded = Journal::load_with(&path, &TestProtector).expect("loaded");
        assert_eq!(loaded.adoption_digests(), [None, None]);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn saving_again_replaces_the_journal_and_forgetting_twice_is_fine() {
        let world = world();
        let (path, entry) = saved(&world, "replace");
        Journal::new(
            &entry,
            world.base.head_digest(),
            &[5u8; 32],
            fictional_recovery(),
            1,
        )
        .save_with(&path, &TestProtector)
        .expect("saved");
        assert_eq!(
            *Journal::load_with(&path, &TestProtector)
                .expect("loaded")
                .key(),
            [5u8; 32]
        );
        forget(&path).expect("forgotten");
        forget(&path).expect("forgetting twice is fine");
        assert!(!is_pending(&path));
        assert!(Journal::load_with(&path, &TestProtector).is_err());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_damaged_or_foreign_journal_is_refused() {
        let world = world();
        let (path, _) = saved(&world, "damaged");
        std::fs::write(&path, b"not json").unwrap();
        assert!(Journal::load_with(&path, &TestProtector).is_err());
        std::fs::write(&path, b"").unwrap();
        assert!(Journal::load_with(&path, &TestProtector).is_err());

        let cases: [(&str, serde_json::Value); 7] = [
            ("version", serde_json::json!(2)),
            ("vaultId", serde_json::json!("")),
            ("entryIndex", serde_json::json!(1)),
            ("epochAfter", serde_json::json!(1)),
            ("entryDigest", serde_json::json!("")),
            (
                "protectedKey",
                serde_json::json!(URL_SAFE_NO_PAD.encode([4u8; 31])),
            ),
            ("protectedKey", serde_json::json!("not base64!")),
        ];
        for (field, value) in cases {
            let (path, _) = saved(&world, "field");
            rewritten(&path, |body| body[field] = value);
            assert!(
                Journal::load_with(&path, &TestProtector).is_err(),
                "{field}"
            );
            let _ = std::fs::remove_dir_all(path.parent().unwrap());
        }
        let (path, _) = saved(&world, "extra");
        rewritten(&path, |body| body["extra"] = serde_json::json!(true));
        assert!(Journal::load_with(&path, &TestProtector).is_err());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_removal_that_reached_the_list_is_adopted() {
        let world = world();
        let entry = removal(&world, &world.base, &world.second);
        let journal = Journal::new(
            &entry,
            world.base.head_digest(),
            &[4u8; 32],
            fictional_recovery(),
            1,
        );
        let committed = extended(&world.base, &entry);
        assert_eq!(journal.outcome(&committed), Outcome::Adopt);
    }

    #[test]
    fn a_removal_that_never_reached_the_list_is_discarded() {
        let world = world();
        let entry = removal(&world, &world.base, &world.second);
        let journal = Journal::new(
            &entry,
            world.base.head_digest(),
            &[4u8; 32],
            fictional_recovery(),
            1,
        );
        assert_eq!(journal.outcome(&world.base), Outcome::Discard);
    }

    #[test]
    fn another_removal_at_the_same_place_or_a_later_key_change_is_discarded() {
        let world = world();
        let ours = removal(&world, &world.base, &world.second);
        let journal = Journal::new(
            &ours,
            world.base.head_digest(),
            &[4u8; 32],
            fictional_recovery(),
            1,
        );

        let theirs = removal(&world, &world.base, &world.first);
        assert_eq!(
            journal.outcome(&extended(&world.base, &theirs)),
            Outcome::Discard
        );

        let committed = extended(&world.base, &ours);
        let later = removal(&world, &committed, &world.first);
        let moved_on = extended(&committed, &later);
        assert_eq!(journal.outcome(&moved_on), Outcome::Discard);
    }

    #[test]
    fn a_journal_for_another_vault_is_discarded() {
        let world = world();
        let entry = removal(&world, &world.base, &world.second);
        let mut journal = Journal::new(
            &entry,
            world.base.head_digest(),
            &[4u8; 32],
            fictional_recovery(),
            1,
        );
        journal.vault_id = "vaultBBBBBBBBBBBB02".to_string();
        assert_eq!(
            journal.outcome(&extended(&world.base, &entry)),
            Outcome::Discard
        );
    }

    const SESSION: [u8; 32] = [11u8; 32];
    const STRANGER: [u8; 32] = [12u8; 32];

    fn sealed_adoption(world: &World, name: &str) -> (PathBuf, Journal) {
        let entry = removal(world, &world.base, &world.second);
        let list = extended(&world.base, &entry);
        let package = KeyPackageV3 {
            vault_id: VAULT.to_string(),
            sender_device_id: world.creator.device_id.clone(),
            recipient_device_id: world.first.device_id.clone(),
            vault_epoch: entry.epoch_after,
            entry_digest: entry.digest(),
            ciphertext: "fictional".to_string(),
            signature: "fictional".to_string(),
        };
        let journal = Journal::for_adoption(
            &package,
            &list,
            &[4u8; 32],
            fictional_recovery(),
            "FICTI-ONALK-ITAAA-AAAAA-AAAAA".to_string(),
            None,
            1_700_000_000,
        )
        .expect("journal");
        let path = scratch(name);
        journal
            .save_sealed_with(&path, &TestProtector, &SESSION)
            .expect("saved");
        (path, journal)
    }

    #[test]
    fn a_sealed_journal_keeps_no_key_or_kit_that_the_device_protector_alone_opens() {
        let world = world();
        let (path, _) = sealed_adoption(&world, "sealed-secret");
        let body = std::fs::read(&path).unwrap();
        let stored: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(stored["version"], 2);
        let unprotected = TestProtector
            .unprotect(
                &URL_SAFE_NO_PAD
                    .decode(stored["protectedSeals"].as_str().unwrap())
                    .unwrap(),
            )
            .unwrap();
        let seals: Vec<crate::seal::Sealed> = serde_json::from_slice(&unprotected).unwrap();
        let mut whole = [body, unprotected].concat();
        for sealed in &seals {
            whole.extend(URL_SAFE_NO_PAD.decode(&sealed.ciphertext).unwrap());
        }
        for needle in [
            [4u8; 32].to_vec(),
            URL_SAFE_NO_PAD.encode([4u8; 32]).into_bytes(),
            b"FICTI-ONALK-ITAAA".to_vec(),
        ] {
            assert!(
                !whole
                    .windows(needle.len())
                    .any(|window| window == needle.as_slice()),
                "a secret is readable"
            );
        }
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_sealed_journal_whose_saved_record_was_changed_does_not_open() {
        let world = world();
        let (path, _) = sealed_adoption(&world, "sealed-record");
        let saved = std::fs::read(&path).unwrap();
        let changes: [(&str, fn(&mut serde_json::Value)); 9] = [
            ("the recovery wrap", |stored| {
                stored["recovery"]["wrap"]["ciphertext"] = "other-ciphertext".into()
            }),
            ("the recovery nonce", |stored| {
                stored["recovery"]["wrap"]["nonce"] = "other-nonce".into()
            }),
            ("the recovery salt", |stored| {
                stored["recovery"]["kdf"]["salt"] = "other-salt".into()
            }),
            ("the recovery cost", |stored| {
                stored["recovery"]["kdf"]["memoryKib"] = 8.into()
            }),
            ("the recovery passes", |stored| {
                stored["recovery"]["kdf"]["iterations"] = 1.into()
            }),
            ("a missing recovery wrap", |stored| {
                stored["recovery"] = serde_json::Value::Null
            }),
            ("the key package", |stored| {
                stored["packageDigest"] = "A".repeat(43).into()
            }),
            ("the list head", |stored| {
                stored["baseHeadDigest"] = "A".repeat(43).into()
            }),
            ("the entry index", |stored| {
                stored["entryIndex"] = (stored["entryIndex"].as_u64().unwrap() + 1).into()
            }),
        ];
        for (what, change) in changes {
            let mut stored: serde_json::Value = serde_json::from_slice(&saved).unwrap();
            let before = stored.clone();
            change(&mut stored);
            assert_ne!(stored, before, "{what} was not changed");
            std::fs::write(&path, serde_json::to_vec(&stored).unwrap()).unwrap();
            assert!(
                Journal::load_sealed_with(&path, &TestProtector, &SESSION).is_err(),
                "{what}"
            );
        }
        std::fs::write(&path, &saved).unwrap();
        assert!(Journal::load_sealed_with(&path, &TestProtector, &SESSION).is_ok());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_sealed_journal_opens_with_the_old_session_key_and_with_its_own_key_only() {
        let world = world();
        let (path, journal) = sealed_adoption(&world, "sealed-open");
        for key in [SESSION, [4u8; 32]] {
            let loaded = Journal::load_sealed_with(&path, &TestProtector, &key).expect("opened");
            assert_eq!(loaded.key(), journal.key());
            assert_eq!(loaded.recovery_kit(), journal.recovery_kit());
            assert_eq!(loaded.purpose, Purpose::Adoption);
        }
        let before = std::fs::read(&path).unwrap();
        assert!(Journal::load_sealed_with(&path, &TestProtector, &STRANGER).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), before);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_join_journal_at_the_first_epoch_saves_and_opens() {
        let world = world();
        let joined = world
            .base
            .member(&world.first.device_id)
            .expect("member")
            .added_index;
        let entry_digest = world.base.digest_at(joined).expect("digest").to_string();
        let package = KeyPackageV3 {
            vault_id: VAULT.to_string(),
            sender_device_id: world.creator.device_id.clone(),
            recipient_device_id: world.first.device_id.clone(),
            vault_epoch: 1,
            entry_digest,
            ciphertext: "fictional".to_string(),
            signature: "fictional".to_string(),
        };
        let journal = Journal::for_join(
            &package,
            &world.base,
            &[4u8; 32],
            fictional_recovery(),
            "FICTI-ONALK-ITAAA-AAAAA-AAAAA".to_string(),
            1_700_000_000,
        )
        .expect("journal");
        let path = scratch("join");
        journal
            .save_sealed_with(&path, &TestProtector, &SESSION)
            .expect("saved");
        let loaded = Journal::load_sealed_with(&path, &TestProtector, &[4u8; 32]).expect("opened");
        assert_eq!(loaded.purpose, Purpose::Join);
        assert_eq!(loaded.epoch_after, 1);
        assert_eq!(loaded.package_digest, Some(package.digest()));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_version_one_journal_is_refused_and_left_as_it_was() {
        let world = world();
        let (path, _) = saved(&world, "legacy");
        let before = std::fs::read(&path).unwrap();
        assert!(Journal::load_with(&path, &TestProtector).is_ok());

        assert_eq!(
            Journal::load_sealed_with(&path, &TestProtector, &SESSION).err(),
            Some(UNREADABLE.to_string())
        );
        assert_eq!(std::fs::read(&path).unwrap(), before);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}
