use tauri::AppHandle;
use zeroize::Zeroize;

use crate::vault::service::{
    read_service_connection, read_service_token, service_target, ServiceTarget,
};
use crate::vault::VaultResult;

pub use sesame_app::network::service_account::*;

#[tauri::command]
pub async fn get_service_account(app: AppHandle) -> VaultResult<Option<ServiceAccount>> {
    let Ok(connection) = read_service_connection(&app) else {
        return Ok(None);
    };
    let Ok(target) = service_target(&connection) else {
        return Ok(None);
    };
    if !matches!(target, ServiceTarget::Official { .. }) {
        return Ok(None);
    }
    let Ok(mut token) = read_service_token(&connection) else {
        return Ok(Some(unavailable()));
    };
    let account = fetch_account(&target, &token).await;
    token.zeroize();
    Ok(account)
}

#[cfg(test)]
#[path = "service_account_tests.rs"]
mod tests;
