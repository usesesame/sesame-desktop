use latticeui::secret::Secret;

const MAX_IMPORT_BYTES: usize = 2 * 1024 * 1024;
const MAX_IMPORT_ROWS: usize = 10_000;

const LOWER: &[u8] = b"abcdefghijklmnopqrstuvwxyz";
const LOWER_NO_AMBIG: &[u8] = b"abcdefghjkmnpqrstuvwxyz";
const UPPER: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ";
const UPPER_NO_AMBIG: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ";
const DIGITS: &[u8] = b"0123456789";
const DIGITS_NO_AMBIG: &[u8] = b"23456789";
const SYMBOLS: &[u8] = b"!@#$%^&*()-_=+[]{}:;,.?";

const WORDLIST: [&str; 128] = [
    "acorn", "alder", "amber", "anchor", "apple", "apron", "arbor", "aspen", "atlas", "badge",
    "baker", "basil", "beacon", "berry", "birch", "blade", "bloom", "board", "bough", "brook",
    "brush", "cabin", "cairn", "canal", "canoe", "caper", "cedar", "chalk", "charm", "cider",
    "cliff", "cloak", "cloud", "clover", "coast", "comet", "coral", "crane", "creek", "crest",
    "crown", "daisy", "delta", "drift", "dune", "eagle", "earth", "elder", "elm", "ember", "fable",
    "fern", "field", "finch", "fjord", "flame", "flint", "flora", "flute", "forge", "frost",
    "garden", "glade", "gleam", "globe", "grain", "grape", "grove", "harbor", "haven", "hazel",
    "hearth", "heron", "hill", "hollow", "honey", "inlet", "iris", "island", "ivory", "jasper",
    "juniper", "kayak", "kelp", "kestrel", "kettle", "lantern", "larch", "laurel", "ledge",
    "lemon", "lichen", "lilac", "linden", "linen", "lotus", "maple", "marsh", "meadow", "melon",
    "mesa", "mint", "mist", "moss", "nectar", "needle", "nettle", "oak", "oasis", "ochre", "olive",
    "opal", "orchard", "osprey", "otter", "pebble", "pepper", "petal", "pine", "plover", "poplar",
    "quartz", "quill", "raven", "reed", "ridge", "river", "willow",
];

#[cfg(unix)]
pub fn fill_os_random(buf: &mut [u8]) -> Result<(), &'static str> {
    use std::io::Read;
    let mut file =
        std::fs::File::open("/dev/urandom").map_err(|_| "OS randomness source unavailable")?;
    file.read_exact(buf)
        .map_err(|_| "failed to read OS random bytes")
}

#[cfg(target_os = "windows")]
pub fn fill_os_random(buf: &mut [u8]) -> Result<(), &'static str> {
    const BCRYPT_USE_SYSTEM_PREFERRED_RNG: u32 = 0x0000_0002;
    #[link(name = "bcrypt")]
    unsafe extern "system" {
        fn BCryptGenRandom(
            h_algorithm: *mut std::ffi::c_void,
            pb_buffer: *mut u8,
            cb_buffer: u32,
            dw_flags: u32,
        ) -> i32;
    }
    let len = u32::try_from(buf.len()).map_err(|_| "random request too large")?;
    let status = unsafe {
        BCryptGenRandom(
            std::ptr::null_mut(),
            buf.as_mut_ptr(),
            len,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    if status >= 0 {
        Ok(())
    } else {
        Err("Windows CSPRNG failed")
    }
}

#[cfg(not(any(unix, target_os = "windows")))]
pub fn fill_os_random(_buf: &mut [u8]) -> Result<(), &'static str> {
    Err("OS randomness unsupported on this platform")
}

