use std::path::{Path, PathBuf};

use sesame_core::VaultResult;

use super::state::{forget_protected, read_tagged, tagged_files_exist, write_tagged};

pub const FORK_ALARM_FILE_NAME: &str = "sync-fork-alarm.json";
const FORK_ALARM_TAG_LABEL: &[u8] = b"sesame-sync-fork-alarm-tag-v1";
const MAX_MESSAGE_BYTES: usize = 4096;
pub const STORED_FORK: &str = "Your devices disagreed about this vault.";

pub fn fork_alarm_path(app_local_data_dir: &Path) -> PathBuf {
    app_local_data_dir.join(FORK_ALARM_FILE_NAME)
}

pub fn record(path: &Path, message: &str) -> VaultResult<()> {
    let message = if message.is_empty() || message.len() > MAX_MESSAGE_BYTES {
        STORED_FORK
    } else {
        message
    };
    write_tagged(path, FORK_ALARM_TAG_LABEL, message.as_bytes())
}

pub fn stored(path: &Path) -> Option<String> {
    if !tagged_files_exist(path) {
        return None;
    }
    let message = read_tagged(path, FORK_ALARM_TAG_LABEL)
        .and_then(|body| String::from_utf8(body).ok())
        .filter(|message| !message.is_empty() && message.len() <= MAX_MESSAGE_BYTES);
    Some(message.unwrap_or_else(|| STORED_FORK.to_string()))
}

pub fn forget(path: &Path) -> VaultResult<()> {
    forget_protected(path)
}
