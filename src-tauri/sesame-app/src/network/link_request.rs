fn expiry_seconds(value: Option<&str>) -> Option<u64> {
    value
        .and_then(|text| {
            time::OffsetDateTime::parse(text, &time::format_description::well_known::Rfc3339).ok()
        })
        .and_then(|moment| u64::try_from(moment.unix_timestamp()).ok())
}

fn validated_link_code(raw: &str) -> VaultResult<String> {
    let code = raw.trim();
    if code.len() < LINK_CODE_MIN_LENGTH || code.len() > LINK_CODE_MAX_LENGTH {
        return Err("Enter the one-time desktop code from your Sesame account.".into());
    }
    Ok(code.to_string())
}

fn platform_label(os: &str) -> &str {
    match os {
        "windows" => "Windows",
        "linux" => "Linux",
        "macos" => "macOS",
        other => other,
    }
}

fn default_device_name_for(os: &str) -> String {
    format!("{} desktop", platform_label(os))
}

fn default_device_name() -> String {
    default_device_name_for(std::env::consts::OS)
}

fn error_code(body: &[u8]) -> String {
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

fn link_refusal(status: u16, code: &str, retry_after: Option<&str>, hosted: bool) -> String {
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

async fn request_link(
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
