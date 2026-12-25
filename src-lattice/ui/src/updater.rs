pub const ALLOWED_RELEASE_HOSTS: [&str; 3] = [
    "github.com",
    "release-assets.githubusercontent.com",
    "objects.githubusercontent.com",
];

pub const WINDOWS_X64_NSIS_TARGET: &str = "windows-x86_64-nsis";
pub const WINDOWS_X64_TARGET: &str = "windows-x86_64";
pub const WINDOWS_ARM64_NSIS_TARGET: &str = "windows-aarch64-nsis";
pub const WINDOWS_ARM64_TARGET: &str = "windows-aarch64";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateError {
    UnsupportedPlatform(&'static str),
    InvalidManifest(&'static str),
    DisallowedHost(&'static str),
    NotNewer,
    InvalidPublicKey(&'static str),
    InvalidSignature(&'static str),
    KeyIdMismatch,
    SignatureVerificationFailed,
    SizeMismatch(&'static str),
    DigestMismatch,
    FreshnessRefused(String),
    Transport(String),
}

impl std::fmt::Display for UpdateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnsupportedPlatform(msg)
            | Self::InvalidManifest(msg)
            | Self::DisallowedHost(msg)
            | Self::InvalidPublicKey(msg)
            | Self::InvalidSignature(msg)
            | Self::SizeMismatch(msg) => f.write_str(msg),
            Self::NotNewer => f.write_str("The offered release is not newer than this build."),
            Self::KeyIdMismatch => {
                f.write_str("Update signature key ID does not match the pinned updater key.")
            }
            Self::SignatureVerificationFailed => {
                f.write_str("Update cryptographic signature verification failed.")
            }
            Self::DigestMismatch => {
                f.write_str("Downloaded update does not match its signed SHA-256 digest.")
            }
            Self::FreshnessRefused(msg) | Self::Transport(msg) => f.write_str(msg),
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

pub fn updater_targets_for_os(
    os: &str,
    arch: &str,
) -> Result<&'static [&'static str], UpdateError> {
    match (os, arch) {
        ("windows", "x86_64") => Ok(&[WINDOWS_X64_NSIS_TARGET, WINDOWS_X64_TARGET]),
        ("windows", "aarch64") => Ok(&[WINDOWS_ARM64_NSIS_TARGET, WINDOWS_ARM64_TARGET]),
        ("linux", _) => Err(UpdateError::UnsupportedPlatform(
            "In-app updates stay off on Linux. Get new versions where you downloaded Sesame, or through your package manager.",
        )),
        _ => Err(UpdateError::UnsupportedPlatform(
            "In-app updates are not enabled for this platform.",
        )),
    }
}

pub fn updater_target_for_os(os: &str, arch: &str) -> Result<&'static str, UpdateError> {
    updater_targets_for_os(os, arch).map(|targets| targets[0])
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

impl MinisignPublicKey {
    pub fn key_id_hex(&self) -> String {
        let mut out = String::with_capacity(16);
        for b in self.key_id.iter().rev() {
            out.push_str(&format!("{b:02X}"));
        }
        out
    }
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

pub fn encode_base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = u32::from(*chunk.get(1).unwrap_or(&0));
        let b2 = u32::from(*chunk.get(2).unwrap_or(&0));
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((n >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(n & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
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

pub fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity(data.len() + 72);
    padded.extend_from_slice(data);
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());
    for block in padded.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                block[i * 4],
                block[i * 4 + 1],
                block[i * 4 + 2],
                block[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        for (slot, delta) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *slot = slot.wrapping_add(delta);
        }
    }
    let mut out = String::with_capacity(64);
    for word in h {
        out.push_str(&format!("{word:08x}"));
    }
    out
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseManifestEntry {
    pub version: String,
    pub download_url: String,
    pub signature: String,
}

struct JsonScanner<'a> {
    src: &'a str,
    pos: usize,
}

impl<'a> JsonScanner<'a> {
    fn new(src: &'a str) -> Self {
        Self { src, pos: 0 }
    }

    fn rest(&self) -> &'a str {
        &self.src[self.pos..]
    }

    fn skip_ws(&mut self) {
        while let Some(ch) = self.rest().chars().next() {
            if ch.is_ascii_whitespace() {
                self.pos += ch.len_utf8();
            } else {
                break;
            }
        }
    }

    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    fn consume_char(&mut self, expected: char) -> bool {
        self.skip_ws();
        if self.peek() == Some(expected) {
            self.pos += expected.len_utf8();
            true
        } else {
            false
        }
    }

    fn parse_string(&mut self) -> Option<String> {
        self.skip_ws();
        if self.peek() != Some('"') {
            return None;
        }
        self.pos += 1;
        let mut out = String::new();
        while let Some(ch) = self.rest().chars().next() {
            self.pos += ch.len_utf8();
            if ch == '"' {
                return Some(out);
            }
            if ch == '\\' {
                let esc = self.rest().chars().next()?;
                self.pos += esc.len_utf8();
                match esc {
                    '"' => out.push('"'),
                    '\\' => out.push('\\'),
                    '/' => out.push('/'),
                    'b' => out.push('\u{0008}'),
                    'f' => out.push('\u{000c}'),
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    't' => out.push('\t'),
                    'u' => {
                        let hex = self.rest().get(..4)?;
                        let code = u16::from_str_radix(hex, 16).ok()?;
                        self.pos += 4;
                        let scalar = if (0xD800..=0xDBFF).contains(&code) {
                            let low = self.rest().strip_prefix("\\u")?.get(..4)?;
                            let low = u16::from_str_radix(low, 16).ok()?;
                            if !(0xDC00..=0xDFFF).contains(&low) {
                                return None;
                            }
                            self.pos += 6;
                            0x10000 + ((u32::from(code) - 0xD800) << 10) + u32::from(low) - 0xDC00
                        } else {
                            u32::from(code)
                        };
                        out.push(char::from_u32(scalar)?);
                    }
                    _ => return None,
                }
            } else if ch.is_control() {
                return None;
            } else {
                out.push(ch);
            }
        }
        None
    }

    fn skip_value(&mut self) -> Option<&'a str> {
        self.skip_ws();
        let start = self.pos;
        match self.peek()? {
            '"' => {
                let _ = self.parse_string()?;
                Some(&self.src[start..self.pos])
            }
            '{' => {
                self.pos += 1;
                self.skip_ws();
                if self.peek() == Some('}') {
                    self.pos += 1;
                    return Some(&self.src[start..self.pos]);
                }
                loop {
                    let _ = self.parse_string()?;
                    if !self.consume_char(':') {
                        return None;
                    }
                    let _ = self.skip_value()?;
                    self.skip_ws();
                    if self.consume_char(',') {
                        continue;
                    }
                    if self.consume_char('}') {
                        return Some(&self.src[start..self.pos]);
                    }
                    return None;
                }
            }
            '[' => {
                self.pos += 1;
                self.skip_ws();
                if self.peek() == Some(']') {
                    self.pos += 1;
                    return Some(&self.src[start..self.pos]);
                }
                loop {
                    let _ = self.skip_value()?;
                    self.skip_ws();
                    if self.consume_char(',') {
                        continue;
                    }
                    if self.consume_char(']') {
                        return Some(&self.src[start..self.pos]);
                    }
                    return None;
                }
            }
            _ => {
                while let Some(ch) = self.rest().chars().next() {
                    if ch.is_ascii_whitespace() || matches!(ch, ',' | '}' | ']') {
                        break;
                    }
                    self.pos += ch.len_utf8();
                }
                if self.pos == start {
                    None
                } else {
                    Some(&self.src[start..self.pos])
                }
            }
        }
    }

    fn direct_object_fields(&mut self) -> Option<Vec<(String, &'a str)>> {
        if !self.consume_char('{') {
            return None;
        }
        let mut fields = Vec::new();
        self.skip_ws();
        if self.consume_char('}') {
            return Some(fields);
        }
        loop {
            let key = self.parse_string()?;
            if !self.consume_char(':') {
                return None;
            }
            let raw_val = self.skip_value()?;
            fields.push((key, raw_val));
            self.skip_ws();
            if self.consume_char(',') {
                continue;
            }
            if self.consume_char('}') {
                return Some(fields);
            }
            return None;
        }
    }
}

fn direct_string_field(fields: &[(String, &str)], key: &str) -> Option<String> {
    let raw = fields.iter().find(|(k, _)| k == key).map(|(_, v)| *v)?;
    let mut scanner = JsonScanner::new(raw);
    let value = scanner.parse_string()?;
    scanner.skip_ws();
    (scanner.pos == raw.len()).then_some(value)
}

fn direct_object_field<'a>(fields: &'a [(String, &'a str)], key: &str) -> Option<&'a str> {
    let raw = fields.iter().find(|(k, _)| k == key).map(|(_, v)| *v)?;
    raw.trim_start().starts_with('{').then_some(raw)
}

pub fn parse_latest_manifest_for_targets(
    json: &str,
    current_version: &str,
    target_platforms: &[&str],
) -> Result<ReleaseManifestEntry, UpdateError> {
    let mut root_scanner = JsonScanner::new(json);
    let root_fields = root_scanner
        .direct_object_fields()
        .ok_or(UpdateError::InvalidManifest(
            "Manifest must be a JSON object.",
        ))?;
    root_scanner.skip_ws();
    if root_scanner.pos != json.len() {
        return Err(UpdateError::InvalidManifest(
            "Manifest contains trailing non-JSON content.",
        ));
    }
    let version = direct_string_field(&root_fields, "version")
        .ok_or(UpdateError::InvalidManifest("Manifest is missing version."))?;
    if !is_newer_version(current_version, &version)? {
        return Err(UpdateError::NotNewer);
    }
    let platforms_raw = direct_object_field(&root_fields, "platforms").ok_or(
        UpdateError::InvalidManifest("Manifest is missing platforms."),
    )?;
    let platforms_fields = JsonScanner::new(platforms_raw)
        .direct_object_fields()
        .ok_or(UpdateError::InvalidManifest(
            "Manifest platforms must be a JSON object.",
        ))?;
    let entry_raw = target_platforms
        .iter()
        .find_map(|target| direct_object_field(&platforms_fields, target))
        .ok_or(UpdateError::InvalidManifest(
            "Manifest has no entry for this platform.",
        ))?;
    let entry_fields =
        JsonScanner::new(entry_raw)
            .direct_object_fields()
            .ok_or(UpdateError::InvalidManifest(
                "Platform entry must be a JSON object.",
            ))?;
    let raw_url = direct_string_field(&entry_fields, "url").ok_or(UpdateError::InvalidManifest(
        "Platform entry is missing url.",
    ))?;
    let download_url = validate_release_download_url(&raw_url)?;
    let signature = direct_string_field(&entry_fields, "signature").ok_or(
        UpdateError::InvalidManifest("Platform entry is missing signature."),
    )?;
    if signature.trim().is_empty() {
        return Err(UpdateError::InvalidSignature(
            "Platform entry signature is empty.",
        ));
    }
    Ok(ReleaseManifestEntry {
        version,
        download_url,
        signature,
    })
}

pub fn parse_latest_manifest(
    json: &str,
    current_version: &str,
    target_platform: &str,
) -> Result<ReleaseManifestEntry, UpdateError> {
    parse_latest_manifest_for_targets(json, current_version, &[target_platform])
}

pub struct SignedSizeGuard {
    expected_bytes: u64,
    received: u64,
}

impl SignedSizeGuard {
    pub fn new(expected_bytes: u64) -> Self {
        Self {
            expected_bytes,
            received: 0,
        }
    }

    pub fn check_announced_length(&self, announced: Option<u64>) -> Result<(), UpdateError> {
        if announced.is_some_and(|len| len != self.expected_bytes) {
            return Err(UpdateError::SizeMismatch(
                "The update server announced a size that differs from the signed receipt.",
            ));
        }
        Ok(())
    }

    pub fn push_chunk(&mut self, chunk_len: usize) -> Result<u64, UpdateError> {
        self.received = self.received.saturating_add(chunk_len as u64);
        if self.received > self.expected_bytes {
            return Err(UpdateError::SizeMismatch(
                "The update download exceeded its signed size.",
            ));
        }
        Ok(self.received)
    }

    pub fn finish(&self) -> Result<(), UpdateError> {
        if self.received != self.expected_bytes {
            return Err(UpdateError::SizeMismatch(
                "The update download ended before reaching its signed size.",
            ));
        }
        Ok(())
    }
}

pub fn verify_downloaded_artifact(
    bytes: &[u8],
    expected_bytes: u64,
    expected_sha256: &str,
) -> Result<(), UpdateError> {
    if bytes.len() as u64 != expected_bytes {
        return Err(UpdateError::SizeMismatch(
            "Downloaded installer size does not match the signed receipt.",
        ));
    }
    let actual = sha256_hex(bytes);
    if !actual.eq_ignore_ascii_case(expected_sha256.trim()) {
        return Err(UpdateError::DigestMismatch);
    }
    Ok(())
}

pub fn windows_installer_handoff_args(extra_args: &[String]) -> Vec<String> {
    let mut args = vec![
        "/P".to_string(),
        "/UPDATE".to_string(),
        "/R".to_string(),
        "/ARGS".to_string(),
    ];
    args.extend(extra_args.iter().cloned());
    args
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignedReceiptExpectation {
    pub expected_bytes: u64,
    pub expected_sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifiedUpdatePackage {
    pub version: String,
    pub bytes: Vec<u8>,
    pub installer_args: Vec<String>,
}

pub trait UpdateTransport {
    fn fetch_manifest(&mut self) -> Result<String, UpdateError>;
    fn confirm_freshness(
        &mut self,
        offered_version: &str,
    ) -> Result<SignedReceiptExpectation, UpdateError>;
    fn download_artifact(
        &mut self,
        url: &str,
        guard: &mut SignedSizeGuard,
    ) -> Result<Vec<u8>, UpdateError>;
}

pub fn check_and_verify_update(
    os: &str,
    arch: &str,
    current_version: &str,
    pinned_pubkey: &MinisignPublicKey,
    transport: &mut dyn UpdateTransport,
    verifier: &dyn Ed25519Verifier,
    extra_installer_args: &[String],
) -> Result<VerifiedUpdatePackage, UpdateError> {
    let targets = updater_targets_for_os(os, arch)?;
    let manifest_json = transport.fetch_manifest()?;
    let entry = parse_latest_manifest_for_targets(&manifest_json, current_version, targets)?;
    let sig = parse_minisign_signature(&entry.signature)?;
    if sig.key_id != pinned_pubkey.key_id {
        return Err(UpdateError::KeyIdMismatch);
    }
    let receipt = transport.confirm_freshness(&entry.version)?;
    let mut guard = SignedSizeGuard::new(receipt.expected_bytes);
    let bytes = transport.download_artifact(&entry.download_url, &mut guard)?;
    guard.finish()?;
    verify_downloaded_artifact(&bytes, receipt.expected_bytes, &receipt.expected_sha256)?;
    verify_minisign_signature(pinned_pubkey, &sig, &bytes, verifier)?;
    Ok(VerifiedUpdatePackage {
        version: entry.version,
        bytes,
        installer_args: windows_installer_handoff_args(extra_installer_args),
    })
}

#[cfg(test)]
mod tests;
