//! Encrypted local recovery artifacts written before a Sync conflict is resolved.
//! Each is a real `VaultFile`, read back and decrypted before the live vault is touched.

use std::path::{Path, PathBuf};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;

use sha2::Sha256;

use sesame_core::crypto::encrypt_bytes;
use sesame_core::loader::{AuthenticatedPayload, Credential, LoadFailure, VaultLoader};
use sesame_core::{UnlockedVault, VaultFile, VaultResult, PAYLOAD_AAD, VAULT_FORMAT_VERSION};

pub const BACKUP_DIR_NAME: &str = "sync-conflict-backups";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    ThisDevice,
    OtherDevice,
    BeforeJoin,
}

impl Side {
    fn slug(self) -> &'static str {
        match self {
            Side::ThisDevice => "this-device",
            Side::OtherDevice => "other-device",
            Side::BeforeJoin => "before-join",
        }
    }
}

pub fn backup_dir(app_local_data_dir: &Path) -> PathBuf {
    app_local_data_dir.join(BACKUP_DIR_NAME)
}

/// Writes one artifact, then reads it back and decrypts it; an unverifiable file is worse than none.
pub fn write_verified(
    directory: &Path,
    vault: &UnlockedVault,
    side: Side,
    revision: i64,
    payload_bytes: &[u8],
    stamp: &str,
) -> VaultResult<PathBuf> {
    if !vault.setup_complete {
        return Err("Verify your recovery kit before creating recovery copies.".into());
    }
    std::fs::create_dir_all(directory)
        .map_err(|_| "Sesame could not create the recovery copy folder.".to_string())?;
    let content = match side {
        Side::BeforeJoin => {
            Some(vault.expose_vault_key(|key| Ok(content_tag(key, payload_bytes)))?)
        }
        Side::ThisDevice | Side::OtherDevice => None,
    };
    if let Some(existing) = content
        .as_deref()
        .and_then(|tag| kept_copy_of(directory, tag))
    {
        return Ok(existing);
    }

    let encrypted_payload =
        vault.expose_vault_key(|key| encrypt_bytes(key, payload_bytes, PAYLOAD_AAD))?;
    let file = VaultFile {
        format_version: VAULT_FORMAT_VERSION,
        kdf: vault.kdf.clone(),
        key_wrap: vault.key_wrap.clone(),
        legacy_device_wrap: None,
        recovery_kdf: vault.recovery_kdf.clone(),
        recovery_wrap: vault.recovery_wrap.clone(),
        pin_wrap: vault.pin_wrap.clone(),
        hello_wrap: vault.hello_wrap.clone(),
        setup_complete: true,
        payload: encrypted_payload,
    };
    let body = serde_json::to_vec(&file)
        .map_err(|_| "Sesame could not write the recovery copy.".to_string())?;

    let path = create_new_file(
        directory,
        side,
        revision,
        stamp,
        &body,
        content.as_deref().unwrap_or(""),
    )?;

    let recovered = vault.expose_vault_key(|key| read_verified(&path, key))?;
    if recovered.payload.bytes() != payload_bytes || recovered.revision != revision {
        // Remove it rather than leave an artifact that claims to hold a vault it does not.
        let _ = std::fs::remove_file(&path);
        return Err("Sesame could not verify the recovery copy.".to_string());
    }
    Ok(path)
}

/// Exclusive creation, retrying with a fresh random name; never truncates an existing file.
const COPY_TAG_LABEL: &[u8] = b"sesame-before-join-copy-tag-v1";

fn content_tag(vault_key: &[u8; 32], payload_bytes: &[u8]) -> String {
    let mut tag = [0_u8; 8];
    hkdf::Hkdf::<Sha256>::new(Some(COPY_TAG_LABEL), vault_key)
        .expand(payload_bytes, &mut tag)
        .map(|()| tag.iter().map(|byte| format!("{byte:02x}")).collect())
        .unwrap_or_default()
}

fn kept_copy_of(directory: &Path, tag: &str) -> Option<PathBuf> {
    let marker = format!("-{}-0-{tag}-", Side::BeforeJoin.slug());
    std::fs::read_dir(directory)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .find(|path| {
            path.file_name()
                .is_some_and(|name| name.to_string_lossy().contains(&marker))
                && before_join_state(path) == Some(BeforeJoinState::Readable)
        })
}

