use std::collections::HashSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use sha2::{Digest, Sha256};
use zeroize::{Zeroize, Zeroizing};

use crate::crypto::{encrypt_bytes, serialize_payload};
use crate::key_bytes::KeyBytes;
use crate::last_vault::replace_vault;
use crate::loader::{Credential, VaultLoader};
use crate::platform::{
    copy_private_file, create_private_dir, open_private_file, replace_file, same_file_identity,
    unprotect_for_device,
};
use crate::storage::{
    commit_payload_change, require_unchanged_on_disk, vault_file_digest, FileDigest,
};
use crate::{
    types::*,
    util::{random_id, unix_timestamp},
};
use crate::{UnlockedVault, VaultFile, VaultPayload, VaultResult, VAULT_FORMAT_VERSION};

pub fn verify_backup_file(path: &Path, secret: &str) -> VaultResult<BackupVerification> {
    let file = read_backup_file(path)?;
    let authenticated =
        VaultLoader::authenticate(&file, Credential::PasswordOrRecoveryKit(secret))?;
    let payload = authenticated.payload();
    Ok(BackupVerification {
        file_name: path
            .file_name()
            .and_then(|name| name.to_str())
            .map(str::to_string)
            .ok_or("Sesame could not read the backup file name.")?,
        format_version: file.format_version,
        compatibility: VaultLoader::compatibility(file.format_version),
        vault_name: payload.vault_name.clone(),
        entry_count: payload.entries.len(),
        vault_id: payload.vault_id.clone(),
        revision: payload.revision,
    })
}

/// Device-bound material on another profile can never be used again.
fn usable_on_this_profile(protected: &str) -> bool {
    let Ok(bytes) = URL_SAFE_NO_PAD.decode(protected) else {
        return false;
    };
    match unprotect_for_device(&bytes) {
        Ok(mut plain) => {
            plain.zeroize();
            true
        }
        Err(_) => false,
    }
}

/// A restored vault must never advertise an unlock method that must fail.
pub fn strip_unusable_device_material(file: &mut VaultFile) {
    if file
        .pin_wrap
        .as_ref()
        .is_some_and(|pin_wrap| !usable_on_this_profile(&pin_wrap.protected_pepper))
    {
        file.pin_wrap = None;
    }
    if file
        .legacy_device_wrap
        .as_deref()
        .is_some_and(|wrap| !usable_on_this_profile(wrap))
    {
        file.legacy_device_wrap = None;
    }
    if file
        .hello_wrap
        .as_ref()
        .is_some_and(|wrap| !crate::windows_hello::key_exists(&wrap.key_name))
    {
        file.hello_wrap = None;
    }
}

pub const RECOVERY_HEALTH_FILE: &str = "recovery-health.sesame";
pub const RECOVERY_REPLACEMENT_FILE: &str = "recovery-replacement.sesame";

fn is_random_id(id: &str) -> bool {
    id.len() == 16 && URL_SAFE_NO_PAD.decode(id).is_ok()
}

pub fn managed_vault_paths(vault: &Path) -> Vec<PathBuf> {
    let parent = vault.parent().unwrap_or_else(|| Path::new(""));
    let pairings = vault.with_extension("browsers");
    let mut paths = vec![
        vault.to_path_buf(),
        vault.with_extension("sesame.prev"),
        pairings.clone(),
        vault.with_extension("sesame.tmp"),
        parent.join(crate::storage::PIN_THROTTLE_FILE),
        parent.join(RECOVERY_HEALTH_FILE),
        parent.join(RECOVERY_REPLACEMENT_FILE),
        parent.join(crate::release_record::RECORD_FILE),
        parent.join(crate::pending_change::PENDING_FILE),
        parent.join(crate::pending_change::NEXT_KEY_PENDING_FILE),
        parent.join("backups"),
    ];
    paths.extend(crate::release_record::damaged_paths(vault));
    paths.extend(crate::pending_change::damaged_pending_paths(vault));
    if let (Some(name), Some(pairing_name)) = (
        vault.file_name().and_then(|name| name.to_str()),
        pairings.file_name().and_then(|name| name.to_str()),
    ) {
        let prefix = format!(".{name}.");
        let pairing_prefix = format!(".{pairing_name}.");
        if let Ok(entries) = fs::read_dir(parent) {
            for entry in entries.flatten() {
                let file_name = entry.file_name();
                let file_name = file_name.to_string_lossy();
                let pairing_temp = file_name
                    .strip_prefix(&pairing_prefix)
                    .and_then(|suffix| suffix.strip_suffix(".tmp"))
                    .is_some_and(is_random_id);
                if (file_name.starts_with(&prefix) && file_name.ends_with(".tmp"))
                    || (pairing_temp && entry.file_type().is_ok_and(|kind| kind.is_file()))
                {
                    paths.push(entry.path());
                }
            }
        }
    }
    paths
}

pub fn stage_managed_vault_files(vault: &Path, parent: &Path) -> VaultResult<StagedVaultFiles> {
    stage_managed_vault_files_with(vault, parent, |from, to| fs::rename(from, to))
}

pub fn stage_managed_vault_files_with<F>(
    vault: &Path,
    parent: &Path,
    mut move_path: F,
) -> VaultResult<StagedVaultFiles>
where
    F: FnMut(&Path, &Path) -> std::io::Result<()>,
{
    let staging_dir = parent.join(format!(".sesame-delete-{}", random_id()));
    fs::create_dir(&staging_dir).map_err(|_| {
        "Sesame could not prepare the local vault for deletion. The vault was left unchanged."
            .to_string()
    })?;

    let mut moved = Vec::new();
    for source in managed_vault_paths(vault) {
        if !source.exists() {
            continue;
        }
        let name = source
            .file_name()
            .ok_or("Sesame could not prepare the local vault for deletion.")?;
        let destination = staging_dir.join(name);
        match move_path(&source, &destination) {
            Ok(()) => moved.push((source, destination)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => {
                let rollback_ok =
                    moved
                        .iter()
                        .rev()
                        .fold(true, |all_restored, (original, staged)| {
                            fs::rename(staged, original).is_ok() && all_restored
                        });
                let _ = fs::remove_dir(&staging_dir);
                if rollback_ok {
                    return Err("Sesame could not prepare every local vault file for deletion. The vault was left unchanged.".into());
                }
                return Err("Sesame could not prepare every local vault file for deletion, and could not fully restore the staged files. Do not restart Sesame; contact support with this error.".into());
            }
        }
    }

    Ok(StagedVaultFiles { staging_dir })
}

pub const READABLE_EXPORT_FORMAT: &str = "sesame-export";
pub const READABLE_EXPORT_VERSION: u32 = 1;

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct ReadableExport<'a> {
    format: &'static str,
    version: u32,
    exported_at: u64,
    vault_name: &'a str,
    folders: &'a [crate::types::Folder],
    logins: &'a [crate::types::VaultEntry],
    identities: &'a [crate::types::Identity],
    secure_notes: &'a [crate::types::SecureNote],
    cards: &'a [crate::types::Card],
    wifi_networks: &'a [crate::types::WifiNetwork],
    ssh_keys: &'a [crate::types::SshKey],
    software_licenses: &'a [crate::types::SoftwareLicense],
    documents: &'a [crate::types::DocumentMetadata],
    custom_records: &'a [crate::types::CustomRecord],
    trash: &'a [crate::types::TrashedItem],
}

pub fn json_export_bytes(payload: &VaultPayload) -> VaultResult<Zeroizing<Vec<u8>>> {
    let document = ReadableExport {
        format: READABLE_EXPORT_FORMAT,
        version: READABLE_EXPORT_VERSION,
        exported_at: unix_timestamp(),
        vault_name: &payload.vault_name,
        folders: &payload.folders,
        logins: &payload.entries,
        identities: &payload.identities,
        secure_notes: &payload.secure_notes,
        cards: &payload.cards,
        wifi_networks: &payload.wifi_networks,
        ssh_keys: &payload.ssh_keys,
        software_licenses: &payload.software_licenses,
        documents: &payload.documents,
        custom_records: &payload.custom_records,
        trash: &payload.trash,
    };
    serde_json::to_vec_pretty(&document)
        .map(Zeroizing::new)
        .map_err(|_| "Sesame could not write the readable export.".to_string())
}

