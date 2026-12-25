use std::path::{Path, PathBuf};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use serde::Serialize;
use zeroize::Zeroize;

use crate::application::sync::{
    confirm_master_password, local_payload_bytes, master_password_proof, prepare_recovery, present,
    present_proof, refresh, refresh_history, release_claim_after_failure, require_activated,
    require_current_epoch, require_master_password_in_state, require_sync_size, signed_revision,
    transfer_result, unix_now, vault_has_local_changes, vault_id_of, Refreshed, SyncFailure,
    SyncStore, SyncTransferResult, SEAL_OVERHEAD_BYTES, UNLOCK_FOR_SYNC,
};
use crate::application::sync_adopt::{
    adopt_prepared, digest_after_commit, AdoptionWraps, KeptThroughAdoption,
};
use crate::application::sync_recovery::backup_stamp;
use crate::application::DesktopEffects;
use crate::sync::client::{SyncClient, SyncError};
use crate::sync::devicelist::DeviceList;
use crate::sync::engine::{
    build_header, open_label, plan_header, remove_entry, rotate_entry, verify_accepted,
};
use crate::sync::failure::FORK_PREFIX;
use crate::sync::header::Header;
use crate::sync::key_change::PreparedKeyChange;
use crate::sync::rekey_journal::{self, Journal, Outcome, Purpose};
use crate::sync::request::KeyPackageV3;
use crate::sync::state::{change_digest, payload_digest, StateNames, SyncState};
use crate::vault::key_bytes::KeyBytes;
use crate::vault::{UnlockedVault, VaultPayload, VaultResult, VaultState};
use sesame_core::loader::AuthenticatedPayload;

fn decode_bytes(value: &str) -> Result<Vec<u8>, String> {
    URL_SAFE_NO_PAD
        .decode(value)
        .map_err(|_| "A Sync value is not valid base64.".to_string())
}

fn persist(
    store: &SyncStore,
    mut state: SyncState,
    refreshed_entries: Vec<crate::sync::devicelist::DeviceListEntry>,
) -> VaultResult<SyncState> {
    let read = state.clone();
    state.entries = refreshed_entries;
    store.save_state_over(&read, &state)?;
    Ok(state)
}

pub async fn upload_on_in_state(
    state: &VaultState,
    store: &SyncStore,
    previous: Option<Header>,
    base: &SyncState,
    client: &SyncClient,
    refreshed: Refreshed,
) -> Result<SyncTransferResult, SyncFailure> {
    if !base.holds_key_for(&refreshed.update.list) {
        return Err(SyncFailure::not_activated());
    }
    let identity = store
        .this_identity(state)
        .map_err(SyncFailure::from_device_keys)?;
    let list = refreshed.update.list;
    let plan = plan_header(&identity.device_id, &list, previous.as_ref())
        .map_err(SyncFailure::from_proof)?;
    let aad = plan.aad();
    state.pause_for_test("uploadSealing");
    let (blob, entry_count, plaintext_digest, vault_bytes) = {
        let session = state
            .session
            .lock()
            .map_err(|_| "Sesame could not read the unlocked vault.".to_string())
            .map_err(SyncFailure::local)?;
        if state.new_kit_on_screen() {
            return Err(SyncFailure::local(NEW_KIT_ON_SCREEN));
        }
        let unlocked = session.as_ref().ok_or_else(SyncFailure::locked)?;
        let payload = unlocked.open_payload().map_err(SyncFailure::local)?;
        let entries = payload.entries.len();
        let digest = change_digest(&payload).map_err(SyncFailure::local)?;
        let padded =
            crate::vault::crypto::serialize_payload(&payload).map_err(SyncFailure::local)?;
        drop(payload);
        let vault_bytes = u64::try_from(padded.len())
            .unwrap_or(u64::MAX)
            .saturating_add(SEAL_OVERHEAD_BYTES);
        require_sync_size(vault_bytes)?;
        let blob = unlocked
            .expose_vault_key(|key| crate::vault::crypto::encrypt_bytes(key, &padded, &aad))
            .map_err(SyncFailure::local)?;
        (blob, entries, digest, vault_bytes)
    };
    let nonce = decode_bytes(&blob.nonce).map_err(SyncFailure::local)?;
    let ciphertext = decode_bytes(&blob.ciphertext).map_err(SyncFailure::local)?;
    let header = build_header(&identity, &plan, &nonce, &ciphertext);
    let pending = crate::sync::state::PendingUpload {
        header: header.clone(),
        payload_digest: plaintext_digest,
    };
    store
        .change_state(|current| {
            store.require_no_pending_key_change()?;
            if current.activated_epoch != base.activated_epoch
                || current.head_revision() > base.head_revision()
            {
                return Err(CHANGED_BEFORE_UPLOAD.into());
            }
            current.head = base.head.clone();
            current.pending_upload = Some(pending.clone());
            Ok(())
        })
        .map_err(SyncFailure::local)?;
    let accepted = client
        .upload(&identity, &header, &ciphertext)
        .await
        .map_err(|error| match error {
            SyncError::TooLarge => {
                SyncFailure::too_large(vault_bytes, crate::sync::canonical::MAX_CIPHERTEXT_BYTES)
            }
            SyncError::StorageFull => SyncFailure::too_large(vault_bytes, 0),
            other => SyncFailure::Service(other),
        })?;
    let receipt = verify_accepted(
        &header,
        &accepted.digest,
        accepted.revision,
        &accepted.receipt,
        &accepted.accepted_at,
        client.instance_key(),
    )
    .map_err(SyncFailure::from_proof)?;
    store
        .change_state(|current| {
            current.extend_entries(refreshed.update.entries);
            current.settle_upload(&pending, receipt);
            Ok(())
        })
        .map_err(SyncFailure::local)?;
    Ok(transfer_result(
        header.revision,
        header.vault_epoch,
        entry_count,
    ))
}

pub const CHANGED_BEFORE_UPLOAD: &str = "Sync changed on this device. Try again in a moment.";

/// An earlier upload may have reached the service while its answer was lost or the app stopped.
/// This settles that before anything is compared, so the upload is not mistaken for a conflict.
pub async fn reconcile_pending_upload_in_state(
    store: &SyncStore,
    client: &SyncClient,
    local: SyncState,
) -> Result<SyncState, SyncFailure> {
    use crate::sync::state::{landed_state, pending_outcome, PendingOutcome};

    let Some(pending) = local.pending_upload.clone() else {
        return Ok(local);
    };
    let refreshed = refresh_history(client, &local).await?;
    let head_digest = refreshed.update.head.as_ref().map(Header::digest);
    let outcome = pending_outcome(
        &pending,
        local.head_revision(),
        refreshed.server.current_revision,
        head_digest.as_deref(),
    );
    if outcome == PendingOutcome::Landed {
        let served = client
            .headers(pending.header.revision.saturating_sub(1))
            .await?;
        let item = served
            .into_iter()
            .find(|item| item.header.revision == pending.header.revision)
            .ok_or("The service did not list the upload this device made.")
            .map_err(SyncFailure::local)?;
        let receipt = verify_accepted(
            &pending.header,
            &item.digest,
            item.header.revision,
            &item.receipt,
            &item.accepted_at,
            client.instance_key(),
        )
        .map_err(SyncFailure::from_proof)?;
        let next = landed_state(&local, &pending, refreshed.update.entries, receipt);
        store
            .save_state_over(&local, &next)
            .map_err(SyncFailure::local)?;
        return Ok(next);
    }
    let mut next = local.clone();
    next.pending_upload = None;
    next.entries = refreshed.update.entries;
    store
        .save_state_over(&local, &next)
        .map_err(SyncFailure::local)?;
    Ok(next)
}

