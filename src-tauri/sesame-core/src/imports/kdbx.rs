use std::{collections::HashMap, io::Read};

use aes::{
    cipher::{
        block_padding::Pkcs7, BlockCipherEncrypt, BlockModeDecrypt, KeyInit, KeyIvInit,
        StreamCipher,
    },
    Aes256,
};
use argon2::{Algorithm, Argon2, Block, Params, Version};
use chacha20::ChaCha20;
use flate2::read::GzDecoder;
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256, Sha512};
use zeroize::{Zeroize, Zeroizing};

use super::keepass::UNREADABLE;
use crate::{
    key_bytes::{with_cleared_stack, KeyBytes},
    VaultResult,
};

const SIGNATURE: [u8; 8] = [0x03, 0xd9, 0xa2, 0x9a, 0x67, 0xfb, 0x4b, 0xb5];
const SUPPORTED_MAJOR_VERSION: u32 = 4;
const AES_CIPHER: [u8; 16] = [
    0x31, 0xc1, 0xf2, 0xe6, 0xbf, 0x71, 0x43, 0x50, 0xbe, 0x58, 0x05, 0x21, 0x6a, 0xfc, 0x5a, 0xff,
];
const CHACHA20_CIPHER: [u8; 16] = [
    0xd6, 0x03, 0x8a, 0x2b, 0x8b, 0x6f, 0x4c, 0xb5, 0xa5, 0x24, 0x33, 0x9a, 0x31, 0xdb, 0xb5, 0x9a,
];
const AES_KDF: [u8; 16] = [
    0xc9, 0xd9, 0xf3, 0x9a, 0x62, 0x8a, 0x44, 0x60, 0xbf, 0x74, 0x0d, 0x08, 0xc1, 0x8a, 0x4f, 0xea,
];
const AES_KDF_KDBX4: [u8; 16] = [
    0x7c, 0x02, 0xbb, 0x82, 0x79, 0xa7, 0x4a, 0xc0, 0x92, 0x7d, 0x11, 0x4a, 0x00, 0x64, 0x82, 0x38,
];
const ARGON2D: [u8; 16] = [
    0xef, 0x63, 0x6d, 0xdf, 0x8c, 0x29, 0x44, 0x4b, 0x91, 0xf7, 0xa9, 0xa4, 0x03, 0xe3, 0x0a, 0x0c,
];
const ARGON2ID: [u8; 16] = [
    0x9e, 0x29, 0x8b, 0x19, 0x56, 0xdb, 0x47, 0x73, 0xb2, 0x3d, 0xfc, 0x3e, 0xc6, 0xf0, 0xa1, 0xe6,
];
const CHACHA20_INNER_STREAM: u32 = 3;
const MAX_ARGON2_MEMORY_KIB: u64 = 1024 * 1024;
const MAX_ARGON2_TOTAL_KIB: u64 = 64 * 1024 * 1024;
const MAX_ARGON2_LANES: u32 = 64;
const MAX_AES_KDF_ROUNDS: u64 = 500_000_000;
const MAX_OPENED_BYTES: u32 = 256 * 1024 * 1024;

const NOT_A_DATABASE: &str = "That file isn't a KeePassXC database.";
const OLDER_FORMAT: &str = "That database uses an older format. In KeePassXC, choose KDBX 4 in the database's encryption settings, save it and try again.";
const WRONG_PASSWORD: &str = "That password doesn't open this database. If it also needs a key file or hardware key, remove that in KeePassXC first.";
const OTHER_CIPHER: &str = "Sesame can't read this database's encryption. In KeePassXC, choose AES or ChaCha20 in the encryption settings, save it and try again.";
const TOO_MUCH_WORK: &str = "This database takes too much work to open. In KeePassXC, lower the decryption time in the encryption settings, save it and try again.";
const TOO_LARGE: &str = "That database is too large for Sesame to import.";

pub(super) struct OpenedDatabase {
    pub content: Zeroizing<Vec<u8>>,
    pub xml_start: usize,
    pub files: HashMap<String, Zeroizing<Vec<u8>>>,
    pub protected_values: ChaCha20,
}

struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, length: usize) -> VaultResult<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(length).ok_or(UNREADABLE)?;
        self.0 = rest;
        Ok(taken)
    }

    fn array<const N: usize>(&mut self) -> VaultResult<[u8; N]> {
        fixed(self.take(N)?)
    }

    fn number(&mut self) -> VaultResult<u32> {
        Ok(u32::from_le_bytes(self.array()?))
    }

    fn sized(&mut self) -> VaultResult<&'a [u8]> {
        let length = self.number()?;
        self.take(usize::try_from(length).map_err(|_| UNREADABLE)?)
    }
}

fn fixed<const N: usize>(bytes: &[u8]) -> VaultResult<[u8; N]> {
    bytes.try_into().map_err(|_| UNREADABLE.to_string())
}

struct Header<'a> {
    cipher: [u8; 16],
    compressed: bool,
    seed: &'a [u8],
    iv: &'a [u8],
    derivation: Derivation<'a>,
}

enum Derivation<'a> {
    Aes {
        rounds: u64,
        seed: &'a [u8],
    },
    Argon2 {
        algorithm: Algorithm,
        version: Version,
        salt: &'a [u8],
        params: Params,
    },
}

pub(super) fn open(database: &[u8], password: &str) -> VaultResult<OpenedDatabase> {
    let mut bytes = Bytes(database);
    if bytes.array().ok() != Some(SIGNATURE) {
        return Err(NOT_A_DATABASE.into());
    }
    if bytes.number()? >> 16 != SUPPORTED_MAJOR_VERSION {
        return Err(OLDER_FORMAT.into());
    }
    let header = read_header(&mut bytes)?;
    let header_bytes = &database[..database.len() - bytes.0.len()];
    if bytes.take(32)? != Sha256::digest(header_bytes).as_slice() {
        return Err(UNREADABLE.into());
    }
    let transformed = header.derivation.transform(password)?;
    let (key, block_key) = with_cleared_stack(|| keys(header.seed, &transformed));
    if !authentic(&block_key, u64::MAX, &[header_bytes], bytes.take(32)?) {
        return Err(WRONG_PASSWORD.into());
    }
    let mut payload = read_blocks(&mut bytes, &block_key)?;
    decrypt(&header, &key, &mut payload)?;
    let content = if header.compressed {
        inflate(&payload)?
    } else {
        payload
    };
    read_content(content)
}

fn read_header<'a>(bytes: &mut Bytes<'a>) -> VaultResult<Header<'a>> {
    let mut fields: HashMap<u8, &[u8]> = HashMap::new();
    loop {
        let [kind] = bytes.array()?;
        let value = bytes.sized()?;
        if kind == 0 {
            break;
        }
        fields.insert(kind, value);
    }
    let field = |kind: u8| fields.get(&kind).copied().ok_or(UNREADABLE);
    let cipher = fixed(field(2)?)?;
    if cipher != AES_CIPHER && cipher != CHACHA20_CIPHER {
        return Err(OTHER_CIPHER.into());
    }
    let compressed = match u32::from_le_bytes(fixed(field(3)?)?) {
        0 => false,
        1 => true,
        _ => return Err(UNREADABLE.into()),
    };
    Ok(Header {
        cipher,
        compressed,
        seed: field(4)?,
        iv: field(7)?,
        derivation: read_derivation(field(11)?)?,
    })
}

fn read_derivation(dictionary: &[u8]) -> VaultResult<Derivation<'_>> {
    let mut bytes = Bytes(dictionary);
    bytes.array::<2>()?;
    let mut values: HashMap<&[u8], &[u8]> = HashMap::new();
    loop {
        let [kind] = bytes.array()?;
        if kind == 0 {
            break;
        }
        let name = bytes.sized()?;
        values.insert(name, bytes.sized()?);
    }
    let value = |name: &str| values.get(name.as_bytes()).copied().ok_or(UNREADABLE);
    let number = |name: &str| Ok::<_, String>(u64::from_le_bytes(fixed(value(name)?)?));
    let small = |name: &str| Ok::<_, String>(u32::from_le_bytes(fixed(value(name)?)?));
    let algorithm = match fixed(value("$UUID")?)? {
        AES_KDF | AES_KDF_KDBX4 => {
            let rounds = number("R")?;
            if rounds > MAX_AES_KDF_ROUNDS {
                return Err(TOO_MUCH_WORK.into());
            }
            return Ok(Derivation::Aes {
                rounds,
                seed: value("S")?,
            });
        }
        ARGON2D => Algorithm::Argon2d,
        ARGON2ID => Algorithm::Argon2id,
        _ => return Err(OTHER_CIPHER.into()),
    };
    let memory = number("M")? / 1024;
    let iterations = number("I")?;
    let lanes = small("P")?;
    if memory > MAX_ARGON2_MEMORY_KIB
        || memory.saturating_mul(iterations) > MAX_ARGON2_TOTAL_KIB
        || lanes > MAX_ARGON2_LANES
    {
        return Err(TOO_MUCH_WORK.into());
    }
    let small = |number: u64| u32::try_from(number).map_err(|_| UNREADABLE);
    Ok(Derivation::Argon2 {
        algorithm,
        version: Version::try_from(u32::from_le_bytes(fixed(value("V")?)?))
            .map_err(|_| UNREADABLE)?,
        salt: value("S")?,
        params: Params::new(small(memory)?, small(iterations)?, lanes, Some(32))
            .map_err(|_| UNREADABLE)?,
    })
}