pub fn csv_export_bytes(payload: &VaultPayload) -> VaultResult<Vec<u8>> {
    let mut writer = csv::WriterBuilder::new()
        .quote_style(csv::QuoteStyle::Always)
        .from_writer(Vec::new());
    writer
        .write_record([
            "name",
            "url",
            "username",
            "email",
            "password",
            "folder",
            "totp",
            "backup_codes",
            "recovery_email",
            "recovery_phone",
            "recovery_not_applicable",
            "notes",
            "custom_fields",
        ])
        .map_err(|_| "Sesame could not prepare the readable export.".to_string())?;
    for entry in &payload.entries {
        let title = safe_csv_cell(&entry.title);
        let url = safe_csv_cell(&entry.url);
        let folder_name = crate::snapshot::folder_name_for(payload, entry);
        let folder = safe_csv_cell(&folder_name);
        let joined_backup_codes = entry.backup_codes.join("\n");
        let joined_custom_fields = Zeroizing::new(
            entry
                .custom_fields
                .iter()
                .map(|field| format!("{}: {}", field.label, field.value))
                .collect::<Vec<_>>()
                .join("\n"),
        );
        let custom_fields = safe_csv_cell(&joined_custom_fields);
        let username = safe_csv_cell(&entry.username);
        let email = safe_csv_cell(&entry.email);
        let recovery_email = safe_csv_cell(entry.recovery_email.as_deref().unwrap_or_default());
        let recovery_phone = safe_csv_cell(entry.recovery_phone.as_deref().unwrap_or_default());
        let notes = safe_csv_cell(entry.notes.as_deref().unwrap_or_default());
        writer
            .write_record([
                title.as_ref(),
                url.as_ref(),
                username.as_ref(),
                email.as_ref(),
                entry.password.as_str(),
                folder.as_ref(),
                entry.totp.as_deref().unwrap_or_default(),
                joined_backup_codes.as_str(),
                recovery_email.as_ref(),
                recovery_phone.as_ref(),
                if entry.recovery_not_applicable {
                    "true"
                } else {
                    "false"
                },
                notes.as_ref(),
                custom_fields.as_ref(),
            ])
            .map_err(|_| "Sesame could not prepare the readable export.".to_string())?;
    }
    writer
        .into_inner()
        .map_err(|_| "Sesame could not prepare the readable export.".to_string())
}

pub fn identities_csv_bytes(payload: &VaultPayload) -> VaultResult<Vec<u8>> {
    let mut writer = csv::WriterBuilder::new()
        .quote_style(csv::QuoteStyle::Always)
        .from_writer(Vec::new());
    writer
        .write_record([
            "label",
            "full_name",
            "email",
            "phone",
            "address_line1",
            "address_line2",
            "city",
            "region",
            "postal_code",
            "country",
        ])
        .map_err(|_| "Sesame could not prepare the readable export.".to_string())?;
    for identity in &payload.identities {
        let cells = [
            &identity.label,
            &identity.full_name,
            &identity.email,
            &identity.phone,
            &identity.address_line1,
            &identity.address_line2,
            &identity.city,
            &identity.region,
            &identity.postal_code,
            &identity.country,
        ]
        .map(|value| safe_csv_cell(value));
        writer
            .write_record(cells.iter().map(|cell| cell.as_bytes()))
            .map_err(|_| "Sesame could not prepare the readable export.".to_string())?;
    }
    writer
        .into_inner()
        .map_err(|_| "Sesame could not prepare the readable export.".to_string())
}

fn safe_csv_cell(value: &str) -> std::borrow::Cow<'_, str> {
    if value
        .chars()
        .next()
        .is_some_and(|character| matches!(character, '=' | '+' | '-' | '@' | '\t' | '\r' | '\n'))
    {
        std::borrow::Cow::Owned(format!("'{value}"))
    } else {
        std::borrow::Cow::Borrowed(value)
    }
}

/// Pre-change encrypted copy; the change can be undone by restoring it.
pub fn snapshot_vault_revision(vault: &Path, label: &str) -> VaultResult<Option<String>> {
    let Some((backup_dir, name)) = copy_vault_revision(vault, label)? else {
        return Ok(None);
    };
    if PRUNED_REVISION_LABELS.contains(&label) {
        prune_revision_backups(&backup_dir, label, &name, KEPT_REVISIONS_PER_LABEL);
    }
    Ok(Some(name))
}

fn copy_vault_revision(vault: &Path, label: &str) -> VaultResult<Option<(PathBuf, String)>> {
    if !vault.exists() {
        return Ok(None);
    }
    let backup_dir = vault
        .parent()
        .ok_or("Sesame could not find the vault folder.")?
        .join("backups");
    create_private_dir(&backup_dir)
        .map_err(|_| "Sesame could not prepare a revision before this change.".to_string())?;
    let name = format!(
        "sesame-before-{label}-{}-{}.sesame",
        unix_timestamp(),
        random_id()
    );
    copy_private_file(vault, &backup_dir.join(&name))
        .map_err(|_| "Sesame could not create a revision before this change.".to_string())?;
    Ok(Some((backup_dir, name)))
}

const IMPORT_LABEL: &str = "import";
pub const VAULT_FILE_DAMAGED: &str =
    "Your vault file is damaged, so nothing was imported. Save a change to any item to repair it, then import again.";

pub fn save_import(
    session: &mut UnlockedVault,
    next_payload: VaultPayload,
) -> VaultResult<Option<String>> {
    let mut next_payload = Zeroizing::new(next_payload);
    require_unchanged_on_disk(session)?;
    let Some((backup_dir, name)) = copy_vault_revision(&session.path, IMPORT_LABEL)? else {
        commit_payload_change(session, std::mem::take(&mut *next_payload))?;
        return Ok(None);
    };
    let copy = backup_dir.join(&name);
    let saved = if holds_saved_vault(&copy, session) {
        commit_payload_change(session, std::mem::take(&mut *next_payload))
    } else {
        Err(VAULT_FILE_DAMAGED.into())
    };
    if let Err(error) = saved {
        let _ = fs::remove_file(copy);
        return Err(error);
    }
    prune_revision_backups(&backup_dir, IMPORT_LABEL, &name, KEPT_REVISIONS_PER_LABEL);
    Ok(Some(name))
}

fn holds_saved_vault(copy: &Path, session: &UnlockedVault) -> bool {
    VaultLoader::read_bytes(copy)
        .and_then(|bytes| VaultLoader::parse(&bytes))
        .is_ok_and(|file| {
            vault_file_digest(&file).is_ok_and(|digest| session.known_files.contains(&digest))
        })
}

pub const KEPT_REVISIONS_PER_LABEL: usize = 5;
const PRUNED_REVISION_LABELS: &[&str] = &["import", "merge"];

fn revision_stamp(name: &str, label: &str) -> Option<u64> {
    let rest = name
        .strip_prefix("sesame-before-")?
        .strip_prefix(label)?
        .strip_prefix('-')?
        .strip_suffix(".sesame")?;
    let (stamp, id) = rest.split_once('-')?;
    if id.is_empty() || stamp.is_empty() || !stamp.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    stamp.parse().ok()
}

pub fn prune_revision_backups(backup_dir: &Path, label: &str, written: &str, keep: usize) -> usize {
    let Ok(entries) = fs::read_dir(backup_dir) else {
        return 0;
    };
    let mut revisions: Vec<(u64, String)> = entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| name != written)
        .filter_map(|name| revision_stamp(&name, label).map(|stamp| (stamp, name)))
        .collect();
    revisions.sort_by(|left, right| right.cmp(left));
    revisions
        .into_iter()
        .skip(keep.saturating_sub(1))
        .filter(|(_, name)| fs::remove_file(backup_dir.join(name)).is_ok())
        .count()
}

const UPGRADE_BACKUP_PREFIX: &str = "sesame-before-upgrade-";
const UPGRADE_BACKUP_FAILED: &str =
    "Sesame could not save a copy of your vault before upgrading it. Your saved vault has not changed.";

pub fn preserve_vault_before_upgrade(vault: &Path) -> VaultResult<Option<String>> {
    if !vault.exists() {
        return Ok(None);
    }
    let original = VaultLoader::read_bytes(vault).map_err(|_| UPGRADE_BACKUP_FAILED.to_string())?;
    let format =
        VaultLoader::probe_format(&original).map_err(|_| UPGRADE_BACKUP_FAILED.to_string())?;
    if format >= VAULT_FORMAT_VERSION {
        return Ok(None);
    }
    let backup_dir = vault.parent().ok_or(UPGRADE_BACKUP_FAILED)?.join("backups");
    if let Some(existing) = matching_backup(&backup_dir, UPGRADE_BACKUP_PREFIX, &original) {
        return Ok(Some(existing));
    }
    let name = snapshot_vault_revision(vault, "upgrade")
        .map_err(|_| UPGRADE_BACKUP_FAILED.to_string())?
        .ok_or(UPGRADE_BACKUP_FAILED)?;
    let copy = backup_dir.join(&name);
    let verified =
        VaultLoader::read_bytes(&copy).is_ok_and(|copied| copied.as_slice() == original.as_slice());
    if !verified {
        let _ = fs::remove_file(&copy);
        return Err(UPGRADE_BACKUP_FAILED.into());
    }
    Ok(Some(name))
}