pub async fn upload_vault_in_state(
    state: &VaultState,
    store: &SyncStore,
    client: &SyncClient,
) -> Result<SyncTransferResult, SyncFailure> {
    store.require_no_fork_alarm()?;
    let result = upload_checked(state, store, client).await;
    if let Err(failure) = &result {
        store.note_fork(failure);
    }
    result
}

async fn upload_checked(
    state: &VaultState,
    store: &SyncStore,
    client: &SyncClient,
) -> Result<SyncTransferResult, SyncFailure> {
    store
        .require_no_pending_key_change()
        .map_err(SyncFailure::local)?;
    crate::application::sync::require_unlocked(state, crate::sync::failure::LOCKED)
        .map_err(|_| SyncFailure::locked())?;
    store
        .require_pinned_list(state)
        .map_err(SyncFailure::from_device_keys)?;
    let local = store
        .load_state()
        .map_err(SyncFailure::local)?
        .ok_or("Set up Sesame Sync on this device first.")
        .map_err(SyncFailure::local)?;
    if state.new_kit_on_screen() {
        return Err(SyncFailure::local(NEW_KIT_ON_SCREEN));
    }
    let local = reconcile_pending_upload_in_state(store, client, local).await?;
    let refreshed = refresh_history(client, &local).await?;
    require_activated(&refreshed, &local)?;
    let previous = if refreshed.update.newest_is_under_an_older_key(&local) {
        if local.head.is_none()
            || !refreshed
                .update
                .only_devices_that_left_signed_after_the_head(&local)
        {
            return Err(SyncFailure::from_proof(
                crate::sync::canonical::ProofError::older_key(
                    "this device holds a newer key, so it waits for a version saved with it",
                ),
            ));
        }
        refreshed.update.head.clone()
    } else {
        match crate::sync::state::decide_upload(
            local.head_revision(),
            refreshed.server.current_revision,
        ) {
            crate::sync::state::UploadDecision::Offer { .. } => {}
            crate::sync::state::UploadDecision::Conflict { server_revision } => {
                persist(store, local, refreshed.update.entries).map_err(SyncFailure::local)?;
                return Err(SyncFailure::conflict(server_revision));
            }
        }
        local.head.clone()
    };
    upload_on_in_state(state, store, previous, &local, client, refreshed).await
}

pub fn decrypt_remote(
    key: &[u8; 32],
    header: &Header,
    ciphertext_b64: &str,
) -> Result<AuthenticatedPayload, SyncFailure> {
    let ciphertext = decode_bytes(ciphertext_b64).map_err(SyncFailure::local)?;
    header
        .verify_ciphertext(&ciphertext)
        .map_err(SyncFailure::from_proof)?;
    let blob = crate::vault::types::CipherBlob {
        nonce: header.nonce.clone(),
        ciphertext: ciphertext_b64.to_string(),
    };
    sesame_core::loader::VaultLoader::open_snapshot(header.version, key, &blob, &header.aad())
        .map_err(SyncFailure::from_snapshot)
}

pub fn apply_remote_payload(
    unlocked: &mut crate::vault::UnlockedVault,
    mut payload: VaultPayload,
) -> Result<(String, usize), String> {
    {
        let local = unlocked.open_payload()?;
        payload.keep_newer_use_from(&local);
    }
    let entries = payload.entries.len();
    let digest = digest_after_commit(&payload)?;
    crate::vault::storage::commit_payload_change(unlocked, payload)?;
    Ok((digest, entries))
}

struct Remote {
    refreshed: Refreshed,
    header: Header,
    accepted_at: String,
    ciphertext: String,
}

async fn fetch_remote(client: &SyncClient, local: &SyncState) -> Result<Remote, SyncFailure> {
    let refreshed = refresh(client, local).await?;
    let head = refreshed
        .update
        .head
        .clone()
        .ok_or("This vault has not been synced from another device yet.")
        .map_err(SyncFailure::local)?;
    let snapshot = client.snapshot().await?;
    if snapshot.header.digest() != head.digest() {
        return Err(SyncFailure::Fork(
            "The snapshot the service sent is not the one its history names.".into(),
        ));
    }
    Ok(Remote {
        refreshed,
        header: head,
        accepted_at: snapshot.accepted_at,
        ciphertext: snapshot.ciphertext,
    })
}

fn record_applied(
    store: &SyncStore,
    update: crate::sync::engine::VerifiedUpdate,
    header: &Header,
    payload_digest: &str,
) -> VaultResult<()> {
    store.change_state(|current| {
        current.extend_entries(update.entries);
        current.advance_head(header, payload_digest, update.receipt);
        Ok(())
    })?;
    Ok(())
}

fn save_copy_before_replacing(
    unlocked: &crate::vault::UnlockedVault,
    store: &SyncStore,
    effects: &dyn DesktopEffects,
    applied_revision: u64,
) -> Result<(), String> {
    let (current, _) = local_payload_bytes(unlocked)?;
    let directory = store.backup_dir();
    let written = crate::sync::conflict_backup::write_verified(
        &directory,
        unlocked,
        crate::sync::conflict_backup::Side::ThisDevice,
        signed_revision(applied_revision),
        &current,
        &backup_stamp(),
    )?;
    crate::application::sync_recovery::prune_and_report(effects, &directory, &[written]);
    Ok(())
}

pub async fn download_vault_in_state(
    state: &VaultState,
    store: &SyncStore,
    client: &SyncClient,
    effects: &dyn DesktopEffects,
) -> Result<SyncTransferResult, SyncFailure> {
    store.require_no_fork_alarm()?;
    let result = download_checked(state, store, client, effects, require_activated).await;
    if let Err(failure) = &result {
        store.note_fork(failure);
    }
    result
}