fn random_index(bound: usize) -> Result<usize, &'static str> {
    if bound == 0 {
        return Err("random bound must be positive");
    }
    if bound == 1 {
        return Ok(0);
    }
    let limit = (u64::MAX / bound as u64) * bound as u64;
    let mut bytes = [0u8; 8];
    loop {
        fill_os_random(&mut bytes)?;
        let val = u64::from_le_bytes(bytes);
        if val < limit {
            return Ok((val % bound as u64) as usize);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PasswordOptions {
    pub length: usize,
    pub lowercase: bool,
    pub uppercase: bool,
    pub digits: bool,
    pub symbols: bool,
    pub exclude_ambiguous: bool,
}

impl Default for PasswordOptions {
    fn default() -> Self {
        Self {
            length: 20,
            lowercase: true,
            uppercase: true,
            digits: true,
            symbols: true,
            exclude_ambiguous: false,
        }
    }
}

fn wipe_bytes(buf: &mut [u8]) {
    for b in buf.iter_mut() {
        unsafe {
            std::ptr::write_volatile(b, 0);
        }
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

pub fn generate_password(opts: PasswordOptions) -> Result<Secret, &'static str> {
    if !(8..=64).contains(&opts.length) {
        return Err("Password length must be between 8 and 64 characters.");
    }
    let mut groups: Vec<&[u8]> = Vec::new();
    if opts.lowercase {
        groups.push(if opts.exclude_ambiguous {
            LOWER_NO_AMBIG
        } else {
            LOWER
        });
    }
    if opts.uppercase {
        groups.push(if opts.exclude_ambiguous {
            UPPER_NO_AMBIG
        } else {
            UPPER
        });
    }
    if opts.digits {
        groups.push(if opts.exclude_ambiguous {
            DIGITS_NO_AMBIG
        } else {
            DIGITS
        });
    }
    if opts.symbols {
        groups.push(SYMBOLS);
    }
    if groups.is_empty() {
        return Err("Select at least one character set.");
    }
    let mut pool = Vec::new();
    for g in &groups {
        pool.extend_from_slice(g);
    }
    let mut chars: Vec<u8> = Vec::with_capacity(opts.length);
    for g in &groups {
        let idx = random_index(g.len())?;
        chars.push(g[idx]);
    }
    while chars.len() < opts.length {
        let idx = random_index(pool.len())?;
        chars.push(pool[idx]);
    }
    for i in (1..chars.len()).rev() {
        let j = random_index(i + 1)?;
        chars.swap(i, j);
    }
    let mut out = Secret::with_capacity(chars.len());
    for &b in &chars {
        out.push(b as char);
    }
    wipe_bytes(&mut chars);
    Ok(out)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PassphraseOptions {
    pub words: usize,
    pub separator: char,
    pub capitalize: bool,
    pub include_number: bool,
}

impl Default for PassphraseOptions {
    fn default() -> Self {
        Self {
            words: 5,
            separator: '-',
            capitalize: true,
            include_number: true,
        }
    }
}

pub const MAX_WORDS: usize = 12;

pub fn generate_passphrase(opts: PassphraseOptions) -> Result<Secret, &'static str> {
    if !(4..=MAX_WORDS).contains(&opts.words) {
        return Err("Passphrase must have between 4 and 12 words.");
    }
    if !matches!(opts.separator, '-' | ' ' | '.' | '_') {
        return Err("Choose a valid separator.");
    }
    let num_word = if opts.include_number {
        Some(random_index(opts.words)?)
    } else {
        None
    };
    let mut out = Secret::with_capacity(opts.words * 10);
    for i in 0..opts.words {
        if i > 0 {
            out.push(opts.separator);
        }
        let word = WORDLIST[random_index(WORDLIST.len())?];
        let mut chars = word.chars();
        if let Some(first) = chars.next() {
            if opts.capitalize {
                out.push(first.to_ascii_uppercase());
            } else {
                out.push(first);
            }
            for ch in chars {
                out.push(ch);
            }
        }
        if num_word == Some(i) {
            let digit = random_index(10)? as u8;
            out.push((b'0' + digit) as char);
        }
    }
    Ok(out)
}

pub fn generate_recovery_kit() -> Result<Secret, &'static str> {
    const ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let mut out = Secret::with_capacity(48);
    out.push_str("SESAME-RK-");
    for group in 0..6 {
        if group > 0 {
            out.push('-');
        }
        for _ in 0..4 {
            let idx = random_index(ALPHABET.len())?;
            out.push(ALPHABET[idx] as char);
        }
    }
    Ok(out)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum StrengthLevel {
    Weak,
    Fair,
    Strong,
    VeryStrong,
}

impl StrengthLevel {
    pub fn label(self) -> &'static str {
        match self {
            Self::Weak => "Weak",
            Self::Fair => "Fair",
            Self::Strong => "Strong",
            Self::VeryStrong => "Very strong",
        }
    }
}

pub fn evaluate_strength(value: &str) -> (StrengthLevel, u8) {
    let analysis = sesame_core::analyse_password_value(value);
    let score = if analysis.has("compromised-pattern") {
        analysis.score.min(2)
    } else {
        analysis.score
    };
    let level = match score {
        0 | 1 => StrengthLevel::Weak,
        2 => StrengthLevel::Fair,
        3 => StrengthLevel::Strong,
        _ => StrengthLevel::VeryStrong,
    };
    let shown = if value.is_empty() { 0 } else { score.max(1) };
    (level, shown)
}

pub fn password_weakness(value: &str) -> Option<&'static str> {
    let analysis = sesame_core::analyse_password_value(value);
    if value.is_empty() {
        None
    } else if analysis.has("common-password") {
        Some("Attackers try this password first.")
    } else if analysis.has("compromised-pattern") {
        Some("It has a pattern attackers try first.")
    } else if analysis.has("weak-password") {
        Some("Make it longer.")
    } else {
        None
    }
}

pub fn decode_base32(raw: &str) -> Result<Vec<u8>, &'static str> {
    let cleaned: String = raw
        .chars()
        .filter(|c| !c.is_ascii_whitespace() && *c != '-')
        .collect();
    let trimmed = cleaned.trim_end_matches('=');
    if trimmed.is_empty() {
        return Err("Enter a Base32 authenticator secret.");
    }
    let mut out = Vec::with_capacity(trimmed.len() * 5 / 8);
    let mut buffer: u32 = 0;
    let mut bits: u32 = 0;
    for byte in trimmed.bytes() {
        let val = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a',
            b'2'..=b'7' => byte - b'2' + 26,
            _ => return Err("Secret contains invalid Base32 characters."),
        };
        buffer = (buffer << 5) | u32::from(val);
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
            buffer &= (1u32 << bits) - 1;
        }
    }
    if out.is_empty() {
        return Err("Authenticator secret is too short.");
    }
    Ok(out)
}