fn matching_backup(backup_dir: &Path, prefix: &str, original: &[u8]) -> Option<String> {
    fs::read_dir(backup_dir)
        .ok()?
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| name.starts_with(prefix) && name.ends_with(".sesame"))
        .find(|name| {
            VaultLoader::read_bytes(&backup_dir.join(name))
                .is_ok_and(|bytes| bytes.as_slice() == original)
        })
}

const SWITCH_BACKUP_LABEL: &str = "switch";
const SWITCH_BACKUP_PREFIX: &str = "sesame-before-switch-";
pub const SWITCH_BACKUP_FAILED: &str =
    "Sesame could not save a copy of your vault before opening it, so it stopped. Your vault has not changed. Check your free disk space and open Sesame again.";

const SWITCH_VAULT_UNREADABLE: &str =
    "Sesame could not read your vault, so it stopped before opening it. Your vault has not changed. Check that vault.sesame in the Sesame data folder can be read.";

pub(crate) fn preserve_vault_before_switch(
    vault: &Path,
    left_by_this_app: &[FileDigest],
) -> VaultResult<Option<FileDigest>> {
    preserve_vault_before_switch_with(vault, left_by_this_app, |bytes, copy| {
        crate::storage::atomic_replace(copy, bytes)
    })
}

fn preserve_vault_before_switch_with(
    vault: &Path,
    left_by_this_app: &[FileDigest],
    write_copy: impl FnOnce(&[u8], &Path) -> VaultResult<()>,
) -> VaultResult<Option<FileDigest>> {
    let failed = || SWITCH_BACKUP_FAILED.to_string();
    let backup_dir = vault.parent().ok_or_else(failed)?.join("backups");
    remove_unfinished_switch_copies(&backup_dir);
    if fs::symlink_metadata(vault).is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound)
    {
        return Ok(None);
    }
    let original = VaultLoader::read_bytes(vault).map_err(|_| SWITCH_VAULT_UNREADABLE)?;
    let digest: FileDigest = Sha256::digest(original.as_slice()).into();
    if left_by_this_app.contains(&digest)
        || matching_backup(&backup_dir, SWITCH_BACKUP_PREFIX, &original).is_some()
    {
        return Ok(Some(digest));
    }
    create_private_dir(&backup_dir).map_err(|_| failed())?;
    let name = format!(
        "{SWITCH_BACKUP_PREFIX}{}-{}.sesame",
        unix_timestamp(),
        random_id()
    );
    let copy = backup_dir.join(&name);
    let verified = write_copy(&original, &copy).is_ok()
        && VaultLoader::read_bytes(&copy)
            .is_ok_and(|copied| copied.as_slice() == original.as_slice());
    if !verified {
        let _ = fs::remove_file(&copy);
        return Err(failed());
    }
    prune_switch_backups(&backup_dir, &name);
    Ok(Some(digest))
}

fn is_unfinished_switch_copy(name: &str) -> bool {
    name.strip_prefix('.')
        .and_then(|rest| rest.strip_prefix(SWITCH_BACKUP_PREFIX))
        .and_then(|rest| rest.strip_suffix(".tmp"))
        .and_then(|rest| rest.split_once(".sesame."))
        .and_then(|(copy, id)| Some((copy.split_once('-')?, id)))
        .is_some_and(|((stamp, copy_id), id)| {
            !stamp.is_empty()
                && stamp.bytes().all(|byte| byte.is_ascii_digit())
                && is_random_id(copy_id)
                && is_random_id(id)
        })
}

fn remove_unfinished_switch_copies(backup_dir: &Path) {
    let Ok(entries) = fs::read_dir(backup_dir) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.file_type().is_ok_and(|kind| kind.is_file())
            && entry
                .file_name()
                .to_str()
                .is_some_and(is_unfinished_switch_copy)
        {
            let _ = fs::remove_file(entry.path());
        }
    }
}

fn prune_switch_backups(backup_dir: &Path, written: &str) {
    let Ok(entries) = fs::read_dir(backup_dir) else {
        return;
    };
    let mut copies: Vec<(u64, String)> = entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| name != written)
        .filter_map(|name| revision_stamp(&name, SWITCH_BACKUP_LABEL).map(|stamp| (stamp, name)))
        .collect();
    copies.sort();
    let spare = (copies.len() + 1).saturating_sub(KEPT_REVISIONS_PER_LABEL);
    for (_, name) in copies.into_iter().skip(1).take(spare) {
        let _ = fs::remove_file(backup_dir.join(name));
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BackupPruneOutcome {
    pub removed: usize,
    pub remaining: usize,
}

pub fn prune_vault_backups(vault: &Path) -> VaultResult<BackupPruneOutcome> {
    prune_vault_backups_with(vault, |path, is_dir| {
        if is_dir {
            fs::remove_dir_all(path)
        } else {
            fs::remove_file(path)
        }
    })
}

fn prune_vault_backups_with<F>(vault: &Path, mut remove_entry: F) -> VaultResult<BackupPruneOutcome>
where
    F: FnMut(&Path, bool) -> std::io::Result<()>,
{
    let backup_dir = vault
        .parent()
        .ok_or("Sesame could not find the vault folder.")?
        .join("backups");
    let entries = match fs::read_dir(&backup_dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(BackupPruneOutcome {
                removed: 0,
                remaining: 0,
            })
        }
        Err(_) => return Err("Sesame could not read the local backup folder.".to_string()),
    };
    let mut removed = 0;
    let mut remaining = 0;
    for entry in entries {
        let Ok(entry) = entry else {
            remaining += 1;
            continue;
        };
        let is_dir = match entry.file_type() {
            Ok(file_type) => file_type.is_dir(),
            Err(_) => {
                remaining += 1;
                continue;
            }
        };
        match remove_entry(&entry.path(), is_dir) {
            Ok(()) => removed += 1,
            Err(_) => remaining += 1,
        }
    }
    Ok(BackupPruneOutcome { removed, remaining })
}

pub struct PreparedRestore {
    file: VaultFile,
    key: KeyBytes,
    vault_id: Option<String>,
    revision: u64,
}

impl PreparedRestore {
    pub fn vault_id(&self) -> Option<&str> {
        self.vault_id.as_deref()
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }
}

pub fn restore_revision_delta(
    prepared: &PreparedRestore,
    current_vault_id: Option<&str>,
    current_revision: u64,
) -> VaultResult<(u64, u64)> {
    if prepared.vault_id.as_deref() != current_vault_id {
        return Err(
            "That backup belongs to a different vault. Sesame did not replace this vault.".into(),
        );
    }
    Ok((prepared.revision, current_revision))
}

pub struct RestoreInstall {
    pub safety_backup_name: Option<String>,
    pub pin_unlock_available: bool,
    pub hello_unlock_available: bool,
}

pub fn prepare_backup_for_restore(
    source: &Path,
    destination: &Path,
    secret: &str,
) -> VaultResult<PreparedRestore> {
    if same_file(source, destination) {
        return Err("Choose an exported backup, not Sesame's active vault file.".into());
    }

    let source_file = read_backup_file(source)?;
    let opened = VaultLoader::open(&source_file, Credential::PasswordOrRecoveryKit(secret))
        .map_err(|error| match error {
            crate::loader::LoadFailure::RecoveryRequired { format } => migration_error(
                format,
                "its authenticated records need the recovery reader.",
            ),
            error => error.to_string(),
        })?;
    validate_migrated_payload(&opened.payload, opened.migration.source_format)?;
    let mut file = opened.file.clone();
    if file.setup_complete && (file.recovery_kdf.is_none() || file.recovery_wrap.is_none()) {
        return Err(migration_error(
            opened.migration.source_format,
            "its recovery access is incomplete.",
        ));
    }
    strip_unusable_device_material(&mut file);
    let payload = Zeroizing::new(serialize_payload(&opened.payload).map_err(|_| {
        migration_error(
            opened.migration.source_format,
            "its migrated records could not be encoded.",
        )
    })?);
    let aad =
        crate::payload_aad_for_file(file.format_version, file.setup_complete).map_err(|_| {
            migration_error(
                opened.migration.source_format,
                "its current authentication label is invalid.",
            )
        })?;
    file.payload = encrypt_bytes(&opened.key, &payload, aad).map_err(|_| {
        migration_error(
            opened.migration.source_format,
            "its migrated records could not be resealed.",
        )
    })?;
    let sealed = Zeroizing::new(serde_json::to_vec(&file).map_err(|_| {
        migration_error(
            opened.migration.source_format,
            "the upgraded vault file could not be encoded.",
        )
    })?);
    let reopened =
        VaultLoader::load(&sealed, Credential::PasswordOrRecoveryKit(secret)).map_err(|_| {
            migration_error(
                opened.migration.source_format,
                "the resealed vault did not authenticate.",
            )
        })?;
    let reopened_payload = Zeroizing::new(serialize_payload(&reopened.payload).map_err(|_| {
        migration_error(
            opened.migration.source_format,
            "the resealed records could not be checked.",
        )
    })?);
    if reopened.migration.required() || *payload != *reopened_payload {
        return Err(migration_error(
            opened.migration.source_format,
            "the upgraded records changed during validation.",
        ));
    }
    Ok(PreparedRestore {
        file,
        key: KeyBytes::copy_of(&opened.key),
        vault_id: opened.payload.vault_id.clone(),
        revision: opened.payload.revision,
    })
}

