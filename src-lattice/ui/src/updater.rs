use crate::approval::{AvailableUpdate, UpdateState};

pub const ALLOWED_RELEASE_HOSTS: [&str; 3] = [
    "github.com",
    "release-assets.githubusercontent.com",
    "objects.githubusercontent.com",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateError {
    InvalidManifest(&'static str),
    DisallowedHost(&'static str),
}

impl std::fmt::Display for UpdateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidManifest(msg) | Self::DisallowedHost(msg) => f.write_str(msg),
        }
    }
}

impl std::error::Error for UpdateError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SemVer {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
}

impl SemVer {
    pub fn parse(raw: &str) -> Result<Self, UpdateError> {
        let trimmed = raw.trim().strip_prefix('v').unwrap_or(raw.trim());
        let mut parts = trimmed.split('.');
        let major = parts
            .next()
            .filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()))
            .and_then(|s| s.parse::<u64>().ok())
            .ok_or(UpdateError::InvalidManifest("Invalid release version."))?;
        let minor = parts
            .next()
            .filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()))
            .and_then(|s| s.parse::<u64>().ok())
            .ok_or(UpdateError::InvalidManifest("Invalid release version."))?;
        let patch = parts
            .next()
            .filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()))
            .and_then(|s| s.parse::<u64>().ok())
            .ok_or(UpdateError::InvalidManifest("Invalid release version."))?;
        if parts.next().is_some() {
            return Err(UpdateError::InvalidManifest("Invalid release version."));
        }
        Ok(Self {
            major,
            minor,
            patch,
        })
    }

    pub fn tuple(self) -> (u64, u64, u64) {
        (self.major, self.minor, self.patch)
    }
}

pub fn is_newer_version(current: &str, offered: &str) -> Result<bool, UpdateError> {
    let cur = SemVer::parse(current)?;
    let next = SemVer::parse(offered)?;
    Ok(next.tuple() > cur.tuple())
}

pub fn release_link(update_waiting: bool) -> (&'static str, &'static str) {
    if update_waiting {
        (
            "What's new",
            "https://github.com/usesesame/sesame-desktop/blob/main/CHANGELOG.md",
        )
    } else {
        (
            "Releases",
            "https://github.com/usesesame/sesame-desktop/releases",
        )
    }
}

impl AvailableUpdate {
    pub fn title(&self) -> String {
        let state = match self.state {
            UpdateState::Installed { .. } => "installed",
            _ => "available",
        };
        format!("Sesame {} is {state}", self.version)
    }

    pub fn message(&self) -> String {
        let next = match self.state {
            UpdateState::ByHand => {
                " Get it where you downloaded Sesame, or through your package manager."
            }
            UpdateState::Installable => "",
            UpdateState::Installed {
                browser_waits: false,
            } => " Quit and reopen Sesame to use it.",
            UpdateState::Installed {
                browser_waits: true,
            } => " Quit and reopen Sesame to use it and to reconnect your browser.",
        };
        format!("{}.{next}", self.title())
    }
}

pub fn validate_release_download_url(raw: &str) -> Result<String, UpdateError> {
    if raw.chars().any(char::is_control) {
        return Err(UpdateError::DisallowedHost(
            "Release URL cannot contain control characters.",
        ));
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_whitespace) {
        return Err(UpdateError::DisallowedHost(
            "Release URL cannot be empty or contain spaces.",
        ));
    }
    let Some(rest) = trimmed.strip_prefix("https://") else {
        return Err(UpdateError::DisallowedHost(
            "Release URL must use https://.",
        ));
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.is_empty() || authority.contains(['@', '\\', ':']) {
        return Err(UpdateError::DisallowedHost(
            "Release URL host cannot contain credentials, backslashes, or non-standard ports.",
        ));
    }
    let host_lower = authority.to_ascii_lowercase();
    if !ALLOWED_RELEASE_HOSTS.contains(&host_lower.as_str()) {
        return Err(UpdateError::DisallowedHost(
            "Release URL host is outside the pinned GitHub release allowlist.",
        ));
    }
    Ok(trimmed.to_owned())
}

#[cfg(test)]
mod tests;