pub(crate) fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h0: u32 = 0x6745_2301;
    let mut h1: u32 = 0xEFCD_AB89;
    let mut h2: u32 = 0x98BA_DCFE;
    let mut h3: u32 = 0x1032_5476;
    let mut h4: u32 = 0xC3D2_E1F0;

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = Vec::with_capacity(data.len() + 72);
    msg.extend_from_slice(data);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 80];
        for (i, word) in chunk.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes(*word);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let (mut a, mut b, mut c, mut d, mut e) = (h0, h1, h2, h3, h4);
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A82_7999),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
                _ => (b ^ c ^ d, 0xCA62_C1D6),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        h0 = h0.wrapping_add(a);
        h1 = h1.wrapping_add(b);
        h2 = h2.wrapping_add(c);
        h3 = h3.wrapping_add(d);
        h4 = h4.wrapping_add(e);
    }

    let mut out = [0u8; 20];
    for (i, h) in [h0, h1, h2, h3, h4].into_iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&h.to_be_bytes());
    }
    out
}

fn hmac_sha1(key: &[u8], message: &[u8]) -> [u8; 20] {
    let mut block_key = [0u8; 64];
    if key.len() > 64 {
        let digest = sha1(key);
        block_key[..20].copy_from_slice(&digest);
    } else {
        block_key[..key.len()].copy_from_slice(key);
    }
    let mut inner = Vec::with_capacity(64 + message.len());
    for b in block_key {
        inner.push(b ^ 0x36);
    }
    inner.extend_from_slice(message);
    let mut inner_hash = sha1(&inner);
    wipe_bytes(&mut inner);

    let mut outer = Vec::with_capacity(64 + 20);
    for b in block_key {
        outer.push(b ^ 0x5C);
    }
    outer.extend_from_slice(&inner_hash);
    let digest = sha1(&outer);
    wipe_bytes(&mut inner_hash);
    wipe_bytes(&mut outer);
    wipe_bytes(&mut block_key);
    digest
}

