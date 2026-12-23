use std::path::{Path, PathBuf};

use zeroize::{Zeroize, Zeroizing};

use crate::application::file_choices::{resolve_path, FilePurpose, FileSelectionState};
use crate::application::release::require_release_presence;
use crate::application::unlock::require_older_confirmation;
use crate::application::DesktopEffects;
use crate::release::ReleasePresence;
use crate::vault::backup::{
    apply_restored_vault_file, csv_export_bytes, identities_csv_bytes, inspect_backup_file,
    json_export_bytes, managed_vault_paths, prepare_backup_for_restore, restore_revision_delta,
    stage_managed_vault_files, verify_backup_file,
};
use crate::vault::key_proof::VAULT_CHANGED_DURING_CHECK;
use crate::vault::platform::{copy_private_file, create_private_dir, securely_delete};
use crate::vault::recovery_health::RecoveryHealth;
use crate::vault::release_record::{EntryKind, Outcome, ReleaseDraft};
use crate::vault::storage::write_export_file;
use crate::vault::util::{backup_file_name, random_id, unix_timestamp};
use crate::vault::{
    BackupInspection, BackupVerification, RestoreBackupRequest, RestoreBackupResult, UnlockedVault,
    VaultResult, VaultState,
};

const BACKUP_INTERVAL: std::time::Duration = std::time::Duration::from_secs(60);

pub fn create_backup_in_state(state: &VaultState) -> VaultResult<String> {
    create_backup_at(state, std::time::Instant::now)
}

fn create_backup_at(
    state: &VaultState,
    now: impl Fn() -> std::time::Instant,
) -> VaultResult<String> {
    let session = state
        .session
        .lock()
        .map_err(|_| "Sesame could not read the vault session.".to_string())?;
    let session = session
        .as_ref()
        .ok_or("Unlock your vault before creating a backup.")?;
    let mut last = state
        .last_local_backup
        .lock()
        .map_err(|_| "Sesame could not check the last backup.".to_string())?;
    if last.is_some_and(|then| now().saturating_duration_since(then) < BACKUP_INTERVAL) {
        return Err("Wait one minute between local backups.".into());
    }
    let backup_dir = session
        .path
        .parent()
        .ok_or("Sesame could not find the vault folder.")?
        .join("backups");
    create_private_dir(&backup_dir)?;
    let backup_name = format!("sesame-backup-{}-{}.sesame", unix_timestamp(), random_id());
    copy_private_file(&session.path, &backup_dir.join(&backup_name))
        .map_err(|_| "Sesame could not create the encrypted backup.".to_string())?;
    *last = Some(now());
    state.release_record.append(
        session,
        ReleaseDraft::new(EntryKind::BackupCreated, Outcome::Released),
    );
    Ok(backup_name)
}

pub fn export_backup_in_state(
    state: &VaultState,
    presence: &ReleasePresence,
    effects: &dyn DesktopEffects,
    selection: &FileSelectionState,
    token: Option<&str>,
    destination: Option<&str>,
) -> VaultResult<String> {
    require_release_presence(state, presence)?;
    let session = state
        .session
        .lock()
        .map_err(|_| "Sesame could not read the vault session.".to_string())?;
    let session = session
        .as_ref()
        .ok_or("Unlock your vault before exporting a backup.")?;
    let destination = resolve_path(
        selection,
        token,
        destination,
        FilePurpose::BackupExport,
        true,
    )?;
    if destination
        .extension()
        .and_then(|extension| extension.to_str())
        != Some("sesame")
    {
        return Err("Save the encrypted backup with a .sesame extension.".into());
    }
    if destination == session.path {
        return Err("Choose a different location for the backup.".into());
    }
    let parent = destination
        .parent()
        .ok_or("Choose a valid location for the backup.")?;
    if !parent.exists() {
        return Err("The selected backup folder no longer exists.".into());
    }
    copy_private_file(&session.path, &destination)
        .map_err(|_| "Sesame could not write the encrypted backup to that location.".to_string())?;
    state.release_record.append(
        session,
        ReleaseDraft::new(EntryKind::BackupExport, Outcome::Released),
    );
    let snapshot = session.snapshot();
    if let (Some(vault_id), revision) = (snapshot.vault_id.as_deref(), snapshot.revision) {
        effects.record_recovery_export(vault_id, revision);
    }
    destination
        .file_name()
        .and_then(|name| name.to_str())
        .map(str::to_string)
        .ok_or("Sesame could not name the exported backup.".into())
}

