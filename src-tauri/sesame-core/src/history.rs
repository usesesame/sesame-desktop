//! Local item history: prior versions captured before a save overwrote an item.
//! Distinct from `vault::trash`: trash recovers a deleted item, history recovers an edited one.

use crate::secret_fields::SecretSlots;
use crate::types::{
    HistoryEntry, HistoryOperation, HistorySummary, ItemPreview, TaggedItem, VaultPayload,
};
use crate::util::{random_id, unix_timestamp};
use crate::VaultResult;
use std::collections::HashMap;
use zeroize::{Zeroize, Zeroizing};

pub const HISTORY_RETENTION_SECONDS: u64 = 30 * 24 * 60 * 60;

/// Cap bounds growth from repeated saves, which the time cutoff alone does not.
pub const MAX_VERSIONS_PER_ITEM: usize = 20;

/// Capture and replacement land in one atomic `commit_payload_change`.
pub fn capture_history(payload: &mut VaultPayload, item: TaggedItem) {
    capture_history_for_operation(payload, item, HistoryOperation::Edit);
}

fn capture_history_for_operation(
    payload: &mut VaultPayload,
    mut item: TaggedItem,
    operation: HistoryOperation,
) {
    if let TaggedItem::Document(document) = &mut item {
        document.attachments.clear();
    }
    payload.history.push(HistoryEntry {
        id: random_id(),
        item,
        captured_at: unix_timestamp(),
        operation,
    });
    prune_expired_history(payload);
}

fn visit_history_secrets(item: &mut TaggedItem, mut visit: impl FnMut(&str, &str)) {
    item.visit_secrets(&mut |slot, value| visit(slot, value));
    if let TaggedItem::Login(login) = item {
        if let Some(seed) = &login.totp {
            visit("totp", seed);
        }
        for (index, code) in login.backup_codes.iter().enumerate() {
            visit(&format!("backup:{index}"), code);
        }
        for passkey in &login.passkeys {
            visit(
                &format!("passkey:{}", passkey.credential_id),
                &passkey.private_key,
            );
        }
    }
}

fn live_secrets(payload: &VaultPayload, id: &str) -> HashMap<String, Zeroizing<String>> {
    let mut secrets = HashMap::new();
    if let Some(mut item) = payload.active_item(id) {
        visit_history_secrets(&mut item, |slot, value| {
            if !value.is_empty() {
                secrets.insert(slot.to_owned(), Zeroizing::new(value.to_owned()));
            }
        });
    }
    secrets
}

pub fn prune_expired_history(payload: &mut VaultPayload) {
    let cutoff = unix_timestamp().saturating_sub(HISTORY_RETENTION_SECONDS);
    payload.history.retain(|entry| entry.captured_at > cutoff);

    let mut counts = HashMap::new();
    let mut live = HashMap::new();
    // Newest first, so the entries counted past the cap are the oldest ones.
    let mut ordered: Vec<usize> = (0..payload.history.len()).collect();
    ordered.sort_by(|&left, &right| {
        payload.history[right]
            .captured_at
            .cmp(&payload.history[left].captured_at)
            .then_with(|| right.cmp(&left))
    });
    let mut keep = vec![false; payload.history.len()];
    for index in ordered {
        let entry = &payload.history[index];
        let key = (entry.item.kind(), entry.item.id().to_string());
        let count = counts.entry(key).or_insert(0);
        if *count < MAX_VERSIONS_PER_ITEM {
            keep[index] = true;
            *count += 1;
            continue;
        }
        let id = entry.item.id();
        let current = live
            .entry(id.to_owned())
            .or_insert_with(|| live_secrets(payload, id));
        visit_history_secrets(&mut payload.history[index].item, |slot, value| {
            if !value.is_empty() && current.get(slot).map(|v| v.as_str()) != Some(value) {
                keep[index] = true;
            }
        });
    }
    let mut kept = keep.into_iter();
    payload.history.retain(|_| kept.next().unwrap_or(false));
}

/// Bookkeeping the person did not change, so it never reads as an edit.
const UNCHANGED_BY_HAND: &[&str] = &[
    "id",
    "createdAt",
    "updatedAt",
    "revision",
    "passwordUpdatedAt",
    "lastUsedAt",
    "importSource",
    "recoveryNotApplicable",
];