impl Derivation<'_> {
    fn transform(&self, password: &str) -> VaultResult<KeyBytes> {
        let mut key = KeyBytes::zeroed();
        with_cleared_stack(|| {
            let mut digest = Sha256::digest(password.as_bytes());
            key.copy_from_slice(&Sha256::digest(digest));
            digest.zeroize();
        });
        match self {
            Self::Aes { rounds, seed } => {
                let cipher = Aes256::new_from_slice(seed).map_err(|_| UNREADABLE)?;
                with_cleared_stack(|| {
                    let mut blocks = [aes::Block::default(), aes::Block::default()];
                    for (block, half) in blocks.iter_mut().zip(key.as_chunks::<16>().0) {
                        block.copy_from_slice(half);
                    }
                    for _ in 0..*rounds {
                        cipher.encrypt_blocks(&mut blocks);
                    }
                    let mut digest = Sha256::new();
                    for block in &mut blocks {
                        digest.update(block.as_slice());
                        block.zeroize();
                    }
                    key.copy_from_slice(&digest.finalize());
                });
                Ok(key)
            }
            Self::Argon2 {
                algorithm,
                version,
                salt,
                params,
            } => {
                let count = params.block_count();
                let mut memory: Vec<Block> = Vec::new();
                memory.try_reserve_exact(count).map_err(|_| TOO_MUCH_WORK)?;
                memory.resize(count, Block::new());
                let mut memory = Zeroizing::new(memory);
                let mut output = KeyBytes::zeroed();
                with_cleared_stack(|| {
                    Argon2::new(*algorithm, *version, params.clone())
                        .hash_password_into_with_memory(&*key, salt, &mut *output, &mut *memory)
                })
                .map_err(|_| UNREADABLE)?;
                Ok(output)
            }
        }
    }
}

fn keys(seed: &[u8], transformed: &KeyBytes) -> (KeyBytes, Zeroizing<Vec<u8>>) {
    let mut key = KeyBytes::zeroed();
    key.copy_from_slice(
        &Sha256::new()
            .chain_update(seed)
            .chain_update(transformed.as_slice())
            .finalize(),
    );
    let block_key = Sha512::new()
        .chain_update(seed)
        .chain_update(transformed.as_slice())
        .chain_update([1])
        .finalize()
        .to_vec();
    (key, Zeroizing::new(block_key))
}

fn authentic(block_key: &[u8], index: u64, parts: &[&[u8]], tag: &[u8]) -> bool {
    with_cleared_stack(|| {
        let key = Sha512::new()
            .chain_update(index.to_le_bytes())
            .chain_update(block_key)
            .finalize();
        let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(&key) else {
            return false;
        };
        for part in parts {
            mac.update(part);
        }
        mac.verify_slice(tag).is_ok()
    })
}

fn read_blocks(bytes: &mut Bytes, block_key: &[u8]) -> VaultResult<Zeroizing<Vec<u8>>> {
    let mut payload = Zeroizing::new(Vec::with_capacity(bytes.0.len()));
    for index in 0_u64.. {
        let tag = bytes.take(32)?;
        let block = bytes.sized()?;
        let length = (block.len() as u32).to_le_bytes();
        if !authentic(
            block_key,
            index,
            &[&index.to_le_bytes(), &length, block],
            tag,
        ) {
            return Err(UNREADABLE.into());
        }
        if block.is_empty() {
            break;
        }
        payload.extend_from_slice(block);
    }
    Ok(payload)
}

