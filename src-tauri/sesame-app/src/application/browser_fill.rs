use serde::Serialize;
use url::{Host, Url};

use crate::application::DesktopEffects;
use crate::browser_protocol::{CardFillFields, MAX_CREDENTIAL_FIELD_BYTES};
use crate::vault::imports::entry_from_input;
use crate::vault::storage::{commit_payload_change, payload_with_saved_login};
use crate::vault::util::unix_timestamp;
use crate::vault::{
    Card, LoginInput, MatchRule, SaveLoginResult, VaultEntry, VaultResult, VaultState,
};

use super::browser_fill_broker::{BrowserFillState, ConfirmedChoice, APPROVAL_BUSY};
use super::release_record::{browser_draft, record_in};
use crate::vault::release_record::Outcome;

const APPROVAL_GONE: &str = "That browser approval is no longer available.";
const APPROVAL_EXPIRED: &str = "That browser approval expired or is no longer available.";
pub const APPROVAL_TOO_SOON: &str = "approvalTooSoon";
pub const APPROVAL_TOO_SOON_MESSAGE: &str =
    "Wait a moment after Sesame comes forward, then approve again.";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NormalizedOrigin {
    scheme: &'static str,
    pub hostname: String,
    port: u16,
}

impl NormalizedOrigin {
    pub fn from_request(value: &str) -> Option<Self> {
        let url = Url::parse(value).ok()?;
        if url.path() != "/"
            || url.query().is_some()
            || url.fragment().is_some()
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return None;
        }
        Self::from_url(&url)
    }

    pub fn from_saved_url(value: &str) -> Option<Self> {
        if !sesame_core::util::has_url_scheme(value) {
            return None;
        }
        let url = sesame_core::util::saved_web_url(value)?;
        Self::from_url(&url)
    }

    fn from_url(url: &Url) -> Option<Self> {
        let host = url.host()?;
        let local_development_host = matches!(
            &host,
            Host::Domain(domain) if domain.eq_ignore_ascii_case("localhost")
        ) || matches!(&host, Host::Ipv4(address) if address.octets() == [127, 0, 0, 1])
            || matches!(&host, Host::Ipv6(address) if address.is_loopback());
        let scheme = match url.scheme() {
            "https" => "https",
            "http" if local_development_host => "http",
            _ => return None,
        };
        let hostname = match host {
            // A trailing-dot host is a distinct origin; reject it rather than silently matching.
            Host::Domain(domain) if domain.ends_with('.') => return None,
            Host::Domain(domain) => domain.to_ascii_lowercase(),
            Host::Ipv4(address) => address.to_string(),
            Host::Ipv6(address) => address.to_string(),
        };
        if hostname.is_empty() || hostname.len() > 253 || hostname.chars().any(char::is_control) {
            return None;
        }
        Some(Self {
            scheme,
            hostname,
            port: url.port_or_known_default()?,
        })
    }

    pub fn canonical(&self) -> String {
        let hostname = if self.hostname.contains(':') {
            format!("[{}]", self.hostname)
        } else {
            self.hostname.clone()
        };
        if (self.scheme == "https" && self.port == 443)
            || (self.scheme == "http" && self.port == 80)
        {
            format!("{}://{}", self.scheme, hostname)
        } else {
            format!("{}://{}:{}", self.scheme, hostname, self.port)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OriginMatchKind {
    Exact,
    WwwAlias,
    Site,
}

impl OriginMatchKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Exact => "exact",
            Self::WwwAlias => "wwwAlias",
            Self::Site => "site",
        }
    }
}

pub fn origin_match_kind(
    saved: &NormalizedOrigin,
    requested: &NormalizedOrigin,
) -> Option<OriginMatchKind> {
    if saved == requested {
        return Some(OriginMatchKind::Exact);
    }
    if saved.scheme != requested.scheme || saved.port != requested.port {
        return None;
    }

    let saved_without_www = saved.hostname.strip_prefix("www.");
    let requested_without_www = requested.hostname.strip_prefix("www.");
    let base = match (saved_without_www, requested_without_www) {
        (Some(saved_base), None) if saved_base == requested.hostname => saved_base,
        (None, Some(requested_base)) if saved.hostname == requested_base => requested_base,
        _ => return None,
    };
    // Do not apply this convenience rule to localhost or single-label hosts.
    base.contains('.').then_some(OriginMatchKind::WwwAlias)
}

pub fn registrable_domain(hostname: &str) -> Option<&str> {
    if !hostname.contains('.') || hostname.contains(':') {
        return None;
    }
    match Host::parse(hostname) {
        Ok(Host::Domain(domain)) if domain == hostname => psl::domain_str(hostname),
        _ => None,
    }
}