fn create_new_file(
    directory: &Path,
    side: Side,
    revision: i64,
    stamp: &str,
    body: &[u8],
    tag: &str,
) -> VaultResult<PathBuf> {
    create_new_file_with(directory, side, revision, stamp, tag, |file| {
        use std::io::Write;
        file.write_all(body).and_then(|()| file.sync_all())
    })
}

fn create_new_file_with(
    directory: &Path,
    side: Side,
    revision: i64,
    stamp: &str,
    tag: &str,
    persist: impl Fn(&mut std::fs::File) -> std::io::Result<()>,
) -> VaultResult<PathBuf> {
    for _ in 0..8 {
        let mut suffix = [0_u8; 8];
        sesame_core::util::fill_random(&mut suffix);
        let tagged = if tag.is_empty() {
            String::new()
        } else {
            format!("{tag}-")
        };
        let name = format!(
            "{stamp}-{}-{revision}-{tagged}{}.sesame",
            side.slug(),
            URL_SAFE_NO_PAD.encode(suffix)
        );
        let path = directory.join(name);
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(mut file) => {
                let durable = persist(&mut file).and_then(|()| {
                    drop(file);
                    sync_directory(directory)
                });
                if durable.is_err() {
                    let _ = std::fs::remove_file(&path);
                    return Err("Sesame could not write the recovery copy.".to_string());
                }
                return Ok(path);
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => return Err("Sesame could not write the recovery copy.".to_string()),
        }
    }
    Err("Sesame could not write the recovery copy.".to_string())
}

#[cfg(unix)]
fn sync_directory(directory: &Path) -> std::io::Result<()> {
    std::fs::File::open(directory)?.sync_all()
}

#[cfg(not(unix))]
fn sync_directory(_directory: &Path) -> std::io::Result<()> {
    Ok(())
}

/// Read back with the session's raw key; revision comes from the file name, not the payload.
pub struct RecoveredBackup {
    pub revision: i64,
    pub entry_count: usize,
    pub payload: AuthenticatedPayload,
}

/// Fast-path read with the raw session key; the same file opens by master password or kit like any backup.
pub fn read_verified(path: &Path, key: &[u8; 32]) -> VaultResult<RecoveredBackup> {
    let file = VaultLoader::read(path)?;
    let payload = VaultLoader::authenticate(&file, Credential::VaultKey(key))?;
    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let (_, revision) = parse_file_name(&file_name)
        .ok_or("Sesame could not read the recovery copy.".to_string())?;
    Ok(RecoveredBackup {
        revision,
        entry_count: payload.payload().entries.len(),
        payload,
    })
}

pub fn newest_from_other_device(
    directory: &Path,
    key: &[u8; 32],
    revision: i64,
) -> Option<(PathBuf, AuthenticatedPayload)> {
    let mut matching: Vec<(String, PathBuf)> = std::fs::read_dir(directory)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let ((stamp, side), found) = parse_file_name(&name)?;
            (side == Side::OtherDevice && found == revision && name.ends_with(".sesame"))
                .then(|| (stamp.to_string(), entry.path()))
        })
        .collect();
    matching.sort_by(|left, right| right.cmp(left));
    matching.into_iter().find_map(|(_, path)| {
        let recovered = read_verified(&path, key).ok()?;
        Some((path, recovered.payload))
    })
}

pub struct BackupListing {
    pub file_name: String,
    pub side: String,
    pub revision: i64,
    pub entry_count: usize,
    pub created_at: String,
}

/// Finds a side slug rather than splitting on `-`, which appears inside the slugs themselves.
fn parse_file_name(file_name: &str) -> Option<((&str, Side), i64)> {
    for side in [Side::ThisDevice, Side::OtherDevice, Side::BeforeJoin] {
        let marker = format!("-{}-", side.slug());
        let Some(index) = file_name.find(&marker) else {
            continue;
        };
        let stamp = &file_name[..index];
        let after = &file_name[index + marker.len()..];
        let revision: i64 = after.split('-').next()?.parse().ok()?;
        return Some(((stamp, side), revision));
    }
    None
}

