//! OS browser launch behind a Rust-owned URL policy.
//! The renderer has no opener permission; this rejects non-web schemes and embedded credentials.

use std::collections::BTreeSet;

use tauri::{AppHandle, State, WebviewWindow};
use tauri_plugin_opener::OpenerExt;

use crate::vault::{VaultEntry, VaultResult, VaultState};

const SAVED_LOGIN_PURPOSE: &str = "savedLogin";
const SUPPORT_PURPOSE: &str = "support";

fn allowed_external_url(value: &str) -> VaultResult<url::Url> {
    let parsed =
        url::Url::parse(value).map_err(|_| "That website address is invalid.".to_string())?;
    if !matches!(parsed.scheme(), "http" | "https")
        || parsed.host_str().is_none()
        || !parsed.username().is_empty()
        || parsed.password().is_some()
    {
        return Err("Sesame opens only credential-free HTTP or HTTPS website addresses.".into());
    }
    Ok(parsed)
}

fn saved_url(value: &str) -> Option<url::Url> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    let candidate = if value.contains("://") {
        value.to_owned()
    } else {
        format!("https://{value}")
    };
    allowed_external_url(&candidate).ok()
}

fn entry_owns_url(entry: &VaultEntry, requested: &url::Url) -> bool {
    std::iter::once(&entry.url)
        .chain(entry.urls.iter())
        .filter_map(|candidate| saved_url(candidate))
        .any(|candidate| candidate == *requested)
}

fn safe_support_value(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

fn support_url_matches(requested: &url::Url, configured_origin: Option<&str>) -> bool {
    let Some(origin) = configured_origin.and_then(|value| allowed_external_url(value).ok()) else {
        return false;
    };
    if requested.origin() != origin.origin()
        || requested.path() != "/support"
        || requested.fragment().is_some()
    {
        return false;
    }
    let mut names = BTreeSet::new();
    requested.query_pairs().all(|(name, value)| {
        matches!(
            name.as_ref(),
            "appVersion" | "diagnosticCode" | "browserIntegration" | "requestId"
        ) && names.insert(name.into_owned())
            && safe_support_value(&value)
    })
}

fn support_link_for(code: &str, configured_origin: Option<&str>) -> Option<String> {
    let origin = allowed_external_url(configured_origin?).ok()?;
    let mut link = origin.join("/support").ok()?;
    link.set_fragment(None);
    link.query_pairs_mut()
        .clear()
        .append_pair("diagnosticCode", code);
    support_url_matches(&link, configured_origin).then(|| link.to_string())
}

pub fn support_report_link(code: &str) -> Option<String> {
    support_link_for(code, option_env!("VITE_SESAME_SITE_ORIGIN"))
}

#[tauri::command]
pub fn open_external_url(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, VaultState>,
    url: String,
    purpose: String,
) -> VaultResult<()> {
    if window.label() != "main" {
        return Err("This window cannot open external websites.".into());
    }
    let parsed = allowed_external_url(url.trim())?;
    match purpose.as_str() {
        SAVED_LOGIN_PURPOSE => {
            let session = state
                .session
                .lock()
                .map_err(|_| "Sesame could not read the vault session.".to_string())?;
            let session = session.as_ref().ok_or("Unlock your vault first.")?;
            let index = session.snapshot();
            let mut owned = false;
            for summary in &index.entries {
                let item = session.open_item(&summary.id)?;
                let crate::vault::TaggedItem::Login(entry) = &*item else {
                    return Err("That saved login no longer exists.".into());
                };
                if entry_owns_url(entry, &parsed) {
                    owned = true;
                    break;
                }
            }
            if !owned {
                return Err("That website is not attached to a saved login.".into());
            }
        }
        SUPPORT_PURPOSE => {
            if !support_url_matches(&parsed, option_env!("VITE_SESAME_SITE_ORIGIN")) {
                return Err("The Sesame support website is not configured for this build.".into());
            }
        }
        _ => return Err("That external website request is not supported.".into()),
    }
    app.opener()
        .open_url(parsed.as_str(), None::<&str>)
        .map_err(|_| "Sesame could not open that website.".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SITE: &str = "https://site.example.test";

    #[test]
    fn a_report_code_becomes_an_allowlisted_support_link() {
        let link = support_link_for("SD-7K2MQ-X9P4T", Some(SITE)).unwrap();
        assert_eq!(
            link,
            "https://site.example.test/support?diagnosticCode=SD-7K2MQ-X9P4T"
        );
        assert!(support_url_matches(
            &url::Url::parse(&link).unwrap(),
            Some(SITE)
        ));
    }

    #[test]
    fn no_support_link_is_made_without_a_site_or_for_an_unsafe_code() {
        assert_eq!(support_link_for("SD-7K2MQ-X9P4T", None), None);
        assert_eq!(
            support_link_for("SD-7K2MQ-X9P4T", Some("ftp://site.example.test")),
            None
        );
        for code in ["", "SD 7K2MQ", "SD-7K2MQ&appVersion=1", &"A".repeat(65)] {
            assert_eq!(support_link_for(code, Some(SITE)), None, "{code}");
        }
    }
}
