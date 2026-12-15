use super::*;
use sesame_core::{
    crypto::{decrypt_bytes, encrypt_bytes},
    storage::atomic_replace,
    util::read_file_with_limit,
};

const AAD: &[u8] = b"sesame-browser-pairings-v10";
pub(super) const LIMIT: usize = 16;

#[derive(Deserialize, Serialize, Zeroize)]
#[zeroize(drop)]
pub(super) struct Entry {
    pub id: String,
    pub secret: [u8; 32],
}

fn path(session: &UnlockedVault) -> std::path::PathBuf {
    session.path.with_extension("browsers")
}

pub(super) fn load(session: &UnlockedVault) -> Option<Vec<Entry>> {
    let bytes = match read_file_with_limit(&path(session), 16384) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Some(Vec::new()),
        Err(_) => return None,
    };
    let blob = serde_json::from_slice(&bytes).ok()?;
    let plain = session
        .expose_vault_key(|key| decrypt_bytes(key, &blob, AAD))
        .ok()?;
    let entries: Vec<Entry> = serde_json::from_slice(&plain).ok()?;
    (entries.len() <= LIMIT).then_some(entries)
}

pub(super) fn lookup(session: &UnlockedVault, id: &str) -> Option<Secret> {
    let entries = load(session)?;
    entries
        .iter()
        .find(|e| e.id == id)
        .map(|e| Zeroizing::new(e.secret))
}

pub(super) fn save(session: &UnlockedVault, entries: &[Entry]) -> Option<()> {
    let plain = Zeroizing::new(serde_json::to_vec(entries).ok()?);
    let sealed = session
        .expose_vault_key(|key| encrypt_bytes(key, &plain, AAD))
        .ok()?;
    atomic_replace(&path(session), &serde_json::to_vec(&sealed).ok()?).ok()
}