pub fn totp_code_from_bytes(
    key: &[u8],
    unix_secs: u64,
    period: u64,
    digits: u32,
) -> Result<(String, u64), &'static str> {
    if key.is_empty() {
        return Err("Authenticator secret cannot be empty.");
    }
    if period == 0 || !(6..=8).contains(&digits) {
        return Err("Invalid TOTP parameters.");
    }
    let counter = unix_secs / period;
    let remaining = period - (unix_secs % period);
    let mac = hmac_sha1(key, &counter.to_be_bytes());
    let offset = (mac[19] & 0x0F) as usize;
    let binary = ((u32::from(mac[offset]) & 0x7F) << 24)
        | (u32::from(mac[offset + 1]) << 16)
        | (u32::from(mac[offset + 2]) << 8)
        | u32::from(mac[offset + 3]);
    let modulo = 10u32.pow(digits);
    let code = binary % modulo;
    Ok((
        format!("{code:0width$}", width = digits as usize),
        remaining,
    ))
}

pub fn totp_code(
    secret_b32: &str,
    unix_secs: u64,
    period: u64,
    digits: u32,
) -> Result<(String, u64), &'static str> {
    let mut key = decode_base32(secret_b32)?;
    let result = totp_code_from_bytes(&key, unix_secs, period, digits);
    wipe_bytes(&mut key);
    result
}

pub fn sanitize_csv_cell(value: &str) -> String {
    let first_raw = value.chars().next();
    let first_trimmed = value.trim_start().chars().next();
    let needs_prefix = first_raw.is_some_and(|c| matches!(c, '=' | '+' | '-' | '@' | '\t' | '\r'))
        || first_trimmed.is_some_and(|c| matches!(c, '=' | '+' | '-' | '@'));
    let safe = if needs_prefix {
        format!("'{value}")
    } else {
        value.to_owned()
    };
    if safe.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", safe.replace('"', "\"\""))
    } else {
        safe
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportedLoginRow {
    pub name: String,
    pub website: String,
    pub username: String,
    pub notes: String,
    pub folder: Option<String>,
    pub tags: Vec<String>,
}

pub fn export_csv_rows(rows: &[ImportedLoginRow]) -> String {
    let structured = rows
        .iter()
        .flat_map(|row| &row.tags)
        .any(|tag| tag.contains([',', ';']));
    let column = if structured { "tags_json" } else { "tags" };
    let mut out = format!("name,website,username,folder,{column},notes\n");
    for row in rows {
        let fields = [
            sanitize_csv_cell(&row.name),
            sanitize_csv_cell(&row.website),
            sanitize_csv_cell(&row.username),
            sanitize_csv_cell(row.folder.as_deref().unwrap_or("")),
            if structured {
                sanitize_csv_cell(&json_tags(&row.tags))
            } else {
                sanitize_csv_cell(&row.tags.join(";"))
            },
            sanitize_csv_cell(&row.notes),
        ];
        out.push_str(&fields.join(","));
        out.push('\n');
    }
    out
}

fn escape_json_str(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn json_tags(tags: &[String]) -> String {
    let values = tags
        .iter()
        .map(|tag| escape_json_str(tag))
        .collect::<Vec<_>>();
    format!("[{}]", values.join(","))
}

pub fn export_json_rows(rows: &[ImportedLoginRow]) -> String {
    let mut out = String::from("{\n  \"version\": 1,\n  \"items\": [");
    for (idx, row) in rows.iter().enumerate() {
        let folder = row
            .folder
            .as_deref()
            .map_or("null".to_owned(), escape_json_str);
        let fields = [
            ("name", escape_json_str(&row.name)),
            ("website", escape_json_str(&row.website)),
            ("username", escape_json_str(&row.username)),
            ("folder", folder),
            ("tags", json_tags(&row.tags)),
            ("notes", escape_json_str(&row.notes)),
        ]
        .map(|(name, value)| format!("      \"{name}\": {value}"));
        out.push_str(if idx > 0 { ",\n    {\n" } else { "\n    {\n" });
        out.push_str(&fields.join(",\n"));
        out.push_str("\n    }");
    }
    out.push_str(if rows.is_empty() {
        "]\n}\n"
    } else {
        "\n  ]\n}\n"
    });
    out
}

fn parse_csv_records(raw: &str) -> Result<Vec<Vec<String>>, &'static str> {
    let mut records = Vec::new();
    let mut row = Vec::new();
    let mut current = String::new();
    let mut chars = raw.chars().peekable();
    let mut in_quotes = false;
    while let Some(ch) = chars.next() {
        if in_quotes {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    current.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                current.push(ch);
            }
        } else if ch == '"' && current.is_empty() {
            in_quotes = true;
        } else if ch == ',' {
            row.push(std::mem::take(&mut current));
        } else if ch == '\n' || ch == '\r' {
            if ch == '\r' && chars.peek() == Some(&'\n') {
                chars.next();
            }
            if !row.is_empty() || !current.trim().is_empty() {
                row.push(std::mem::take(&mut current));
                records.push(std::mem::take(&mut row));
                if records.len() > MAX_IMPORT_ROWS + 1 {
                    return Err("Import exceeds the 10,000 item limit.");
                }
            } else {
                current.clear();
            }
        } else {
            current.push(ch);
        }
    }
    if in_quotes {
        return Err("Unclosed quote in CSV import.");
    }
    if !row.is_empty() || !current.trim().is_empty() {
        row.push(current);
        records.push(row);
    }
    Ok(records)
}

