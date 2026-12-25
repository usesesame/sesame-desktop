const SUCCESS_TTL_SECS: u64 = 30 * 24 * 60 * 60;
const FAILURE_RETRY_SECS: u64 = 6 * 60 * 60;
const MAX_ICON_BYTES: usize = 128 * 1024;
const MAX_CACHED_ICON_BYTES: usize = 512 * 1024;
const MAX_ICON_DIMENSION: u32 = 256;
const SHARP_ICON_SIDE: u32 = 48;
const MAX_SHOWN_SIDE: u32 = 96;
const PNG_DECODE_MEMORY_BYTES: usize = 8 * 1024 * 1024;
const MAX_PAGE_BYTES: usize = 256 * 1024;
const MAX_ICON_CANDIDATES: usize = 3;
const MAX_LINK_TAGS: usize = 64;
const MAX_CACHE_BYTES: u64 = 16 * 1024 * 1024;
const MAX_CACHE_ENTRIES: usize = 500;
const CACHE_SALT_FILE: &str = "icon-cache-salt.bin";
const CACHE_SALT_BYTES: usize = 32;
const PNG_MEDIA_TYPE: &str = "image/png";
const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n'];
const ICO_SIGNATURE: [u8; 4] = [0x00, 0x00, 0x01, 0x00];
const ICO_DIRECTORY_BYTES: usize = 6;
const ICO_ENTRY_BYTES: usize = 16;
const BMP_HEADER_BYTES: usize = 40;
const ALLOWED_ICON_MEDIA_TYPES: [&str; 3] =
    ["image/x-icon", "image/vnd.microsoft.icon", "image/png"];

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct CacheMetadata {
    fetched_at: Option<u64>,
    failed_at: Option<u64>,
    #[serde(default)]
    looked_for_larger: bool,
    media_type: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
struct CachePaths {
    metadata: PathBuf,
    image: PathBuf,
}

#[derive(Default)]
struct Asked(std::sync::Mutex<Vec<String>>);

struct ValidatedHost {
    host: String,
    addresses: Vec<SocketAddr>,
}
