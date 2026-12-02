use tauri::AppHandle;

use crate::sync::client::SyncClient;
use crate::sync::coordinator::Halt;
use crate::sync::failure::SyncFailure;

use super::account_service::{
    read_service_connection, read_service_token, service_connection_stored, service_target,
};

pub async fn connect(app: &AppHandle) -> Result<SyncClient, SyncFailure> {
    use tauri::Manager;
    let data_dir = app
        .path()
        .app_local_data_dir()
        .map_err(|_| "Sesame could not locate its local data folder.".to_string())
        .map_err(SyncFailure::local)?;
    super::sync_floor::require_sync_allowed(&data_dir)
        .await
        .map_err(SyncFailure::from_floor)?;
    let connection = read_service_connection(app).map_err(|message| {
        if service_connection_stored(app) {
            SyncFailure::Local(message)
        } else {
            SyncFailure::stopped(Halt::NotLinked, message)
        }
    })?;
    let target = service_target(&connection).map_err(SyncFailure::local)?;
    let token = read_service_token(&connection).map_err(SyncFailure::local)?;
    SyncClient::for_target(&target, token, crate::app_identity::APP_VERSION).await
}
