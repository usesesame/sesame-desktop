pub const ALLOWED_RELEASE_HOSTS: [&str; 3] = [
    "github.com",
    "release-assets.githubusercontent.com",
    "objects.githubusercontent.com",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateError {
    InvalidManifest(&'static str),
    DisallowedHost(&'static str),
    InvalidPublicKey(&'static str),
    InvalidSignature(&'static str),
    KeyIdMismatch,
    SignatureVerificationFailed,
}

impl std::fmt::Display for UpdateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidManifest(msg)
            | Self::DisallowedHost(msg)
            | Self::InvalidPublicKey(msg)
            | Self::InvalidSignature(msg) => f.write_str(msg),
            Self::KeyIdMismatch => {
                f.write_str("Update signature key ID does not match the pinned updater key.")
            }
            Self::SignatureVerificationFailed => {
                f.write_str("Update cryptographic signature verification failed.")
            }
        }
    }
}

impl std::error::Error for UpdateError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SemVer {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
}

impl SemVer {
    pub fn parse(raw: &str) -> Result<Self, UpdateError> {
        let trimmed = raw.trim().strip_prefix('v').unwrap_or(raw.trim());
        let mut parts = trimmed.split('.');
        let major = parts
            .next()
            .filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()))
            .and_then(|s| s.parse::<u64>().ok())
            .ok_or(UpdateError::InvalidManifest("Invalid release version."))?;
        let minor = parts
            .next()
            .filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()))
            .and_then(|s| s.parse::<u64>().ok())
            .ok_or(UpdateError::InvalidManifest("Invalid release version."))?;
        let patch = parts
            .next()
            .filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()))
            .and_then(|s| s.parse::<u64>().ok())
            .ok_or(UpdateError::InvalidManifest("Invalid release version."))?;
        if parts.next().is_some() {
            return Err(UpdateError::InvalidManifest("Invalid release version."));
        }
        Ok(Self {
            major,
            minor,
            patch,
        })
    }

    pub fn tuple(self) -> (u64, u64, u64) {
        (self.major, self.minor, self.patch)
    }
}

pub fn is_newer_version(current: &str, offered: &str) -> Result<bool, UpdateError> {
    let cur = SemVer::parse(current)?;
    let next = SemVer::parse(offered)?;
    Ok(next.tuple() > cur.tuple())
}

pub fn release_link(update_waiting: bool) -> (&'static str, &'static str) {
    if update_waiting {
        (
            "What's new",
            "https://github.com/usesesame/sesame-desktop/blob/main/CHANGELOG.md",
        )
    } else {
        (
            "Releases",
            "https://github.com/usesesame/sesame-desktop/releases",
        )
    }
}

pub fn available_message(version: &str) -> String {
    if cfg!(windows) {
        format!("Sesame {version} is available.")
    } else {
        format!(
            "Sesame {version} is available. Get it where you downloaded Sesame, or through your package manager."
        )
    }
}