pub fn export_vault_csv_in_state(
    state: &VaultState,
    presence: &ReleasePresence,
    selection: &FileSelectionState,
    token: Option<&str>,
    destination: Option<&str>,
) -> VaultResult<Vec<String>> {
    require_release_presence(state, presence)?;
    let session = state
        .session
        .lock()
        .map_err(|_| "Sesame could not read the vault session.".to_string())?;
    let session = session
        .as_ref()
        .ok_or("Unlock your vault before exporting it.")?;
    let destination = resolve_path(selection, token, destination, FilePurpose::CsvExport, true)?;
    if destination
        .extension()
        .and_then(|extension| extension.to_str())
        != Some("csv")
    {
        return Err("Save the readable export with a .csv extension.".into());
    }
    let parent = destination
        .parent()
        .ok_or("Choose a valid location for the export.")?;
    if !parent.exists() {
        return Err("The selected export folder no longer exists.".into());
    }
    let payload = session.open_payload()?;
    let mut outputs = vec![(destination.clone(), csv_export_bytes(&payload)?)];
    if !payload.identities.is_empty() {
        let identities_destination = identities_export_path(&destination)
            .ok_or("Sesame could not name the exported identities file.")?;
        outputs.push((identities_destination, identities_csv_bytes(&payload)?));
    }

    let mut created: Vec<PathBuf> = Vec::new();
    let mut replaced: Vec<String> = Vec::new();
    let mut written = Vec::new();
    for (path, bytes) in &outputs {
        let existed = path.exists();
        if let Err(error) = write_export_file(path, bytes) {
            for path in &created {
                let _ = std::fs::remove_file(path);
            }
            if replaced.is_empty() {
                return Err(error);
            }
            return Err(format!(
                "Sesame could not finish the readable export. It replaced {} before stopping, so review or remove that file.",
                replaced.join(", ")
            ));
        }
        if existed {
            replaced.push(backup_file_name(path)?);
        } else {
            created.push(path.clone());
        }
        written.push(backup_file_name(path)?);
    }
    state.release_record.append(
        session,
        ReleaseDraft::new(EntryKind::CsvExport, Outcome::Released).count(item_count(&[
            payload.entries.len(),
            payload.identities.len(),
        ])),
    );

    Ok(written)
}

pub(super) fn require_json_extension(destination: &Path) -> VaultResult<()> {
    if destination
        .extension()
        .and_then(|extension| extension.to_str())
        != Some("json")
    {
        return Err("Save the complete export with a .json extension.".into());
    }
    Ok(())
}

pub fn export_vault_json_in_state(
    state: &VaultState,
    presence: &ReleasePresence,
    selection: &FileSelectionState,
    token: Option<&str>,
    destination: Option<&str>,
) -> VaultResult<String> {
    require_release_presence(state, presence)?;
    let session = state
        .session
        .lock()
        .map_err(|_| "Sesame could not read the vault session.".to_string())?;
    let session = session
        .as_ref()
        .ok_or("Unlock your vault before exporting it.")?;
    let destination = resolve_path(selection, token, destination, FilePurpose::JsonExport, true)?;
    require_json_extension(&destination)?;
    let parent = destination
        .parent()
        .ok_or("Choose a valid location for the export.")?;
    if !parent.exists() {
        return Err("The selected export folder no longer exists.".into());
    }
    let payload = session.open_payload()?;
    let bytes = json_export_bytes(&payload)?;
    write_export_file(&destination, &bytes)?;
    state.release_record.append(
        session,
        ReleaseDraft::new(EntryKind::JsonExport, Outcome::Released).count(item_count(&[
            payload.entries.len(),
            payload.identities.len(),
            payload.secure_notes.len(),
            payload.cards.len(),
            payload.wifi_networks.len(),
            payload.ssh_keys.len(),
            payload.software_licenses.len(),
            payload.documents.len(),
            payload.custom_records.len(),
        ])),
    );
    backup_file_name(&destination)
}

fn identities_export_path(logins_destination: &Path) -> Option<PathBuf> {
    let stem = logins_destination.file_stem()?.to_str()?;
    Some(logins_destination.with_file_name(format!("{stem}-identities.csv")))
}

pub fn export_recovery_kit_in_state(
    state: &VaultState,
    presence: &ReleasePresence,
    selection: &FileSelectionState,
    kit: String,
    token: Option<&str>,
    destination: Option<&str>,
) -> VaultResult<String> {
    write_kit(
        state,
        presence,
        selection,
        Zeroizing::new(kit),
        token,
        destination,
        write_export_file,
    )
}