/// Lists artifacts this key can open and copies kept from before joining, newest first; other artifacts are skipped.
pub fn list(directory: &Path, key: &[u8; 32]) -> Vec<BackupListing> {
    let mut found = Vec::new();
    let Ok(entries) = std::fs::read_dir(directory) else {
        return found;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|value| value.to_str()) != Some("sesame") {
            continue;
        }
        let file_name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let Some(((stamp, side), revision)) = parse_file_name(&file_name) else {
            continue;
        };
        let entry_count = if side == Side::BeforeJoin {
            if before_join_state(&path) != Some(BeforeJoinState::Readable) {
                continue;
            }
            0
        } else {
            let Ok(recovered) = read_verified(&path, key) else {
                continue;
            };
            recovered.entry_count
        };
        found.push(BackupListing {
            file_name: file_name.clone(),
            side: side.slug().to_string(),
            revision,
            entry_count,
            created_at: stamp.to_string(),
        });
    }
    found.sort_by(|left, right| right.created_at.cmp(&left.created_at));
    found
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BeforeJoinState {
    Readable,
    Unreadable,
    NotAVault,
}

fn before_join_state(path: &Path) -> Option<BeforeJoinState> {
    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    if !matches!(
        parse_file_name(&file_name),
        Some(((_, Side::BeforeJoin), _))
    ) {
        return None;
    }
    Some(match VaultLoader::read(path) {
        Ok(_) => BeforeJoinState::Readable,
        Err(LoadFailure::InvalidStructure) => BeforeJoinState::NotAVault,
        Err(_) => BeforeJoinState::Unreadable,
    })
}

fn stamp_of(path: &Path) -> String {
    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    parse_file_name(&file_name)
        .map(|((stamp, _), _)| stamp.to_string())
        .unwrap_or_default()
}

/// Bounded directory: two copies per resolution near the 10 MiB snapshot limit can fill a disk.
pub const MAX_BACKUPS: usize = 12;
pub const MAX_BACKUP_BYTES: u64 = 256 * 1024 * 1024;
pub const MAX_BEFORE_JOIN_COPIES: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Pruned {
    pub removed: usize,
    pub failed: usize,
}