pub fn parse_csv_import(raw: &str) -> Result<Vec<ImportedLoginRow>, &'static str> {
    if raw.len() > MAX_IMPORT_BYTES {
        return Err("Import file exceeds the 2 MiB limit.");
    }
    let mut records = parse_csv_records(raw)?.into_iter();
    let Some(header_row) = records.next() else {
        return Err("Import file is empty.");
    };
    let headers: Vec<String> = header_row
        .into_iter()
        .map(|h| h.trim().to_ascii_lowercase())
        .collect();
    let col = |names: &[&str]| headers.iter().position(|h| names.iter().any(|n| h == n));
    let Some(name_col) = col(&["name", "title"]) else {
        return Err("CSV import requires a name or title column.");
    };
    let site_col = col(&["website", "url", "login_uri"]);
    let user_col = col(&["username", "login_username", "user"]);
    let folder_col = col(&["folder", "group"]);
    let tags_col = col(&["tags"]);
    let structured = col(&["tags_json"]);
    let notes_col = col(&["notes", "note"]);

    let mut rows = Vec::new();
    for cells in records {
        if rows.len() >= MAX_IMPORT_ROWS {
            return Err("Import exceeds the 10,000 item limit.");
        }
        let get = |idx: Option<usize>| {
            idx.and_then(|i| cells.get(i))
                .map(|s| s.trim().to_owned())
                .unwrap_or_default()
        };
        let name = get(Some(name_col));
        if name.is_empty() {
            continue;
        }
        let folder_raw = get(folder_col);
        let tags = if structured.is_some() {
            let raw = get(structured);
            let mut cursor = JsonCursor::new(&raw);
            let JsonVal::Arr(values) = cursor.parse_value(0)? else {
                return Err("Expected a list of tags.");
            };
            cursor.skip_ws();
            if cursor.pos != raw.len() {
                return Err("Unexpected data after the tags.");
            }
            values
                .into_iter()
                .map(|value| match value {
                    JsonVal::Str(tag) => Ok(tag),
                    _ => Err("Expected a text tag."),
                })
                .collect::<Result<Vec<_>, _>>()?
        } else {
            get(tags_col)
                .split([';', ','])
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect()
        };
        rows.push(ImportedLoginRow {
            name,
            website: get(site_col),
            username: get(user_col),
            notes: get(notes_col),
            folder: (!folder_raw.is_empty()).then_some(folder_raw),
            tags,
        });
    }
    if rows.is_empty() {
        return Err("No valid login rows found in CSV import.");
    }
    Ok(rows)
}

enum JsonVal {
    Null,
    Bool,
    Number,
    Str(String),
    Arr(Vec<JsonVal>),
    Obj(Vec<(String, JsonVal)>),
}

