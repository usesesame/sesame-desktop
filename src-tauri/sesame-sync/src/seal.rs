use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use hkdf::Hkdf;
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use zeroize::Zeroizing;

use sesame_core::crypto::{decrypt_bytes, encrypt_bytes};
use sesame_core::key_bytes::{with_cleared_stack, KeyBytes};
use sesame_core::types::CipherBlob;
use sesame_core::VaultResult;

pub const SEALED_FOR_ANOTHER_KEY: &str =
    "This device's Sync keys belong to another vault key. Turn Sync off here and join again with a code.";
pub const SEAL_DAMAGED: &str = "Sesame could not read this device's Sync keys.";

const SEAL_ID_LABEL: &[u8] = b"sesame-sync-v3-seal-id";
const SEAL_KEY_LABEL: &[u8] = b"sesame-sync-v3-seal-key:";
const SEAL_ID_BYTES: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Sealed {
    pub seal_id: String,
    pub nonce: String,
    pub ciphertext: String,
}

pub fn seal_id(vault_key: &[u8; 32]) -> String {
    with_cleared_stack(|| {
        let hkdf = Hkdf::<Sha256>::new(None, vault_key);
        let mut id = [0u8; SEAL_ID_BYTES];
        let _ = hkdf.expand(SEAL_ID_LABEL, &mut id);
        URL_SAFE_NO_PAD.encode(id)
    })
}

fn sealing_key(vault_key: &[u8; 32], purpose: &str) -> VaultResult<KeyBytes> {
    with_cleared_stack(|| {
        let hkdf = Hkdf::<Sha256>::new(None, vault_key);
        let mut info = SEAL_KEY_LABEL.to_vec();
        info.extend_from_slice(purpose.as_bytes());
        let mut key = KeyBytes::zeroed();
        hkdf.expand(&info, &mut *key)
            .map_err(|_| "Sesame could not seal this device's Sync keys.".to_string())?;
        Ok(key)
    })
}

pub fn seal(
    vault_key: &[u8; 32],
    purpose: &str,
    aad: &[u8],
    plaintext: &[u8],
) -> VaultResult<Sealed> {
    let key = sealing_key(vault_key, purpose)?;
    let blob = encrypt_bytes(&key, plaintext, aad)?;
    Ok(Sealed {
        seal_id: seal_id(vault_key),
        nonce: blob.nonce,
        ciphertext: blob.ciphertext,
    })
}

pub fn open(
    seals: &[Sealed],
    vault_key: &[u8; 32],
    purpose: &str,
    aad: &[u8],
) -> VaultResult<Zeroizing<Vec<u8>>> {
    let id = seal_id(vault_key);
    let sealed = seals
        .iter()
        .find(|sealed| sealed.seal_id == id)
        .ok_or_else(|| SEALED_FOR_ANOTHER_KEY.to_string())?;
    let key = sealing_key(vault_key, purpose)?;
    decrypt_bytes(
        &key,
        &CipherBlob {
            nonce: sealed.nonce.clone(),
            ciphertext: sealed.ciphertext.clone(),
        },
        aad,
    )
    .map_err(|_| SEAL_DAMAGED.to_string())
}

pub fn holds(seals: &[Sealed], vault_key: &[u8; 32]) -> bool {
    let id = seal_id(vault_key);
    seals.iter().any(|sealed| sealed.seal_id == id)
}

pub fn keep_only(seals: &mut Vec<Sealed>, vault_key: &[u8; 32]) {
    let id = seal_id(vault_key);
    seals.retain(|sealed| sealed.seal_id == id);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stack_probe::StackLeftovers;

    const AAD: &[u8] = b"fictional aad";

    #[test]
    fn deriving_a_seal_leaves_no_key_on_the_stack() {
        let vault_key = KeyBytes::random().expect("vault key");
        let key = sealing_key(&vault_key, "identity").expect("sealing key");
        let naming = StackLeftovers::after(|| drop(seal_id(&vault_key)));
        assert!(!naming.contain_part_of(&vault_key));
        let deriving = StackLeftovers::after(|| drop(sealing_key(&vault_key, "identity")));
        assert!(!deriving.contain_part_of(&vault_key));
        assert!(!deriving.contain_part_of(&key));
    }

    #[test]
    fn a_seal_opens_only_with_its_own_vault_key() {
        let sealed = seal(&[1u8; 32], "identity", AAD, b"fictional secret").expect("sealed");
        assert_eq!(
            open(std::slice::from_ref(&sealed), &[1u8; 32], "identity", AAD)
                .expect("opened")
                .as_slice(),
            b"fictional secret"
        );
        assert_eq!(
            open(std::slice::from_ref(&sealed), &[2u8; 32], "identity", AAD).unwrap_err(),
            SEALED_FOR_ANOTHER_KEY
        );
    }

    #[test]
    fn the_purpose_and_the_aad_are_bound_and_a_changed_byte_is_refused() {
        let sealed = seal(&[1u8; 32], "identity", AAD, b"fictional secret").expect("sealed");
        let seals = std::slice::from_ref(&sealed);
        assert_eq!(
            open(seals, &[1u8; 32], "journal", AAD).unwrap_err(),
            SEAL_DAMAGED
        );
        assert_eq!(
            open(seals, &[1u8; 32], "identity", b"other aad").unwrap_err(),
            SEAL_DAMAGED
        );
        let mut changed = sealed.clone();
        let mut bytes = URL_SAFE_NO_PAD.decode(&changed.ciphertext).expect("bytes");
        bytes[0] ^= 1;
        changed.ciphertext = URL_SAFE_NO_PAD.encode(bytes);
        assert_eq!(
            open(&[changed], &[1u8; 32], "identity", AAD).unwrap_err(),
            SEAL_DAMAGED
        );
    }

    #[test]
    fn the_seal_for_the_current_key_is_found_among_several_and_the_rest_can_be_dropped() {
        let mut seals = vec![
            seal(&[1u8; 32], "identity", AAD, b"old").expect("old"),
            seal(&[2u8; 32], "identity", AAD, b"new").expect("new"),
        ];
        assert_eq!(
            open(&seals, &[2u8; 32], "identity", AAD)
                .expect("opened")
                .as_slice(),
            b"new"
        );
        assert!(holds(&seals, &[1u8; 32]));
        keep_only(&mut seals, &[2u8; 32]);
        assert_eq!(seals.len(), 1);
        assert!(!holds(&seals, &[1u8; 32]));
        assert_ne!(seal_id(&[1u8; 32]), seal_id(&[2u8; 32]));
    }
}