pub fn apply_restored_vault_file(
    destination: &Path,
    prepared: &PreparedRestore,
) -> VaultResult<RestoreInstall> {
    apply_restored_vault_file_with_storage(
        destination,
        prepared,
        &mut FileRestoreStorage { new_only: false },
    )
}

pub fn install_restored_vault_if_absent(
    destination: &Path,
    prepared: &PreparedRestore,
) -> VaultResult<RestoreInstall> {
    apply_restored_vault_file_with_storage(
        destination,
        prepared,
        &mut FileRestoreStorage { new_only: true },
    )
}

fn apply_restored_vault_file_with_storage<S: RestoreStorage>(
    destination: &Path,
    prepared: &PreparedRestore,
    storage: &mut S,
) -> VaultResult<RestoreInstall> {
    let safety_backup_name = if storage.exists(destination) {
        let backup_dir = destination
            .parent()
            .ok_or("Sesame could not find the vault folder. Restart Sesame and try again.")?
            .join("backups");
        storage.create_dir(&backup_dir).map_err(|_| {
            "Sesame could not prepare the safety-backup folder. Check local storage and try again."
                .to_string()
        })?;
        let name = format!(
            "sesame-before-restore-{}-{}.sesame",
            unix_timestamp(),
            random_id()
        );
        let safety = backup_dir.join(&name);
        if let Err(error) = storage.copy_safety(destination, &safety).and_then(|()| {
            let active = storage.read(destination)?;
            let copied = storage.read(&safety)?;
            if active.as_slice() == copied.as_slice() {
                Ok(())
            } else {
                Err("Sesame could not verify the safety backup. The active vault was not changed. Check local storage and try again.".to_string())
            }
        }) {
            storage.remove(&safety);
            return Err(error);
        }
        Some(name)
    } else {
        None
    };

    let bytes = Zeroizing::new(serde_json::to_vec(&prepared.file).map_err(|_| {
        "Sesame could not prepare the restored vault. Keep the original backup and try again."
            .to_string()
    })?);
    let parent = destination
        .parent()
        .ok_or("Sesame could not find the vault folder. Restart Sesame and try again.")?;
    storage.create_dir(parent).map_err(|_| {
        "Sesame could not prepare the vault folder. Check local storage and try again.".to_string()
    })?;
    let name = destination
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("Sesame could not read the local vault file name. Restart Sesame and try again.")?;
    let temporary = parent.join(format!(".{name}.{}.restore.tmp", random_id()));
    let staged = storage
        .write_temporary(&temporary, &bytes)
        .and_then(|()| storage.sync_temporary(&temporary))
        .and_then(|()| {
            let stored = storage.read(&temporary)?;
            if stored.as_slice() != bytes.as_slice() {
                return Err("Sesame could not verify the restored vault write. The active vault was not changed. Check local storage and try again.".to_string());
            }
            let reopened = VaultLoader::load(&stored, Credential::VaultKey(&prepared.key))?;
            if reopened.migration.required() {
                return Err("Sesame could not validate the restored vault write. The active vault was not changed. Keep the original backup and try again.".to_string());
            }
            Ok(())
        });
    if let Err(error) = staged {
        storage.remove(&temporary);
        return Err(error);
    }
    if let Err(error) = replace_vault(destination, &bytes, || {
        storage.replace(&temporary, destination)
    }) {
        storage.remove(&temporary);
        return Err(error);
    }

    let pin_unlock_available = prepared.file.pin_wrap.is_some();
    let hello_unlock_available = prepared.file.hello_wrap.is_some();
    Ok(RestoreInstall {
        safety_backup_name,
        pin_unlock_available,
        hello_unlock_available,
    })
}

fn same_file(source: &Path, destination: &Path) -> bool {
    if source == destination {
        return true;
    }
    if same_file_identity(source, destination) {
        return true;
    }
    match (fs::canonicalize(source), fs::canonicalize(destination)) {
        (Ok(source), Ok(destination)) => source == destination,
        _ => false,
    }
}

fn validate_migrated_payload(payload: &VaultPayload, source_format: u8) -> VaultResult<()> {
    if payload
        .vault_id
        .as_deref()
        .is_none_or(|id| id.trim().is_empty())
        || payload.revision == 0
    {
        return Err(migration_error(
            source_format,
            "its vault identity or revision is invalid.",
        ));
    }
    let mut folder_ids = HashSet::new();
    let mut folder_names = HashSet::new();
    for folder in &payload.folders {
        if folder.id.trim().is_empty()
            || folder.name.trim().is_empty()
            || !folder_ids.insert(folder.id.as_str())
            || !folder_names.insert(folder.name.to_ascii_lowercase())
        {
            return Err(migration_error(source_format, "its folders are invalid."));
        }
    }
    let mut item_ids = HashSet::new();
    for item in payload.item_views() {
        if item.id().trim().is_empty()
            || item_revision(&item) == 0
            || !item_ids.insert(item.id().to_string())
        {
            return Err(migration_error(
                source_format,
                "its item identifiers are invalid.",
            ));
        }
        if item
            .metadata()
            .item_folder_id()
            .is_some_and(|folder_id| !folder_ids.contains(folder_id))
        {
            return Err(migration_error(
                source_format,
                "an item refers to a missing folder.",
            ));
        }
    }
    let mut history_ids = HashSet::new();
    for entry in &payload.history {
        if entry.id.trim().is_empty()
            || entry.item.id().trim().is_empty()
            || item_revision(&entry.item) == 0
            || entry.captured_at == 0
            || entry
                .item
                .metadata()
                .item_folder_id()
                .is_some_and(str::is_empty)
            || !history_ids.insert(entry.id.as_str())
        {
            return Err(migration_error(
                source_format,
                "its history identifiers are invalid.",
            ));
        }
    }
    let mut trash_ids = HashSet::new();
    for entry in &payload.trash {
        let id = entry.item.id();
        if id.trim().is_empty()
            || item_revision(&entry.item) == 0
            || entry.deleted_at == 0
            || entry
                .item
                .metadata()
                .item_folder_id()
                .is_some_and(str::is_empty)
            || item_ids.contains(id)
            || !trash_ids.insert(id)
        {
            return Err(migration_error(
                source_format,
                "its trash identifiers are invalid.",
            ));
        }
    }
    serialize_payload(payload)
        .map(|_| ())
        .map_err(|_| migration_error(source_format, "its records could not be encoded."))
}

fn item_revision(item: &TaggedItem) -> u32 {
    match item {
        TaggedItem::Login(item) => item.revision,
        TaggedItem::Identity(item) => item.revision,
        TaggedItem::SecureNote(item) => item.revision,
        TaggedItem::Card(item) => item.revision,
        TaggedItem::WifiNetwork(item) => item.revision,
        TaggedItem::SshKey(item) => item.revision,
        TaggedItem::SoftwareLicense(item) => item.revision,
        TaggedItem::Document(item) => item.revision,
        TaggedItem::CustomRecord(item) => item.revision,
    }
}

fn migration_error(source_format: u8, reason: &str) -> String {
    format!(
        "Sesame authenticated vault format {source_format}, but could not upgrade it because {reason} Keep the original backup and contact support."
    )
}

