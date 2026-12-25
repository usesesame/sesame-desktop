use tauri::AppHandle;

use super::sync::local_data_dir;
use crate::adapters::desktop_effects::DesktopHostEffects;
use crate::adapters::network::sync::connect;
use crate::application::sync::SyncStore;
use crate::sync::failure::SyncFailure;
use crate::sync::key_change::PreparedKeyChange;
use crate::vault::VaultState;

pub use crate::application::sync::{SyncCoordinatorView, SyncPreparedKit, SyncTransferResult};
pub use crate::application::sync_recovery::SyncBackupView;
pub use crate::application::sync_transfer::{
    SyncConflictView, SyncResolutionResult, SyncTakeKeyResult,
};

const ALREADY_SYNCING: &str = "Sesame is already syncing. Try again in a moment.";

pub(super) fn claim(
    coordinator: &crate::sync::coordinator::Coordinator,
) -> Result<crate::sync::coordinator::ManualRun, String> {
    coordinator
        .begin_manual()
        .ok_or_else(|| ALREADY_SYNCING.to_string())
}

fn release_manual_run(
    app: &AppHandle,
    state: &VaultState,
    run: crate::sync::coordinator::ManualRun,
    failed: bool,
) {
    match local_data_dir(app) {
        Ok(data_dir) if failed => crate::application::sync::release_claim_after_failure(
            state,
            &SyncStore::new(data_dir),
            || drop(run),
        ),
        _ => drop(run),
    }
}

async fn upload_vault(
    app: AppHandle,
    state: tauri::State<'_, VaultState>,
) -> Result<SyncTransferResult, String> {
    let store = SyncStore::new(local_data_dir(&app)?);
    store.require_no_fork_alarm()?;
    store.require_no_pending_key_change()?;
    crate::application::sync::require_unlocked(&state, "Unlock Sesame before syncing.")?;
    let client = connect(&app).await?;
    crate::application::sync_transfer::upload_vault_in_state(&state, &store, &client)
        .await
        .map_err(String::from)
}

#[tauri::command]
pub async fn sync_upload_vault(
    app: AppHandle,
    state: tauri::State<'_, VaultState>,
    coordinator: tauri::State<'_, crate::sync::coordinator::Coordinator>,
) -> Result<SyncTransferResult, String> {
    let run = claim(&coordinator)?;
    let result = upload_vault(app.clone(), state.clone()).await;
    release_manual_run(&app, &state, run, result.is_err());
    result
}

async fn download_vault(
    app: AppHandle,
    state: tauri::State<'_, VaultState>,
) -> Result<SyncTransferResult, String> {
    let store = SyncStore::new(local_data_dir(&app)?);
    store.require_no_fork_alarm()?;
    store.require_no_pending_key_change()?;
    crate::application::sync::require_unlocked(&state, "Unlock Sesame before syncing.")?;
    let client = connect(&app).await?;
    crate::application::sync_transfer::download_vault_in_state(
        &state,
        &store,
        &client,
        &DesktopHostEffects::new(&app),
    )
    .await
    .map_err(String::from)
}

#[tauri::command]
pub async fn sync_download_vault(
    app: AppHandle,
    state: tauri::State<'_, VaultState>,
    coordinator: tauri::State<'_, crate::sync::coordinator::Coordinator>,
) -> Result<SyncTransferResult, String> {
    let run = claim(&coordinator)?;
    let result = download_vault(app.clone(), state.clone()).await;
    release_manual_run(&app, &state, run, result.is_err());
    result
}

#[tauri::command]
pub async fn sync_take_new_key(
    app: AppHandle,
    state: tauri::State<'_, VaultState>,
    coordinator: tauri::State<'_, crate::sync::coordinator::Coordinator>,
    master_password: String,
) -> Result<SyncTakeKeyResult, String> {
    let _run = claim(&coordinator)?;
    let store = SyncStore::new(local_data_dir(&app)?);
    crate::application::sync::require_unlocked(&state, "Unlock Sesame before taking the new key.")?;
    store.require_no_fork_alarm()?;
    let client = connect(&app).await?;
    let result = crate::application::sync_transfer::take_new_key_in_state(
        &state,
        &store,
        &DesktopHostEffects::new(&app),
        &client,
        master_password,
    )
    .await?;
    coordinator.key_taken();
    Ok(result)
}

#[tauri::command]
pub fn sync_confirm_new_kit(state: tauri::State<'_, VaultState>, generation: u64) {
    state.confirm_new_kit(generation);
}