struct JsonCursor<'a> {
    raw: &'a str,
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonCursor<'a> {
    fn new(raw: &'a str) -> Self {
        Self {
            raw,
            bytes: raw.as_bytes(),
            pos: 0,
        }
    }

    fn skip_ws(&mut self) {
        while let Some(&b) = self.bytes.get(self.pos) {
            if matches!(b, b' ' | b'\n' | b'\r' | b'\t') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn next_byte(&mut self) -> Option<u8> {
        let b = self.bytes.get(self.pos).copied()?;
        self.pos += 1;
        Some(b)
    }

    fn parse_value(&mut self, depth: usize) -> Result<JsonVal, &'static str> {
        if depth > 16 {
            return Err("JSON import is nested too deeply.");
        }
        self.skip_ws();
        match self.peek() {
            Some(b'"') => self.parse_string().map(JsonVal::Str),
            Some(b'[') => self.parse_array(depth + 1),
            Some(b'{') => self.parse_object(depth + 1),
            Some(b't') => {
                self.expect_bytes(b"true")?;
                Ok(JsonVal::Bool)
            }
            Some(b'f') => {
                self.expect_bytes(b"false")?;
                Ok(JsonVal::Bool)
            }
            Some(b'n') => {
                self.expect_bytes(b"null")?;
                Ok(JsonVal::Null)
            }
            Some(b'-' | b'0'..=b'9') => {
                self.parse_number()?;
                Ok(JsonVal::Number)
            }
            _ => Err("Invalid JSON syntax in import."),
        }
    }

    fn expect_bytes(&mut self, expected: &[u8]) -> Result<(), &'static str> {
        if self.bytes.get(self.pos..self.pos + expected.len()) == Some(expected) {
            self.pos += expected.len();
            Ok(())
        } else {
            Err("Invalid JSON token in import.")
        }
    }

    fn parse_number(&mut self) -> Result<(), &'static str> {
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        let start = self.pos;
        while let Some(b) = self.peek() {
            if matches!(b, b'0'..=b'9' | b'.' | b'e' | b'E' | b'+' | b'-') {
                self.pos += 1;
            } else {
                break;
            }
        }
        if self.pos == start {
            return Err("Invalid JSON number in import.");
        }
        Ok(())
    }

    fn parse_u16_hex(&mut self) -> Result<u16, &'static str> {
        let hex = self
            .bytes
            .get(self.pos..self.pos + 4)
            .ok_or("Truncated JSON unicode escape.")?;
        let hex_str = std::str::from_utf8(hex).map_err(|_| "Invalid JSON unicode escape.")?;
        let code = u16::from_str_radix(hex_str, 16).map_err(|_| "Invalid JSON unicode escape.")?;
        self.pos += 4;
        Ok(code)
    }

    fn parse_string(&mut self) -> Result<String, &'static str> {
        if self.next_byte() != Some(b'"') {
            return Err("Expected JSON string.");
        }
        let mut out = String::new();
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            if b == b'"' {
                self.pos += 1;
                return Ok(out);
            }
            if b == b'\\' {
                self.pos += 1;
                let esc = self.next_byte().ok_or("Truncated JSON escape.")?;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\u{0008}'),
                    b'f' => out.push('\u{000c}'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let code = self.parse_u16_hex()?;
                        if (0xD800..=0xDBFF).contains(&code) {
                            if self.bytes.get(self.pos..self.pos + 2) == Some(b"\\u") {
                                self.pos += 2;
                                let low = self.parse_u16_hex()?;
                                if (0xDC00..=0xDFFF).contains(&low) {
                                    let combined = 0x10000
                                        + ((u32::from(code) - 0xD800) << 10)
                                        + (u32::from(low) - 0xDC00);
                                    out.push(char::from_u32(combined).unwrap_or('\u{FFFD}'));
                                } else {
                                    out.push('\u{FFFD}');
                                    out.push(char::from_u32(u32::from(low)).unwrap_or('\u{FFFD}'));
                                }
                            } else {
                                out.push('\u{FFFD}');
                            }
                        } else {
                            out.push(char::from_u32(u32::from(code)).unwrap_or('\u{FFFD}'));
                        }
                    }
                    _ => return Err("Unsupported JSON escape sequence."),
                }
            } else if b < 0x20 {
                return Err("Unescaped control character in JSON string.");
            } else {
                let tail = self
                    .raw
                    .get(self.pos..)
                    .ok_or("Invalid UTF-8 in JSON string.")?;
                let ch = tail
                    .chars()
                    .next()
                    .ok_or("Unexpected end of JSON string.")?;
                out.push(ch);
                self.pos += ch.len_utf8();
            }
        }
        Err("Unterminated JSON string.")
    }

    fn parse_array(&mut self, depth: usize) -> Result<JsonVal, &'static str> {
        self.pos += 1;
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(JsonVal::Arr(items));
        }
        loop {
            if items.len() >= MAX_IMPORT_ROWS {
                return Err("Import exceeds the 10,000 item limit.");
            }
            items.push(self.parse_value(depth)?);
            self.skip_ws();
            match self.next_byte() {
                Some(b',') => continue,
                Some(b']') => return Ok(JsonVal::Arr(items)),
                _ => return Err("Expected comma or closing bracket in JSON array."),
            }
        }
    }

    fn parse_object(&mut self, depth: usize) -> Result<JsonVal, &'static str> {
        self.pos += 1;
        let mut pairs = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(JsonVal::Obj(pairs));
        }
        loop {
            self.skip_ws();
            let key = self.parse_string()?;
            self.skip_ws();
            if self.next_byte() != Some(b':') {
                return Err("Expected colon in JSON object.");
            }
            let val = self.parse_value(depth)?;
            pairs.push((key, val));
            self.skip_ws();
            match self.next_byte() {
                Some(b',') => continue,
                Some(b'}') => return Ok(JsonVal::Obj(pairs)),
                _ => return Err("Expected comma or closing brace in JSON object."),
            }
        }
    }
}