trait RestoreStorage {
    fn exists(&self, path: &Path) -> bool;
    fn create_dir(&mut self, path: &Path) -> VaultResult<()>;
    fn copy_safety(&mut self, source: &Path, destination: &Path) -> VaultResult<()>;
    fn read(&mut self, path: &Path) -> VaultResult<Zeroizing<Vec<u8>>>;
    fn write_temporary(&mut self, path: &Path, bytes: &[u8]) -> VaultResult<()>;
    fn sync_temporary(&mut self, path: &Path) -> VaultResult<()>;
    fn replace(&mut self, source: &Path, destination: &Path) -> VaultResult<()>;
    fn remove(&mut self, path: &Path);
}

struct FileRestoreStorage {
    new_only: bool,
}

impl RestoreStorage for FileRestoreStorage {
    fn exists(&self, path: &Path) -> bool {
        path.exists()
    }

    fn create_dir(&mut self, path: &Path) -> VaultResult<()> {
        create_private_dir(path)
    }

    fn copy_safety(&mut self, source: &Path, destination: &Path) -> VaultResult<()> {
        if self.new_only {
            return Err("The profile already contains a vault.".into());
        }
        copy_private_file(source, destination)
            .map_err(|_| "Sesame could not create the safety backup. The active vault was not changed. Check available disk space and try again.".to_string())
    }

    fn read(&mut self, path: &Path) -> VaultResult<Zeroizing<Vec<u8>>> {
        VaultLoader::read_bytes(path).map_err(|_| {
            "Sesame could not verify the restored vault file. Check local storage and try again."
                .to_string()
        })
    }

    fn write_temporary(&mut self, path: &Path, bytes: &[u8]) -> VaultResult<()> {
        let mut file = open_private_file(path).map_err(|_| {
            "Sesame could not prepare the restored vault file. The active vault was not changed. Check local storage and try again."
                .to_string()
        })?;
        file.write_all(bytes)
            .map_err(|_| "Sesame could not write the restored vault. The active vault was not changed. Check available disk space and try again.".to_string())
    }

    fn sync_temporary(&mut self, path: &Path) -> VaultResult<()> {
        std::fs::OpenOptions::new()
            .write(true)
            .open(path)
            .and_then(|file| file.sync_all())
            .map_err(|_| "Sesame could not sync the restored vault. The active vault was not changed. Check local storage and try again.".to_string())
    }

    fn replace(&mut self, source: &Path, destination: &Path) -> VaultResult<()> {
        if self.new_only {
            fs::hard_link(source, destination).map_err(|_| {
                "Sesame could not install a new vault without replacing an existing file."
                    .to_string()
            })?;
            self.remove(source);
            return Ok(());
        }
        replace_file(source, destination).map_err(|_| {
            "Sesame could not replace the active vault. The active vault was not changed. Check local storage and try again."
                .to_string()
        })
    }

    fn remove(&mut self, path: &Path) {
        let _ = fs::remove_file(path);
    }
}

pub fn inspect_backup_file(path: &Path) -> VaultResult<BackupInspection> {
    ensure_sesame_extension(path)?;
    let bytes = VaultLoader::read_bytes(path)?;
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .map(str::to_string)
        .ok_or("Sesame could not read the backup file name.")?;
    let format_version = VaultLoader::probe_format(&bytes)?;
    let compatibility = VaultLoader::compatibility(format_version);
    let setup_complete = match compatibility {
        BackupCompatibility::Current | BackupCompatibility::Upgrade => {
            VaultLoader::parse(&bytes)?.setup_complete
        }
        BackupCompatibility::Newer | BackupCompatibility::Unsupported => false,
    };
    Ok(BackupInspection {
        file_name,
        format_version,
        compatibility,
        setup_complete,
    })
}

fn ensure_sesame_extension(path: &Path) -> VaultResult<()> {
    if path.extension().and_then(|extension| extension.to_str()) == Some("sesame") {
        return Ok(());
    }
    Err("Choose a Sesame backup with a .sesame extension.".into())
}

pub fn read_backup_file(path: &Path) -> VaultResult<VaultFile> {
    ensure_sesame_extension(path)?;
    VaultLoader::read(path).map_err(Into::into)
}

pub fn validate_backup_file(file: &VaultFile) -> VaultResult<()> {
    VaultLoader::validate(file).map_err(Into::into)
}

#[cfg(test)]
mod restore_fault_tests {
    use super::*;
    use crate::{UnlockedVault, VaultState};

    const PASSWORD: &str = "fictional master password 01";
    const RECOVERY_KIT: &str = "QCSZU-SRJ6G-WP527-YRKXJ-GBS8A";
    const SOURCE: &[u8] = include_bytes!("../tests/fixtures/compatibility/v0.1.0.sesame");
    const ACTIVE: &[u8] = include_bytes!("../tests/fixtures/compatibility/v0.2.2.sesame");

    #[derive(Clone, Copy)]
    enum Fault {
        SafetyInterrupted,
        SafetyNoSpace,
        SafetyCorrupt,
        TemporaryInterrupted,
        TemporaryNoSpace,
        TemporarySync,
        Replacement,
    }

    struct FaultStorage {
        filesystem: FileRestoreStorage,
        fault: Fault,
    }

    impl RestoreStorage for FaultStorage {
        fn exists(&self, path: &Path) -> bool {
            self.filesystem.exists(path)
        }

        fn create_dir(&mut self, path: &Path) -> VaultResult<()> {
            self.filesystem.create_dir(path)
        }

        fn copy_safety(&mut self, source: &Path, destination: &Path) -> VaultResult<()> {
            match self.fault {
                Fault::SafetyInterrupted => {
                    fs::write(destination, &ACTIVE[..ACTIVE.len() / 2])
                        .map_err(|_| "fault setup failed".to_string())?;
                    Err("interrupted safety copy".into())
                }
                Fault::SafetyNoSpace => Err("low disk space during safety copy".into()),
                Fault::SafetyCorrupt => {
                    self.filesystem.copy_safety(source, destination)?;
                    fs::write(destination, b"corrupt safety copy")
                        .map_err(|_| "fault setup failed".to_string())
                }
                _ => self.filesystem.copy_safety(source, destination),
            }
        }

        fn read(&mut self, path: &Path) -> VaultResult<Zeroizing<Vec<u8>>> {
            self.filesystem.read(path)
        }

        fn write_temporary(&mut self, path: &Path, bytes: &[u8]) -> VaultResult<()> {
            match self.fault {
                Fault::TemporaryInterrupted => {
                    fs::write(path, &bytes[..bytes.len() / 2])
                        .map_err(|_| "fault setup failed".to_string())?;
                    Err("interrupted temporary write".into())
                }
                Fault::TemporaryNoSpace => Err("low disk space during temporary write".into()),
                _ => self.filesystem.write_temporary(path, bytes),
            }
        }

        fn sync_temporary(&mut self, path: &Path) -> VaultResult<()> {
            if matches!(self.fault, Fault::TemporarySync) {
                Err("interrupted temporary sync".into())
            } else {
                self.filesystem.sync_temporary(path)
            }
        }

        fn replace(&mut self, source: &Path, destination: &Path) -> VaultResult<()> {
            if matches!(self.fault, Fault::Replacement) {
                Err("replacement failed".into())
            } else {
                self.filesystem.replace(source, destination)
            }
        }

        fn remove(&mut self, path: &Path) {
            self.filesystem.remove(path);
        }
    }

    struct TestDirectory(PathBuf);

    impl TestDirectory {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!("sesame-restore-{}", random_id()));
            fs::create_dir(&path).expect("test directory");
            Self(path)
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn restoring_into_an_empty_profile_does_not_replace_a_racing_vault() {
        let directory = TestDirectory::new();
        let source = directory.0.join("source.sesame");
        let destination = directory.0.join("active.sesame");
        fs::write(&source, SOURCE).expect("source");
        let prepared =
            prepare_backup_for_restore(&source, &destination, PASSWORD).expect("prepare");
        fs::write(&destination, ACTIVE).expect("second writer");
        assert!(install_restored_vault_if_absent(&destination, &prepared).is_err());
        assert_eq!(fs::read(&destination).expect("existing vault"), ACTIVE);
        fs::remove_file(&destination).expect("empty test profile");
        let installed =
            install_restored_vault_if_absent(&destination, &prepared).expect("new vault");
        assert!(installed.safety_backup_name.is_none());
        assert!(verify_backup_file(&destination, PASSWORD).is_ok());
        assert!(install_restored_vault_if_absent(&destination, &prepared).is_err());
        assert_eq!(fs::read(&source).expect("unchanged backup"), SOURCE);
    }

