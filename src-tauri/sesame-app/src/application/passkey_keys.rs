use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use ring::{
    rand::SystemRandom,
    signature::{EcdsaKeyPair, KeyPair, ECDSA_P256_SHA256_ASN1_SIGNING},
};
use serde::Serialize;
use sesame_core::key_bytes::with_cleared_stack;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::vault::Passkey;

pub const SESAME_AAGUID: [u8; 16] = [
    0x28, 0xb4, 0x6f, 0x29, 0x57, 0x28, 0x49, 0x26, 0xa5, 0x7c, 0xbe, 0x4e, 0x43, 0xe8, 0xf9, 0x4f,
];

const USER_PRESENT: u8 = 0x01;
const USER_VERIFIED: u8 = 0x04;
const BACKUP_ELIGIBLE: u8 = 0x08;
const HAS_PUBLIC_KEY: u8 = 0x40;
const CREDENTIAL_ID_BYTES: usize = 32;
const PUBLIC_KEY_BYTES: usize = 65;
const PUBLIC_KEY_PREFIX: [u8; 26] = [
    0x30, 0x59, 0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06, 0x08, 0x2a,
    0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07, 0x03, 0x42, 0x00,
];

pub struct NewKey {
    pub credential_id: String,
    pub private_key: Zeroizing<String>,
    pub public_key: String,
    pub authenticator_data: String,
    pub attestation: String,
}

pub struct Signed {
    pub authenticator_data: String,
    pub signature: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ClientData<'a> {
    r#type: &'static str,
    challenge: &'a str,
    origin: &'a str,
    cross_origin: bool,
}

pub fn client_data(creating: bool, challenge: &str, origin: &str) -> Option<Vec<u8>> {
    serde_json::to_vec(&ClientData {
        r#type: if creating {
            "webauthn.create"
        } else {
            "webauthn.get"
        },
        challenge,
        origin,
        cross_origin: false,
    })
    .ok()
}

fn authenticator_data(rp_id: &str, verified: bool, extra: u8) -> Vec<u8> {
    let mut data = Sha256::digest(rp_id.as_bytes()).to_vec();
    let verified = if verified { USER_VERIFIED } else { 0 };
    data.push(USER_PRESENT | BACKUP_ELIGIBLE | verified | extra);
    data.extend([0; 4]);
    data
}

fn credential_public_key(point: &[u8]) -> Vec<u8> {
    let mut key = vec![0xa5, 0x01, 0x02, 0x03, 0x26, 0x20, 0x01, 0x21, 0x58, 0x20];
    key.extend_from_slice(&point[1..33]);
    key.extend([0x22, 0x58, 0x20]);
    key.extend_from_slice(&point[33..65]);
    key
}

fn attestation(data: &[u8]) -> Option<Vec<u8>> {
    let mut object = vec![0xa3, 0x63];
    object.extend_from_slice(b"fmt");
    object.push(0x64);
    object.extend_from_slice(b"none");
    object.push(0x67);
    object.extend_from_slice(b"attStmt");
    object.extend([0xa0, 0x68]);
    object.extend_from_slice(b"authData");
    object.extend([0x58, u8::try_from(data.len()).ok()?]);
    object.extend_from_slice(data);
    Some(object)
}

pub fn new_key(rp_id: &str, verified: bool) -> Option<NewKey> {
    let mut id = [0; CREDENTIAL_ID_BYTES];
    sesame_core::util::fill_secret(&mut id).ok()?;
    let random = SystemRandom::new();
    let (private_key, point) = with_cleared_stack(|| {
        let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &random).ok()?;
        let pair =
            EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, pkcs8.as_ref(), &random)
                .ok()?;
        Some((
            Zeroizing::new(URL_SAFE_NO_PAD.encode(pkcs8.as_ref())),
            pair.public_key().as_ref().to_vec(),
        ))
    })?;
    if point.len() != PUBLIC_KEY_BYTES {
        return None;
    }
    let mut data = authenticator_data(rp_id, verified, HAS_PUBLIC_KEY);
    data.extend(SESAME_AAGUID);
    data.extend(u16::try_from(id.len()).ok()?.to_be_bytes());
    data.extend(id);
    data.extend(credential_public_key(&point));
    let mut public_key = PUBLIC_KEY_PREFIX.to_vec();
    public_key.extend(&point);
    Some(NewKey {
        credential_id: URL_SAFE_NO_PAD.encode(id),
        private_key,
        public_key: URL_SAFE_NO_PAD.encode(public_key),
        attestation: URL_SAFE_NO_PAD.encode(attestation(&data)?),
        authenticator_data: URL_SAFE_NO_PAD.encode(data),
    })
}

pub fn can_sign(passkey: &Passkey) -> bool {
    sign(passkey, &[], false).is_some()
}

pub fn sign(passkey: &Passkey, client_data: &[u8], verified: bool) -> Option<Signed> {
    let data = authenticator_data(&passkey.rp_id, verified, 0);
    let mut message = data.clone();
    message.extend(Sha256::digest(client_data));
    let random = SystemRandom::new();
    let signature = with_cleared_stack(|| {
        let pkcs8 = Zeroizing::new(URL_SAFE_NO_PAD.decode(&passkey.private_key).ok()?);
        EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &pkcs8, &random)
            .ok()?
            .sign(&random, &message)
            .ok()
    })?;
    Some(Signed {
        authenticator_data: URL_SAFE_NO_PAD.encode(data),
        signature: URL_SAFE_NO_PAD.encode(signature),
    })
}