pub fn same_site(saved: &NormalizedOrigin, requested: &NormalizedOrigin) -> bool {
    saved.scheme == requested.scheme
        && saved.port == requested.port
        && registrable_domain(&saved.hostname)
            .zip(registrable_domain(&requested.hostname))
            .is_some_and(|(saved_site, requested_site)| saved_site == requested_site)
}

pub fn login_match(
    entry: &VaultEntry,
    requested: &NormalizedOrigin,
    allow_site: bool,
) -> Option<(OriginMatchKind, NormalizedOrigin)> {
    if entry.match_rule == MatchRule::Never {
        return None;
    }
    if let Some(saved) = NormalizedOrigin::from_saved_url(&entry.url) {
        if let Some(kind) = origin_match_kind(&saved, requested) {
            return Some((kind, saved));
        }
    }
    if !allow_site || entry.match_rule != MatchRule::Site {
        return None;
    }
    std::iter::once(&entry.url)
        .chain(entry.urls.iter())
        .filter_map(|url| NormalizedOrigin::from_saved_url(url))
        .find(|saved| same_site(saved, requested))
        .map(|saved| (OriginMatchKind::Site, saved))
}

pub const MAX_NEVER_SAVE_SITES: usize = 500;

pub fn never_save_origin(value: &str) -> Option<String> {
    NormalizedOrigin::from_request(value.trim()).map(|origin| origin.canonical())
}

pub fn never_saves(sites: &[String], origin: &NormalizedOrigin) -> bool {
    let canonical = origin.canonical();
    sites
        .iter()
        .any(|site| never_save_origin(site).as_deref() == Some(canonical.as_str()))
}

#[derive(Clone, Serialize, ts_rs::TS)]
#[ts(export, optional_fields)]
#[serde(rename_all = "camelCase")]
pub struct BrowserFillCandidate {
    pub id: String,
    pub title: String,
    pub username: String,
    /// Never crosses the pipe to the extension; only the desktop's own approval modal.
    pub email: String,
    pub saved_origin: String,
    #[ts(type = "'exact' | 'wwwAlias' | 'site'")]
    pub match_kind: &'static str,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CardFillCandidate {
    pub id: String,
    title: String,
    brand: String,
    pub last_four: String,
}

impl CardFillCandidate {
    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn brand(&self) -> &str {
        &self.brand
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserFillRequestEvent {
    pub approval_id: String,
    pub origin: String,
    pub hostname: String,
    pub candidates: Vec<BrowserFillCandidate>,
    pub expires_in_seconds: u64,
    pub expires_at_unix_ms: u64,
}

/// Display-safe save prompt: the captured password never appears, and `candidates` are exact-origin targets for `update` only.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserSaveRequestEvent {
    pub approval_id: String,
    pub origin: String,
    pub hostname: String,
    pub kind: &'static str,
    pub title: String,
    pub username: String,
    pub candidates: Vec<BrowserFillCandidate>,
    pub expires_in_seconds: u64,
    pub expires_at_unix_ms: u64,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserChangeRequestEvent {
    pub approval_id: String,
    pub origin: String,
    pub hostname: String,
    pub candidates: Vec<BrowserFillCandidate>,
    pub unconfirmed: Vec<String>,
    pub expires_in_seconds: u64,
    pub expires_at_unix_ms: u64,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserCreateRequestEvent {
    pub approval_id: String,
    pub origin: String,
    pub hostname: String,
    pub suggestions: Vec<String>,
    pub allow_username: bool,
    pub expires_in_seconds: u64,
    pub expires_at_unix_ms: u64,
}

/// Names only; identity values are read from the vault after the user picks.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IdentityFillCandidate {
    pub id: String,
    pub label: String,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserIdentityRequestEvent {
    pub approval_id: String,
    pub origin: String,
    pub hostname: String,
    pub requested_fields: Vec<String>,
    pub candidates: Vec<IdentityFillCandidate>,
    pub expires_in_seconds: u64,
    pub expires_at_unix_ms: u64,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserCardRequestEvent {
    pub approval_id: String,
    pub origin: String,
    pub hostname: String,
    pub requested_fields: Vec<String>,
    pub candidates: Vec<CardFillCandidate>,
    pub expires_in_seconds: u64,
    pub expires_at_unix_ms: u64,
}

/// Display fields only: neither the seed nor a derived code enters the prompt.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TotpFillCandidate {
    pub id: String,
    pub title: String,
    pub username: String,
    pub saved_origin: String,
    pub match_kind: &'static str,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserTotpRequestEvent {
    pub approval_id: String,
    pub origin: String,
    pub hostname: String,
    pub candidates: Vec<TotpFillCandidate>,
    pub expires_in_seconds: u64,
    pub expires_at_unix_ms: u64,
}

/// `new` versus `update`, decided by the extension from the page's own form structure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveKind {
    New,
    Update,
}

impl SaveKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::New => "new",
            Self::Update => "update",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "new" => Some(Self::New),
            "update" => Some(Self::Update),
            _ => None,
        }
    }
}