    #[test]
    fn every_failed_write_phase_preserves_the_source_and_active_vault() {
        let directory = TestDirectory::new();
        let source = directory.0.join("source.sesame");
        let destination = directory.0.join("active.sesame");
        fs::write(&source, SOURCE).expect("source");
        fs::write(&destination, ACTIVE).expect("active");
        let prepared =
            prepare_backup_for_restore(&source, &destination, PASSWORD).expect("prepared restore");

        for fault in [
            Fault::SafetyInterrupted,
            Fault::SafetyNoSpace,
            Fault::SafetyCorrupt,
            Fault::TemporaryInterrupted,
            Fault::TemporaryNoSpace,
            Fault::TemporarySync,
            Fault::Replacement,
        ] {
            let mut storage = FaultStorage {
                filesystem: FileRestoreStorage { new_only: false },
                fault,
            };
            assert!(
                apply_restored_vault_file_with_storage(&destination, &prepared, &mut storage)
                    .is_err()
            );
            assert_eq!(fs::read(&source).expect("source preserved"), SOURCE);
            assert_eq!(fs::read(&destination).expect("active preserved"), ACTIVE);
            assert!(fs::read_dir(&directory.0)
                .expect("directory")
                .filter_map(Result::ok)
                .all(|entry| !entry
                    .file_name()
                    .to_string_lossy()
                    .ends_with(".restore.tmp")));
        }
    }

    #[test]
    fn rejected_restore_inputs_preserve_source_and_active_vault() {
        let directory = TestDirectory::new();
        let source = directory.0.join("source.sesame");
        let destination = directory.0.join("active.sesame");
        fs::write(&destination, ACTIVE).expect("active");

        for (bytes, secret) in [
            (b"{".to_vec(), PASSWORD),
            (relabelled_source(), PASSWORD),
            (SOURCE.to_vec(), "fictional wrong password"),
        ] {
            fs::write(&source, &bytes).expect("source case");
            assert!(prepare_backup_for_restore(&source, &destination, secret).is_err());
            assert_eq!(fs::read(&source).expect("source preserved"), bytes);
            assert_eq!(fs::read(&destination).expect("active preserved"), ACTIVE);
        }

        let future = future_schema_source();
        fs::write(&source, &future).expect("future source");
        let error = prepare_backup_for_restore(&source, &destination, PASSWORD)
            .err()
            .expect("future schema rejected");
        assert!(error.contains("vault format 10"));
        assert!(error.contains("Keep the original backup and contact support."));
        assert_eq!(fs::read(&source).expect("future source preserved"), future);
        assert_eq!(fs::read(&destination).expect("active preserved"), ACTIVE);

        fs::write(&source, SOURCE).expect("same source");
        assert!(prepare_backup_for_restore(&source, &source, PASSWORD).is_err());
        assert_eq!(fs::read(&source).expect("same source preserved"), SOURCE);
        let linked_source = directory.0.join("linked-source.sesame");
        fs::hard_link(&source, &linked_source).expect("linked source");
        assert!(prepare_backup_for_restore(&linked_source, &source, PASSWORD).is_err());
        assert_eq!(
            fs::read(&linked_source).expect("linked source preserved"),
            SOURCE
        );
        assert_eq!(
            fs::read(&destination).expect("active still preserved"),
            ACTIVE
        );
    }

    #[test]
    fn invalid_authenticated_migrations_are_rejected_with_recovery_guidance() {
        let directory = TestDirectory::new();
        let source = directory.0.join("source.sesame");
        let destination = directory.0.join("active.sesame");
        fs::write(&destination, ACTIVE).expect("active");
        let opened =
            VaultLoader::load(SOURCE, Credential::MasterPassword(PASSWORD)).expect("opened source");

        for change in [
            invalid_vault_identity as fn(&mut VaultPayload),
            invalid_folder,
            duplicate_active_id,
            zero_active_revision,
            dangling_active_folder,
            duplicate_history_id,
            zero_history_revision,
            active_id_in_trash,
            zero_trash_timestamp,
        ] {
            let mut payload = opened.payload.clone();
            change(&mut payload);
            let error = validate_migrated_payload(&payload, opened.migration.source_format)
                .err()
                .expect("invalid migration rejected");
            assert!(error.contains("vault format 10"));
            assert!(error.contains("Keep the original backup and contact support."));
        }

        let mut file = VaultLoader::parse(SOURCE).expect("source file");
        file.recovery_kdf = None;
        file.recovery_wrap = None;
        let bytes = serde_json::to_vec(&file).expect("source without recovery");
        fs::write(&source, &bytes).expect("recovery source");
        let error = prepare_backup_for_restore(&source, &destination, PASSWORD)
            .err()
            .expect("missing recovery rejected");
        assert!(error.contains("recovery access is incomplete"));
        assert_eq!(fs::read(&source).expect("source preserved"), bytes);
        assert_eq!(fs::read(&destination).expect("active preserved"), ACTIVE);
    }

    fn relabelled_source() -> Vec<u8> {
        let mut file = VaultLoader::parse(SOURCE).expect("source file");
        file.format_version = 9;
        serde_json::to_vec(&file).expect("relabelled source")
    }

