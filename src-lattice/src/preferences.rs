use crate::host::HostCore;
use sesame_app::sync::state::{read_tagged, write_tagged};
use sesame_native_ui::backend::Failure;
use std::path::Path;

const LABEL: &[u8] = b"sesame-native-timeouts-v1";
const FILE: &str = "native-timeouts.json";
const FALLBACK: (u32, u32) = (5, 30);

fn valid(&(minutes, seconds): &(u32, u32)) -> bool {
    matches!(minutes, 5 | 15 | 30) && matches!(seconds, 15 | 30 | 60)
}

pub(crate) fn load(dir: &Path) -> (u32, u32) {
    let path = dir.join(FILE);
    if !path
        .symlink_metadata()
        .is_ok_and(|m| m.is_file() && m.len() <= 4096)
    {
        return FALLBACK;
    }
    read_tagged(&path, LABEL)
        .and_then(|b| serde_json::from_slice(&b).ok())
        .filter(valid)
        .unwrap_or(FALLBACK)
}

impl HostCore {
    pub(crate) fn timeouts(&self) -> (u32, u32) {
        self.timeouts.lock().map(|value| *value).unwrap_or(FALLBACK)
    }
    pub(crate) fn save_timeouts(&self, next: (u32, u32)) -> Result<(), Failure> {
        if !valid(&next) {
            return Err(Failure::Conflict);
        }
        let path = self.paths().data_dir().join(FILE);
        if path.is_symlink() {
            return Err(Failure::Storage);
        }
        let mut current = self.timeouts.lock().map_err(|_| Failure::Storage)?;
        let bytes = serde_json::to_vec(&next).map_err(|_| Failure::Storage)?;
        write_tagged(&path, LABEL, &bytes).map_err(|_| Failure::Storage)?;
        *current = next;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_cannot_disable_lock_or_clipboard_expiry() {
        for value in [(0, 0), (5, 0), (1, 15), (60, 60), (30, 120)] {
            assert!(!valid(&value));
        }
        assert!(valid(&(5, 15)));
        assert!(valid(&(30, 60)));
        assert!(valid(&FALLBACK));
    }
}
