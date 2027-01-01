//! Quick access searches every saved item and hands back one field at a time.
//! Search results carry titles and non-secret detail only; a stored value
//! crosses back solely for the field the person just chose.

use std::cmp::Reverse;

use serde::Serialize;
use sesame_core::secret_fields::secret_keys;
use zeroize::Zeroizing;

use crate::application::release::require_secret_read_presence_in_session;
use crate::application::release_record::record;
use crate::application::DesktopEffects;
use crate::release::ReleasePresence;
use crate::vault::release_record::{EntryKind, Outcome, ReleaseDraft};
use crate::vault::snapshot::current_totp;
use crate::vault::util::initials_for;
use crate::vault::{Identity, TaggedItem, VaultResult, VaultState};

pub(super) const QUICK_ACCESS_WINDOW: &str = "quick-access";
pub(super) const QUICK_ACCESS_RESULT_LIMIT: usize = 8;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuickAccessStatus {
    pub(super) exists: bool,
    pub(super) unlocked: bool,
}

#[derive(Serialize, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct QuickAccessAction {
    pub field: &'static str,
    pub label: &'static str,
    pub guarded: bool,
}

#[derive(Serialize, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct QuickAccessItem {
    pub id: String,
    pub kind: &'static str,
    pub title: String,
    /// Never a stored secret: a domain, an SSID, a card brand, a product name.
    pub subtitle: String,
    pub initials: String,
    pub actions: Vec<QuickAccessAction>,
}

pub fn require_quick_access(window_label: &str) -> VaultResult<()> {
    if window_label == QUICK_ACCESS_WINDOW {
        Ok(())
    } else {
        Err("That command is available only from quick access.".into())
    }
}

pub fn quick_access_status_in_state(
    state: &VaultState,
    effects: &dyn DesktopEffects,
) -> VaultResult<QuickAccessStatus> {
    let unlocked = state
        .session
        .lock()
        .map_err(|_| "Sesame could not read the vault state.".to_string())?
        .is_some();
    Ok(QuickAccessStatus {
        exists: effects.vault_path()?.exists(),
        unlocked,
    })
}

pub fn search_quick_access_items_in_state(
    state: &VaultState,
    query: &str,
) -> VaultResult<Vec<QuickAccessItem>> {
    let session = state
        .session
        .lock()
        .map_err(|_| "Sesame could not read the vault session.".to_string())?;
    let session = session
        .as_ref()
        .ok_or("Unlock your vault in Sesame first.")?;
    let index = session.snapshot();
    let query = query.to_lowercase();
    let words: Vec<&str> = query.split_whitespace().collect();
    let mut found = Vec::new();
    for id in index
        .entries
        .iter()
        .map(|item| item.id.as_str())
        .chain(index.items.iter().map(|item| item.id.as_str()))
    {
        let item = session.open_item(id)?;
        if words.iter().all(|word| quick_access_matches(&item, word)) {
            let title = item.metadata().item_title().to_lowercase();
            let outside_title = words.iter().filter(|word| !title.contains(**word)).count();
            let last_used = Reverse(item.metadata().item_last_used_at());
            found.push(((outside_title, last_used, title), quick_access_item(&item)));
        }
    }
    found.sort_by(|(left, _), (right, _)| left.cmp(right));
    found.truncate(QUICK_ACCESS_RESULT_LIMIT);
    Ok(found.into_iter().map(|(_, item)| item).collect())
}

pub fn copy_quick_access_field_in_state(
    state: &VaultState,
    presence: &ReleasePresence,
    effects: &dyn DesktopEffects,
    id: &str,
    field: &str,
    clear_after_ms: Option<u64>,
) -> VaultResult<u64> {
    let value = quick_access_field_in_state(state, presence, id, field)?;
    let copied = effects.copy_secret(value, clear_after_ms)?;
    record_quick_access(state, id, field);
    Ok(copied)
}

pub fn quick_access_field_in_state(
    state: &VaultState,
    presence: &ReleasePresence,
    id: &str,
    field: &str,
) -> VaultResult<Zeroizing<String>> {
    authorized_value(state, presence, id, field).map(|(value, _)| value)
}