    fn future_schema_source() -> Vec<u8> {
        let mut file = VaultLoader::parse(SOURCE).expect("source file");
        let key = VaultLoader::unwrap_key(&file, Credential::MasterPassword(PASSWORD))
            .expect("source key");
        let aad = crate::payload_aad_for_file(file.format_version, file.setup_complete)
            .expect("payload label");
        file.payload = encrypt_bytes(&key, br#"{"items":[{"kind":"future-record"}]}"#, aad)
            .expect("future payload");
        serde_json::to_vec(&file).expect("future source")
    }

    fn duplicate_active_id(payload: &mut VaultPayload) {
        payload.identities[0].id = payload.entries[0].id.clone();
    }

    fn invalid_vault_identity(payload: &mut VaultPayload) {
        payload.vault_id = None;
    }

    fn invalid_folder(payload: &mut VaultPayload) {
        payload.folders[0].name.clear();
    }

    fn dangling_active_folder(payload: &mut VaultPayload) {
        payload.identities[0].folder_id = Some("missing-folder".into());
    }

    fn zero_active_revision(payload: &mut VaultPayload) {
        payload.identities[0].revision = 0;
    }

    fn duplicate_history_id(payload: &mut VaultPayload) {
        payload.history.push(payload.history[0].clone());
    }

    fn zero_history_revision(payload: &mut VaultPayload) {
        if let TaggedItem::Login(item) = &mut payload.history[0].item {
            item.revision = 0;
        }
    }

    fn active_id_in_trash(payload: &mut VaultPayload) {
        payload.trash.push(TrashedItem {
            item: TaggedItem::Login(payload.entries[0].clone()),
            deleted_at: unix_timestamp(),
        });
    }

    fn zero_trash_timestamp(payload: &mut VaultPayload) {
        payload.trash[0].deleted_at = 0;
    }

    #[test]
    fn lifecycle_state_is_cleared_only_after_replacement_succeeds() {
        let directory = TestDirectory::new();
        let source = directory.0.join("source.sesame");
        let destination = directory.0.join("active.sesame");
        fs::write(&source, SOURCE).expect("source");
        fs::write(&destination, ACTIVE).expect("active");
        let opened = VaultLoader::load(SOURCE, Credential::MasterPassword(PASSWORD))
            .expect("opened fixture");
        let state = VaultState::default();
        *state.session.lock().expect("session") =
            Some(UnlockedVault::from_opened(destination.clone(), &opened).expect("session vault"));
        let epoch = state.session_epoch();

        let failed: VaultResult<()> =
            state.apply_lifecycle_replacement(|_| Err("replacement failed".into()));
        assert!(failed.is_err());
        assert!(state
            .session
            .lock()
            .expect("session after failure")
            .is_some());
        assert_eq!(state.session_epoch(), epoch);

        let prepared =
            prepare_backup_for_restore(&source, &destination, PASSWORD).expect("prepared restore");
        state
            .apply_lifecycle_replacement(|_| {
                apply_restored_vault_file(&destination, &prepared).map(|_| ())
            })
            .expect("replacement success");
        assert!(state
            .session
            .lock()
            .expect("session after success")
            .is_none());
        assert_eq!(state.session_epoch(), epoch + 1);

        let restarted_file = VaultLoader::read(&destination).expect("restart read");
        let restarted = VaultLoader::open(&restarted_file, Credential::MasterPassword(PASSWORD))
            .expect("restart password");
        VaultLoader::open(&restarted_file, Credential::RecoveryKit(RECOVERY_KIT))
            .expect("restart recovery");
        let restarted_state = VaultState::default();
        *restarted_state.session.lock().expect("restart session") = Some(
            UnlockedVault::from_opened(destination, &restarted).expect("restarted session vault"),
        );
        assert_eq!(
            restarted_state
                .session
                .lock()
                .expect("restarted session")
                .as_ref()
                .expect("unlocked after restart")
                .snapshot()
                .vault_id,
            restarted.payload.vault_id
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PASSWORD: &str = "fictional master password 01";
    const SOURCE: &[u8] = include_bytes!("../tests/fixtures/compatibility/v0.1.0.sesame");

    struct TestDirectory(PathBuf);

    impl TestDirectory {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("sesame-{name}-{}", random_id()));
            fs::create_dir(&path).expect("test directory");
            Self(path)
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn only_a_copy_of_the_last_saved_vault_counts_as_a_backup() {
        let directory = TestDirectory::new("older-copy");
        let vault = directory.0.join("vault.sesame");
        let older = directory.0.join("older.sesame");
        fs::write(&vault, SOURCE).expect("vault");
        fs::write(&older, SOURCE).expect("older copy");
        let opened =
            VaultLoader::load(SOURCE, Credential::MasterPassword(PASSWORD)).expect("opened");
        let mut session = UnlockedVault::from_opened(vault.clone(), &opened).expect("session");
        assert!(holds_saved_vault(&older, &session));

        let payload = session.open_payload().expect("payload").clone();
        commit_payload_change(&mut session, payload).expect("newer vault");
        assert!(holds_saved_vault(&vault, &session));
        assert!(!holds_saved_vault(&older, &session));
    }

    #[test]
    fn pruning_removes_local_backup_files_and_reports_the_count() {
        let directory = TestDirectory::new("prune-backups");
        let vault = directory.0.join("vault.sesame");
        let backups = directory.0.join("backups");
        fs::create_dir(&backups).expect("backup folder");
        assert_eq!(
            prune_vault_backups(&vault).expect("empty folder"),
            BackupPruneOutcome {
                removed: 0,
                remaining: 0
            }
        );

        fs::write(
            backups.join("sesame-backup-fictional.sesame"),
            b"fictional copy",
        )
        .expect("backup copy");
        fs::write(
            backups.join("sesame-before-import-fictional.sesame"),
            b"fictional copy",
        )
        .expect("revision copy");
        assert_eq!(
            prune_vault_backups(&vault).expect("pruned"),
            BackupPruneOutcome {
                removed: 2,
                remaining: 0
            }
        );
        assert_eq!(fs::read_dir(&backups).expect("backup folder").count(), 0);
        assert_eq!(
            prune_vault_backups(&vault).expect("pruned again"),
            BackupPruneOutcome {
                removed: 0,
                remaining: 0
            }
        );
    }

    #[test]
    fn pruning_continues_after_one_copy_cannot_be_removed() {
        let directory = TestDirectory::new("prune-backups-failure");
        let vault = directory.0.join("vault.sesame");
        let backups = directory.0.join("backups");
        fs::create_dir(&backups).expect("backup folder");
        let blocked = backups.join("sesame-backup-fictional.sesame");
        let removed = backups.join("sesame-before-import-fictional.sesame");
        fs::write(&blocked, b"fictional copy").expect("backup copy");
        fs::write(&removed, b"fictional copy").expect("revision copy");

        let outcome = prune_vault_backups_with(&vault, |path, _is_dir| {
            if path == blocked.as_path() {
                Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied))
            } else {
                fs::remove_file(path)
            }
        })
        .expect("pruned");

        assert_eq!(
            outcome,
            BackupPruneOutcome {
                removed: 1,
                remaining: 1
            }
        );
        assert!(blocked.exists());
        assert!(!removed.exists());
    }

    #[test]
    fn restore_refuses_a_backup_from_a_different_vault() {
        let directory = TestDirectory::new("restore-different-vault");
        let source = directory.0.join("fictional-source.sesame");
        let destination = directory.0.join("fictional-active.sesame");
        fs::write(&source, SOURCE).expect("source");
        let prepared =
            prepare_backup_for_restore(&source, &destination, PASSWORD).expect("prepared restore");

        let error = restore_revision_delta(&prepared, Some("fictional-other-vault"), 4)
            .err()
            .expect("refused");
        assert!(error.contains("belongs to a different vault"));
    }

    #[test]
    fn restore_returns_the_revision_delta_for_the_same_vault() {
        let directory = TestDirectory::new("restore-delta");
        let source = directory.0.join("fictional-source.sesame");
        let destination = directory.0.join("fictional-active.sesame");
        fs::write(&source, SOURCE).expect("source");
        let opened =
            VaultLoader::load(SOURCE, Credential::MasterPassword(PASSWORD)).expect("opened source");
        let prepared =
            prepare_backup_for_restore(&source, &destination, PASSWORD).expect("prepared restore");

        assert_eq!(prepared.vault_id(), opened.payload.vault_id.as_deref());
        assert_eq!(prepared.revision(), opened.payload.revision);
        let (restored, replaced) =
            restore_revision_delta(&prepared, prepared.vault_id(), 9).expect("same vault");
        assert_eq!(restored, opened.payload.revision);
        assert_eq!(replaced, 9);
    }

    fn revision_names(directory: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(directory)
            .expect("backup folder")
            .flatten()
            .filter_map(|entry| entry.file_name().into_string().ok())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn automatic_revisions_keep_only_the_newest_few_per_label() {
        let directory = TestDirectory::new("revision-pruning");
        let vault = directory.0.join("vault.sesame");
        fs::write(&vault, b"fictional vault bytes").expect("vault");
        let backup_dir = directory.0.join("backups");
        fs::create_dir_all(&backup_dir).expect("backup folder");
        for stamp in 1_000..1_008 {
            fs::write(
                backup_dir.join(format!("sesame-before-import-{stamp}-fictionalid.sesame")),
                b"old import",
            )
            .expect("old import");
        }
        let kept_by_hand = [
            "sesame-backup-fictional.sesame",
            "sesame-before-import-manual-copy.sesame",
            "sesame-before-import-1000-.sesame",
            "sesame-before-import-12x4-fictionalid.sesame",
            "sesame-before-merge-1000-fictionalid.sesame",
            "sesame-before-upgrade-1000-fictionalid.sesame",
            "notes.txt",
        ];
        for name in kept_by_hand {
            fs::write(backup_dir.join(name), b"kept").expect("kept file");
        }
        fs::create_dir_all(backup_dir.join("sesame-before-import-999-folder.sesame"))
            .expect("a folder that looks like a revision");

        let written = snapshot_vault_revision(&vault, "import")
            .expect("snapshot")
            .expect("snapshot name");

        let names = revision_names(&backup_dir);
        assert!(names.contains(&written), "the copy just written is kept");
        for kept in kept_by_hand {
            assert!(names.iter().any(|name| name == kept), "{kept}");
        }
        assert!(names
            .iter()
            .any(|name| name == "sesame-before-import-999-folder.sesame"));
        let imports: Vec<&String> = names
            .iter()
            .filter(|name| revision_stamp(name, "import").is_some())
            .filter(|name| backup_dir.join(name).is_file())
            .collect();
        assert_eq!(imports.len(), KEPT_REVISIONS_PER_LABEL);
        for stamp in 1_004..1_008 {
            assert!(
                names.contains(&format!("sesame-before-import-{stamp}-fictionalid.sesame")),
                "{stamp}"
            );
        }
        for stamp in 1_000..1_004 {
            assert!(
                !names.contains(&format!("sesame-before-import-{stamp}-fictionalid.sesame")),
                "{stamp}"
            );
        }
    }

    #[test]
    fn the_copy_just_written_survives_even_when_older_copies_claim_a_later_time() {
        let directory = TestDirectory::new("revision-pruning-clock");
        let backup_dir = directory.0.join("backups");
        fs::create_dir_all(&backup_dir).expect("backup folder");
        for stamp in 9_000_000_000_u64..9_000_000_010 {
            fs::write(
                backup_dir.join(format!("sesame-before-merge-{stamp}-fictionalid.sesame")),
                b"future merge",
            )
            .expect("future merge");
        }
        let written = "sesame-before-merge-1000-justwritten.sesame";
        fs::write(backup_dir.join(written), b"current").expect("current");

        let removed = prune_revision_backups(&backup_dir, "merge", written, 3);

        assert_eq!(removed, 8);
        let names = revision_names(&backup_dir);
        assert!(names.iter().any(|name| name == written));
        assert_eq!(names.len(), 3);
    }

    #[test]
    fn upgrade_copies_are_never_pruned_and_a_missing_folder_is_not_an_error() {
        let directory = TestDirectory::new("revision-pruning-upgrade");
        assert_eq!(
            prune_revision_backups(&directory.0.join("backups"), "import", "x", 1),
            0
        );
        let vault = directory.0.join("vault.sesame");
        fs::write(&vault, b"fictional vault bytes").expect("vault");
        for _ in 0..(KEPT_REVISIONS_PER_LABEL + 3) {
            snapshot_vault_revision(&vault, "upgrade")
                .expect("snapshot")
                .expect("name");
        }
        assert_eq!(
            revision_names(&directory.0.join("backups")).len(),
            KEPT_REVISIONS_PER_LABEL + 3
        );
    }

    #[cfg(unix)]
    #[test]
    fn snapshots_use_the_private_directory_and_file_helpers() {
        use std::os::unix::fs::PermissionsExt;

        let directory = TestDirectory::new("snapshot-permissions");
        let vault = directory.0.join("vault.sesame");
        fs::write(&vault, b"fictional vault bytes").expect("vault");
        fs::set_permissions(&vault, fs::Permissions::from_mode(0o644)).expect("loose mode");

        let name = snapshot_vault_revision(&vault, "import")
            .expect("snapshot")
            .expect("snapshot name");
        let backup_dir = directory.0.join("backups");
        let directory_mode = fs::metadata(&backup_dir)
            .expect("backup folder")
            .permissions()
            .mode()
            & 0o777;
        let file_mode = fs::metadata(backup_dir.join(&name))
            .expect("snapshot file")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(directory_mode, 0o700);
        assert_eq!(file_mode, 0o600);
    }
}

#[cfg(test)]
mod switch_backup_tests {
    use super::*;

    const VAULT: &[u8] = b"fictional encrypted vault";

    fn digest_of(bytes: &[u8]) -> FileDigest {
        Sha256::digest(bytes).into()
    }

    struct Profile(PathBuf);

    impl Profile {
        fn new() -> Self {
            let folder = std::env::temp_dir().join(format!("sesame-switch-{}", random_id()));
            fs::create_dir_all(&folder).expect("profile");
            fs::write(folder.join("vault.sesame"), VAULT).expect("vault");
            Self(folder)
        }

        fn vault(&self) -> PathBuf {
            self.0.join("vault.sesame")
        }

        fn copies(&self) -> Vec<String> {
            let mut names: Vec<String> = fs::read_dir(self.0.join("backups"))
                .into_iter()
                .flatten()
                .flatten()
                .filter_map(|entry| entry.file_name().into_string().ok())
                .collect();
            names.sort();
            names
        }
    }

    impl Drop for Profile {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_vault_another_app_left_is_copied_once_byte_for_byte() {
        let profile = Profile::new();
        for _ in 0..2 {
            assert_eq!(
                preserve_vault_before_switch(&profile.vault(), &[]),
                Ok(Some(digest_of(VAULT)))
            );
            let [name] = profile.copies().try_into().expect("one copy");
            let copy = profile.0.join("backups").join(name);
            assert_eq!(fs::read(&copy).expect("copy"), VAULT);
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = fs::metadata(&copy).expect("copy").permissions().mode();
                assert_eq!(mode & 0o777, 0o600);
            }
        }
        assert_eq!(fs::read(profile.vault()).expect("vault"), VAULT);
    }

    #[test]
    fn a_vault_this_app_saved_last_needs_no_copy_until_another_app_changes_it() {
        let profile = Profile::new();
        let ours = [digest_of(b"an earlier save"), digest_of(VAULT)];
        assert_eq!(
            preserve_vault_before_switch(&profile.vault(), &ours),
            Ok(Some(digest_of(VAULT)))
        );
        assert!(profile.copies().is_empty());
        fs::write(profile.vault(), b"fictional vault another app saved").expect("vault");
        assert!(preserve_vault_before_switch(&profile.vault(), &ours).is_ok());
        assert_eq!(profile.copies().len(), 1);
    }

    #[test]
    fn a_new_profile_has_nothing_to_copy() {
        let profile = Profile::new();
        fs::remove_file(profile.vault()).expect("removed");
        assert_eq!(
            preserve_vault_before_switch(&profile.vault(), &[]),
            Ok(None)
        );
        assert!(!profile.0.join("backups").exists());
    }

    #[test]
    fn a_copy_that_cannot_be_written_whole_stops_the_switch_and_leaves_no_file() {
        let profile = Profile::new();
        for write in [
            (|bytes: &[u8], copy: &Path| {
                fs::write(copy, &bytes[..bytes.len() / 2]).map_err(|_| String::new())
            }) as fn(&[u8], &Path) -> VaultResult<()>,
            |_, _| Err("no space left".into()),
            |_, _| Ok(()),
        ] {
            assert_eq!(
                preserve_vault_before_switch_with(&profile.vault(), &[], write),
                Err(SWITCH_BACKUP_FAILED.into())
            );
            assert!(profile.copies().is_empty());
        }
        fs::remove_dir_all(profile.0.join("backups")).expect("folder");
        fs::write(profile.0.join("backups"), b"in the way").expect("file");
        assert_eq!(
            preserve_vault_before_switch(&profile.vault(), &[]),
            Err(SWITCH_BACKUP_FAILED.into())
        );
        assert_eq!(fs::read(profile.vault()).expect("vault"), VAULT);
    }

    #[test]
    fn a_vault_that_cannot_be_read_is_named_as_the_problem() {
        let profile = Profile::new();
        fs::remove_file(profile.vault()).expect("removed");
        fs::create_dir(profile.vault()).expect("folder");
        assert_eq!(
            preserve_vault_before_switch(&profile.vault(), &[]),
            Err(SWITCH_VAULT_UNREADABLE.into())
        );
        assert!(!profile.0.join("backups").exists());
    }

    #[test]
    fn the_first_copy_and_the_newest_ones_are_kept() {
        let profile = Profile::new();
        let backups = profile.0.join("backups");
        fs::create_dir_all(&backups).expect("folder");
        for stamp in 1..=7 {
            fs::write(
                backups.join(format!("sesame-before-switch-{stamp}-fictional.sesame")),
                [stamp],
            )
            .expect("copy");
        }
        fs::write(
            backups.join("sesame-before-upgrade-1-other.sesame"),
            b"other",
        )
        .expect("other");
        assert!(preserve_vault_before_switch(&profile.vault(), &[]).is_ok());
        let name = profile
            .copies()
            .into_iter()
            .find(|name| fs::read(backups.join(name)).expect("copy") == VAULT)
            .expect("a new copy");
        let mut expected = vec![
            "sesame-before-switch-1-fictional.sesame".to_string(),
            "sesame-before-switch-5-fictional.sesame".to_string(),
            "sesame-before-switch-6-fictional.sesame".to_string(),
            "sesame-before-switch-7-fictional.sesame".to_string(),
            name,
            "sesame-before-upgrade-1-other.sesame".to_string(),
        ];
        expected.sort();
        assert_eq!(profile.copies(), expected);
    }

    #[test]
    fn only_unfinished_switch_copies_are_removed_at_the_next_start() {
        let profile = Profile::new();
        let backups = profile.0.join("backups");
        fs::create_dir_all(&backups).expect("folder");
        let (copy_id, id) = (random_id(), random_id());
        let unfinished = format!(".sesame-before-switch-17-{copy_id}.sesame.{id}.tmp");
        let mut kept = vec![
            format!("sesame-before-switch-17-{copy_id}.sesame"),
            format!("sesame-before-switch-17-{copy_id}.sesame.{id}.tmp"),
            format!(".sesame-before-switch-17-{copy_id}.sesame"),
            format!(".sesame-before-switch-17-{copy_id}.sesame.{id}.tmp.bak"),
            format!(".sesame-before-switch-17-{copy_id}.sesame.notes.tmp"),
            format!(".sesame-before-switch-17-short.sesame.{id}.tmp"),
            format!(".sesame-before-switch-today-{copy_id}.sesame.{id}.tmp"),
            format!(".sesame-before-switch-+17-{copy_id}.sesame.{id}.tmp"),
            format!(".sesame-before-upgrade-17-{copy_id}.sesame.{id}.tmp"),
            ".sesame-before-switch-notes.tmp".to_string(),
        ];
        for name in kept.iter().chain([&unfinished]) {
            fs::write(backups.join(name), VAULT).expect("file");
        }
        let folder = format!(".sesame-before-switch-18-{copy_id}.sesame.{id}.tmp");
        fs::create_dir(backups.join(&folder)).expect("folder");
        kept.push(folder);
        kept.sort();
        assert!(preserve_vault_before_switch(&profile.vault(), &[]).is_ok());
        assert_eq!(profile.copies(), kept);
    }
}
