use serde::Serialize;
use zeroize::Zeroize;

use super::account_service::*;
use super::server_address::{
    normalized_fingerprint, parse_pairing_input, validate_pairing_code, PairingInput,
};
use super::server_trust::{
    inspect_server, refresh_server_proof, verify_pinned_server, InstanceInfo, ServerFailure,
};
pub use crate::application::sync::connection_ended_state as ended_state;
use crate::vault::{
    DesktopLinkResponse, DesktopServiceStatusResponse, ServiceConnectionFile,
    ServiceConnectionStatus, VaultResult,
};

pub const LINK_CODE_MIN_LENGTH: usize = 32;
pub const LINK_CODE_MAX_LENGTH: usize = 128;
pub const MAX_SERVICE_RESPONSE_BYTES: usize = 64 * 1024;
pub const MAX_RETRY_AFTER_SECONDS: u64 = 24 * 60 * 60;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerInspection {
    pub address: String,
    pub name: String,
    pub version: String,
    pub fingerprint: String,
    pub fingerprint_in_link: bool,
    pub code_in_link: bool,
    pub plain_http: bool,
}

pub fn expiry_seconds(value: Option<&str>) -> Option<u64> {
    value
        .and_then(|text| {
            time::OffsetDateTime::parse(text, &time::format_description::well_known::Rfc3339).ok()
        })
        .and_then(|moment| u64::try_from(moment.unix_timestamp()).ok())
}

pub fn validated_link_code(raw: &str) -> VaultResult<String> {
    let code = raw.trim();
    if code.len() < LINK_CODE_MIN_LENGTH || code.len() > LINK_CODE_MAX_LENGTH {
        return Err("Enter the one-time desktop code from your Sesame account.".into());
    }
    Ok(code.to_string())
}

pub fn platform_label(os: &str) -> &str {
    match os {
        "windows" => "Windows",
        "linux" => "Linux",
        "macos" => "macOS",
        other => other,
    }
}

pub fn default_device_name_for(os: &str) -> String {
    format!("{} desktop", platform_label(os))
}

pub fn default_device_name() -> String {
    default_device_name_for(std::env::consts::OS)
}

pub fn error_code(body: &[u8]) -> String {
    #[derive(serde::Deserialize)]
    struct Envelope {
        #[serde(default)]
        error: Option<Detail>,
    }
    #[derive(serde::Deserialize)]
    struct Detail {
        #[serde(default)]
        code: String,
    }
    serde_json::from_slice::<Envelope>(body)
        .ok()
        .and_then(|envelope| envelope.error)
        .map(|detail| detail.code)
        .unwrap_or_default()
}

pub fn link_refusal(status: u16, code: &str, retry_after: Option<&str>, hosted: bool) -> String {
    if status == 421 || code == "host_mismatch" {
        return "The address you entered is not the public address this server is set up with. Use the address your server's console shows.".into();
    }
    if status == 429 {
        return match retry_after
            .and_then(|value| value.trim().parse::<u64>().ok())
            .filter(|seconds| (1..=MAX_RETRY_AFTER_SECONDS).contains(seconds))
        {
            Some(1) => {
                "The server is limiting pairing attempts. Wait 1 second, then try again.".into()
            }
            Some(seconds) => format!(
                "The server is limiting pairing attempts. Wait {seconds} seconds, then try again."
            ),
            None => {
                "The server is limiting pairing attempts. Wait a moment, then try again.".into()
            }
        };
    }
    if code == "desktop_linking_disabled" && hosted {
        return "Linking a desktop is not open for this account yet, or Sesame has switched it off for now. Your vault on this device still works. Try again later.".into();
    }
    if code == "desktop_linking_disabled" {
        return "Pairing is switched off on this server. Turn it on in the server console, then try again.".into();
    }
    if status >= 500 {
        return "The server could not complete pairing right now. Try again later.".into();
    }
    if matches!(status, 400 | 401) {
        return "That desktop code is invalid, expired, or has already been used.".into();
    }
    "The server refused the pairing request.".into()
}