pub fn validate_release_download_url(raw: &str) -> Result<String, UpdateError> {
    if raw.chars().any(char::is_control) {
        return Err(UpdateError::DisallowedHost(
            "Release URL cannot contain control characters.",
        ));
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_whitespace) {
        return Err(UpdateError::DisallowedHost(
            "Release URL cannot be empty or contain spaces.",
        ));
    }
    let Some(rest) = trimmed.strip_prefix("https://") else {
        return Err(UpdateError::DisallowedHost(
            "Release URL must use https://.",
        ));
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.is_empty() || authority.contains(['@', '\\', ':']) {
        return Err(UpdateError::DisallowedHost(
            "Release URL host cannot contain credentials, backslashes, or non-standard ports.",
        ));
    }
    let host_lower = authority.to_ascii_lowercase();
    if !ALLOWED_RELEASE_HOSTS.contains(&host_lower.as_str()) {
        return Err(UpdateError::DisallowedHost(
            "Release URL host is outside the pinned GitHub release allowlist.",
        ));
    }
    Ok(trimmed.to_owned())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MinisignPublicKey {
    pub key_id: [u8; 8],
    pub public_key: [u8; 32],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MinisignAlgorithm {
    PureEd25519,
    PrehashedBlake2bEd25519,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MinisignSignature {
    pub algorithm: MinisignAlgorithm,
    pub key_id: [u8; 8],
    pub signature: [u8; 64],
    pub trusted_comment: String,
    pub global_signature: [u8; 64],
}

impl MinisignSignature {
    pub fn global_message(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(64 + self.trusted_comment.len());
        out.extend_from_slice(&self.signature);
        out.extend_from_slice(self.trusted_comment.as_bytes());
        out
    }
}

pub trait Ed25519Verifier {
    fn verify(&self, public_key: &[u8; 32], message: &[u8], signature: &[u8; 64]) -> bool;
}

pub fn decode_base64(raw: &str) -> Result<Vec<u8>, &'static str> {
    let mut out = Vec::with_capacity(raw.len() * 3 / 4);
    let mut buf: u32 = 0;
    let mut bits: u8 = 0;
    let mut pad_count: usize = 0;
    let mut non_ws_count: usize = 0;
    for b in raw.bytes() {
        if b.is_ascii_whitespace() {
            continue;
        }
        non_ws_count += 1;
        if b == b'=' {
            pad_count += 1;
            if pad_count > 2 {
                return Err("Invalid base64 padding.");
            }
            continue;
        }
        if pad_count > 0 {
            return Err("Invalid base64 padding.");
        }
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return Err("Invalid base64 character."),
        };
        buf = (buf << 6) | u32::from(val);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
            buf &= (1u32 << bits) - 1;
        }
    }
    if non_ws_count % 4 == 1 || (pad_count > 0 && !non_ws_count.is_multiple_of(4)) {
        return Err("Invalid base64 length.");
    }
    if non_ws_count > 0 && out.is_empty() {
        return Err("Invalid base64 padding.");
    }
    if bits > 0 && buf != 0 {
        return Err("Non-canonical base64 trailing bits.");
    }
    Ok(out)
}

pub fn parse_minisign_pubkey(raw: &str) -> Result<MinisignPublicKey, UpdateError> {
    let trimmed = raw.trim();
    let decoded_outer = if trimmed.starts_with("untrusted comment:") {
        trimmed.to_owned()
    } else {
        let bytes = decode_base64(trimmed).map_err(|_| {
            UpdateError::InvalidPublicKey("Updater public key is not valid base64.")
        })?;
        String::from_utf8(bytes)
            .map_err(|_| UpdateError::InvalidPublicKey("Updater public key is not UTF-8."))?
    };
    let lines: Vec<&str> = decoded_outer
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if lines.len() != 2 || !lines[0].starts_with("untrusted comment:") {
        return Err(UpdateError::InvalidPublicKey(
            "Updater public key must contain a comment line and a key line.",
        ));
    }
    let key_bytes = decode_base64(lines[1])
        .map_err(|_| UpdateError::InvalidPublicKey("Minisign key line is not valid base64."))?;
    if key_bytes.len() != 42 || &key_bytes[0..2] != b"Ed" {
        return Err(UpdateError::InvalidPublicKey(
            "Minisign public key must be 42 bytes with Ed25519 header.",
        ));
    }
    let mut key_id = [0u8; 8];
    key_id.copy_from_slice(&key_bytes[2..10]);
    let mut public_key = [0u8; 32];
    public_key.copy_from_slice(&key_bytes[10..42]);
    Ok(MinisignPublicKey { key_id, public_key })
}

pub fn parse_minisign_signature(raw: &str) -> Result<MinisignSignature, UpdateError> {
    let trimmed = raw.trim();
    let decoded_outer = if trimmed.starts_with("untrusted comment:") {
        trimmed.to_owned()
    } else {
        let bytes = decode_base64(trimmed)
            .map_err(|_| UpdateError::InvalidSignature("Update signature is not valid base64."))?;
        String::from_utf8(bytes)
            .map_err(|_| UpdateError::InvalidSignature("Update signature is not UTF-8."))?
    };
    let lines: Vec<&str> = decoded_outer.lines().map(str::trim_end).collect();
    if lines.len() < 4 || !lines[0].starts_with("untrusted comment:") {
        return Err(UpdateError::InvalidSignature(
            "Minisign signature must have four lines.",
        ));
    }
    let sig_bytes = decode_base64(lines[1].trim()).map_err(|_| {
        UpdateError::InvalidSignature("Minisign signature line is not valid base64.")
    })?;
    if sig_bytes.len() != 74 {
        return Err(UpdateError::InvalidSignature(
            "Minisign signature block must be 74 bytes.",
        ));
    }
    let algorithm = match &sig_bytes[0..2] {
        b"Ed" => MinisignAlgorithm::PureEd25519,
        b"ED" => MinisignAlgorithm::PrehashedBlake2bEd25519,
        _ => {
            return Err(UpdateError::InvalidSignature(
                "Unsupported minisign signature algorithm.",
            ));
        }
    };
    let Some(trusted_comment) = lines[2].strip_prefix("trusted comment: ") else {
        return Err(UpdateError::InvalidSignature(
            "Minisign signature is missing trusted comment.",
        ));
    };
    let global_bytes = decode_base64(lines[3].trim()).map_err(|_| {
        UpdateError::InvalidSignature("Minisign global signature is invalid base64.")
    })?;
    if global_bytes.len() != 64 {
        return Err(UpdateError::InvalidSignature(
            "Minisign global signature must be 64 bytes.",
        ));
    }
    let mut key_id = [0u8; 8];
    key_id.copy_from_slice(&sig_bytes[2..10]);
    let mut signature = [0u8; 64];
    signature.copy_from_slice(&sig_bytes[10..74]);
    let mut global_signature = [0u8; 64];
    global_signature.copy_from_slice(&global_bytes);
    Ok(MinisignSignature {
        algorithm,
        key_id,
        signature,
        trusted_comment: trusted_comment.to_owned(),
        global_signature,
    })
}

pub fn blake2b_512(data: &[u8]) -> [u8; 64] {
    const IV: [u64; 8] = [
        0x6a09e667f3bcc908,
        0xbb67ae8584caa73b,
        0x3c6ef372fe94f82b,
        0xa54ff53a5f1d36f1,
        0x510e527fade682d1,
        0x9b05688c2b3e6c1f,
        0x1f83d9abfb41bd6b,
        0x5be0cd19137e2179,
    ];
    const SIGMA: [[usize; 16]; 12] = [
        [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
        [14, 10, 4, 8, 9, 15, 13, 6, 1, 12, 0, 2, 11, 7, 5, 3],
        [11, 8, 12, 0, 5, 2, 15, 13, 10, 14, 3, 6, 7, 1, 9, 4],
        [7, 9, 3, 1, 13, 12, 11, 14, 2, 6, 5, 10, 4, 0, 15, 8],
        [9, 0, 5, 7, 2, 4, 10, 15, 14, 1, 11, 12, 6, 8, 3, 13],
        [2, 12, 6, 10, 0, 11, 8, 3, 4, 13, 7, 5, 15, 14, 1, 9],
        [12, 5, 1, 15, 14, 13, 4, 10, 0, 7, 6, 3, 9, 2, 8, 11],
        [13, 11, 7, 14, 12, 1, 3, 9, 5, 0, 15, 4, 8, 6, 2, 10],
        [6, 15, 14, 9, 11, 3, 0, 8, 12, 2, 13, 7, 1, 4, 10, 5],
        [10, 2, 8, 4, 7, 6, 1, 5, 15, 11, 9, 14, 3, 12, 13, 0],
        [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
        [14, 10, 4, 8, 9, 15, 13, 6, 1, 12, 0, 2, 11, 7, 5, 3],
    ];
    let mut h = IV;
    h[0] ^= 0x01010040;
    let compress = |h: &mut [u64; 8], block: &[u8; 128], t: u128, last: bool| {
        let mut v = [0u64; 16];
        v[..8].copy_from_slice(h);
        v[8..16].copy_from_slice(&IV);
        v[12] ^= t as u64;
        v[13] ^= (t >> 64) as u64;
        if last {
            v[14] = !v[14];
        }
        let mut m = [0u64; 16];
        for (i, slot) in m.iter_mut().enumerate() {
            let off = i * 8;
            *slot = u64::from_le_bytes([
                block[off],
                block[off + 1],
                block[off + 2],
                block[off + 3],
                block[off + 4],
                block[off + 5],
                block[off + 6],
                block[off + 7],
            ]);
        }
        let mix = |v: &mut [u64; 16], a: usize, b: usize, c: usize, d: usize, x: u64, y: u64| {
            v[a] = v[a].wrapping_add(v[b]).wrapping_add(x);
            v[d] = (v[d] ^ v[a]).rotate_right(32);
            v[c] = v[c].wrapping_add(v[d]);
            v[b] = (v[b] ^ v[c]).rotate_right(24);
            v[a] = v[a].wrapping_add(v[b]).wrapping_add(y);
            v[d] = (v[d] ^ v[a]).rotate_right(16);
            v[c] = v[c].wrapping_add(v[d]);
            v[b] = (v[b] ^ v[c]).rotate_right(63);
        };
        for s in SIGMA {
            mix(&mut v, 0, 4, 8, 12, m[s[0]], m[s[1]]);
            mix(&mut v, 1, 5, 9, 13, m[s[2]], m[s[3]]);
            mix(&mut v, 2, 6, 10, 14, m[s[4]], m[s[5]]);
            mix(&mut v, 3, 7, 11, 15, m[s[6]], m[s[7]]);
            mix(&mut v, 0, 5, 10, 15, m[s[8]], m[s[9]]);
            mix(&mut v, 1, 6, 11, 12, m[s[10]], m[s[11]]);
            mix(&mut v, 2, 7, 8, 13, m[s[12]], m[s[13]]);
            mix(&mut v, 3, 4, 9, 14, m[s[14]], m[s[15]]);
        }
        for i in 0..8 {
            h[i] ^= v[i] ^ v[i + 8];
        }
    };

    let mut offset = 0usize;
    let mut t: u128 = 0;
    while data.len().saturating_sub(offset) > 128 {
        let mut block = [0u8; 128];
        block.copy_from_slice(&data[offset..offset + 128]);
        offset += 128;
        t += 128;
        compress(&mut h, &block, t, false);
    }
    let remaining = &data[offset..];
    let mut final_block = [0u8; 128];
    final_block[..remaining.len()].copy_from_slice(remaining);
    t += remaining.len() as u128;
    compress(&mut h, &final_block, t, true);

    let mut out = [0u8; 64];
    for (i, word) in h.iter().enumerate() {
        out[i * 8..(i + 1) * 8].copy_from_slice(&word.to_le_bytes());
    }
    out
}

pub fn verify_minisign_signature(
    pubkey: &MinisignPublicKey,
    sig: &MinisignSignature,
    signed_payload: &[u8],
    verifier: &dyn Ed25519Verifier,
) -> Result<(), UpdateError> {
    if sig.key_id != pubkey.key_id {
        return Err(UpdateError::KeyIdMismatch);
    }
    let prehashed;
    let data_to_verify: &[u8] = match sig.algorithm {
        MinisignAlgorithm::PureEd25519 => signed_payload,
        MinisignAlgorithm::PrehashedBlake2bEd25519 => {
            prehashed = blake2b_512(signed_payload);
            &prehashed
        }
    };
    if !verifier.verify(&pubkey.public_key, data_to_verify, &sig.signature) {
        return Err(UpdateError::SignatureVerificationFailed);
    }
    let global_msg = sig.global_message();
    if !verifier.verify(&pubkey.public_key, &global_msg, &sig.global_signature) {
        return Err(UpdateError::SignatureVerificationFailed);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