pub fn save_new_recovery_kit_in_state(
    state: &VaultState,
    presence: &ReleasePresence,
    selection: &FileSelectionState,
    kit: Zeroizing<String>,
    token: &str,
) -> VaultResult<String> {
    write_kit(
        state,
        presence,
        selection,
        kit,
        Some(token),
        None,
        |path, bytes| {
            use std::io::Write;
            let mut file = sesame_core::open_private_file(path)?;
            file.write_all(bytes)
                .and_then(|_| file.sync_all())
                .map_err(|_| "Sesame could not save the recovery kit.".to_string())
        },
    )
}

fn write_kit(
    state: &VaultState,
    presence: &ReleasePresence,
    selection: &FileSelectionState,
    kit: Zeroizing<String>,
    token: Option<&str>,
    destination: Option<&str>,
    write: impl FnOnce(&Path, &[u8]) -> VaultResult<()>,
) -> VaultResult<String> {
    require_release_presence(state, presence)?;
    let session = state
        .session
        .lock()
        .map_err(|_| "Sesame could not read the vault session.".to_string())?;
    if session.is_none() {
        return Err("Unlock your vault before saving the recovery kit.".into());
    }
    if kit.trim().is_empty() {
        return Err("There is no recovery kit to save.".into());
    }
    let destination = resolve_path(
        selection,
        token,
        destination,
        FilePurpose::RecoveryKitExport,
        true,
    )?;
    if destination
        .extension()
        .and_then(|extension| extension.to_str())
        != Some("txt")
    {
        return Err("Save the recovery kit with a .txt extension.".into());
    }
    let parent = destination
        .parent()
        .ok_or("Choose a valid location for the recovery kit.")?;
    if !parent.exists() {
        return Err("The selected folder no longer exists.".into());
    }
    let kit = kit.as_str();
    let body = Zeroizing::new(format!(
        "Sesame recovery kit\n\n{kit}\n\nKeep this file somewhere Sesame cannot reach: a password \
         manager entry elsewhere, printed and stored safely, or an encrypted drive Sesame does not \
         have access to. Anyone who has this kit and your device can open your vault.\n"
    ));
    write(&destination, body.as_bytes())?;
    if let Some(session) = session.as_ref() {
        state.release_record.append(
            session,
            ReleaseDraft::new(EntryKind::RecoveryKitSaved, Outcome::Released),
        );
    }
    backup_file_name(&destination)
}

fn item_count(counts: &[usize]) -> u32 {
    u32::try_from(
        counts
            .iter()
            .fold(0_usize, |total, count| total.saturating_add(*count)),
    )
    .unwrap_or(u32::MAX)
}

pub fn delete_local_vault_in_state(
    state: &VaultState,
    effects: &dyn DesktopEffects,
    master_password: String,
) -> VaultResult<()> {
    delete_checked_local_vault_in_state(state, effects, master_password, |_| true)
}

pub fn delete_checked_local_vault_in_state(
    state: &VaultState,
    effects: &dyn DesktopEffects,
    master_password: String,
    authorized: impl FnOnce(Option<&UnlockedVault>) -> bool,
) -> VaultResult<()> {
    let generation = state.lock_generation();
    let vault = effects.vault_path()?;
    // Re-authenticate against the vault file rather than the open session, so an
    // unattended unlocked window cannot destroy the vault and its backups, and so
    // a locked window cannot either.
    use sesame_core::loader::{Credential, LoadFailure, VaultLoader};
    let master_password = Zeroizing::new(master_password);
    state.pause_for_test("deleteWaitingForPassword");
    let mut attempts = state.password_attempts.begin()?;
    if generation != state.lock_generation() {
        return Err(VAULT_CHANGED_DURING_CHECK.into());
    }
    let file = VaultLoader::read(&vault)?;
    let checked =
        VaultLoader::unwrap_key(&file, Credential::MasterPassword(&master_password)).map(drop);
    drop(master_password);
    let parent = vault
        .parent()
        .ok_or("Sesame could not find the vault folder.")?;

    state.pause_for_test("deleteAuthenticated");
    // Guard held through staging so a racing save can never recreate the vault.
    let session = state.begin_destructive_lifecycle_change(|session| {
        let current = VaultLoader::read(&vault)?;
        if !authorized(session) {
            return Err(VAULT_CHANGED_DURING_CHECK.into());
        }
        if generation != state.lock_generation()
            || !crate::application::lifecycle::same_key_settings(&file, &current)
        {
            return Err(VAULT_CHANGED_DURING_CHECK.into());
        }
        match checked {
            Ok(()) => {
                attempts.succeeded();
                Ok(())
            }
            Err(LoadFailure::WrongPassword) => {
                attempts.failed();
                Err("That master password is not correct. The vault was not removed.".into())
            }
            Err(error) => Err(error.into()),
        }
    })?;
    drop(attempts);
    state.cache_pin_unlock(false);
    state.cache_hello_unlock(false);
    let staged = stage_managed_vault_files(&vault, parent);
    if staged.is_ok() {
        state.release_record.discard();
    }
    drop(session);
    crate::application::breach_scan::stop_breach_scan(effects);
    let _ = effects.clear_armed_clipboard();
    // Never recreate a PIN throttle file after the vault and its PIN wrapper are gone.
    crate::application::unlock::discard_pin_throttle_state(state, effects);
    let staged = staged?;
    if securely_delete(&staged.staging_dir).is_err() {
        return Err("Sesame removed the local vault from its normal location, but could not finish deleting its staged data. Restart Sesame and try deleting the vault again.".into());
    }
    for path in managed_vault_paths(&vault) {
        if path.exists() {
            return Err("Sesame removed the local vault, but a file reappeared at its original location. Restart Sesame and try deleting the vault again.".into());
        }
    }
    Ok(())
}

