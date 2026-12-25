use std::collections::BTreeSet;

use crate::vault::VaultResult;

pub fn allowed_external_url(value: &str) -> VaultResult<url::Url> {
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

fn safe_support_value(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

pub fn support_url_matches(requested: &url::Url, configured_origin: Option<&str>) -> bool {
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

pub fn support_link_for(code: &str, configured_origin: Option<&str>) -> Option<String> {
    let origin = allowed_external_url(configured_origin?).ok()?;
    let mut link = origin.join("/support").ok()?;
    link.set_fragment(None);
    link.query_pairs_mut()
        .clear()
        .append_pair("diagnosticCode", code);
    support_url_matches(&link, configured_origin).then(|| link.to_string())
}

const ACCOUNT_PAGES: [(&str, &str); 2] = [("account", "/account"), ("billing", "/account/billing")];

pub fn sesame_page_url(page: &str, configured_origin: Option<&str>) -> Option<url::Url> {
    let path = ACCOUNT_PAGES
        .iter()
        .find(|(name, _)| *name == page)
        .map(|(_, path)| *path)?;
    let origin = allowed_external_url(configured_origin?).ok()?;
    if origin.scheme() != "https" {
        return None;
    }
    let link = origin.join(path).ok()?;
    (link.origin() == origin.origin()
        && link.path() == path
        && link.query().is_none()
        && link.fragment().is_none())
    .then_some(link)
}

const PROJECT_PAGES: [(&str, &str); 3] = [
    (
        "changelog",
        "https://github.com/usesesame/sesame-desktop/blob/main/CHANGELOG.md",
    ),
    (
        "releases",
        "https://github.com/usesesame/sesame-desktop/releases",
    ),
    ("source", "https://github.com/usesesame/sesame-desktop"),
];

pub fn project_page_url(page: &str) -> Option<url::Url> {
    PROJECT_PAGES
        .iter()
        .find(|(name, _)| *name == page)
        .and_then(|(_, link)| url::Url::parse(link).ok())
}
