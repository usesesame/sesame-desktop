use std::time::Instant;

use tauri::{AppHandle, Manager};

use super::sync::local_data_dir;
use super::sync_adopt::SyncAdoptResult;
use crate::adapters::desktop_effects::DesktopHostEffects;
use crate::adapters::network::sync::connect;
use crate::application::browser_fill_broker::NativePrompt;
use crate::application::sync::SyncStore;
use crate::application::sync_pairing::{
    approval_still_wanted, cancel_pairing, pairing_code_in_state, take_shown_code, PAIRING_POLL,
};
use crate::vault::VaultState;

pub use crate::application::sync_pairing::{ApprovedDeviceView, PairingCodeView};

async fn pause() {
    let _ = tauri::async_runtime::spawn_blocking(|| std::thread::sleep(PAIRING_POLL)).await;
}

async fn confirm_on_this_device(
    app: AppHandle,
    prompt: NativePrompt,
    session: u64,
    attempt: u64,
) -> bool {
    tauri::async_runtime::spawn_blocking(move || {
        let wanted = || approval_still_wanted(&app.state::<VaultState>(), session, attempt);
        crate::adapters::platform::native_confirm::confirm(&app, &prompt, &wanted)
    })
    .await
    .unwrap_or(false)
}

#[tauri::command]
pub async fn sync_pairing_code(
    vault: tauri::State<'_, VaultState>,
    master_password: String,
) -> Result<PairingCodeView, String> {
    let master_password = zeroize::Zeroizing::new(master_password);
    pairing_code_in_state(&vault, &master_password)
}

#[tauri::command]
pub async fn sync_cancel_pairing() -> Result<(), String> {
    cancel_pairing()
}

#[tauri::command]
pub async fn sync_approve_with_code(
    app: AppHandle,
    vault: tauri::State<'_, VaultState>,
    allow_classical: Option<bool>,
) -> Result<ApprovedDeviceView, String> {
    approve(&app, &vault, allow_classical.unwrap_or(false)).await
}

async fn approve(
    app: &AppHandle,
    vault: &tauri::State<'_, VaultState>,
    allow_classical: bool,
) -> Result<ApprovedDeviceView, String> {
    let shown = take_shown_code()?;
    let started = Instant::now();
    let store = SyncStore::new(local_data_dir(app)?);
    let identity = store.this_identity(vault)?;
    store.require_no_fork_alarm()?;
    let client = connect(app).await?;
    crate::application::sync_pairing::approve_in_state(
        vault,
        &store,
        &client,
        &identity,
        crate::application::sync_pairing::ApproveRequest {
            code: &shown.code,
            session: shown.session,
            attempt: shown.attempt,
            started,
            allow_classical,
        },
        pause,
        |prompt| confirm_on_this_device(app.clone(), prompt, shown.session, shown.attempt),
    )
    .await
}

#[tauri::command]
pub async fn sync_join_with_code(
    app: AppHandle,
    vault: tauri::State<'_, VaultState>,
    code: String,
    label: String,
    master_password: String,
) -> Result<SyncAdoptResult, String> {
    let code = zeroize::Zeroizing::new(code);
    let master_password = zeroize::Zeroizing::new(master_password);
    let store = SyncStore::new(local_data_dir(&app)?);
    let (label, pending) = crate::application::sync_join::join_preflight_in_state(
        &vault,
        &store,
        &label,
        &master_password,
    )?;
    let client = connect(&app).await?;
    crate::application::sync_join::join_with_code_in_state(
        &vault,
        &store,
        &DesktopHostEffects::new(&app),
        &client,
        crate::application::sync_join::JoinRequest {
            code: &code,
            label: &label,
            master_password: &master_password,
            pending,
        },
        pause,
    )
    .await
}