pub async fn request_link(
    client: &reqwest::Client,
    base_url: &str,
    code: &str,
    hosted: bool,
) -> VaultResult<DesktopLinkResponse> {
    let response = client
        .post(format!("{base_url}/v1/desktop/link"))
        .json(&serde_json::json!({ "code": code, "deviceName": default_device_name() }))
        .send()
        .await
        .map_err(|_| {
            "Sesame could not reach the account service. Check your connection and try again."
                .to_string()
        })?;
    if !response.status().is_success() {
        let status = response.status().as_u16();
        let retry_after = response
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|value| value.to_str().ok())
            .map(str::to_string);
        let code = match read_limited(response, MAX_SERVICE_RESPONSE_BYTES).await {
            Some(body) => error_code(&body),
            None => String::new(),
        };
        return Err(link_refusal(status, &code, retry_after.as_deref(), hosted));
    }
    let body = read_limited(response, MAX_SERVICE_RESPONSE_BYTES)
        .await
        .ok_or_else(|| "Sesame could not read the account service response.".to_string())?;
    let mut linked: DesktopLinkResponse = serde_json::from_slice(&body)
        .map_err(|_| "Sesame could not read the account service response.".to_string())?;
    if linked.access_token.is_empty()
        || linked.device.device_id.is_empty()
        || linked.device.device_name.is_empty()
    {
        linked.access_token.zeroize();
        return Err("The account service returned an incomplete desktop connection.".into());
    }
    Ok(linked)
}

pub fn inspection_for(parsed: &PairingInput, info: &InstanceInfo) -> ServerInspection {
    ServerInspection {
        address: parsed.address.as_str().to_string(),
        name: info.name.clone(),
        version: info.version.clone(),
        fingerprint: info.fingerprint.clone(),
        fingerprint_in_link: parsed.fingerprint.is_some(),
        code_in_link: parsed.code.is_some(),
        plain_http: parsed.address.is_plain_http(),
    }
}

pub fn parse_custom_input(input: &str) -> VaultResult<PairingInput> {
    let parsed = parse_pairing_input(input)?;
    parsed
        .address
        .refuse_official_host(service_api_base_url().ok().as_deref())?;
    Ok(parsed)
}

pub async fn inspect_custom(version: &str, input: &str) -> VaultResult<ServerInspection> {
    let parsed = parse_custom_input(input)?;
    let client = client_for_base(parsed.address.as_str())?;
    let info = inspect_server(
        &client,
        &parsed.address,
        parsed.fingerprint.as_deref(),
        version,
    )
    .await?;
    Ok(inspection_for(&parsed, &info))
}

pub async fn pair_with_server(
    version: &str,
    client: &reqwest::Client,
    parsed: &PairingInput,
    typed_code: &str,
    confirmed_fingerprint: &str,
    device_ready: impl FnOnce() -> VaultResult<()>,
) -> VaultResult<(InstanceInfo, DesktopLinkResponse)> {
    let confirmed = normalized_fingerprint(confirmed_fingerprint)
        .ok_or("Confirm the server fingerprint before pairing.")?;
    let code = match (&parsed.code, typed_code.trim()) {
        (Some(from_link), "") => from_link.clone(),
        (None, typed) => validate_pairing_code(typed)?,
        (Some(from_link), typed) if validate_pairing_code(typed)? == *from_link => {
            from_link.clone()
        }
        (Some(_), _) => {
            return Err(
                "The pairing link and the code you typed are different. Use one of them.".into(),
            )
        }
    };
    device_ready()?;
    let info = inspect_server(
        client,
        &parsed.address,
        parsed.fingerprint.as_deref(),
        version,
    )
    .await?;
    if info.fingerprint != confirmed {
        return Err(ServerFailure::LinkMismatch.message());
    }
    let linked = request_link(client, parsed.address.as_str(), &code, false).await?;
    Ok((info, linked))
}

pub fn status_for(
    connection: Option<&ServiceConnectionFile>,
    state: &str,
    connected: bool,
    online: bool,
    device_name: Option<String>,
    sync_available: bool,
    browser_helper_available: bool,
) -> ServiceConnectionStatus {
    let pin = connection.and_then(|connection| connection.custom_server.as_ref());
    ServiceConnectionStatus {
        state: state.into(),
        connected,
        online,
        device_name,
        sync_available,
        browser_helper_available,
        server_address: pin
            .and(connection)
            .map(|connection| connection.api_base_url.clone()),
        server_fingerprint: pin.map(|pin| pin.fingerprint.clone()),
        server_name: pin
            .map(|pin| pin.name.clone())
            .filter(|name| !name.is_empty()),
    }
}