fn decrypt(header: &Header, key: &KeyBytes, payload: &mut Vec<u8>) -> VaultResult<()> {
    with_cleared_stack(|| {
        if header.cipher == CHACHA20_CIPHER {
            let mut cipher =
                ChaCha20::new_from_slices(&**key, header.iv).map_err(|_| UNREADABLE)?;
            return Ok(cipher
                .try_apply_keystream(payload)
                .map_err(|_| UNREADABLE)?);
        }
        let length = cbc::Decryptor::<Aes256>::new_from_slices(&**key, header.iv)
            .map_err(|_| UNREADABLE)?
            .decrypt_padded::<Pkcs7>(payload)
            .map_err(|_| UNREADABLE)?
            .len();
        payload.truncate(length);
        Ok(())
    })
}

fn inflate(payload: &[u8]) -> VaultResult<Zeroizing<Vec<u8>>> {
    let length = payload.last_chunk::<4>().ok_or(UNREADABLE)?;
    let length = u32::from_le_bytes(*length);
    if length > MAX_OPENED_BYTES {
        return Err(TOO_LARGE.into());
    }
    read_claimed(GzDecoder::new(payload), length)
}

fn read_claimed(mut reader: impl Read, length: u32) -> VaultResult<Zeroizing<Vec<u8>>> {
    let length = length as usize;
    let mut content = Zeroizing::new(Vec::new());
    content.try_reserve_exact(length).map_err(|_| TOO_LARGE)?;
    content.resize(length, 0);
    reader.read_exact(&mut content).map_err(|_| UNREADABLE)?;
    match reader.read(&mut [0]) {
        Ok(0) => Ok(content),
        _ => Err(UNREADABLE.into()),
    }
}

fn read_content(content: Zeroizing<Vec<u8>>) -> VaultResult<OpenedDatabase> {
    let mut bytes = Bytes(&content);
    let mut files = HashMap::new();
    let mut stream = None;
    let mut stream_key = None;
    loop {
        let [kind] = bytes.array()?;
        let value = bytes.sized()?;
        match kind {
            0 => break,
            1 => stream = Some(u32::from_le_bytes(fixed(value)?)),
            2 => stream_key = Some(value),
            3 => {
                let (_, data) = value.split_first().ok_or(UNREADABLE)?;
                files.insert(files.len().to_string(), Zeroizing::new(data.to_vec()));
            }
            _ => {}
        }
    }
    if stream != Some(CHACHA20_INNER_STREAM) {
        return Err(UNREADABLE.into());
    }
    let stream_key = stream_key.ok_or(UNREADABLE)?;
    let protected_values = with_cleared_stack(|| {
        let digest = Sha512::digest(stream_key);
        ChaCha20::new_from_slices(&digest[..32], &digest[32..44])
    })
    .map_err(|_| UNREADABLE)?;
    let xml_start = content.len() - bytes.0.len();
    Ok(OpenedDatabase {
        content,
        xml_start,
        files,
        protected_values,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{write::GzEncoder, Compression};
    use std::io::Write;

    fn packed(content: &[u8], claimed: u32) -> Vec<u8> {
        let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
        encoder.write_all(content).expect("packed");
        let mut packed = encoder.finish().expect("packed");
        let length = packed.len() - 4;
        packed[length..].copy_from_slice(&claimed.to_le_bytes());
        packed
    }

    #[test]
    fn content_is_unpacked_only_up_to_the_size_it_claims_and_sesame_allows() {
        let content = vec![b' '; 1 << 20];
        assert_eq!(
            *inflate(&packed(&content, 1 << 20)).expect("content"),
            content
        );
        assert_eq!(
            inflate(&packed(&content, MAX_OPENED_BYTES + 1))
                .err()
                .as_deref(),
            Some(TOO_LARGE)
        );
        assert_eq!(
            inflate(&packed(&content, 16)).err().as_deref(),
            Some(UNREADABLE)
        );
        let mut endless = std::io::repeat(b' ').take(1 << 20);
        assert!(read_claimed(&mut endless, 16).is_err());
        assert_eq!(endless.limit(), (1 << 20) - 17);
    }
}