/// Prunes oldest first; the copies for the resolution happening right now are protected.
#[must_use]
pub fn prune_counting(directory: &Path, keep: &[PathBuf]) -> Pruned {
    let entries = match std::fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Pruned::default(),
        Err(_) => {
            return Pruned {
                removed: 0,
                failed: 1,
            }
        }
    };
    let mut failed = 0_usize;
    let mut removed = 0_usize;
    let mut files: Vec<(std::time::SystemTime, u64, PathBuf)> = Vec::new();
    let mut before_join: Vec<(String, PathBuf)> = Vec::new();
    for entry in entries {
        let Ok(entry) = entry else {
            failed += 1;
            continue;
        };
        let path = entry.path();
        if path.extension().and_then(|value| value.to_str()) != Some("sesame") {
            continue;
        }
        match before_join_state(&path) {
            Some(BeforeJoinState::Readable) => {
                before_join.push((stamp_of(&path), path));
                continue;
            }
            Some(BeforeJoinState::Unreadable) => continue,
            Some(BeforeJoinState::NotAVault) | None => {}
        }
        match entry.metadata() {
            Ok(metadata) => files.push((
                metadata.modified().unwrap_or(std::time::UNIX_EPOCH),
                metadata.len(),
                path,
            )),
            Err(_) => failed += 1,
        }
    }
    before_join.sort();
    let removable = before_join
        .len()
        .saturating_sub(1)
        .saturating_sub(MAX_BEFORE_JOIN_COPIES.saturating_sub(1));
    for (_, path) in before_join.into_iter().skip(1).take(removable) {
        if keep.iter().any(|reserved| reserved == &path) {
            continue;
        }
        if std::fs::remove_file(&path).is_err() {
            failed += 1;
        } else {
            removed += 1;
        }
    }
    // Newest first, so draining from the end removes the oldest.
    files.sort_by_key(|entry| std::cmp::Reverse(entry.0));

    let mut kept = 0_usize;
    let mut bytes = 0_u64;
    for (_, size, path) in files {
        let protected = keep.iter().any(|reserved| reserved == &path);
        kept += 1;
        bytes = bytes.saturating_add(size);
        if protected {
            continue;
        }
        if kept > MAX_BACKUPS || bytes > MAX_BACKUP_BYTES {
            if std::fs::remove_file(&path).is_err() {
                failed += 1;
            } else {
                removed += 1;
            }
        }
    }
    Pruned { removed, failed }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sesame_core::api::create_vault;
    use sesame_core::storage::commit_payload_change;
    use sesame_core::util::random_id;
    use sesame_core::{VaultEntry, VaultState};
    use sha2::Digest;
    use std::time::{Duration, SystemTime};

    const TEST_PASSWORD: &str = "fictional master password";

    struct TestVault {
        state: VaultState,
        directory: PathBuf,
    }

    impl TestVault {
        fn with_login(id: &str, url: &str) -> Self {
            let (opened, _) =
                create_vault(TEST_PASSWORD, "Fictional vault").expect("created test vault");
            let directory = std::env::temp_dir().join(format!("sesame-command-{}", random_id()));
            let path = directory.join("vault.sesame");
            let mut session =
                UnlockedVault::from_opened(path.clone(), &opened).expect("unlocked vault");
            session.setup_complete = true;
            let mut payload = session.open_payload().expect("opened payload").clone();
            let mut entry = VaultEntry::default();
            entry.id = id.to_string();
            entry.title = "Northwind".to_string();
            entry.url = url.to_string();
            entry.username = "fictional-user".to_string();
            entry.password = "fictional-stored-secret".to_string();
            entry.updated_at = 41;
            entry.password_updated_at = 42;
            entry.revision = 7;
            payload.entries.push(entry);
            commit_payload_change(&mut session, payload).expect("seeded payload");
            let state = VaultState::default();
            *state.session.lock().expect("session lock") = Some(session);
            Self { state, directory }
        }
    }

    impl Drop for TestVault {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.directory);
        }
    }

    fn scratch(name: &str) -> PathBuf {
        let directory = std::env::temp_dir().join(format!(
            "sesame-recovery-{name}-{}",
            sesame_core::util::random_id()
        ));
        std::fs::create_dir_all(&directory).expect("scratch directory");
        directory
    }

    fn copies(directory: &Path) -> Vec<PathBuf> {
        let mut found: Vec<PathBuf> = std::fs::read_dir(directory)
            .expect("listed directory")
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.extension().and_then(|value| value.to_str()) == Some("sesame"))
            .collect();
        found.sort();
        found
    }

    fn write_aged(directory: &Path, name: &str, age_seconds: u64) -> PathBuf {
        let path = directory.join(name);
        let file = std::fs::File::create(&path).expect("created copy");
        file.set_modified(SystemTime::now() - Duration::from_secs(age_seconds))
            .expect("set age");
        path
    }

    #[test]
    fn a_failed_write_leaves_no_partial_copy_behind() {
        let directory = scratch("partial");

        let result = create_new_file_with(&directory, Side::ThisDevice, 3, "stamp", "", |file| {
            use std::io::Write;
            file.write_all(b"half a vault")?;
            Err(std::io::Error::other("disk full"))
        });

        assert!(result.is_err());
        assert!(copies(&directory).is_empty());
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn a_copy_that_reaches_the_disk_stays() {
        let directory = scratch("whole");

        let path = create_new_file_with(&directory, Side::OtherDevice, 4, "stamp", "", |file| {
            use std::io::Write;
            file.write_all(b"a vault").and_then(|()| file.sync_all())
        })
        .expect("written copy");

        assert_eq!(copies(&directory), vec![path.clone()]);
        assert_eq!(std::fs::read(&path).expect("read copy"), b"a vault");
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[cfg(unix)]
    #[test]
    fn the_directory_entry_is_synced_and_a_missing_directory_is_an_error() {
        let directory = scratch("sync");

        assert!(sync_directory(&directory).is_ok());
        assert!(sync_directory(&directory.join("missing")).is_err());
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn a_verified_copy_reads_back_with_the_session_key() {
        let vault = TestVault::with_login("login-a", "https://northwind.example");
        let directory = scratch("verified");
        let guard = vault.state.session.lock().expect("session lock");
        let session = guard.as_ref().expect("session");
        let payload =
            serde_json::to_vec(&*session.open_payload().expect("payload")).expect("payload bytes");

        let path = write_verified(&directory, session, Side::ThisDevice, 7, &payload, "stamp")
            .expect("written copy");

        let recovered = session
            .expose_vault_key(|key| read_verified(&path, key))
            .expect("read back");
        assert_eq!(recovered.revision, 7);
        assert_eq!(recovered.entry_count, 1);
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn a_vault_without_a_verified_recovery_kit_writes_no_copy() {
        let vault = TestVault::with_login("login-a", "https://northwind.example");
        let directory = scratch("unverified");
        let mut guard = vault.state.session.lock().expect("session lock");
        let session = guard.as_mut().expect("session");
        session.setup_complete = false;

        let result = write_verified(&directory, session, Side::ThisDevice, 1, b"{}", "stamp");

        assert!(result.is_err());
        assert!(copies(&directory).is_empty());
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn pruning_removes_the_oldest_beyond_the_limit_and_keeps_the_protected_copy() {
        let directory = scratch("prune");
        let mut paths = Vec::new();
        for index in 0..MAX_BACKUPS + 3 {
            paths.push(write_aged(
                &directory,
                &format!("copy-{index:02}.sesame"),
                (MAX_BACKUPS as u64 + 3 - index as u64) * 60,
            ));
        }
        let protected = paths[0].clone();

        let pruned = prune_counting(&directory, std::slice::from_ref(&protected));

        assert_eq!(
            pruned,
            Pruned {
                removed: 2,
                failed: 0
            }
        );
        let left = copies(&directory);
        assert!(left.contains(&protected));
        assert!(!left.contains(&paths[1]));
        assert!(left.contains(&paths[MAX_BACKUPS + 2]));
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn pruning_below_the_limit_removes_nothing_and_says_so() {
        let directory = scratch("below-limit");
        for index in 0..MAX_BACKUPS {
            write_aged(
                &directory,
                &format!("copy-{index:02}.sesame"),
                (MAX_BACKUPS as u64 - index as u64) * 60,
            );
        }

        assert_eq!(prune_counting(&directory, &[]), Pruned::default());
        assert_eq!(copies(&directory).len(), MAX_BACKUPS);
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[cfg(unix)]
    #[test]
    fn a_copy_that_cannot_be_removed_is_counted_not_hidden() {
        use std::os::unix::fs::PermissionsExt;
        let directory = scratch("locked");
        for index in 0..MAX_BACKUPS + 2 {
            write_aged(
                &directory,
                &format!("copy-{index:02}.sesame"),
                (MAX_BACKUPS as u64 + 2 - index as u64) * 60,
            );
        }
        std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o555))
            .expect("locked directory");
        let probe = directory.join("probe");
        let root = std::fs::File::create(&probe).is_ok();
        if root {
            std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o755))
                .expect("restored directory");
            let _ = std::fs::remove_dir_all(&directory);
            return;
        }

        let failed = prune_counting(&directory, &[]).failed;

        std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o755))
            .expect("restored directory");
        assert_eq!(failed, 2);
        assert_eq!(copies(&directory).len(), MAX_BACKUPS + 2);
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn a_missing_directory_has_nothing_to_prune() {
        let directory = scratch("missing-prune");
        let missing = directory.join("not-created");
        assert_eq!(prune_counting(&missing, &[]).failed, 0);
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn a_directory_that_cannot_be_listed_counts_as_a_pruning_failure() {
        let directory = scratch("unlistable-prune");
        let not_a_directory = directory.join("plain-file");
        std::fs::write(&not_a_directory, b"x").expect("plain file");
        assert_eq!(prune_counting(&not_a_directory, &[]).failed, 1);
        let _ = std::fs::remove_dir_all(&directory);
    }
    fn before_join_payload(session: &UnlockedVault, name: &str) -> Vec<u8> {
        let mut value = serde_json::to_value(&*session.open_payload().expect("payload"))
            .expect("payload value");
        value["vaultName"] = serde_json::json!(name);
        serde_json::to_vec(&value).expect("payload bytes")
    }

    fn before_join_files(directory: &Path) -> Vec<PathBuf> {
        copies(directory)
            .into_iter()
            .filter(|path| {
                path.file_name()
                    .is_some_and(|name| name.to_string_lossy().contains("-before-join-"))
            })
            .collect()
    }

    #[test]
    fn repeated_joins_never_delete_the_oldest_copy_from_before_joining() {
        let vault = TestVault::with_login("login-a", "https://northwind.example");
        let directory = scratch("before-join-limit");
        let guard = vault.state.session.lock().expect("session lock");
        let session = guard.as_ref().expect("session");
        let mut written = Vec::new();
        for index in 0..5_u64 {
            let payload = before_join_payload(session, &format!("Fictional vault {index}"));
            let path = write_verified(
                &directory,
                session,
                Side::BeforeJoin,
                0,
                &payload,
                &format!("2026010{}T000000Z", index + 1),
            )
            .expect("written copy");
            std::fs::File::options()
                .write(true)
                .open(&path)
                .expect("opened copy")
                .set_modified(SystemTime::now() - Duration::from_secs(index * 3600))
                .expect("set age");
            assert_eq!(
                prune_counting(&directory, std::slice::from_ref(&path)).failed,
                0
            );
            written.push(path);
        }
        let left = before_join_files(&directory);
        assert!(left.contains(&written[0]), "the oldest copy was removed");
        assert!(left.contains(&written[3]));
        assert!(left.contains(&written[4]));
        assert!(!left.contains(&written[1]));
        assert!(!left.contains(&written[2]));
        assert_eq!(left.len(), MAX_BEFORE_JOIN_COPIES);
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn the_copy_tag_is_keyed_by_the_vault_key_and_never_a_plain_hash_of_the_vault() {
        let payload = br#"{"vaultName":"Fictional vault"}"#;
        let first = content_tag(&[1_u8; 32], payload);
        let second = content_tag(&[2_u8; 32], payload);
        assert_eq!(first.len(), 16);
        assert_ne!(first, second);
        assert_eq!(first, content_tag(&[1_u8; 32], payload));

        let vault = TestVault::with_login("login-a", "https://northwind.example");
        let directory = scratch("before-join-keyed");
        let guard = vault.state.session.lock().expect("session lock");
        let session = guard.as_ref().expect("session");
        let bytes = before_join_payload(session, "Fictional vault");
        let path = write_verified(
            &directory,
            session,
            Side::BeforeJoin,
            0,
            &bytes,
            "20260101T000000Z",
        )
        .expect("written copy");
        let name = path
            .file_name()
            .expect("name")
            .to_string_lossy()
            .into_owned();
        let plain: String = Sha256::digest(&bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        assert!(!name.contains(&plain[..16]), "{name}");
        let keyed = session
            .expose_vault_key(|key| Ok(content_tag(key, &bytes)))
            .expect("tag");
        assert!(name.contains(&keyed), "{name}");
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn joining_again_with_the_same_local_vault_keeps_one_copy() {
        let vault = TestVault::with_login("login-a", "https://northwind.example");
        let directory = scratch("before-join-same");
        let guard = vault.state.session.lock().expect("session lock");
        let session = guard.as_ref().expect("session");
        let payload = before_join_payload(session, "Fictional vault");
        let first = write_verified(
            &directory,
            session,
            Side::BeforeJoin,
            0,
            &payload,
            "20260101T000000Z",
        )
        .expect("first copy");
        let second = write_verified(
            &directory,
            session,
            Side::BeforeJoin,
            0,
            &payload,
            "20260102T000000Z",
        )
        .expect("second copy");
        assert_eq!(first, second);
        assert_eq!(before_join_files(&directory).len(), 1);
        let other = before_join_payload(session, "Another fictional vault");
        let third = write_verified(
            &directory,
            session,
            Side::BeforeJoin,
            0,
            &other,
            "20260103T000000Z",
        )
        .expect("third copy");
        assert_ne!(third, first);
        assert_eq!(before_join_files(&directory).len(), 2);
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn a_copy_from_before_joining_that_cannot_be_read_now_is_left_alone() {
        let directory = scratch("before-join-unreadable");
        let vault = TestVault::with_login("login-a", "https://northwind.example");
        let guard = vault.state.session.lock().expect("session lock");
        let session = guard.as_ref().expect("session");
        let payload = before_join_payload(session, "Fictional vault");
        let written = write_verified(
            &directory,
            session,
            Side::BeforeJoin,
            0,
            &payload,
            "20260101T000000Z",
        )
        .expect("written copy");
        let newer = directory.join("20260101T000000Z-before-join-0-newer.sesame");
        let mut file: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&written).expect("copy bytes")).expect("json");
        file["formatVersion"] = serde_json::json!(250);
        std::fs::write(&newer, serde_json::to_vec(&file).expect("bytes")).expect("newer copy");
        std::fs::remove_file(&written).expect("removed original");
        let unreadable = directory.join("20260102T000000Z-before-join-0-busy.sesame");
        std::fs::create_dir_all(&unreadable).expect("unreadable entry");
        let aged = SystemTime::now() - Duration::from_secs(10 * 365 * 24 * 60 * 60);
        std::fs::File::options()
            .write(true)
            .open(&newer)
            .expect("opened copy")
            .set_modified(aged)
            .expect("set age");
        for index in 0..MAX_BACKUPS + 2 {
            write_aged(
                &directory,
                &format!("copy-{index:02}.sesame"),
                60 + index as u64,
            );
        }
        let pruned = prune_counting(&directory, &[]);
        assert_eq!(pruned.removed, 2);
        assert!(newer.exists(), "a newer-format copy was removed");
        assert!(
            unreadable.exists(),
            "a copy that could not be read was removed"
        );
        assert!(list(&directory, &[7_u8; 32]).is_empty());
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn a_copy_from_before_joining_is_listed_under_any_key_and_never_pruned() {
        let vault = TestVault::with_login("login-a", "https://northwind.example");
        let directory = scratch("before-join");
        let guard = vault.state.session.lock().expect("session lock");
        let session = guard.as_ref().expect("session");
        let payload =
            serde_json::to_vec(&*session.open_payload().expect("payload")).expect("payload bytes");
        let before_join = write_verified(
            &directory,
            session,
            Side::BeforeJoin,
            0,
            &payload,
            "20260101T000000Z",
        )
        .expect("written copy");
        let aged = std::time::SystemTime::now() - Duration::from_secs(10 * 365 * 24 * 60 * 60);
        std::fs::File::options()
            .write(true)
            .open(&before_join)
            .expect("opened copy")
            .set_modified(aged)
            .expect("set age");
        for index in 0..MAX_BACKUPS + 2 {
            write_aged(
                &directory,
                &format!("copy-{index:02}.sesame"),
                (MAX_BACKUPS as u64 + 2 - index as u64) * 60,
            );
        }

        assert_eq!(
            prune_counting(&directory, &[]),
            Pruned {
                removed: 2,
                failed: 0
            }
        );
        assert!(copies(&directory).contains(&before_join));

        let listed = list(&directory, &[7_u8; 32]);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].side, "before-join");
        assert_eq!(listed[0].revision, 0);
        assert_eq!(listed[0].created_at, "20260101T000000Z");
        assert_eq!(
            session
                .expose_vault_key(|key| Ok(list(&directory, key).len()))
                .expect("listed"),
            1
        );
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn a_file_that_only_claims_to_be_from_before_joining_is_neither_listed_nor_kept() {
        let directory = scratch("fake-before-join");
        let fake = write_aged(&directory, "stamp-before-join-0-fake.sesame", 600);
        std::fs::write(&fake, b"not a vault").expect("fake copy");
        let old = std::time::SystemTime::now() - Duration::from_secs(10 * 365 * 24 * 60 * 60);
        std::fs::File::options()
            .write(true)
            .open(&fake)
            .expect("opened fake")
            .set_modified(old)
            .expect("set age");
        for index in 0..MAX_BACKUPS {
            write_aged(&directory, &format!("copy-{index:02}.sesame"), 60);
        }

        assert!(list(&directory, &[7_u8; 32]).is_empty());
        assert_eq!(prune_counting(&directory, &[]).removed, 1);
        assert!(!copies(&directory).contains(&fake));
        let _ = std::fs::remove_dir_all(&directory);
    }
}