pub async fn connection_status(
    version: &str,
    connection: ServiceConnectionFile,
    read_token: impl FnOnce(&ServiceConnectionFile) -> VaultResult<String>,
    remove: impl FnOnce(),
) -> VaultResult<ServiceConnectionStatus> {
    let target = service_target(&connection)?;
    let client = client_for_base(target.base_url())?;
    let held = |state: &str, online: bool| {
        status_for(
            Some(&connection),
            state,
            true,
            online,
            Some(connection.device_name.clone()),
            false,
            false,
        )
    };
    let proof_status = |failure| match failure {
        ServerFailure::Unreachable => held("offline", false),
        ServerFailure::RateLimited { .. } => held("rateLimited", true),
        ServerFailure::ServerError => held("serviceUnavailable", true),
        ServerFailure::KeyChanged => held("serverKeyChanged", true),
        ServerFailure::Incompatible(_) | ServerFailure::ServerOutdated(_) => {
            held("serverIncompatible", true)
        }
        ServerFailure::ClockDifference(_) => held("serverClockDiffers", true),
        _ => held("needsAttention", true),
    };
    if let ServiceTarget::Custom { address, pin } = &target {
        if let Err(failure) = verify_pinned_server(&client, address, pin, version).await {
            return Ok(proof_status(failure));
        }
    }
    let mut token = read_token(&connection)?;
    let base_url = target.base_url();
    // Heartbeat reports desktop capability, not extension installation.
    let heartbeat = client
        .post(format!("{base_url}/v1/desktop/heartbeat"))
        .header("Authorization", format!("Sesame {token}"))
        .json(&serde_json::json!({
            "appVersion": version,
            "platform": std::env::consts::OS,
            "architecture": std::env::consts::ARCH,
            "updateChannel": "beta",
            "protocolVersion": 1,
            "browserHelperCapable": true,
            "browserHelperObserved": false,
        }))
        .send()
        .await;
    let ended = ended_state(
        &connection,
        time::OffsetDateTime::now_utc().unix_timestamp(),
    );
    if matches!(heartbeat, Ok(ref response) if response.status().as_u16() == 401) {
        token.zeroize();
        remove();
        return Ok(status_for(None, ended, false, true, None, false, false));
    }
    if let ServiceTarget::Custom { pin, .. } = &target {
        if let Err(failure) = refresh_server_proof(&client, base_url, pin).await {
            token.zeroize();
            return Ok(proof_status(failure));
        }
    }
    let result = client
        .get(format!("{base_url}/v1/desktop/status"))
        .header("Authorization", format!("Sesame {token}"))
        .send()
        .await;
    token.zeroize();
    match result {
        Ok(response) if response.status().is_success() => {
            let body = read_limited(response, MAX_SERVICE_RESPONSE_BYTES)
                .await
                .ok_or_else(|| "Sesame could not read the account service response.".to_string())?;
            let status: DesktopServiceStatusResponse = serde_json::from_slice(&body)
                .map_err(|_| "Sesame could not read the account service response.".to_string())?;
            Ok(status_for(
                Some(&connection),
                if status.connected { "connected" } else { ended },
                status.connected,
                true,
                Some(status.device.device_name),
                status.sync_available,
                status.browser_helper_available,
            ))
        }
        Ok(response) if response.status().as_u16() == 401 => {
            remove();
            Ok(status_for(None, ended, false, true, None, false, false))
        }
        Ok(response) if response.status().as_u16() == 423 => Ok(held("suspended", true)),
        Ok(response) if response.status().as_u16() == 429 => Ok(held("rateLimited", true)),
        Ok(response) if response.status().is_server_error() => Ok(held("serviceUnavailable", true)),
        Ok(_) => Ok(held("needsAttention", true)),
        Err(_) => Ok(held("offline", false)),
    }
}

pub async fn revoke_on_server(version: &str, target: &ServiceTarget, token: &str) -> bool {
    let Ok(client) = client_for_base(target.base_url()) else {
        return false;
    };
    if let ServiceTarget::Custom { address, pin } = target {
        if verify_pinned_server(&client, address, pin, version)
            .await
            .is_err()
        {
            return false;
        }
    }
    match client
        .delete(format!("{}/v1/desktop/connection", target.base_url()))
        .header("Authorization", format!("Sesame {token}"))
        .send()
        .await
    {
        Ok(response) => response.status().is_success() || response.status().as_u16() == 401,
        Err(_) => false,
    }
}

#[cfg(test)]
#[path = "connection_tests.rs"]
mod tests;