pub fn copy_quick_access_with(
    state: &VaultState,
    presence: &ReleasePresence,
    id: &str,
    field: &str,
    copy: impl FnOnce(&str, Option<std::time::Instant>) -> VaultResult<u64>,
) -> VaultResult<u64> {
    let (value, expiry) = authorized_value(state, presence, id, field)?;
    let copied = copy(&value, expiry)?;
    record_quick_access(state, id, field);
    Ok(copied)
}

fn authorized_value(
    state: &VaultState,
    presence: &ReleasePresence,
    id: &str,
    field: &str,
) -> VaultResult<(Zeroizing<String>, Option<std::time::Instant>)> {
    let session = state
        .session
        .lock()
        .map_err(|_| "Sesame could not read the vault session.".to_string())?;
    let session = session
        .as_ref()
        .ok_or("Unlock your vault in Sesame first.")?;
    let item = session.open_item(id.trim())?;
    let action = quick_access_actions(&item)
        .into_iter()
        .find(|action| action.field == field.trim())
        .ok_or("Quick access cannot copy that field for this item.")?;
    if action.guarded {
        require_secret_read_presence_in_session(state, session, presence)?;
    }
    if let (TaggedItem::Login(entry), "totp") = (&*item, action.field) {
        let start = std::time::Instant::now();
        let (code, remaining, _) = entry
            .totp
            .as_deref()
            .and_then(current_totp)
            .ok_or("This login has no current code.")?;
        let expires = start + std::time::Duration::from_secs(remaining.saturating_sub(1));
        return Ok((Zeroizing::new(code), Some(expires)));
    }
    quick_access_value(&item, action.field)
        .map(|value| (Zeroizing::new(value), None))
        .ok_or_else(|| "Nothing is saved in that field for this item.".to_string())
}

fn record_quick_access(state: &VaultState, id: &str, field: &str) {
    let id = id.trim();
    let kind = state
        .session
        .lock()
        .ok()
        .and_then(|session| {
            session
                .as_ref()
                .and_then(|session| session.open_item(id).ok())
                .map(|item| item.kind().to_string())
        })
        .unwrap_or_default();
    record(
        state,
        ReleaseDraft::new(EntryKind::QuickAccess, Outcome::Released)
            .item(id, &kind)
            .field(field.trim()),
    );
}

pub fn open_quick_access_item_in_state(state: &VaultState, id: &str) -> VaultResult<String> {
    let id = id.trim().to_string();
    {
        let session = state
            .session
            .lock()
            .map_err(|_| "Sesame could not read the vault session.".to_string())?;
        let session = session
            .as_ref()
            .ok_or("Unlock your vault in Sesame first.")?;
        session.open_item(&id)?;
    }
    Ok(id)
}

pub(super) fn quick_access_item(item: &TaggedItem) -> QuickAccessItem {
    let actions = quick_access_actions(item);
    let preview = item.preview();
    QuickAccessItem {
        id: item.id().to_string(),
        kind: item.kind(),
        initials: initials_for(&preview.title),
        title: preview.title,
        subtitle: preview.detail.unwrap_or_default(),
        actions,
    }
}

pub(super) fn quick_access_matches(item: &TaggedItem, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    let metadata = item.metadata();
    if metadata.item_title().to_lowercase().contains(needle)
        || metadata
            .item_tags()
            .iter()
            .any(|tag| tag.to_lowercase().contains(needle))
    {
        return true;
    }
    // Only fields already safe to print in a result row take part in matching.
    let searchable: Vec<&str> = match item {
        TaggedItem::Login(entry) => vec![
            entry.username.as_str(),
            entry.email.as_str(),
            entry.url.as_str(),
        ],
        TaggedItem::Identity(identity) => {
            vec![identity.full_name.as_str(), identity.email.as_str()]
        }
        TaggedItem::Card(card) => vec![card.brand.as_str(), card.cardholder_name.as_str()],
        TaggedItem::WifiNetwork(network) => vec![network.ssid.as_str()],
        TaggedItem::SshKey(key) => vec![key.key_type.as_str()],
        TaggedItem::SoftwareLicense(license) => vec![license.product_name.as_str()],
        TaggedItem::Document(document) => vec![document.document_type.as_str()],
        TaggedItem::SecureNote(_) | TaggedItem::CustomRecord(_) => Vec::new(),
    };
    searchable
        .iter()
        .any(|field| field.to_lowercase().contains(needle))
}