pub fn parse_json_import(raw: &str) -> Result<Vec<ImportedLoginRow>, &'static str> {
    if raw.len() > MAX_IMPORT_BYTES {
        return Err("Import file exceeds the 2 MiB limit.");
    }
    let mut cursor = JsonCursor::new(raw);
    let root = cursor.parse_value(0)?;
    cursor.skip_ws();
    if cursor.pos != cursor.bytes.len() {
        return Err("Unexpected trailing data after JSON import.");
    }
    let items = match root {
        JsonVal::Arr(arr) => arr,
        JsonVal::Obj(pairs) => {
            let found = pairs
                .into_iter()
                .find(|(k, _)| k == "items")
                .map(|(_, v)| v);
            match found {
                Some(JsonVal::Arr(arr)) => arr,
                _ => return Err("JSON import requires an items array."),
            }
        }
        _ => return Err("JSON import must be an array or an object with items."),
    };
    let mut rows = Vec::new();
    for item in items {
        if rows.len() >= MAX_IMPORT_ROWS {
            return Err("Import exceeds the 10,000 item limit.");
        }
        let JsonVal::Obj(pairs) = item else {
            return Err("Each JSON import entry must be an object.");
        };
        let mut name = String::new();
        let mut website = String::new();
        let mut username = String::new();
        let mut notes = String::new();
        let mut folder = None;
        let mut tags = Vec::new();
        for (k, v) in pairs {
            match (k.as_str(), v) {
                ("name" | "title", JsonVal::Str(s)) => name = s.trim().to_owned(),
                ("website" | "url", JsonVal::Str(s)) => website = s.trim().to_owned(),
                ("username" | "user", JsonVal::Str(s)) => username = s.trim().to_owned(),
                ("notes" | "note", JsonVal::Str(s)) => notes = s.trim().to_owned(),
                ("folder", JsonVal::Str(s)) => {
                    let trimmed = s.trim();
                    if !trimmed.is_empty() {
                        folder = Some(trimmed.to_owned());
                    }
                }
                ("tags", JsonVal::Arr(arr)) => {
                    for el in arr {
                        if let JsonVal::Str(t) = el {
                            let trimmed = t.trim();
                            if !trimmed.is_empty() {
                                tags.push(trimmed.to_owned());
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        if !name.is_empty() {
            rows.push(ImportedLoginRow {
                name,
                website,
                username,
                notes,
                folder,
                tags,
            });
        }
    }
    if rows.is_empty() {
        return Err("No valid login rows found in JSON import.");
    }
    Ok(rows)
}

pub fn parse_import(raw: &str) -> Result<Vec<ImportedLoginRow>, &'static str> {
    let trimmed = raw.trim_start();
    if trimmed.starts_with('{') || trimmed.starts_with('[') {
        parse_json_import(trimmed)
    } else {
        parse_csv_import(raw)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc6238_sha1_totp_test_vectors_and_base32_validation() {
        let key = b"12345678901234567890";
        assert_eq!(
            totp_code_from_bytes(key, 59, 30, 8).unwrap(),
            ("94287082".into(), 1)
        );
        assert_eq!(
            totp_code_from_bytes(key, 1_111_111_109, 30, 8).unwrap(),
            ("07081804".into(), 1)
        );
        assert_eq!(
            totp_code_from_bytes(key, 1_234_567_890, 30, 8).unwrap(),
            ("89005924".into(), 30)
        );
        let b32 = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";
        assert_eq!(totp_code(b32, 59, 30, 8).unwrap(), ("94287082".into(), 1));
        assert!(totp_code("", 59, 30, 6).is_err());
        assert!(totp_code("INVALID!189", 59, 30, 6).is_err());
    }

    #[test]
    fn password_and_passphrase_generators_honor_bounds_and_reject_empty_sets() {
        let pwd = generate_password(PasswordOptions {
            length: 24,
            lowercase: true,
            uppercase: true,
            digits: true,
            symbols: false,
            exclude_ambiguous: true,
        })
        .unwrap();
        assert_eq!(pwd.expose().len(), 24);
        assert!(
            !pwd.expose()
                .chars()
                .any(|c| matches!(c, '0' | 'O' | '1' | 'l' | 'I'))
        );

        assert!(
            generate_password(PasswordOptions {
                length: 16,
                lowercase: false,
                uppercase: false,
                digits: false,
                symbols: false,
                exclude_ambiguous: false,
            })
            .is_err()
        );
        assert!(
            generate_password(PasswordOptions {
                length: 4,
                ..Default::default()
            })
            .is_err()
        );

        let phrase = generate_passphrase(PassphraseOptions {
            words: 6,
            separator: '-',
            capitalize: true,
            include_number: true,
        })
        .unwrap();
        assert_eq!(phrase.expose().split('-').count(), 6);
        assert!(phrase.expose().chars().any(|c| c.is_ascii_digit()));
        assert!(
            generate_passphrase(PassphraseOptions {
                words: 2,
                ..Default::default()
            })
            .is_err()
        );
        assert_eq!(evaluate_strength("abc").0, StrengthLevel::Weak);
        assert!(evaluate_strength(pwd.expose()).0 >= StrengthLevel::Strong);
    }

    #[test]
    fn a_long_password_that_is_easy_to_guess_is_not_called_strong() {
        use StrengthLevel::*;
        for (value, level, weakness) in [
            ("", Weak, None),
            (
                "Password1",
                Weak,
                Some("Attackers try this password first."),
            ),
            (
                "Qwerty123456!",
                Fair,
                Some("It has a pattern attackers try first."),
            ),
            (
                "abcxQwerty123456!-and-more",
                Fair,
                Some("It has a pattern attackers try first."),
            ),
            ("tulip-harbour", Fair, Some("Make it longer.")),
            ("copper-tulip-harbour-lantern", VeryStrong, None),
        ] {
            assert_eq!(evaluate_strength(value).0, level, "{value}");
            assert_eq!(password_weakness(value), weakness, "{value}");
        }
        assert_eq!(evaluate_strength("").1, 0);
        assert_eq!(evaluate_strength("abc").1, 1);
    }

    #[test]
    fn csv_export_neutralizes_formulas_and_import_rejects_malformed_input() {
        let rows = vec![ImportedLoginRow {
            name: "=CMD()".into(),
            website: "https://example.test".into(),
            username: "alex@studio.test".into(),
            notes: "line, \"quoted\"".into(),
            folder: Some("Work".into()),
            tags: vec!["ops".into(), "dev".into()],
        }];
        let csv = export_csv_rows(&rows);
        assert!(csv.contains(
            "'=CMD(),https://example.test,alex@studio.test,Work,ops;dev,\"line, \"\"quoted\"\"\"\n"
        ));
        let json = export_json_rows(&rows);
        assert!(json.contains("\"name\": \"=CMD()\""));
        let parsed = parse_csv_import(&csv).unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].username, "alex@studio.test");
        let mut special = rows;
        special[0].tags = vec!["ops;dev".into(), "red,blue".into()];
        assert_eq!(
            parse_csv_import(&export_csv_rows(&special)).unwrap()[0].tags,
            special[0].tags
        );
        assert!(parse_csv_import("name,tags_json\nTeam,[true]").is_err());
        let notes = "é".repeat(262144);
        special[0].notes.clone_from(&notes);
        assert_eq!(
            parse_json_import(&export_json_rows(&special)).unwrap()[0].notes,
            notes
        );
        assert!(parse_csv_import("bad,header\n1,2").is_err());
        assert!(parse_csv_import("name,url\n\"unclosed,https://example.test").is_err());
    }
}