async fn download_checked(
    state: &VaultState,
    store: &SyncStore,
    client: &SyncClient,
    effects: &dyn DesktopEffects,
    may_read: fn(&Refreshed, &SyncState) -> Result<(), SyncFailure>,
) -> Result<SyncTransferResult, SyncFailure> {
    store
        .require_no_pending_key_change()
        .map_err(SyncFailure::local)?;
    crate::application::sync::require_unlocked(state, crate::sync::failure::LOCKED)
        .map_err(|_| SyncFailure::locked())?;
    store
        .require_pinned_list(state)
        .map_err(SyncFailure::from_device_keys)?;
    let local = store
        .load_state()
        .map_err(SyncFailure::local)?
        .ok_or("Set up Sesame Sync on this device first.")
        .map_err(SyncFailure::local)?;
    let remote = fetch_remote(client, &local).await?;
    may_read(&remote.refreshed, &local)?;
    let current_revision = local.head_revision();
    if remote.header.revision <= current_revision && local.head.is_some() {
        persist(store, local, remote.refreshed.update.entries).map_err(SyncFailure::local)?;
        return Ok(transfer_result(
            current_revision,
            remote.header.vault_epoch,
            0,
        ));
    }
    let (applied_digest, entry_count) = {
        let mut session = state
            .session
            .lock()
            .map_err(|_| "Sesame could not read the unlocked vault.".to_string())
            .map_err(SyncFailure::local)?;
        let unlocked = session.as_mut().ok_or_else(SyncFailure::locked)?;
        if vault_has_local_changes(&local, unlocked).map_err(SyncFailure::local)? {
            return Err(SyncFailure::local("This device has changes that are not synced yet. Upload them, or resolve the difference."));
        }
        let authenticated = unlocked
            .expose_vault_key(|key| Ok(decrypt_remote(key, &remote.header, &remote.ciphertext)))
            .map_err(SyncFailure::local)??;
        save_copy_before_replacing(unlocked, store, effects, current_revision)
            .map_err(SyncFailure::local)?;
        let applied = apply_remote_payload(unlocked, authenticated.payload().clone())
            .map_err(SyncFailure::local)?;
        state.advance_session_epoch();
        crate::application::breach_scan::stop_breach_scan(effects);
        applied
    };
    effects.cancel_pending_approvals();
    record_applied(
        store,
        remote.refreshed.update,
        &remote.header,
        &applied_digest,
    )
    .map_err(SyncFailure::local)?;
    Ok(transfer_result(
        remote.header.revision,
        remote.header.vault_epoch,
        entry_count,
    ))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncTakeKeyResult {
    pub recovery_kit: String,
    pub kit_generation: u64,
    pub kept_other_version: bool,
}

pub async fn take_new_key_in_state(
    state: &VaultState,
    store: &SyncStore,
    effects: &dyn DesktopEffects,
    client: &SyncClient,
    master_password: String,
) -> Result<SyncTakeKeyResult, String> {
    let generation = state
        .begin_new_kit()
        .ok_or_else(|| TAKE_UNDER_WAY.to_string())?;
    let taken = take_new_key_checked(state, store, effects, client, master_password).await;
    match taken {
        Ok(mut taken) => {
            state.show_new_kit(generation);
            taken.kit_generation = generation;
            Ok(taken)
        }
        Err(error) => {
            state.withdraw_new_kit(generation);
            Err(error)
        }
    }
}

async fn take_new_key_checked(
    state: &VaultState,
    store: &SyncStore,
    effects: &dyn DesktopEffects,
    client: &SyncClient,
    master_password: String,
) -> Result<SyncTakeKeyResult, String> {
    store.require_no_fork_alarm()?;
    let identity = store.this_identity(state)?;
    let local = store
        .load_state()?
        .ok_or("Set up Sesame Sync on this device first.")?;
    let refreshed = refresh_history(client, &local)
        .await
        .inspect_err(|failure| store.note_fork(failure))?;
    if refreshed.server.device_state != "approved" {
        return Err("This device is not approved to sync.".into());
    }
    let list = &refreshed.update.list;
    let epoch = list.epoch();
    let maker_left = list.key_maker_left();
    match reconcile_key_change(state, store, list, local.activated_epoch)? {
        KeyChange::Adopt(mut journal) => {
            if journal.purpose == Purpose::Adoption
                && refreshed.server.activated_epoch < journal.epoch_after
            {
                let digest = journal.package_digest.as_deref().ok_or_else(|| {
                    "Sesame could not read the saved vault key change.".to_string()
                })?;
                client.activate(&identity, digest).await.map_err(present)?;
            }
            let kept = KeptVersion::find(state, store, &local)?;
            let mut taken = adopt_journal_key_in_state(
                state,
                store,
                effects,
                local,
                refreshed,
                &mut journal,
                &master_password,
            )
            .await?;
            if let Some(kept) = kept {
                taken.kept_other_version = kept.save_under_current_key(state, store, effects);
            }
            return Ok(taken);
        }
        KeyChange::NotDone if !maker_left => return Err(KEY_CHANGE_NOT_DONE.into()),
        KeyChange::NotDone | KeyChange::Proceed => {}
    }
    if maker_left {
        require_master_password_in_state(
            state,
            &master_password,
            "Unlock Sesame before taking the new key.",
        )?;
        let local = if local.is_at_epoch_of(list) {
            keep_newest_before_new_key(state, store, effects, client, local).await?
        } else {
            local
        };
        let kept = KeptVersion::find(state, store, &local)?;
        if refreshed.server.activated_epoch < epoch {
            let package = client.key_package().await.map_err(present)?;
            client
                .activate(&identity, &package.digest())
                .await
                .map_err(present)?;
        }
        let mut taken =
            replace_departed_key(state, store, effects, client, &master_password).await?;
        if let Some(kept) = kept {
            taken.kept_other_version = kept.save_under_current_key(state, store, effects);
        }
        return Ok(taken);
    }
    if local.activated_epoch >= epoch {
        return Err("This device already has the current vault key.".into());
    }
    let package = client.key_package().await.map_err(present)?;
    let sender = list
        .member(&package.sender_device_id)
        .ok_or("The key package came from a device that is not in the device list.")?;
    package.verify(&sender.signing_key).map_err(present_proof)?;
    if package.recipient_device_id != identity.device_id
        || package.vault_id != local.vault_id
        || package.vault_epoch != epoch
    {
        return Err("The key package is not the one this device was promised.".into());
    }
    crate::sync::engine::verify_package_for_removal(&refreshed.update.entries, &package)
        .map_err(present_proof)?;
    let sealed = decode_bytes(&package.ciphertext)?;
    let mut opened = identity.open_key_package(&sealed, &local.vault_id, epoch)?;
    let key = KeyBytes::from_slice(&opened);
    opened.zeroize();
    let key = key.ok_or_else(|| "The synced vault key is invalid.".to_string())?;
    const LOCKED: &str = "Unlock Sesame before taking the new key.";
    let proof = master_password_proof(state, &master_password, LOCKED)?;
    {
        let session = state
            .session
            .lock()
            .map_err(|_| "Sesame could not read the unlocked vault.".to_string())?;
        confirm_master_password(session.as_ref().ok_or(LOCKED)?, &proof)?;
    }
    let (recovery_kit, recovery) = prepare_recovery(&key)?;
    let wraps = AdoptionWraps::seal(&key, &master_password, Some(recovery.clone()))?;
    let other_version = KeptVersion::find(state, store, &local)?;
    state.pause_for_test("adoptionSealed");
    let (recovery_kit, kept) = {
        let mut session = state
            .session
            .lock()
            .map_err(|_| "Sesame could not read the unlocked vault.".to_string())?;
        let unlocked = session.as_mut().ok_or(LOCKED)?;
        confirm_master_password(unlocked, &proof)?;
        let kept = KeptThroughAdoption::capture(&local, list, unlocked, [None, None])?;
        let payload = unlocked.open_payload()?.clone();
        let mut journal = Journal::for_adoption(
            &package,
            list,
            &key,
            recovery.clone(),
            recovery_kit.clone(),
            kept.adopted_payload_digest(),
            unix_now(),
        )?;
        store.change_state(|current| current.remember_names(kept.names()))?;
        store.save_journal_for(unlocked, &journal)?;
        adopt_prepared(unlocked, wraps, payload, &store.identity_path())?;
        state.advance_session_epoch();
        crate::application::release_record::open_release_record(state, unlocked);
        if journal.prospective_payload_digest.is_some() {
            journal.adopted_payload_digest = journal.prospective_payload_digest.take();
            store.save_journal_for(unlocked, &journal)?;
        }
        (recovery_kit, kept)
    };
    let kept_other_version =
        other_version.is_some_and(|other| other.save_under_current_key(state, store, effects));
    state.cache_pin_unlock(false);
    state.cache_hello_unlock(false);
    crate::application::unlock::discard_pin_throttle_state(state, effects);
    effects.cancel_pending_approvals();
    client
        .activate(&identity, &package.digest())
        .await
        .map_err(present)?;
    record_adoption(store, refreshed.update.entries, epoch, kept)?;
    rekey_journal::forget(&store.journal_path())?;
    Ok(SyncTakeKeyResult {
        recovery_kit,
        kit_generation: 0,
        kept_other_version,
    })
}

pub const CHANGED_BY_ANOTHER_DEVICE: &str = "Another device changed Sync first. Try again.";

struct KeptVersion {
    revision: i64,
    payload: AuthenticatedPayload,
    path: PathBuf,
}

impl KeptVersion {
    fn find(
        state: &VaultState,
        store: &SyncStore,
        local: &SyncState,
    ) -> Result<Option<Self>, String> {
        let session = state
            .session
            .lock()
            .map_err(|_| "Sesame could not read the unlocked vault.".to_string())?;
        let unlocked = session.as_ref().ok_or(UNLOCK_FOR_SYNC)?;
        if !vault_has_local_changes(local, unlocked)? {
            return Ok(None);
        }
        let revision = signed_revision(local.head_revision());
        let found = unlocked.expose_vault_key(|key| {
            Ok(crate::sync::conflict_backup::newest_from_other_device(
                &store.backup_dir(),
                key,
                revision,
            ))
        })?;
        Ok(found.map(|(path, payload)| Self {
            revision,
            payload,
            path,
        }))
    }

    fn save_under_current_key(
        self,
        state: &VaultState,
        store: &SyncStore,
        effects: &dyn DesktopEffects,
    ) -> bool {
        let directory = store.backup_dir();
        let rewritten = state.session.lock().ok().and_then(|session| {
            crate::sync::conflict_backup::write_verified(
                &directory,
                session.as_ref()?,
                crate::sync::conflict_backup::Side::OtherDevice,
                self.revision,
                self.payload.bytes(),
                &backup_stamp(),
            )
            .ok()
        });
        if rewritten.is_none() || std::fs::remove_file(&self.path).is_err() {
            effects.report_backup_io_error();
        }
        rewritten.is_some()
    }
}

async fn keep_newest_before_new_key(
    state: &VaultState,
    store: &SyncStore,
    effects: &dyn DesktopEffects,
    client: &SyncClient,
    local: SyncState,
) -> Result<SyncState, String> {
    let local = reconcile_pending_upload_in_state(store, client, local).await?;
    let refreshed = refresh_history(client, &local)
        .await
        .inspect_err(|failure| store.note_fork(failure))?;
    let is_newer = refreshed.update.head.as_ref().is_some_and(|newest| {
        newest.vault_epoch == local.activated_epoch && newest.revision > local.head_revision()
    });
    if !is_newer {
        return Ok(local);
    }
    let edited_here = {
        let session = state
            .session
            .lock()
            .map_err(|_| "Sesame could not read the unlocked vault.".to_string())?;
        vault_has_local_changes(&local, session.as_ref().ok_or(UNLOCK_FOR_SYNC)?)?
    };
    if edited_here {
        let remote = fetch_remote(client, &local).await?;
        keep_other_version(state, store, effects, remote)?;
    } else {
        download_checked(state, store, client, effects, require_current_epoch).await?;
    }
    store
        .load_state()?
        .ok_or_else(|| "Set up Sesame Sync on this device first.".to_string())
}

fn keep_other_version(
    state: &VaultState,
    store: &SyncStore,
    effects: &dyn DesktopEffects,
    remote: Remote,
) -> Result<(), String> {
    let directory = store.backup_dir();
    let session = state
        .session
        .lock()
        .map_err(|_| "Sesame could not read the unlocked vault.".to_string())?;
    let unlocked = session.as_ref().ok_or(UNLOCK_FOR_SYNC)?;
    let other = unlocked
        .expose_vault_key(|key| Ok(decrypt_remote(key, &remote.header, &remote.ciphertext)))??;
    let written = crate::sync::conflict_backup::write_verified(
        &directory,
        unlocked,
        crate::sync::conflict_backup::Side::OtherDevice,
        signed_revision(remote.header.revision),
        other.bytes(),
        &backup_stamp(),
    )?;
    crate::application::sync_recovery::prune_and_report(effects, &directory, &[written]);
    record_applied(
        store,
        remote.refreshed.update,
        &remote.header,
        &change_digest(other.payload())?,
    )
}

async fn replace_departed_key(
    state: &VaultState,
    store: &SyncStore,
    effects: &dyn DesktopEffects,
    client: &SyncClient,
    master_password: &str,
) -> Result<SyncTakeKeyResult, String> {
    let key = KeyBytes::random()?;
    let (recovery_kit, recovery) = prepare_recovery(&key)?;
    let prepared = PreparedKeyChange::default();
    prepared.stage_with_kit(&key, recovery, &recovery_kit, std::time::Instant::now());
    drop(key);
    change_key_in_state(
        state,
        store,
        effects,
        client,
        RekeyRequest {
            prepared: &prepared,
            subject: None,
            master_password,
            adopt_locally: true,
            shown_kit: None,
        },
        DepartedKey::Replace,
    )
    .await
    .map_err(|message| {
        if message == present(SyncError::Conflict) {
            CHANGED_BY_ANOTHER_DEVICE.to_string()
        } else {
            message
        }
    })?;
    Ok(SyncTakeKeyResult {
        recovery_kit,
        kit_generation: 0,
        kept_other_version: false,
    })
}

fn record_adoption(
    store: &SyncStore,
    entries: Vec<crate::sync::devicelist::DeviceListEntry>,
    epoch: u64,
    kept: KeptThroughAdoption,
) -> VaultResult<SyncState> {
    store.change_state(|current| {
        current.extend_entries(entries);
        current.activated_epoch = current.activated_epoch.max(epoch);
        kept.apply(current);
        Ok(())
    })
}

pub const KEY_CHANGE_NOT_DONE: &str = "The vault key change did not go through, so nothing changed. Remove the device again if you still want to.";

pub enum KeyChange {
    Adopt(Box<Journal>),
    NotDone,
    Proceed,
}

fn save_journal_in_state(
    state: &VaultState,
    store: &SyncStore,
    journal: &Journal,
) -> Result<(), String> {
    let session = state
        .session
        .lock()
        .map_err(|_| "Sesame could not read the unlocked vault.".to_string())?;
    store.save_journal_for(
        session
            .as_ref()
            .ok_or(crate::application::sync::UNLOCK_FOR_SYNC)?,
        journal,
    )
}

pub fn reconcile_key_change(
    state: &VaultState,
    store: &SyncStore,
    list: &DeviceList,
    activated_epoch: u64,
) -> Result<KeyChange, String> {
    let path = store.journal_path();
    let path = path.as_path();
    if !rekey_journal::is_pending(path) {
        return Ok(KeyChange::Proceed);
    }
    let journal = {
        let session = state
            .session
            .lock()
            .map_err(|_| "Sesame could not read the unlocked vault.".to_string())?;
        let unlocked = session
            .as_ref()
            .ok_or(crate::application::sync::UNLOCK_FOR_SYNC)?;
        store.load_journal_for(unlocked)
    }
    .map_err(|error| format!("{error} Turn Sesame Sync off on this device and pair it again."))?;
    if journal.purpose == Purpose::Join {
        let joined = store
            .load_join_state()?
            .is_some_and(|local| local.require_join_complete().is_ok());
        if !joined {
            return Err("Finish joining the synced vault on this device first.".into());
        }
        rekey_journal::forget(path)?;
        return Ok(KeyChange::Proceed);
    }
    if journal.outcome(list) == Outcome::Adopt {
        return Ok(KeyChange::Adopt(Box::new(journal)));
    }
    rekey_journal::forget(path)?;
    if journal.purpose == Purpose::Adoption {
        return Ok(KeyChange::Proceed);
    }
    if activated_epoch >= list.epoch() {
        return Ok(KeyChange::NotDone);
    }
    Ok(KeyChange::Proceed)
}

pub async fn adopt_journal_key_in_state(
    state: &VaultState,
    store: &SyncStore,
    effects: &dyn DesktopEffects,
    local: SyncState,
    refreshed: Refreshed,
    journal: &mut Journal,
    master_password: &str,
) -> Result<SyncTakeKeyResult, String> {
    const LOCKED: &str = "Unlock Sesame before finishing the vault key change.";
    let key = journal.key();
    let proof = master_password_proof(state, master_password, LOCKED)?;
    {
        let session = state
            .session
            .lock()
            .map_err(|_| "Sesame could not read the unlocked vault.".to_string())?;
        confirm_master_password(session.as_ref().ok_or(LOCKED)?, &proof)?;
    }
    let wraps = AdoptionWraps::seal(key, master_password, journal.recovery.clone())?;
    state.pause_for_test("adoptionSealed");
    let adopted = {
        let mut session = state
            .session
            .lock()
            .map_err(|_| "Sesame could not read the unlocked vault.".to_string())?;
        let unlocked = session.as_mut().ok_or(LOCKED)?;
        confirm_master_password(unlocked, &proof).and_then(|()| {
            let kept = KeptThroughAdoption::capture(
                &local,
                &refreshed.update.list,
                unlocked,
                journal.adoption_digests(),
            )?;
            store.change_state(|current| current.remember_names(kept.names()))?;
            let payload = unlocked.open_payload()?.clone();
            if kept.cleaned() {
                journal.prospective_payload_digest =
                    kept.adopted_payload_digest().map(str::to_string);
                store.save_journal_for(unlocked, journal)?;
            }
            let kit = adopt_prepared(unlocked, wraps, payload, &store.identity_path())?;
            state.advance_session_epoch();
            crate::application::release_record::open_release_record(state, unlocked);
            Ok((kit, kept))
        })
    };
    let (kit, kept) = adopted?;
    if kept.cleaned() {
        journal.adopted_payload_digest = kept.adopted_payload_digest().map(str::to_string);
        journal.prospective_payload_digest = None;
        save_journal_in_state(state, store, journal)?;
    }
    let recovery_kit = journal
        .recovery_kit()
        .unwrap_or_else(|| kit.unwrap_or_default());
    state.cache_pin_unlock(false);
    state.cache_hello_unlock(false);
    crate::application::unlock::discard_pin_throttle_state(state, effects);
    effects.cancel_pending_approvals();
    record_adoption(store, refreshed.update.entries, journal.epoch_after, kept)?;
    rekey_journal::forget(&store.journal_path())?;
    Ok(SyncTakeKeyResult {
        recovery_kit,
        kit_generation: 0,
        kept_other_version: false,
    })
}

pub fn survivor_packages(
    identity: &crate::sync::identity::DeviceIdentity,
    list: &DeviceList,
    vault_id: &str,
    new_key: &[u8; 32],
    excluded: &[&str],
    epoch: u64,
    entry_digest: &str,
) -> Result<Vec<KeyPackageV3>, String> {
    let mut packages = Vec::new();
    for member in list.current() {
        if excluded.contains(&member.device_id.as_str()) {
            continue;
        }
        let recipient = decode_bytes(&member.package_key)?;
        let sealed = crate::sync::keys::seal_for_recipient(new_key, &recipient, vault_id, epoch)?;
        packages.push(identity.sign_key_package(KeyPackageV3 {
            vault_id: vault_id.to_string(),
            sender_device_id: identity.device_id.clone(),
            recipient_device_id: member.device_id.clone(),
            vault_epoch: epoch,
            entry_digest: entry_digest.to_string(),
            ciphertext: URL_SAFE_NO_PAD.encode(sealed),
            signature: String::new(),
        }));
    }
    Ok(packages)
}

pub fn every_member_has_the_newer_key(list: &DeviceList) -> bool {
    list.current()
        .iter()
        .all(|member| crate::application::sync::is_newer_key(&member.package_key))
}

pub fn refused_before_commit(error: &SyncError) -> bool {
    !matches!(
        error,
        SyncError::SyncOff { .. }
            | SyncError::ServerProof(_)
            | SyncError::Failed(_)
            | SyncError::Busy { .. }
            | SyncError::RateLimited { .. }
            | SyncError::TooLarge
            | SyncError::LinkEnded
            | SyncError::Unreachable
            | SyncError::NoAnswer
            | SyncError::CertificateUntrusted
            | SyncError::ServerError
            | SyncError::Unrecognized
            | SyncError::SignatureRefused
            | SyncError::Replayed
            | SyncError::ServerFull { .. }
            | SyncError::AccountSuspended { .. }
    )
}

pub struct RekeyRequest<'a> {
    pub prepared: &'a PreparedKeyChange,
    pub subject: Option<&'a str>,
    pub master_password: &'a str,
    pub adopt_locally: bool,
    pub shown_kit: Option<&'a str>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DepartedKey {
    Refuse,
    Replace,
}