#[tauri::command]
pub async fn sync_prepare_key_change(
    app: AppHandle,
    state: tauri::State<'_, VaultState>,
    prepared: tauri::State<'_, PreparedKeyChange>,
    master_password: String,
) -> Result<SyncPreparedKit, String> {
    let store = SyncStore::new(local_data_dir(&app)?);
    crate::application::sync::prepare_key_change_in_state(
        &state,
        &store,
        &prepared,
        &master_password,
    )
}

#[tauri::command]
pub fn sync_cancel_key_change(prepared: tauri::State<'_, PreparedKeyChange>) {
    prepared.discard();
}

#[tauri::command]
pub async fn sync_remove_device(
    app: AppHandle,
    state: tauri::State<'_, VaultState>,
    prepared: tauri::State<'_, PreparedKeyChange>,
    coordinator: tauri::State<'_, crate::sync::coordinator::Coordinator>,
    device_id: String,
    master_password: String,
    recovery_kit: String,
) -> Result<(), String> {
    let _run = claim(&coordinator)?;
    let recovery_kit = zeroize::Zeroizing::new(recovery_kit);
    let store = SyncStore::new(local_data_dir(&app)?);
    let identity = store.this_identity(&state)?;
    crate::application::sync::refuse_self_removal(&device_id, &identity.device_id)?;
    store.require_no_fork_alarm()?;
    let client = connect(&app).await?;
    crate::application::sync_transfer::rekey_without_in_state(
        &state,
        &store,
        &DesktopHostEffects::new(&app),
        &client,
        crate::application::sync_transfer::RekeyRequest {
            prepared: &prepared,
            subject: Some(&device_id),
            master_password: &master_password,
            adopt_locally: true,
            shown_kit: Some(&recovery_kit),
        },
    )
    .await
}

#[tauri::command]
pub async fn sync_rotate_vault_key(
    app: AppHandle,
    state: tauri::State<'_, VaultState>,
    prepared: tauri::State<'_, PreparedKeyChange>,
    coordinator: tauri::State<'_, crate::sync::coordinator::Coordinator>,
    master_password: String,
    recovery_kit: String,
) -> Result<(), String> {
    let _run = claim(&coordinator)?;
    let recovery_kit = zeroize::Zeroizing::new(recovery_kit);
    let store = SyncStore::new(local_data_dir(&app)?);
    crate::application::sync::require_unlocked(
        &state,
        "Unlock Sesame before changing the vault key.",
    )?;
    store.require_no_fork_alarm()?;
    let client = connect(&app).await?;
    crate::application::sync_transfer::rekey_without_in_state(
        &state,
        &store,
        &DesktopHostEffects::new(&app),
        &client,
        crate::application::sync_transfer::RekeyRequest {
            prepared: &prepared,
            subject: None,
            master_password: &master_password,
            adopt_locally: true,
            shown_kit: Some(&recovery_kit),
        },
    )
    .await
}

#[tauri::command]
pub async fn sync_upgrade_device_key(
    app: AppHandle,
    state: tauri::State<'_, VaultState>,
    coordinator: tauri::State<'_, crate::sync::coordinator::Coordinator>,
) -> Result<(), String> {
    let _run = claim(&coordinator)?;
    crate::application::sync::require_unlocked(
        &state,
        "Unlock Sesame before upgrading this device's key.",
    )?;
    let store = SyncStore::new(local_data_dir(&app)?);
    store.require_no_fork_alarm()?;
    let client = connect(&app).await?;
    crate::application::sync::upgrade_device_key_in_state(&state, &store, &client).await
}

pub(super) async fn leave_vault(
    app: &AppHandle,
    state: &tauri::State<'_, VaultState>,
    master_password: &str,
) -> Result<(), String> {
    let store = SyncStore::new(local_data_dir(app)?);
    let identity = store.this_identity(state)?;
    let client = connect(app).await?;
    crate::application::sync_transfer::leave_vault_in_state(
        state,
        &store,
        &DesktopHostEffects::new(app),
        &client,
        &identity.device_id,
        master_password,
    )
    .await
}

#[tauri::command]
pub async fn sync_conflict_details(
    app: AppHandle,
    state: tauri::State<'_, VaultState>,
) -> Result<SyncConflictView, String> {
    let store = SyncStore::new(local_data_dir(&app)?);
    store.require_no_fork_alarm()?;
    crate::application::sync::require_unlocked(&state, "Unlock Sesame before syncing.")?;
    let client = connect(&app).await?;
    crate::application::sync_transfer::sync_conflict_details_in_state(&state, &store, &client).await
}