fn item_value(item: &TaggedItem) -> serde_json::Value {
    let value = match item {
        TaggedItem::Login(item) => serde_json::to_value(item),
        TaggedItem::Identity(item) => serde_json::to_value(item),
        TaggedItem::SecureNote(item) => serde_json::to_value(item),
        TaggedItem::Card(item) => serde_json::to_value(item),
        TaggedItem::WifiNetwork(item) => serde_json::to_value(item),
        TaggedItem::SshKey(item) => serde_json::to_value(item),
        TaggedItem::SoftwareLicense(item) => serde_json::to_value(item),
        TaggedItem::Document(item) => serde_json::to_value(item),
        TaggedItem::CustomRecord(item) => serde_json::to_value(item),
    };
    value.unwrap_or(serde_json::Value::Null)
}

/// camelCase key to the words someone would use for the field.
fn field_label(key: &str) -> String {
    match key {
        "url" | "urls" => return "website".to_string(),
        "totp" => return "2FA code".to_string(),
        "backupCodes" => return "backup codes".to_string(),
        "securityCode" => return "security code".to_string(),
        "ssid" => return "network name".to_string(),
        "keyType" => return "key type".to_string(),
        "privateKey" => return "private key".to_string(),
        "publicKey" => return "public key".to_string(),
        "legacyFields" => return "imported fields".to_string(),
        "matchRule" => return "browser filling".to_string(),
        "favourite" => return "favourite".to_string(),
        _ => {}
    }
    let mut label = String::new();
    for character in key.chars() {
        if character.is_ascii_uppercase() {
            label.push(' ');
            label.push(character.to_ascii_lowercase());
        } else {
            label.push(character);
        }
    }
    label
}

/// Names the fields that differ, so a version can be told apart without opening
/// it. Compares serialized values, so a field added later is covered by default
/// rather than silently missing from the list. Values never leave Rust.
fn changed_fields(previous_item: &TaggedItem, successor_item: &TaggedItem) -> Vec<String> {
    let (previous, successor) = (item_value(previous_item), item_value(successor_item));
    let (Some(previous), Some(successor)) = (previous.as_object(), successor.as_object()) else {
        return Vec::new();
    };
    let mut keys: Vec<&String> = previous.keys().chain(successor.keys()).collect();
    keys.sort();
    keys.dedup();
    let mut changed = Vec::new();
    for key in keys {
        if UNCHANGED_BY_HAND.contains(&key.as_str()) {
            continue;
        }
        if previous.get(key) != successor.get(key) {
            let label = field_label(key);
            if !changed.contains(&label) {
                changed.push(label);
            }
        }
    }
    if let (TaggedItem::SecureNote(previous), TaggedItem::SecureNote(successor)) =
        (previous_item, successor_item)
    {
        let content = field_label("content");
        if previous.locked != successor.locked && !changed.contains(&content) {
            changed.push(content);
        }
    }
    changed
}

pub fn history_summaries(payload: &VaultPayload) -> Vec<HistorySummary> {
    let cutoff = unix_timestamp().saturating_sub(HISTORY_RETENTION_SECONDS);
    let mut live: Vec<TaggedItem> = payload.item_views();
    let mut entries: Vec<&HistoryEntry> = payload
        .history
        .iter()
        .filter(|entry| entry.captured_at > cutoff)
        .collect();
    entries.sort_by_key(|entry| std::cmp::Reverse(entry.captured_at));

    let mut summaries = Vec::with_capacity(entries.len());
    for (index, entry) in entries.iter().enumerate() {
        let item_id = entry.item.id().to_string();
        // The newer neighbour for this same item, if this is not the newest one.
        let successor = entries[..index]
            .iter()
            .rev()
            .find(|candidate| candidate.item.id() == entry.item.id())
            .map(|candidate| &candidate.item)
            .or_else(|| {
                live.iter()
                    .find(|candidate| candidate.id() == entry.item.id())
            });
        summaries.push(HistorySummary {
            id: entry.id.clone(),
            item_id,
            kind: entry.item.kind().to_string(),
            captured_at: entry.captured_at,
            operation: entry.operation,
            changed: successor
                .map(|successor| changed_fields(&entry.item, successor))
                .unwrap_or_default(),
        });
    }
    live.zeroize();
    summaries
}

/// Non-secret preview for one explicitly chosen version; never part of the bulk summaries.
pub fn history_version_preview(
    payload: &VaultPayload,
    history_id: &str,
) -> VaultResult<ItemPreview> {
    let cutoff = unix_timestamp().saturating_sub(HISTORY_RETENTION_SECONDS);
    payload
        .history
        .iter()
        .filter(|entry| entry.captured_at > cutoff)
        .find(|entry| entry.id == history_id)
        .map(|entry| entry.item.preview())
        .ok_or_else(|| "That version is no longer available.".to_string())
}

const NOT_ACTIVE: &str = "Restore the item from trash first, then choose a version to restore.";