pub async fn rekey_without_in_state(
    state: &VaultState,
    store: &SyncStore,
    effects: &dyn DesktopEffects,
    client: &SyncClient,
    request: RekeyRequest<'_>,
) -> Result<(), String> {
    change_key_in_state(state, store, effects, client, request, DepartedKey::Refuse).await
}

async fn change_key_in_state(
    state: &VaultState,
    store: &SyncStore,
    effects: &dyn DesktopEffects,
    client: &SyncClient,
    request: RekeyRequest<'_>,
    departed_key: DepartedKey,
) -> Result<(), String> {
    let RekeyRequest {
        prepared,
        subject,
        master_password,
        adopt_locally,
        shown_kit,
    } = request;
    if adopt_locally {
        store.require_no_fork_alarm()?;
    }
    let identity = store.this_identity(state)?;
    store.require_no_pending_key_change()?;
    let local = store
        .load_state()?
        .ok_or("Set up Sesame Sync on this device first.")?;
    let refreshed = refresh_history(client, &local)
        .await
        .inspect_err(|failure| store.note_fork(failure))?;
    require_current_epoch(&refreshed, &local)?;
    let list = &refreshed.update.list;
    if adopt_locally && list.key_maker_left() && departed_key == DepartedKey::Refuse {
        return Err(SyncFailure::not_activated().into());
    }
    if let Some(subject) = subject {
        if list
            .member(subject)
            .is_none_or(|member| member.removed_index != 0)
        {
            return Err("That device is not part of this vault.".into());
        }
    } else if !list.key_maker_left() && !every_member_has_the_newer_key(list) {
        return Err(
            "Every device must have the newer key before the vault key can be changed.".into(),
        );
    }
    const LOCKED: &str = "Unlock Sesame before removing a device.";
    let proof = master_password_proof(state, master_password, LOCKED)?;
    {
        let session = state
            .session
            .lock()
            .map_err(|_| "Sesame could not read the unlocked vault.".to_string())?;
        let unlocked = session.as_ref().ok_or(LOCKED)?;
        confirm_master_password(unlocked, &proof)?;
        if vault_id_of(unlocked)? != local.vault_id {
            return Err("The unlocked vault is not the Sync vault.".into());
        }
    }
    let entry = match subject {
        Some(subject) => remove_entry(&identity, list, subject),
        None => rotate_entry(&identity, list),
    }
    .map_err(present_proof)?;
    let mut new_key = KeyBytes::zeroed();
    let mut staged_kit = None;
    let recovery = if adopt_locally {
        let taken = prepared.take_all_shown(shown_kit, std::time::Instant::now())?;
        new_key = taken.key;
        staged_kit = taken.kit;
        Some(taken.recovery)
    } else {
        crate::vault::util::fill_secret(&mut *new_key)?;
        None
    };
    let excluded: Vec<&str> = subject
        .into_iter()
        .chain(std::iter::once(identity.device_id.as_str()))
        .collect();
    let packages = survivor_packages(
        &identity,
        list,
        &local.vault_id,
        &new_key,
        &excluded,
        entry.epoch_after,
        &entry.digest(),
    )?;
    let journal_path = store.journal_path();
    let mut journal = None;
    if adopt_locally {
        let saved = recovery
            .clone()
            .ok_or_else(|| "Sesame could not prepare the new recovery kit.".to_string())
            .and_then(|recovery| {
                let journal =
                    Journal::new(&entry, list.head_digest(), &new_key, recovery, unix_now())
                        .with_unseen_kit(match shown_kit {
                            None => staged_kit.as_ref().map(|kit| kit.as_str()),
                            Some(_) => None,
                        });
                save_journal_in_state(state, store, &journal)?;
                Ok(journal)
            });
        journal = Some(saved?);
    }
    let posted = match subject {
        Some(_) => client.remove(&identity, &entry, &packages).await,
        None => client.rotate(&identity, &entry, &packages).await,
    };
    if let Err(error) = posted {
        if adopt_locally && refused_before_commit(&error) {
            let _ = rekey_journal::forget(&journal_path);
            if let Some(recovery) = recovery {
                prepared.put_back(
                    crate::sync::key_change::TakenKeyChange {
                        key: new_key,
                        recovery,
                        kit: staged_kit,
                    },
                    std::time::Instant::now(),
                );
            }
        }
        return Err(present(error));
    }

    let mut clean = false;
    let mut kept_through = None;
    if adopt_locally {
        let wraps = AdoptionWraps::seal(&new_key, master_password, recovery)?;
        state.pause_for_test("adoptionSealed");
        {
            let mut session = state
                .session
                .lock()
                .map_err(|_| "Sesame could not read the unlocked vault.".to_string())?;
            let unlocked = session.as_mut().ok_or(LOCKED)?;
            confirm_master_password(unlocked, &proof)?;
            let kept = KeptThroughAdoption::capture(&local, list, unlocked, [None, None])?;
            clean = kept.cleaned();
            let payload = unlocked.open_payload()?.clone();
            if clean {
                if let Some(journal) = journal.as_mut() {
                    journal.prospective_payload_digest =
                        kept.adopted_payload_digest().map(str::to_string);
                    store.save_journal_for(unlocked, journal)?;
                }
            }
            adopt_prepared(unlocked, wraps, payload, &store.identity_path())?;
            state.advance_session_epoch();
            crate::application::release_record::open_release_record(state, unlocked);
            kept_through = Some(kept);
            if clean {
                if let Some(journal) = journal.as_mut() {
                    journal.adopted_payload_digest = journal.prospective_payload_digest.take();
                    store.save_journal_for(unlocked, journal)?;
                }
            }
        }
        state.cache_pin_unlock(false);
        state.cache_hello_unlock(false);
        crate::application::unlock::discard_pin_throttle_state(state, effects);
        effects.cancel_pending_approvals();
    }
    drop(new_key);
    if let Some(kept) = kept_through {
        let mut entries = refreshed.update.entries.clone();
        entries.push(entry.clone());
        let next = record_adoption(store, entries, entry.epoch_after, kept)?;
        let _ = rekey_journal::forget(&journal_path);
        if clean
            && refreshed.update.head.as_ref().map(Header::digest)
                == local.head.as_ref().map(Header::digest)
        {
            let mut after_entries = refreshed.update.entries.clone();
            after_entries.push(entry.clone());
            let mut after_list = refreshed.update.list.clone();
            after_list.extend(&entry).map_err(present_proof)?;
            let after = Refreshed {
                server: crate::sync::client::StateView {
                    vault_epoch: entry.epoch_after,
                    activated_epoch: entry.epoch_after,
                    ..refreshed.server.clone()
                },
                update: crate::sync::engine::VerifiedUpdate {
                    entries: after_entries,
                    list: after_list,
                    head: refreshed.update.head.clone(),
                    receipt: refreshed.update.receipt.clone(),
                    signers_after_head: refreshed.update.signers_after_head.clone(),
                },
                confirmed_at: refreshed.confirmed_at,
                peer_checks_skipped: refreshed.peer_checks_skipped,
                invalid_checkpoints: refreshed.invalid_checkpoints,
            };
            let _ = upload_on_in_state(state, store, next.head.clone(), &next, client, after).await;
        }
    }
    Ok(())
}