pub enum ApprovalDecision {
    Denied,
    InvalidSelection,
    Selected(String),
    Saved,
    Create(Option<String>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApprovalKind {
    Fill,
    Save,
    Identity,
    Card,
    Totp,
    Change,
    Create,
}

impl ApprovalKind {
    pub fn cancelled_event(self) -> &'static str {
        match self {
            Self::Fill => "browser-fill-cancelled",
            Self::Save => "browser-save-cancelled",
            Self::Identity => "browser-identity-cancelled",
            Self::Card => "browser-card-cancelled",
            Self::Totp => "browser-totp-cancelled",
            Self::Change => "browser-change-cancelled",
            Self::Create => "browser-create-cancelled",
        }
    }

    pub fn timeout_code(self) -> &'static str {
        match self {
            Self::Fill => "fill_timeout",
            Self::Save => "save_timeout",
            Self::Identity => "identity_timeout",
            Self::Card => "card_timeout",
            Self::Totp => "totp_timeout",
            Self::Change => "change_timeout",
            Self::Create => "create_timeout",
        }
    }

    pub fn connection_closed_code(self) -> &'static str {
        match self {
            Self::Fill => "fill_connection_closed",
            Self::Save => "save_connection_closed",
            Self::Identity => "identity_connection_closed",
            Self::Card => "card_connection_closed",
            Self::Totp => "totp_connection_closed",
            Self::Change => "change_connection_closed",
            Self::Create => "create_connection_closed",
        }
    }

    pub fn vault_changed_code(self) -> &'static str {
        match self {
            Self::Fill => "fill_vault_changed",
            Self::Save => "save_vault_changed",
            Self::Identity => "identity_vault_changed",
            Self::Card => "card_vault_changed",
            Self::Totp => "totp_vault_changed",
            Self::Change => "change_vault_changed",
            Self::Create => "create_vault_changed",
        }
    }
}

/// Held credential, returned only while the approval is still bound.
pub struct SavePayload {
    pub request_id: String,
    pub kind: SaveKind,
    pub title: String,
    pub username: String,
    pub password: zeroize::Zeroizing<String>,
    pub origin: String,
    pub epoch: u64,
    pub candidates: Vec<BrowserFillCandidate>,
}

pub fn resolve_browser_fill_in_state(
    state: &BrowserFillState,
    effects: &dyn DesktopEffects,
    approval_id: &str,
    login_id: Option<String>,
) -> VaultResult<ApprovalAnswer> {
    if approval_id.is_empty() || approval_id.len() > 64 {
        return Err(APPROVAL_GONE.into());
    }
    let decision = match login_id {
        Some(id) => match native_selection(state, effects, ApprovalKind::Fill, approval_id, id)? {
            Some(decision) => decision,
            None => return Ok(ApprovalAnswer::Waiting),
        },
        None => ApprovalDecision::Denied,
    };
    let denied = matches!(decision, ApprovalDecision::Denied);
    match state.decide(approval_id, decision) {
        Ok(()) => {
            effects.record_browser_host_registration(if denied {
                "fill_denied"
            } else {
                "fill_approved"
            });
            if denied {
                effects.emit_browser_approval_cancelled(ApprovalKind::Fill, approval_id, "denied");
            }
            Ok(if denied {
                ApprovalAnswer::Declined
            } else {
                ApprovalAnswer::Sent
            })
        }
        Err(error) => Err(rejected_decision(
            effects,
            ApprovalKind::Fill,
            approval_id,
            error,
        )),
    }
}

pub fn resolve_browser_change_in_state(
    state: &BrowserFillState,
    effects: &dyn DesktopEffects,
    approval_id: &str,
    login_id: Option<String>,
) -> VaultResult<ApprovalAnswer> {
    if approval_id.is_empty() || approval_id.len() > 64 {
        return Err(APPROVAL_GONE.into());
    }
    let decision = match login_id {
        Some(id) => {
            match native_selection(state, effects, ApprovalKind::Change, approval_id, id)? {
                Some(decision) => decision,
                None => return Ok(ApprovalAnswer::Waiting),
            }
        }
        None => ApprovalDecision::Denied,
    };
    let denied = matches!(decision, ApprovalDecision::Denied);
    match state.decide(approval_id, decision) {
        Ok(()) => {
            effects.record_browser_host_registration(if denied {
                "change_denied"
            } else {
                "change_approved"
            });
            if denied {
                effects.emit_browser_approval_cancelled(
                    ApprovalKind::Change,
                    approval_id,
                    "denied",
                );
            }
            Ok(if denied {
                ApprovalAnswer::Declined
            } else {
                ApprovalAnswer::Sent
            })
        }
        Err(error) => Err(rejected_decision(
            effects,
            ApprovalKind::Change,
            approval_id,
            error,
        )),
    }
}

