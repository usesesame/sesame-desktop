use super::{
    account_service::*,
    capabilities::require_desktop_linking,
    connection::{
        connection_status, expiry_seconds, pair_with_server, parse_custom_input, request_link,
        revoke_on_server, validated_link_code,
    },
    service_account::{fetch_account, ServiceAccount},
};
use crate::sync::{client::SyncClient, coordinator::Halt, failure::SyncFailure};
use crate::vault::{
    ServiceConnectionFile, ServiceConnectionStatus, VaultResult, SERVICE_CONNECTION_FORMAT_VERSION,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use std::path::Path;
use zeroize::{Zeroize, Zeroizing};

use super::{account_service, ensure_crypto_provider};
mod public_updates {
    use super::VaultResult;
    include!("update_config.rs");
}
mod floor {
    include!("floor_refresh.rs");
    pub(super) async fn require(data_dir: &Path, version: &str) -> Result<(), FloorRefusal> {
        refresh(data_dir).await;
        check_allowed(
            version,
            &floor_path(data_dir),
            configured_endpoint().is_ok() && candidate_trust().is_ok(),
        )
    }
}

fn read(directory: &Path) -> VaultResult<ServiceConnectionFile> {
    read_service_connection_at(
        &directory.join("service-connection.json"),
        service_api_base_url().ok().as_deref(),
    )
}

pub fn linked_device(directory: &Path) -> VaultResult<Option<String>> {
    if !directory
        .join("service-connection.json")
        .try_exists()
        .map_err(|_| "Cannot read the account connection.")?
    {
        return Ok(None);
    }
    Ok(Some(
        read(directory)
            .map(|connection| connection.device_name)
            .unwrap_or_default(),
    ))
}

pub fn linked_server(directory: &Path) -> Option<ServiceConnectionFile> {
    read(directory)
        .ok()
        .filter(|connection| connection.custom_server.is_some())
}

pub struct AccountStatus {
    pub connection: ServiceConnectionStatus,
    pub account: Option<ServiceAccount>,
}

fn relinked(current: Option<&str>, checked: &str, connected: bool) -> bool {
    current.map_or(connected, |token| token != checked)
}

pub async fn account_status(directory: &Path, version: &str) -> VaultResult<Option<AccountStatus>> {
    let held = read(directory)?;
    let token = held.protected_token.clone();
    let remove = || {
        if read(directory).is_ok_and(|current| current.protected_token == token) {
            let _ = std::fs::remove_file(directory.join("service-connection.json"));
        }
    };
    let connection =
        connection_status(version, read(directory)?, read_service_token, remove).await?;
    let account = if connection.connected {
        let target = service_target(&held)?;
        let secret = Zeroizing::new(read_service_token(&held)?);
        fetch_account(&target, &secret).await
    } else {
        None
    };
    let current = read(directory).map(|current| current.protected_token);
    if relinked(current.as_deref().ok(), &token, connection.connected) {
        return Ok(None);
    }
    Ok(Some(AccountStatus {
        connection,
        account,
    }))
}

pub fn linked_time_source(directory: &Path) -> Option<super::trusted_time::LinkedTimeSource> {
    let connection = read(directory).ok()?;
    let source = super::trusted_time::linked_time_source(&connection)?;
    drop(Zeroizing::new(read_service_token(&connection).ok()?));
    Some(source)
}

pub async fn connect(directory: &Path, version: &str) -> Result<SyncClient, SyncFailure> {
    floor::require(directory, version)
        .await
        .map_err(SyncFailure::from_floor)?;
    let connection = read(directory).map_err(|message| {
        if directory.join("service-connection.json").exists() {
            SyncFailure::local(message)
        } else {
            SyncFailure::stopped(Halt::NotLinked, message)
        }
    })?;
    let target = service_target(&connection).map_err(SyncFailure::local)?;
    let token = read_service_token(&connection).map_err(SyncFailure::local)?;
    SyncClient::for_target(&target, token, version).await
}

pub async fn link(
    directory: &Path,
    version: &str,
    address: &str,
    fingerprint: &str,
    code: &str,
    live: &dyn Fn() -> bool,
) -> VaultResult<()> {
    let path = directory.join("service-connection.json");
    let available = || {
        live()
            && path
                .symlink_metadata()
                .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
    };
    if !available() {
        return Err("This account connection changed.".into());
    }
    crate::vault::platform::ensure_device_protection()?;
    let (mut link, api_base_url, custom_server, bytes) = if address.trim().is_empty() {
        if !fingerprint.trim().is_empty() {
            return Err("Enter the server address.".into());
        }
        let code = Zeroizing::new(validated_link_code(code)?);
        require_desktop_linking(version).await?;
        let url = service_api_base_url()?;
        if !available() {
            return Err("The vault changed.".into());
        }
        let link = request_link(&service_client()?, &url, &code, true).await?;
        let bytes = Zeroizing::new(link.access_token.as_bytes().to_vec());
        (link, url, None, bytes)
    } else {
        let parsed = parse_custom_input(address)?;
        let client = client_for_base(parsed.address.as_str())?;
        let (info, link) = pair_with_server(version, &client, &parsed, code, fingerprint, || {
            if available() {
                Ok(())
            } else {
                Err("This account connection changed.".into())
            }
        })
        .await?;
        let bytes = Zeroizing::new(bind_token_to_server(&parsed.address, &link.access_token));
        (
            link,
            parsed.address.as_str().to_owned(),
            Some(info.pin()),
            bytes,
        )
    };
    link.access_token.zeroize();
    let protected = crate::vault::platform::protect_for_device(&bytes)?;
    let record = ServiceConnectionFile {
        format_version: SERVICE_CONNECTION_FORMAT_VERSION,
        api_base_url,
        protected_token: URL_SAFE_NO_PAD.encode(protected),
        device_id: link.device.device_id.clone(),
        device_name: link.device.device_name.clone(),
        expires_at: expiry_seconds(link.expires_at.as_deref()),
        custom_server,
    };
    let body = serde_json::to_vec(&record).map_err(|_| "Cannot save this connection.")?;
    if !available() {
        return Err("This account connection changed.".into());
    }
    crate::vault::storage::atomic_replace(&path, &body)
}

pub async fn unlink(directory: &Path, version: &str, live: &dyn Fn() -> bool) -> VaultResult<bool> {
    let held = read(directory);
    let revoked = match &held {
        Ok(connection) => match (service_target(connection), read_service_token(connection)) {
            (Ok(target), Ok(token)) => {
                let token = Zeroizing::new(token);
                revoke_on_server(version, &target, &token).await
            }
            _ => false,
        },
        Err(_) => false,
    };
    let unchanged = match (&held, read(directory)) {
        (Ok(before), Ok(now)) => before.protected_token == now.protected_token,
        (Err(_), Err(_)) => true,
        _ => false,
    };
    if !live() || !unchanged {
        return Err("The account connection changed.".into());
    }
    std::fs::remove_file(directory.join("service-connection.json"))
        .map_err(|_| "Cannot remove the connection.")?;
    Ok(revoked)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_account_answer_for_an_earlier_link_is_dropped() {
        assert!(!relinked(Some("first"), "first", true));
        assert!(relinked(Some("second"), "first", true));
        assert!(relinked(Some("second"), "first", false));
        assert!(relinked(None, "first", true));
        assert!(!relinked(None, "first", false));
    }
}