pub fn must_publish_after_key_change(
    local: &SyncState,
    server: &crate::sync::client::StateView,
) -> bool {
    if server.current_revision != local.head_revision() {
        return false;
    }
    match local.head.as_ref() {
        None => server.current_revision == 0,
        Some(head) => head.vault_epoch < local.activated_epoch,
    }
}

pub async fn leave_vault_in_state(
    state: &VaultState,
    store: &SyncStore,
    effects: &dyn DesktopEffects,
    client: &SyncClient,
    own_device_id: &str,
    master_password: &str,
) -> Result<(), String> {
    rekey_without_in_state(
        state,
        store,
        effects,
        client,
        RekeyRequest {
            prepared: &PreparedKeyChange::default(),
            subject: Some(own_device_id),
            master_password,
            adopt_locally: false,
            shown_kit: None,
        },
    )
    .await
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncConflictSideView {
    pub device_label: String,
    pub revision: i64,
    pub changed_at: String,
    pub entry_count: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncConflictView {
    pub this_device: SyncConflictSideView,
    pub other_device: SyncConflictSideView,
}

fn sender_label(
    unlocked: &crate::vault::UnlockedVault,
    local: &SyncState,
    list: &DeviceList,
    device_id: &str,
) -> String {
    list.member(device_id)
        .and_then(|member| {
            unlocked
                .expose_vault_key(|key| {
                    Ok(open_label(
                        key,
                        &local.vault_id,
                        &member.device_id,
                        &member.sealed_label,
                    ))
                })
                .ok()
                .flatten()
        })
        .unwrap_or_else(|| "Another device".to_string())
}

pub async fn sync_conflict_details_in_state(
    state: &VaultState,
    store: &SyncStore,
    client: &SyncClient,
) -> Result<SyncConflictView, String> {
    store.require_no_fork_alarm()?;
    let local = store
        .load_state()?
        .ok_or("Set up Sesame Sync on this device first.")?;
    let remote = fetch_remote(client, &local)
        .await
        .inspect_err(|failure| store.note_fork(failure))?;
    require_activated(&remote.refreshed, &local)?;
    let session = state
        .session
        .lock()
        .map_err(|_| "Sesame could not read the unlocked vault.".to_string())?;
    let unlocked = session.as_ref().ok_or("Unlock Sesame before syncing.")?;
    let local_payload = unlocked.open_payload()?;
    let authenticated = unlocked
        .expose_vault_key(|key| Ok(decrypt_remote(key, &remote.header, &remote.ciphertext)))??;
    let label = sender_label(
        unlocked,
        &local,
        &remote.refreshed.update.list,
        &remote.header.device_id,
    );
    Ok(SyncConflictView {
        this_device: SyncConflictSideView {
            device_label: "This device".to_string(),
            revision: signed_revision(local.head_revision()),
            changed_at: String::new(),
            entry_count: local_payload.entries.len(),
        },
        other_device: SyncConflictSideView {
            device_label: label,
            revision: signed_revision(remote.header.revision),
            changed_at: remote.accepted_at.clone(),
            entry_count: authenticated.payload().entries.len(),
        },
    })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncResolutionResult {
    pub revision: i64,
    pub vault_epoch: i64,
    pub entry_count: usize,
    pub recovery_copies: Vec<String>,
    pub removed_old_copies: usize,
}

pub fn conflict_choice(keep: &str) -> Result<bool, String> {
    match keep {
        "this" => Ok(true),
        "other" => Ok(false),
        _ => Err("Choose which vault to keep.".into()),
    }
}

pub const NO_CONFLICT: &str =
    "sync_no_conflict:There is no difference to resolve. Sesame Sync will carry on by itself.";
pub const RELOCKED_DURING_RESOLVE: &str =
    "The vault locked before Sesame finished resolving the difference. Try again.";

pub fn resolution_settles_the_halt(result: &Result<SyncResolutionResult, String>) -> bool {
    match result {
        Ok(_) => true,
        Err(message) => message == NO_CONFLICT,
    }
}

pub async fn resolve_conflict_in_state(
    state: &VaultState,
    presence: &crate::release::ReleasePresence,
    store: &SyncStore,
    effects: &dyn DesktopEffects,
    client: &SyncClient,
    keep: String,
) -> Result<SyncResolutionResult, String> {
    resolve_displayed_conflict(state, presence, store, effects, client, keep, None).await
}

pub async fn resolve_displayed_conflict(
    state: &VaultState,
    presence: &crate::release::ReleasePresence,
    store: &SyncStore,
    effects: &dyn DesktopEffects,
    client: &SyncClient,
    keep: String,
    displayed: Option<(u64, i64)>,
) -> Result<SyncResolutionResult, String> {
    store.require_no_fork_alarm()?;
    let result = resolve_checked(state, presence, store, effects, client, keep, displayed).await;
    if let Err(message) = &result {
        if let Some(fork) = message.strip_prefix(FORK_PREFIX) {
            store.note_fork(&SyncFailure::Fork(fork.to_string()));
        }
    }
    result
}

async fn resolve_checked(
    state: &VaultState,
    presence: &crate::release::ReleasePresence,
    store: &SyncStore,
    effects: &dyn DesktopEffects,
    client: &SyncClient,
    keep: String,
    displayed: Option<(u64, i64)>,
) -> Result<SyncResolutionResult, String> {
    let keep_this = conflict_choice(&keep)?;
    if keep_this && state.new_kit_on_screen() {
        return Err(NEW_KIT_ON_SCREEN.into());
    }
    store.require_no_pending_key_change()?;
    crate::application::sync::require_unlocked(state, "Unlock Sesame before syncing.")?;
    store.require_pinned_list(state)?;
    let local = store
        .load_state()?
        .ok_or("Set up Sesame Sync on this device first.")?;
    let remote = fetch_remote(client, &local).await?;
    require_activated(&remote.refreshed, &local)?;
    state.pause_for_test("resolveFetched");
    let data_dir = store.backup_dir();

    let (
        opened_in,
        local_plaintext,
        remote_authenticated,
        local_entries,
        remote_entries,
        recovery_copies,
        removed_old_copies,
    ) = {
        let session = state
            .session
            .lock()
            .map_err(|_| "Sesame could not read the unlocked vault.".to_string())?;
        let unlocked = session.as_ref().ok_or("Unlock Sesame before syncing.")?;
        if displayed.is_some_and(|(epoch, revision)| {
            epoch != state.session_epoch() || revision != signed_revision(remote.header.revision)
        }) {
            return Err("The vault changed. Compare the copies again.".into());
        }
        if remote.header.revision == local.head_revision()
            || !crate::application::sync::vault_has_local_changes(&local, unlocked)?
        {
            return Err(NO_CONFLICT.into());
        }
        presence.require(state.session_epoch())?;
        let (local_bytes, local_count) = local_payload_bytes(unlocked)?;
        let decrypted = unlocked.expose_vault_key(|key| {
            Ok(decrypt_remote(key, &remote.header, &remote.ciphertext))
        })??;
        let remote_count = decrypted.payload().entries.len();
        let directory = data_dir;
        let stamp = backup_stamp();
        let mut written = Vec::with_capacity(2);
        for (side, revision, payload) in [
            (
                crate::sync::conflict_backup::Side::ThisDevice,
                signed_revision(local.head_revision()),
                local_bytes.as_slice(),
            ),
            (
                crate::sync::conflict_backup::Side::OtherDevice,
                signed_revision(remote.header.revision),
                decrypted.bytes(),
            ),
        ] {
            written.push(crate::sync::conflict_backup::write_verified(
                &directory, unlocked, side, revision, payload, &stamp,
            )?);
        }
        let removed_old_copies =
            crate::application::sync_recovery::prune_and_report(effects, &directory, &written);
        state.advance_session_epoch();
        crate::application::breach_scan::stop_breach_scan(effects);
        let names: Vec<String> = written
            .into_iter()
            .map(|path| {
                path.file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default()
            })
            .collect();
        (
            unlocked.opened_in_lock_generation(),
            local_bytes,
            decrypted,
            local_count,
            remote_count,
            names,
            removed_old_copies,
        )
    };
    let captured = payload_digest(&local_plaintext);
    state.pause_for_test("resolveBackedUp");

    if keep_this {
        let upload_base = {
            let mut base = local.clone();
            base.head = Some(remote.header.clone());
            base
        };
        {
            let session = state
                .session
                .lock()
                .map_err(|_| "Sesame could not read the unlocked vault.".to_string())?;
            let unlocked = session.as_ref().ok_or("Unlock Sesame before syncing.")?;
            if unlocked.opened_in_lock_generation() != opened_in {
                return Err(RELOCKED_DURING_RESOLVE.into());
            }
            confirm_unchanged(unlocked, &captured)?;
        }
        let result = upload_on_in_state(
            state,
            store,
            Some(remote.header.clone()),
            &upload_base,
            client,
            remote.refreshed,
        )
        .await?;
        return Ok(SyncResolutionResult {
            revision: result.revision,
            vault_epoch: result.vault_epoch,
            entry_count: local_entries,
            recovery_copies,
            removed_old_copies,
        });
    }

    let applied_digest = {
        let mut session = state
            .session
            .lock()
            .map_err(|_| "Sesame could not read the unlocked vault.".to_string())?;
        let unlocked = session.as_mut().ok_or("Unlock Sesame before syncing.")?;
        if unlocked.opened_in_lock_generation() != opened_in {
            return Err(RELOCKED_DURING_RESOLVE.into());
        }
        confirm_unchanged(unlocked, &captured)?;
        let (digest, _) = apply_remote_payload(unlocked, remote_authenticated.payload().clone())?;
        state.advance_session_epoch();
        crate::application::breach_scan::stop_breach_scan(effects);
        digest
    };
    effects.cancel_pending_approvals();
    record_applied(
        store,
        remote.refreshed.update,
        &remote.header,
        &applied_digest,
    )?;
    Ok(SyncResolutionResult {
        revision: signed_revision(remote.header.revision),
        vault_epoch: signed_revision(remote.header.vault_epoch),
        entry_count: remote_entries,
        recovery_copies,
        removed_old_copies,
    })
}

pub fn confirm_unchanged(
    vault: &crate::vault::UnlockedVault,
    captured: &str,
) -> Result<(), String> {
    let (now, _) = local_payload_bytes(vault)?;
    if payload_digest(&now) != captured {
        return Err("This vault changed while you were deciding. Open Sesame Sync and resolve the difference again.".into());
    }
    Ok(())
}

pub fn classify_transfer_failure(failure: &SyncFailure) -> crate::sync::coordinator::Outcome {
    failure.outcome()
}

pub fn hold_stored_fork(store: &SyncStore, coordinator: &crate::sync::coordinator::Coordinator) {
    coordinator.hold_fork_when(|| store.fork_alarm().is_some());
}

pub fn finish_run_in_state(
    state: &VaultState,
    store: Option<&SyncStore>,
    coordinator: &crate::sync::coordinator::Coordinator,
    result: Result<crate::sync::coordinator::Outcome, SyncFailure>,
) -> bool {
    if let (Err(failure), Some(store)) = (&result, store) {
        store.note_fork(failure);
    }
    match (result, store) {
        (Ok(outcome), _) => coordinator.finish(outcome),
        (Err(failure), None) => coordinator.finish(classify_transfer_failure(&failure)),
        (Err(failure), Some(store)) => release_claim_after_failure(state, store, || {
            coordinator.finish(classify_transfer_failure(&failure))
        }),
    }
}

pub async fn record_checkpoint_if_due_in_state(
    state: &VaultState,
    store: &SyncStore,
    client: &SyncClient,
    local: &SyncState,
    refreshed: &Refreshed,
) {
    if refreshed.server.device_state != "approved"
        || refreshed.server.activated_epoch != refreshed.server.vault_epoch
        || !local.holds_key_for(&refreshed.update.list)
        || store.require_no_pending_key_change().is_err()
    {
        return;
    }
    let list = &refreshed.update.list;
    let head = refreshed.update.head.as_ref();
    let now = unix_now();
    let revision = head.map_or(0, |header| header.revision);
    if !crate::sync::state::checkpoint_due(
        local.last_checkpoint.as_ref(),
        list.head(),
        revision,
        now,
    ) {
        return;
    }
    let Ok(identity) = store.this_identity(state) else {
        return;
    };
    let checkpoint = identity.sign_checkpoint(crate::sync::checkpoint::Checkpoint::observe(
        list,
        head,
        &local.device_id,
        now,
    ));
    if client
        .post_checkpoint(&identity, &checkpoint)
        .await
        .is_err()
    {
        return;
    }
    let _ = store.change_state(|current| {
        current.extend_entries(refreshed.update.entries.clone());
        current.last_checkpoint = Some(crate::sync::state::PostedCheckpoint {
            device_list_index: checkpoint.device_list_index,
            header_revision: checkpoint.header_revision,
            at: now,
        });
        Ok(())
    });
}

pub async fn run_one_transfer_in_state<Reconnect, Connecting>(
    state: &VaultState,
    store: &SyncStore,
    client: &SyncClient,
    effects: &dyn DesktopEffects,
    local: SyncState,
    reconnect: Reconnect,
) -> Result<crate::sync::coordinator::Outcome, SyncFailure>
where
    Reconnect: Fn() -> Connecting,
    Connecting: std::future::Future<Output = Result<SyncClient, SyncFailure>>,
{
    use crate::sync::coordinator::Outcome;

    store.require_no_fork_alarm()?;
    crate::application::sync::require_unlocked(state, crate::sync::failure::LOCKED)
        .map_err(|_| SyncFailure::locked())?;
    store
        .require_pinned_list(state)
        .map_err(SyncFailure::from_device_keys)?;
    let local = reconcile_pending_upload_in_state(store, client, local).await?;
    let server = client.state().await?;
    let verified = local.clone();
    let outcome: Result<Outcome, SyncFailure> = async {
        let (has_local_changes, local) = {
            let mut session = state
                .session
                .lock()
                .map_err(|_| "Sesame could not read the unlocked vault.".to_string())
                .map_err(SyncFailure::local)?;
            let unlocked = session.as_mut().ok_or_else(SyncFailure::locked)?;
            super::sync::recall_format_upgrade(store, unlocked);
            let changed = vault_has_local_changes(&local, unlocked).map_err(SyncFailure::local)?;
            let settled = super::sync::settle_format_upgrade(store, &local, unlocked)
                .map_err(SyncFailure::local)?;
            (changed, settled.unwrap_or(local))
        };
        if has_local_changes || must_publish_after_key_change(&local, &server) {
            if state.new_kit_on_screen() {
                return Ok(Outcome::AlreadyCurrent);
            }
            let transfer = reconnect().await?;
            return upload_or_take_the_winner(state, store, &transfer, effects, has_local_changes)
                .await;
        }
        if server.current_revision > local.head_revision() {
            let transfer = reconnect().await?;
            let result = match download_vault_in_state(state, store, &transfer, effects).await {
                Err(failure)
                    if failure.outcome()
                        == Outcome::Halt(crate::sync::coordinator::Halt::WaitingForNewKey) =>
                {
                    if state.new_kit_on_screen() {
                        return Err(failure);
                    }
                    return upload_or_take_the_winner(state, store, &transfer, effects, false)
                        .await;
                }
                other => other?,
            };
            return Ok(Outcome::Downloaded {
                revision: result.revision,
            });
        }
        let refreshed = refresh(client, &local).await?;
        require_activated(&refreshed, &local)?;
        record_checkpoint_if_due_in_state(state, store, client, &local, &refreshed).await;
        Ok(Outcome::AlreadyCurrent)
    }
    .await;
    if let Err(failure) = &outcome {
        if failure.leaves_evidence() {
            leave_evidence_after_fork_in_state(state, store, client, &verified, &server).await;
        }
    }
    outcome
}

pub const TAKE_UNDER_WAY: &str = "Sesame is already taking the new key.";

pub const NEW_KIT_ON_SCREEN: &str =
    "Write down the new recovery kit before Sesame uploads with the new key.";

async fn upload_or_take_the_winner(
    state: &VaultState,
    store: &SyncStore,
    transfer: &SyncClient,
    effects: &dyn DesktopEffects,
    has_local_changes: bool,
) -> Result<crate::sync::coordinator::Outcome, SyncFailure> {
    use crate::sync::coordinator::{Halt, Outcome};

    match upload_vault_in_state(state, store, transfer).await {
        Ok(published) => Ok(Outcome::Uploaded {
            revision: published.revision,
        }),
        Err(lost)
            if !has_local_changes
                && matches!(lost.outcome(), Outcome::Halt(Halt::Conflict { .. })) =>
        {
            let pulled = download_vault_in_state(state, store, transfer, effects).await?;
            Ok(Outcome::Downloaded {
                revision: pulled.revision,
            })
        }
        Err(failure) => Err(failure),
    }
}

pub(crate) async fn leave_evidence_after_fork_in_state(
    state: &VaultState,
    store: &SyncStore,
    client: &SyncClient,
    verified: &SyncState,
    server: &crate::sync::client::StateView,
) {
    if server.device_state != "approved"
        || server.activated_epoch != server.vault_epoch
        || store.require_no_pending_key_change().is_err()
    {
        return;
    }
    let Ok(list) = verified.list() else {
        return;
    };
    if !verified.holds_key_for(&list) || server.vault_epoch != list.epoch() {
        return;
    }
    let Ok(identity) = store.this_identity(state) else {
        return;
    };
    let now = unix_now();
    let checkpoint = identity.sign_checkpoint(crate::sync::checkpoint::Checkpoint::observe(
        &list,
        verified.head.as_ref(),
        &verified.device_id,
        now,
    ));
    if client
        .post_checkpoint(&identity, &checkpoint)
        .await
        .is_err()
    {
        return;
    }
    let _ = store.change_state(|current| {
        current.last_checkpoint = Some(crate::sync::state::PostedCheckpoint {
            device_list_index: checkpoint.device_list_index,
            header_revision: checkpoint.header_revision,
            at: now,
        });
        Ok(())
    });
}