/// Restore is reversible like an edit: the current state is captured first; a deleted item's version is refused.
pub fn restore_version(
    payload: &VaultPayload,
    history_id: &str,
) -> VaultResult<(VaultPayload, String)> {
    let mut next = payload.clone();
    let mut entry = next
        .history
        .iter()
        .find(|entry| entry.id == history_id)
        .cloned()
        .ok_or("That version is no longer available.")?;
    let restored_id = entry.item.id().to_string();
    let now = unix_timestamp();

    let previous = next.take_active_item(&restored_id).ok_or(NOT_ACTIVE)?;
    let mut restored = entry.item.restored_over(&previous, now)?;
    next.insert_active_item(&mut restored)?;
    capture_history_for_operation(&mut next, previous, HistoryOperation::Restore);
    Ok((next, restored_id))
}

#[cfg(test)]
mod change_tests {
    use super::*;
    use crate::types::{Card, VaultEntry};

    fn login(password: &str, username: &str) -> TaggedItem {
        let mut entry = VaultEntry::default();
        entry.id = "one".to_string();
        entry.title = "Example".to_string();
        entry.password = password.to_string();
        entry.username = username.to_string();
        TaggedItem::Login(entry)
    }

    #[test]
    fn document_history_keeps_no_attachment_bytes_and_restore_keeps_live_ones() {
        use crate::types::{Attachment, DocumentMetadata};

        fn document(attachments: Vec<Attachment>) -> DocumentMetadata {
            let mut document = DocumentMetadata::default();
            document.id = "doc".to_string();
            document.title = "Passport".to_string();
            document.attachments = attachments;
            document
        }

        let attachment = Attachment {
            id: "a1".to_string(),
            filename: "scan.png".to_string(),
            content_type: "image/png".to_string(),
            size: 3,
            data: vec![1, 2, 3],
        };
        let mut payload = VaultPayload::default();
        payload.documents.push(document(vec![attachment.clone()]));
        capture_history(
            &mut payload,
            TaggedItem::Document(document(vec![attachment])),
        );
        let stored = match &payload.history[0].item {
            TaggedItem::Document(document) => document,
            _ => panic!("expected a document history entry"),
        };
        assert!(
            stored.attachments.is_empty(),
            "history must not duplicate attachment bytes"
        );

        let history_id = payload.history[0].id.clone();
        let (restored, _) = restore_version(&payload, &history_id).expect("restored version");
        assert_eq!(restored.documents[0].attachments.len(), 1);
    }

    #[test]
    fn a_changed_password_is_named() {
        let changed = changed_fields(&login("old", "person"), &login("new", "person"));
        assert_eq!(changed, vec!["password".to_string()]);
    }

    #[test]
    fn several_changes_are_all_named() {
        let changed = changed_fields(&login("old", "person"), &login("new", "someone"));
        assert!(changed.contains(&"password".to_string()));
        assert!(changed.contains(&"username".to_string()));
        assert_eq!(changed.len(), 2);
    }

    #[test]
    fn a_changed_match_rule_uses_the_editor_name_for_it() {
        let previous = login("same", "person");
        let mut successor = login("same", "person");
        if let TaggedItem::Login(entry) = &mut successor {
            entry.match_rule = crate::types::MatchRule::Site;
        }
        assert_eq!(
            changed_fields(&previous, &successor),
            vec!["browser filling".to_string()]
        );
    }

    /// Saving without editing anything must not invent a change.
    #[test]
    fn an_identical_version_names_nothing() {
        assert!(changed_fields(&login("same", "person"), &login("same", "person")).is_empty());
    }

    /// Timestamps and revision counters move on every save and are not edits.
    #[test]
    fn bookkeeping_fields_are_not_reported_as_edits() {
        fn login_at(revision: u32, updated_at: u64) -> TaggedItem {
            let mut entry = VaultEntry::default();
            entry.id = "one".to_string();
            entry.revision = revision;
            entry.updated_at = updated_at;
            entry.password_updated_at = updated_at;
            TaggedItem::Login(entry)
        }
        let before = login_at(1, 100);
        let after = login_at(9, 999);
        assert!(changed_fields(&before, &after).is_empty());
    }

    #[test]
    fn field_names_read_as_words_rather_than_keys() {
        fn card(security_code: &str) -> TaggedItem {
            let mut card = Card::default();
            card.id = "c".to_string();
            card.security_code = security_code.to_string();
            TaggedItem::Card(card)
        }
        let before = card("123");
        let after = card("456");
        assert_eq!(
            changed_fields(&before, &after),
            vec!["security code".to_string()]
        );
    }
}