pub fn inspect_backup_in_state(
    state: &VaultState,
    effects: &dyn DesktopEffects,
    selection: &FileSelectionState,
    token: Option<&str>,
    source: Option<&str>,
) -> VaultResult<BackupInspection> {
    // Session required: a locked renderer must not use this as a file-format oracle.
    let unlocked = state
        .session
        .lock()
        .map_err(|_| "Sesame could not read the vault session.".to_string())?
        .is_some();
    if !unlocked && effects.vault_path()?.exists() {
        return Err("Unlock your vault before inspecting a backup.".into());
    }
    let source = resolve_path(selection, token, source, FilePurpose::BackupRead, false)?;
    inspect_backup_file(&source)
}

pub fn verify_backup_in_state(
    state: &VaultState,
    effects: &dyn DesktopEffects,
    selection: &FileSelectionState,
    request: RestoreBackupRequest,
) -> VaultResult<BackupVerification> {
    let unlocked = state
        .session
        .lock()
        .map_err(|_| "Sesame could not read the vault session.".to_string())?
        .is_some();
    if !unlocked {
        return Err("Unlock your vault before verifying a backup.".into());
    }
    let source = resolve_path(
        selection,
        request.token.as_deref(),
        request.source.as_deref(),
        FilePurpose::BackupRead,
        false,
    )?;
    let mut secret = request.secret;
    let result = verify_backup_file(&source, &secret);
    secret.zeroize();
    let verification = result?;
    let current_vault_id = state
        .session
        .lock()
        .map_err(|_| "Sesame could not read the vault session.".to_string())?
        .as_ref()
        .map(|vault| vault.open_payload())
        .transpose()?
        .and_then(|payload| payload.vault_id.clone());
    if let (Some(vault_id), Some(current_id)) = (
        verification.vault_id.as_deref(),
        current_vault_id.as_deref(),
    ) {
        if vault_id == current_id {
            effects.record_recovery_verification(vault_id, verification.revision);
        }
    }
    Ok(verification)
}

pub fn restore_backup_in_state(
    state: &VaultState,
    presence: &ReleasePresence,
    effects: &dyn DesktopEffects,
    selection: &FileSelectionState,
    request: RestoreBackupRequest,
) -> VaultResult<RestoreBackupResult> {
    restore_checked_backup_in_state(state, presence, effects, selection, request, |_, _, _| true)
}

