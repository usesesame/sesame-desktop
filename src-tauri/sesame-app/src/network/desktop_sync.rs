use super::{
    account_service::*,
    capabilities::require_desktop_linking,
    server_address::{normalized_fingerprint, parse_pairing_input, validate_pairing_code},
    server_trust::{inspect_server, verify_pinned_server},
};
use crate::sync::{client::SyncClient, coordinator::Halt, failure::SyncFailure};
use crate::vault::{
    DesktopLinkResponse, ServiceConnectionFile, VaultResult, SERVICE_CONNECTION_FORMAT_VERSION,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use std::path::Path;
use zeroize::{Zeroize, Zeroizing};

const LINK_CODE_MIN_LENGTH: usize = 32;
const LINK_CODE_MAX_LENGTH: usize = 128;
const MAX_SERVICE_RESPONSE_BYTES: usize = 64 * 1024;
const MAX_RETRY_AFTER_SECONDS: u64 = 24 * 60 * 60;
include!("link_request.rs");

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
    Ok(Some(read(directory)?.device_name))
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
        let parsed = parse_pairing_input(address)?;
        parsed
            .address
            .refuse_official_host(service_api_base_url().ok().as_deref())?;
        if parsed.code.is_some() || parsed.address.is_plain_http() {
            return Err("Enter the HTTPS address separately from the pairing code.".into());
        }
        let expected =
            normalized_fingerprint(fingerprint).ok_or("Check the server fingerprint.")?;
        let code = Zeroizing::new(validate_pairing_code(code)?);
        let client = client_for_base(parsed.address.as_str())?;
        let info = inspect_server(
            &client,
            &parsed.address,
            parsed.fingerprint.as_deref(),
            version,
        )
        .await?;
        if info.fingerprint != expected || !available() {
            return Err("Check the server fingerprint and try again.".into());
        }
        let link = request_link(&client, parsed.address.as_str(), &code, false).await?;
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

pub async fn unlink(directory: &Path, version: &str, live: &dyn Fn() -> bool) -> VaultResult<()> {
    let connection = read(directory)?;
    let target = service_target(&connection)?;
    let token = Zeroizing::new(read_service_token(&connection)?);
    let client = client_for_base(target.base_url())?;
    if let ServiceTarget::Custom { address, pin } = &target {
        verify_pinned_server(&client, address, pin, version)
            .await
            .map_err(|e| e.message())?;
    }
    if !live() {
        return Err("The vault changed.".into());
    }
    let response = client
        .delete(format!("{}/v1/desktop/connection", target.base_url()))
        .header("Authorization", format!("Sesame {}", token.as_str()))
        .send()
        .await
        .map_err(|_| "Cannot reach the account service.")?;
    if !response.status().is_success() && response.status().as_u16() != 401 {
        return Err("The server did not disconnect this device.".into());
    }
    if !live() || read(directory)?.protected_token != connection.protected_token {
        return Err("The account connection changed.".into());
    }
    std::fs::remove_file(directory.join("service-connection.json"))
        .map_err(|_| "Cannot remove the connection.".into())
}