fn action(item: &TaggedItem, field: &'static str, label: &'static str) -> QuickAccessAction {
    QuickAccessAction {
        field,
        label,
        guarded: secret_keys(item).iter().any(|key| key == field),
    }
}

/// A field absent here cannot be copied, whatever the caller asks for.
pub(super) fn quick_access_actions(item: &TaggedItem) -> Vec<QuickAccessAction> {
    let mut actions = Vec::new();
    match item {
        TaggedItem::Login(entry) => {
            if !entry.password.is_empty() {
                actions.push(action(item, "password", "Copy password"));
            }
            if !entry.username.is_empty() {
                actions.push(action(item, "username", "Copy username"));
            }
            if entry.totp.as_deref().is_some_and(|totp| !totp.is_empty()) {
                actions.push(action(item, "totp", "Copy 2FA code"));
            }
        }
        TaggedItem::Card(card) => {
            if !card.number.is_empty() {
                actions.push(action(item, "number", "Copy card number"));
            }
            if !card.expiry_month.is_empty() || !card.expiry_year.is_empty() {
                actions.push(action(item, "expiry", "Copy expiry"));
            }
            if !card.security_code.is_empty() {
                actions.push(action(item, "securityCode", "Copy security code"));
            }
        }
        TaggedItem::WifiNetwork(network) => {
            if !network.password.is_empty() {
                actions.push(action(item, "password", "Copy Wi-Fi password"));
            }
        }
        TaggedItem::SoftwareLicense(license) => {
            if !license.license_key.is_empty() {
                actions.push(action(item, "licenseKey", "Copy licence key"));
            }
        }
        TaggedItem::Identity(identity) => {
            for (field, label) in [
                ("fullName", "Copy full name"),
                ("email", "Copy email"),
                ("phone", "Copy phone"),
                ("address", "Copy address"),
            ] {
                if identity_field(identity, field).is_some() {
                    actions.push(action(item, field, label));
                }
            }
        }
        TaggedItem::SshKey(key) => {
            if !key.public_key.is_empty() {
                actions.push(action(item, "publicKey", "Copy public key"));
            }
            if !key.private_key.is_empty() {
                actions.push(action(item, "privateKey", "Copy private key"));
            }
        }
        // Contents stay in Sesame; a search window is the wrong place to read them.
        TaggedItem::SecureNote(_) | TaggedItem::Document(_) | TaggedItem::CustomRecord(_) => {
            actions.push(action(item, "open", "Open in Sesame"));
        }
    }
    actions
}

fn identity_field(identity: &Identity, field: &str) -> Option<String> {
    let value = match field {
        "fullName" => identity.full_name.clone(),
        "email" => identity.email.clone(),
        "phone" => identity.phone.clone(),
        "address" => [
            identity.address_line1.as_str(),
            identity.address_line2.as_str(),
            identity.city.as_str(),
            identity.region.as_str(),
            identity.postal_code.as_str(),
            identity.country.as_str(),
        ]
        .iter()
        .map(|part| part.trim())
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(", "),
        _ => String::new(),
    };
    (!value.trim().is_empty()).then_some(value)
}

fn quick_access_value(item: &TaggedItem, field: &str) -> Option<String> {
    let value = match (item, field) {
        (TaggedItem::Login(entry), "password") => entry.password.clone(),
        (TaggedItem::Login(entry), "username") => entry.username.clone(),
        (TaggedItem::Card(card), "number") => card.number.clone(),
        (TaggedItem::Card(card), "expiry") => {
            format!("{}/{}", card.expiry_month.trim(), card.expiry_year.trim())
        }
        (TaggedItem::Card(card), "securityCode") => card.security_code.clone(),
        (TaggedItem::WifiNetwork(network), "password") => network.password.clone(),
        (TaggedItem::SoftwareLicense(license), "licenseKey") => license.license_key.clone(),
        (TaggedItem::Identity(identity), field) => identity_field(identity, field)?,
        (TaggedItem::SshKey(key), "publicKey") => key.public_key.clone(),
        (TaggedItem::SshKey(key), "privateKey") => key.private_key.clone(),
        _ => String::new(),
    };
    (!value.trim().is_empty()).then_some(value)
}