pub fn restore_checked_backup_in_state(
    state: &VaultState,
    presence: &ReleasePresence,
    effects: &dyn DesktopEffects,
    selection: &FileSelectionState,
    request: RestoreBackupRequest,
    authorized: impl FnOnce(Option<&str>, u64, Option<u64>) -> bool,
) -> VaultResult<RestoreBackupResult> {
    let destination = effects.vault_path()?;
    let claim = request
        .token
        .as_deref()
        .filter(|token| !token.is_empty())
        .map(|token| selection.claim(token, FilePurpose::BackupRead))
        .transpose()?;
    let source = match claim.as_ref() {
        Some(claim) => claim.path().to_path_buf(),
        None => resolve_path(
            selection,
            None,
            request.source.as_deref(),
            FilePurpose::BackupRead,
            false,
        )?,
    };
    let confirm_older = request.confirm_older;
    let secret = Zeroizing::new(request.secret);

    let restored = (|secret: Zeroizing<String>| -> VaultResult<RestoreBackupResult> {
        let active = destination.exists();
        let current = {
            let session = state
                .session
                .lock()
                .map_err(|_| "Sesame could not read the vault session.".to_string())?;
            let session = session.as_ref();
            if active && session.is_none() {
                return Err("Unlock your vault before restoring a backup.".into());
            }
            session.map(UnlockedVault::opened_in_lock_generation)
        };
        if current.is_some() {
            require_release_presence(state, presence)?;
        }

        // Authenticate before invalidating anything: a failure must not lock the user out.
        let prepared = prepare_backup_for_restore(&source, &destination, &secret);
        drop(secret);
        let prepared = prepared?;
        state.pause_for_test("restorePrepared");

        let (installed, restored_revision, replaced_revision) =
            state.apply_lifecycle_replacement(|session| {
                let (restored_revision, replaced_revision) = match (current, session) {
                    (Some(generation), Some(vault))
                        if vault.opened_in_lock_generation() == generation =>
                    {
                        let snapshot = vault.snapshot();
                        let (restored, replaced) = restore_revision_delta(
                            &prepared,
                            snapshot.vault_id.as_deref(),
                            snapshot.revision,
                        )?;
                        (restored, Some(replaced))
                    }
                    (None, None) if !destination.exists() => (prepared.revision(), None),
                    _ => return Err(VAULT_CHANGED_DURING_CHECK.into()),
                };
                require_older_confirmation(restored_revision, replaced_revision, confirm_older)?;
                if !authorized(prepared.vault_id(), restored_revision, replaced_revision) {
                    return Err(VAULT_CHANGED_DURING_CHECK.into());
                }
                let installed = if replaced_revision.is_none() {
                    sesame_core::backup::install_restored_vault_if_absent(&destination, &prepared)?
                } else {
                    apply_restored_vault_file(&destination, &prepared)?
                };
                Ok((installed, restored_revision, replaced_revision))
            })?;
        effects.reset_rollback_after_restore(prepared.vault_id(), restored_revision);
        crate::application::breach_scan::stop_breach_scan(effects);
        let _ = effects.clear_armed_clipboard();
        state.cache_pin_unlock(installed.pin_unlock_available);
        state.cache_hello_unlock(installed.hello_unlock_available);
        if installed.pin_unlock_available {
            let _ = crate::application::unlock::establish_pin_throttle_state(state, effects);
        } else {
            crate::application::unlock::discard_pin_throttle_state(state, effects);
        }
        Ok(RestoreBackupResult {
            safety_backup_name: installed.safety_backup_name,
            pin_unlock_available: installed.pin_unlock_available,
            hello_unlock_available: installed.hello_unlock_available,
            restored_revision,
            replaced_revision,
        })
    })(secret);

    match restored {
        Ok(restored) => {
            if let Some(claim) = claim {
                selection.consume(claim);
            }
            Ok(restored)
        }
        Err(error) => {
            if let Some(claim) = claim {
                selection.release(claim);
            }
            Err(error)
        }
    }
}

pub fn recovery_health_in_state(
    state: &VaultState,
    effects: &dyn DesktopEffects,
) -> VaultResult<RecoveryHealth> {
    let session = state
        .session
        .lock()
        .map_err(|_| "Sesame could not read the vault session.".to_string())?;
    let current_id = session
        .as_ref()
        .map(|vault| vault.open_payload())
        .transpose()?
        .and_then(|payload| payload.vault_id.clone());
    effects.recovery_health(current_id.as_deref())
}

#[cfg(test)]
mod backup_interval_tests {
    use super::*;
    use crate::test_support::TestVault;

    #[test]
    fn only_a_successful_copy_starts_the_backup_interval() {
        let vault = TestVault::with_login("example", "https://example.test");
        let now = std::time::Instant::now();
        let directory = vault.path().parent().expect("folder").join("backups");
        std::fs::write(&directory, b"blocked").expect("block directory");
        assert!(create_backup_at(&vault.state, || now).is_err());
        std::fs::remove_file(directory).expect("unblock directory");
        create_backup_at(&vault.state, || now).expect("retry");
        assert!(create_backup_at(&vault.state, || now + BACKUP_INTERVAL
            - std::time::Duration::from_nanos(1))
        .is_err());
        create_backup_at(&vault.state, || now + BACKUP_INTERVAL).expect("later backup");
    }
}