pub fn is_control_or_format(character: char) -> bool {
    character.is_control()
        || matches!(
            character,
            '\u{00AD}'
                | '\u{0600}'..='\u{0605}'
                | '\u{061C}'
                | '\u{06DD}'
                | '\u{070F}'
                | '\u{0890}'..='\u{0891}'
                | '\u{08E2}'
                | '\u{180E}'
                | '\u{200B}'..='\u{200F}'
                | '\u{2028}'..='\u{202E}'
                | '\u{2060}'..='\u{2064}'
                | '\u{2066}'..='\u{206F}'
                | '\u{FEFF}'
                | '\u{FFF9}'..='\u{FFFB}'
                | '\u{110BD}'
                | '\u{110CD}'
                | '\u{13430}'..='\u{1343F}'
                | '\u{1BCA0}'..='\u{1BCA3}'
                | '\u{1D173}'..='\u{1D17A}'
                | '\u{E0001}'
                | '\u{E0020}'..='\u{E007F}'
        )
}

fn sanitize_create_username(raw: Option<String>) -> VaultResult<Option<String>> {
    let Some(raw) = raw else {
        return Ok(None);
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.chars().count() > 2_048
        || trimmed.len() > MAX_CREDENTIAL_FIELD_BYTES
        || trimmed.chars().any(is_control_or_format)
    {
        return Err("Enter a shorter email or username without control characters.".into());
    }
    Ok(Some(trimmed.to_string()))
}

pub fn resolve_browser_create_in_state(
    state: &BrowserFillState,
    effects: &dyn DesktopEffects,
    approval_id: &str,
    approved: bool,
    username: Option<String>,
) -> VaultResult<ApprovalAnswer> {
    if approval_id.is_empty() || approval_id.len() > 64 {
        return Err(APPROVAL_GONE.into());
    }
    let allows_username = state
        .pending_create_request()
        .filter(|event| event.approval_id == approval_id)
        .is_some_and(|event| event.allow_username);
    let chosen_username = if approved && allows_username {
        sanitize_create_username(username)?
    } else {
        None
    };
    let decision = if approved {
        match natively_confirmed(
            state,
            effects,
            ApprovalKind::Create,
            approval_id,
            ConfirmedChoice::Create(chosen_username.clone()),
        )? {
            NativeAnswer::Confirmed => ApprovalDecision::Create(chosen_username),
            NativeAnswer::NotConfirmed => return Ok(ApprovalAnswer::Waiting),
            NativeAnswer::LastNotConfirmed | NativeAnswer::NotOffered => ApprovalDecision::Denied,
        }
    } else {
        ApprovalDecision::Denied
    };
    let approved = matches!(decision, ApprovalDecision::Create(_));
    match state.decide(approval_id, decision) {
        Ok(()) => {
            effects.record_browser_host_registration(if approved {
                "create_approved"
            } else {
                "create_denied"
            });
            if !approved {
                effects.emit_browser_approval_cancelled(
                    ApprovalKind::Create,
                    approval_id,
                    "denied",
                );
            }
            Ok(if approved {
                ApprovalAnswer::Sent
            } else {
                ApprovalAnswer::Declined
            })
        }
        Err(error) => Err(rejected_decision(
            effects,
            ApprovalKind::Create,
            approval_id,
            error,
        )),
    }
}

/// `update` changes only the password of a broker-found candidate; the caller can never name a login outside that set.
pub fn resolve_browser_save_in_state(
    state: &BrowserFillState,
    vault: &VaultState,
    effects: &dyn DesktopEffects,
    approval_id: &str,
    approved: bool,
    selected_id: Option<String>,
) -> VaultResult<BrowserSaveAnswer> {
    if !approved {
        resolve_save(state, effects, approval_id, false)?;
        return Ok(BrowserSaveAnswer::declined());
    }

    ensure_save_approval_ready(state, approval_id)?;
    match natively_confirmed(
        state,
        effects,
        ApprovalKind::Save,
        approval_id,
        ConfirmedChoice::Save(selected_id.clone()),
    )? {
        NativeAnswer::Confirmed => {}
        NativeAnswer::NotConfirmed => return Ok(BrowserSaveAnswer::waiting()),
        NativeAnswer::LastNotConfirmed => {
            resolve_save(state, effects, approval_id, false)?;
            return Ok(BrowserSaveAnswer::declined());
        }
        NativeAnswer::NotOffered => return Err(CHOOSE_UPDATE_TARGET.into()),
    }

    let payload = save_payload(state, approval_id).ok_or(APPROVAL_EXPIRED)?;

    let save_result = match payload.kind {
        SaveKind::New => save_new_login(vault, payload),
        SaveKind::Update => save_login_update(vault, payload, selected_id),
    };

    match save_result {
        Ok(result) => {
            resolve_save(state, effects, approval_id, true)?;
            Ok(BrowserSaveAnswer {
                answer: ApprovalAnswer::Sent,
                saved: Some(result),
            })
        }
        Err(error) => {
            // Release the broker so the extension is not left waiting.
            state.mark_outcome(approval_id, Outcome::Withdrawn);
            let _ = resolve_save(state, effects, approval_id, false);
            Err(error)
        }
    }
}

pub fn never_save_browser_site_in_state(
    state: &BrowserFillState,
    vault: &VaultState,
    effects: &dyn DesktopEffects,
    approval_id: &str,
) -> VaultResult<Vec<String>> {
    if approval_id.is_empty() || approval_id.len() > 64 {
        return Err(APPROVAL_GONE.into());
    }
    ensure_save_approval_ready(state, approval_id)?;
    let (origin, epoch, request_id) = state
        .save_origin_if_bound(approval_id)
        .ok_or(APPROVAL_EXPIRED)?;
    let sites = add_never_save_site(vault, &origin.canonical(), Some((epoch, &request_id)));
    state.mark_outcome(approval_id, Outcome::NeverSave);
    let _ = resolve_save(state, effects, approval_id, false);
    sites
}

pub fn never_save_sites_in_state(vault: &VaultState) -> VaultResult<Vec<String>> {
    let session = vault
        .session
        .lock()
        .map_err(|_| "Sesame could not read the vault session.".to_string())?;
    let session = session.as_ref().ok_or("Unlock your vault first.")?;
    Ok(session.open_payload()?.never_save_sites.clone())
}

pub fn add_never_save_site_in_state(vault: &VaultState, origin: &str) -> VaultResult<Vec<String>> {
    add_never_save_site(vault, origin, None)
}

fn add_never_save_site(
    vault: &VaultState,
    origin: &str,
    approval_epoch: Option<(u64, &str)>,
) -> VaultResult<Vec<String>> {
    let origin =
        never_save_origin(origin).ok_or("Sesame can only skip saving for a website address.")?;
    change_never_save_sites(vault, approval_epoch, |sites| {
        if !sites.contains(&origin) {
            if sites.len() >= MAX_NEVER_SAVE_SITES {
                return Err("The list of sites Sesame never saves is full.".to_string());
            }
            sites.push(origin);
        }
        Ok(())
    })
}

pub fn remove_never_save_site_in_state(
    vault: &VaultState,
    origin: &str,
) -> VaultResult<Vec<String>> {
    let origin = origin.trim().to_string();
    change_never_save_sites(vault, None, |sites| {
        sites.retain(|site| *site != origin);
        Ok(())
    })
}

fn change_never_save_sites(
    vault: &VaultState,
    approval_epoch: Option<(u64, &str)>,
    change: impl FnOnce(&mut Vec<String>) -> VaultResult<()>,
) -> VaultResult<Vec<String>> {
    let mut session = vault
        .session
        .lock()
        .map_err(|_| "Sesame could not read the vault session.".to_string())?;
    let session = session
        .as_mut()
        .ok_or("Unlock your vault before changing this list.")?;
    if approval_epoch.is_some_and(|(epoch, _)| epoch != vault.session_epoch()) {
        return Err(APPROVAL_EXPIRED.into());
    }
    let current = session.open_payload()?;
    let mut next_payload = current.clone();
    change(&mut next_payload.never_save_sites)?;
    let sites = next_payload.never_save_sites.clone();
    if sites == current.never_save_sites {
        return Ok(sites);
    }
    commit_payload_change(session, next_payload)?;
    if let Some((_, request_id)) = approval_epoch {
        session.record_browser_write(vault, request_id);
    } else {
        vault.advance_session_epoch();
    }
    Ok(sites)
}

pub fn resolve_browser_identity_fill_in_state(
    state: &BrowserFillState,
    effects: &dyn DesktopEffects,
    approval_id: &str,
    identity_id: Option<String>,
) -> VaultResult<ApprovalAnswer> {
    if approval_id.is_empty() || approval_id.len() > 64 {
        return Err(APPROVAL_GONE.into());
    }
    let decision = match identity_id {
        Some(id) => {
            match native_selection(state, effects, ApprovalKind::Identity, approval_id, id)? {
                Some(decision) => decision,
                None => return Ok(ApprovalAnswer::Waiting),
            }
        }
        None => ApprovalDecision::Denied,
    };
    let denied = matches!(decision, ApprovalDecision::Denied);
    match state.decide(approval_id, decision) {
        Ok(()) => {
            effects.record_browser_host_registration(if denied {
                "identity_denied"
            } else {
                "identity_approved"
            });
            if denied {
                effects.emit_browser_approval_cancelled(
                    ApprovalKind::Identity,
                    approval_id,
                    "denied",
                );
            }
            Ok(if denied {
                ApprovalAnswer::Declined
            } else {
                ApprovalAnswer::Sent
            })
        }
        Err(error) => Err(rejected_decision(
            effects,
            ApprovalKind::Identity,
            approval_id,
            error,
        )),
    }
}

pub fn resolve_browser_card_fill_in_state(
    state: &BrowserFillState,
    effects: &dyn DesktopEffects,
    approval_id: &str,
    card_id: Option<String>,
) -> VaultResult<ApprovalAnswer> {
    if approval_id.is_empty() || approval_id.len() > 64 {
        return Err(APPROVAL_GONE.into());
    }
    let decision = match card_id {
        Some(id) => match native_selection(state, effects, ApprovalKind::Card, approval_id, id)? {
            Some(decision) => decision,
            None => return Ok(ApprovalAnswer::Waiting),
        },
        None => ApprovalDecision::Denied,
    };
    let denied = matches!(decision, ApprovalDecision::Denied);
    match state.decide(approval_id, decision) {
        Ok(()) => {
            effects.record_browser_host_registration(if denied {
                "card_denied"
            } else {
                "card_approved"
            });
            if denied {
                effects.emit_browser_approval_cancelled(ApprovalKind::Card, approval_id, "denied");
            }
            Ok(if denied {
                ApprovalAnswer::Declined
            } else {
                ApprovalAnswer::Sent
            })
        }
        Err(error) => Err(rejected_decision(
            effects,
            ApprovalKind::Card,
            approval_id,
            error,
        )),
    }
}

/// Every TOTP release needs its own approval; no grant is ever recorded.
pub fn resolve_browser_totp_fill_in_state(
    state: &BrowserFillState,
    effects: &dyn DesktopEffects,
    approval_id: &str,
    login_id: Option<String>,
) -> VaultResult<ApprovalAnswer> {
    if approval_id.is_empty() || approval_id.len() > 64 {
        return Err(APPROVAL_GONE.into());
    }
    let decision = match login_id {
        Some(id) => match native_selection(state, effects, ApprovalKind::Totp, approval_id, id)? {
            Some(decision) => decision,
            None => return Ok(ApprovalAnswer::Waiting),
        },
        None => ApprovalDecision::Denied,
    };
    let denied = matches!(decision, ApprovalDecision::Denied);
    match state.decide(approval_id, decision) {
        Ok(()) => {
            effects.record_browser_host_registration(if denied {
                "totp_denied"
            } else {
                "totp_approved"
            });
            if denied {
                effects.emit_browser_approval_cancelled(ApprovalKind::Totp, approval_id, "denied");
            }
            Ok(if denied {
                ApprovalAnswer::Declined
            } else {
                ApprovalAnswer::Sent
            })
        }
        Err(error) => Err(rejected_decision(
            effects,
            ApprovalKind::Totp,
            approval_id,
            error,
        )),
    }
}

/// Releases the approval after the vault commit succeeds or is declined.
fn resolve_save(
    state: &BrowserFillState,
    effects: &dyn DesktopEffects,
    approval_id: &str,
    approved: bool,
) -> VaultResult<()> {
    if approval_id.is_empty() || approval_id.len() > 64 {
        return Err(APPROVAL_GONE.into());
    }
    let decision = if approved {
        ApprovalDecision::Saved
    } else {
        ApprovalDecision::Denied
    };
    match state.decide(approval_id, decision) {
        Ok(()) => {
            effects.record_browser_host_registration(if approved {
                "save_approved"
            } else {
                "save_denied"
            });
            if !approved {
                effects.emit_browser_approval_cancelled(ApprovalKind::Save, approval_id, "denied");
            }
            Ok(())
        }
        Err(error) => Err(rejected_decision(
            effects,
            ApprovalKind::Save,
            approval_id,
            error,
        )),
    }
}

/// The approval stays registered; the caller must finish with `resolve_save` either way.
fn save_payload(state: &BrowserFillState, approval_id: &str) -> Option<SavePayload> {
    state.save_payload_if_bound(approval_id)
}

/// Re-verifies at commit time that the target still matches this origin under its current rule.
pub fn verify_update_target(
    entries: &[VaultEntry],
    origin_canonical: &str,
    target_id: &str,
) -> bool {
    let Some(origin) = NormalizedOrigin::from_request(origin_canonical) else {
        return false;
    };
    entries
        .iter()
        .any(|entry| entry.id == target_id && login_match(entry, &origin, true).is_some())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, ts_rs::TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub enum ApprovalAnswer {
    Sent,
    Declined,
    Waiting,
}

#[derive(Serialize, ts_rs::TS)]
#[ts(export, optional_fields)]
#[serde(rename_all = "camelCase")]
pub struct BrowserSaveAnswer {
    pub answer: ApprovalAnswer,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub saved: Option<SaveLoginResult>,
}

impl BrowserSaveAnswer {
    fn declined() -> Self {
        Self {
            answer: ApprovalAnswer::Declined,
            saved: None,
        }
    }

    fn waiting() -> Self {
        Self {
            answer: ApprovalAnswer::Waiting,
            saved: None,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum NativeAnswer {
    Confirmed,
    NotConfirmed,
    LastNotConfirmed,
    NotOffered,
}

fn natively_confirmed(
    state: &BrowserFillState,
    effects: &dyn DesktopEffects,
    kind: ApprovalKind,
    approval_id: &str,
    choice: ConfirmedChoice,
) -> VaultResult<NativeAnswer> {
    if approval_id.is_empty() || approval_id.len() > 64 {
        return Err(APPROVAL_GONE.into());
    }
    match state.begin_native_confirmation(approval_id, choice) {
        Ok((claim, prompt)) => {
            let last_prompt = claim.is_last_prompt();
            let confirmed = effects
                .confirm_natively(&prompt, &|| state.is_waiting_for_confirmation(approval_id))
                && claim.confirm();
            if confirmed {
                Ok(NativeAnswer::Confirmed)
            } else if !state.is_open(approval_id) {
                Err(rejected_decision(
                    effects,
                    kind,
                    approval_id,
                    "approvalExpired",
                ))
            } else if last_prompt {
                Ok(NativeAnswer::LastNotConfirmed)
            } else {
                Ok(NativeAnswer::NotConfirmed)
            }
        }
        Err("selectionNotOffered") => Ok(NativeAnswer::NotOffered),
        Err(error) => Err(rejected_decision(effects, kind, approval_id, error)),
    }
}

fn native_selection(
    state: &BrowserFillState,
    effects: &dyn DesktopEffects,
    kind: ApprovalKind,
    approval_id: &str,
    id: String,
) -> VaultResult<Option<ApprovalDecision>> {
    let answer = natively_confirmed(
        state,
        effects,
        kind,
        approval_id,
        ConfirmedChoice::Selected(id.clone()),
    )?;
    Ok(match answer {
        NativeAnswer::NotConfirmed => None,
        NativeAnswer::LastNotConfirmed => Some(ApprovalDecision::Denied),
        NativeAnswer::Confirmed | NativeAnswer::NotOffered => Some(ApprovalDecision::Selected(id)),
    })
}

const CHOOSE_UPDATE_TARGET: &str =
    "Choose which saved login this update belongs to before confirming.";

pub const APPROVAL_BUSY_MESSAGE: &str = "Sesame is already asking you about this request.";

fn rejected_decision(
    effects: &dyn DesktopEffects,
    kind: ApprovalKind,
    approval_id: &str,
    error: &str,
) -> String {
    if error == APPROVAL_TOO_SOON {
        return APPROVAL_TOO_SOON_MESSAGE.to_string();
    }
    if error == APPROVAL_BUSY {
        return APPROVAL_BUSY_MESSAGE.to_string();
    }
    effects.emit_browser_approval_cancelled(kind, approval_id, "expired");
    APPROVAL_EXPIRED.to_string()
}

fn ensure_save_approval_ready(state: &BrowserFillState, approval_id: &str) -> VaultResult<()> {
    state.require_ready(approval_id).map_err(|error| {
        if error == APPROVAL_TOO_SOON {
            APPROVAL_TOO_SOON_MESSAGE.to_string()
        } else {
            APPROVAL_EXPIRED.to_string()
        }
    })
}

const NEVER_SAVE_SITE: &str = "Sesame never saves logins for this site.";

fn save_new_login(vault: &VaultState, payload: SavePayload) -> VaultResult<SaveLoginResult> {
    let origin = NormalizedOrigin::from_request(&payload.origin).ok_or(APPROVAL_EXPIRED)?;
    let input = LoginInput {
        urls: Vec::new(),
        tags: Vec::new(),
        id: None,
        title: payload.title,
        url: payload.origin,
        username: payload.username,
        email: String::new(),
        password: payload.password.to_string(),
        folder: String::new(),
        folder_id: None,
        totp: None,
        backup_codes: Vec::new(),
        keep_backup_codes: false,
        recovery_email: String::new(),
        recovery_phone: String::new(),
        recovery_not_applicable: false,
        notes: String::new(),
        match_rule: None,
        custom_fields: None,
        kept_secrets: None,
    };
    let entry = entry_from_input(input)?;
    let entry_id = entry.id.clone();
    let mut session = vault
        .session
        .lock()
        .map_err(|_| "Sesame could not read the vault session.".to_string())?;
    let session = session
        .as_mut()
        .ok_or("Unlock your vault before saving a login.".to_string())?;
    if vault.session_epoch() != payload.epoch {
        return Err(
            "The vault changed while this approval was open. Ask the browser to save again."
                .to_string(),
        );
    }
    let current = session.open_payload()?;
    if never_saves(&current.never_save_sites, &origin) {
        return Err(NEVER_SAVE_SITE.to_string());
    }
    let mut next_payload = current.clone();
    next_payload.entries.push(entry);
    commit_payload_change(session, next_payload)?;
    session.record_browser_write(vault, &payload.request_id);
    record_in(
        vault,
        Some(session),
        browser_draft(ApprovalKind::Save, Outcome::Saved, &origin.hostname)
            .item(&entry_id, "login")
            .fields(["username", "password"]),
    );
    Ok(SaveLoginResult {
        id: entry_id,
        snapshot: session.snapshot(),
    })
}

/// Changes only the password; the outgoing value is captured to history first.
fn save_login_update(
    vault: &VaultState,
    payload: SavePayload,
    selected_id: Option<String>,
) -> VaultResult<SaveLoginResult> {
    let target_id = selected_id
        .filter(|id| {
            payload
                .candidates
                .iter()
                .any(|candidate| candidate.id == *id)
        })
        .ok_or_else(|| CHOOSE_UPDATE_TARGET.to_string())?;

    let mut session = vault
        .session
        .lock()
        .map_err(|_| "Sesame could not read the vault session.".to_string())?;
    let session = session
        .as_mut()
        .ok_or("Unlock your vault before saving a login.".to_string())?;
    if vault.session_epoch() != payload.epoch {
        return Err(
            "The vault changed while this approval was open. Ask the browser to save again."
                .to_string(),
        );
    }
    // Re-verified under the lock: still exactly this origin's saved login.
    let current = session.open_payload()?;
    if NormalizedOrigin::from_request(&payload.origin)
        .is_none_or(|origin| never_saves(&current.never_save_sites, &origin))
    {
        return Err(NEVER_SAVE_SITE.to_string());
    }
    if !verify_update_target(&current.entries, &payload.origin, &target_id) {
        return Err("That saved login no longer matches this site.".to_string());
    }

    let updated = current
        .entries
        .iter()
        .find(|entry| entry.id == target_id)
        .cloned()
        .ok_or("That saved login no longer exists.")?;
    let next_payload = payload_with_saved_login(
        &current,
        updated,
        Some(payload.password.to_string()),
        unix_timestamp(),
    )?;
    commit_payload_change(session, next_payload)?;
    session.record_browser_write(vault, &payload.request_id);
    if let Some(origin) = NormalizedOrigin::from_request(&payload.origin) {
        record_in(
            vault,
            Some(session),
            browser_draft(ApprovalKind::Save, Outcome::Updated, &origin.hostname)
                .item(&target_id, "login")
                .field("password"),
        );
    }
    Ok(SaveLoginResult {
        id: target_id,
        snapshot: session.snapshot(),
    })
}

pub fn card_candidate(card: &Card) -> CardFillCandidate {
    let digits = card
        .number
        .chars()
        .filter(char::is_ascii_digit)
        .collect::<String>();
    let last_four = digits
        .chars()
        .rev()
        .take(4)
        .collect::<String>()
        .chars()
        .rev()
        .collect();
    CardFillCandidate {
        id: card.id.clone(),
        title: bounded_display(&card.title, 128),
        brand: bounded_display(&card.brand, 64),
        last_four,
    }
}

pub fn card_supports_fields(card: &Card, requested: &[String]) -> bool {
    requested.iter().all(|field| match field.as_str() {
        "cardholderName" => {
            !card.cardholder_name.is_empty()
                && card.cardholder_name.len() <= MAX_CREDENTIAL_FIELD_BYTES
        }
        "number" => !card.number.is_empty() && card.number.len() <= MAX_CREDENTIAL_FIELD_BYTES,
        "expiryMonth" => {
            !card.expiry_month.is_empty() && card.expiry_month.len() <= MAX_CREDENTIAL_FIELD_BYTES
        }
        "expiryYear" => {
            !card.expiry_year.is_empty() && card.expiry_year.len() <= MAX_CREDENTIAL_FIELD_BYTES
        }
        "securityCode" => {
            !card.security_code.is_empty() && card.security_code.len() <= MAX_CREDENTIAL_FIELD_BYTES
        }
        _ => false,
    })
}

pub fn selected_card_fields(card: &Card, requested: &[String]) -> CardFillFields {
    let mut fields = CardFillFields::default();
    for key in requested {
        match key.as_str() {
            "cardholderName" => fields.cardholder_name = Some(card.cardholder_name.clone()),
            "number" => fields.number = Some(card.number.clone()),
            "expiryMonth" => fields.expiry_month = Some(card.expiry_month.clone()),
            "expiryYear" => fields.expiry_year = Some(card.expiry_year.clone()),
            "securityCode" => fields.security_code = Some(card.security_code.clone()),
            _ => {}
        }
    }
    fields
}

pub fn bounded_display(value: &str, max_chars: usize) -> String {
    value.chars().take(max_chars).collect()
}