#[tauri::command]
pub async fn sync_resolve_conflict(
    app: AppHandle,
    state: tauri::State<'_, VaultState>,
    presence: tauri::State<'_, crate::release::ReleasePresence>,
    coordinator: tauri::State<'_, crate::sync::coordinator::Coordinator>,
    keep: String,
) -> Result<SyncResolutionResult, String> {
    let _run = claim(&coordinator)?;
    crate::application::sync_transfer::conflict_choice(&keep)?;
    let store = SyncStore::new(local_data_dir(&app)?);
    store.require_no_fork_alarm()?;
    store.require_no_pending_key_change()?;
    crate::application::sync::require_unlocked(&state, "Unlock Sesame before syncing.")?;
    let client = connect(&app).await?;
    let resolved = crate::application::sync_transfer::resolve_conflict_in_state(
        &state,
        &presence,
        &store,
        &DesktopHostEffects::new(&app),
        &client,
        keep,
    )
    .await;
    if crate::application::sync_transfer::resolution_settles_the_halt(&resolved) {
        coordinator.resume();
    }
    resolved
}

#[tauri::command]
pub async fn sync_coordinator_status(
    app: AppHandle,
    coordinator: tauri::State<'_, crate::sync::coordinator::Coordinator>,
) -> Result<SyncCoordinatorView, String> {
    if let Ok(data_dir) = local_data_dir(&app) {
        crate::application::sync_transfer::hold_stored_fork(
            &SyncStore::new(data_dir),
            &coordinator,
        );
    }
    Ok(crate::application::sync::coordinator_view(
        &coordinator.status(),
    ))
}

#[tauri::command]
pub async fn sync_check_fork_again(
    app: AppHandle,
    state: tauri::State<'_, VaultState>,
    coordinator: tauri::State<'_, crate::sync::coordinator::Coordinator>,
    master_password: String,
) -> Result<(), String> {
    let master_password = zeroize::Zeroizing::new(master_password);
    let store = SyncStore::new(local_data_dir(&app)?);
    crate::application::sync::clear_fork_alarm_in_state(
        &state,
        &store,
        &coordinator,
        &master_password,
    )
}

#[tauri::command]
pub async fn sync_now(
    app: AppHandle,
    state: tauri::State<'_, VaultState>,
    coordinator: tauri::State<'_, crate::sync::coordinator::Coordinator>,
    manual: Option<bool>,
    recheck: Option<bool>,
) -> Result<SyncCoordinatorView, String> {
    if manual.unwrap_or(false) {
        coordinator.retry_after_user_action();
    } else if recheck.unwrap_or(false) {
        coordinator.recheck_stop();
    }
    if coordinator.halted_size().is_some() {
        if let Some(vault_bytes) = crate::application::sync::sync_size_in_state(&state) {
            coordinator.vault_resized(vault_bytes);
        }
    }
    let store = local_data_dir(&app).ok().map(SyncStore::new);
    if let Some(store) = store.as_ref() {
        crate::application::sync_transfer::hold_stored_fork(store, &coordinator);
    }
    if !coordinator.begin() {
        return sync_coordinator_status(app, coordinator).await;
    }
    let result = run_one_transfer(&app, &state).await;
    crate::application::sync_transfer::finish_run_in_state(
        &state,
        store.as_ref(),
        &coordinator,
        result,
    );
    sync_coordinator_status(app, coordinator).await
}

async fn run_one_transfer(
    app: &AppHandle,
    state: &tauri::State<'_, VaultState>,
) -> Result<crate::sync::coordinator::Outcome, SyncFailure> {
    use crate::sync::coordinator::Outcome;

    let store = SyncStore::new(local_data_dir(app).map_err(SyncFailure::local)?);
    let Some(local) = store.load_state().map_err(SyncFailure::local)? else {
        return Ok(Outcome::AlreadyCurrent);
    };
    crate::application::sync::require_unlocked(state, crate::sync::failure::LOCKED)
        .map_err(|_| crate::sync::failure::SyncFailure::locked())?;
    let client = connect(app).await?;
    crate::application::sync_transfer::run_one_transfer_in_state(
        state,
        &store,
        &client,
        &DesktopHostEffects::new(app),
        local,
        || connect(app),
    )
    .await
}

include!("sync_transfer_recovery.rs");
