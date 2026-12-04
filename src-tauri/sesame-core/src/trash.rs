//! Local item trash: a 30-day recovery window for deleted items.
//! History for edits is a separate capability; this module covers delete, restore and purge.

use crate::types::{ItemPreview, TaggedItem, TrashSummary, TrashedItem, VaultPayload};
use crate::util::unix_timestamp;
use crate::VaultResult;

pub const TRASH_RETENTION_SECONDS: u64 = 30 * 24 * 60 * 60;

/// Trash move and active-collection removal land in one atomic commit.
pub fn trash_item(payload: &mut VaultPayload, item: TaggedItem) {
    payload.trash.push(TrashedItem {
        item,
        deleted_at: unix_timestamp(),
    });
    prune_expired_trash(payload);
}

pub fn prune_expired_trash(payload: &mut VaultPayload) {
    let cutoff = unix_timestamp().saturating_sub(TRASH_RETENTION_SECONDS);
    payload.trash.retain(|trashed| trashed.deleted_at > cutoff);
}

/// Filters expired entries even before a lazy prune, so retention is never looser than advertised.
pub fn trash_summaries(payload: &VaultPayload) -> Vec<TrashSummary> {
    let cutoff = unix_timestamp().saturating_sub(TRASH_RETENTION_SECONDS);
    payload
        .trash
        .iter()
        .filter(|trashed| trashed.deleted_at > cutoff)
        .map(|trashed| TrashSummary {
            id: trashed.item.id().to_string(),
            kind: trashed.item.kind().to_string(),
            deleted_at: trashed.deleted_at,
        })
        .collect()
}

/// Non-secret preview for one explicitly chosen id; never part of the bulk summaries.
pub fn trash_item_preview(payload: &VaultPayload, id: &str) -> VaultResult<ItemPreview> {
    let cutoff = unix_timestamp().saturating_sub(TRASH_RETENTION_SECONDS);
    payload
        .trash
        .iter()
        .filter(|trashed| trashed.deleted_at > cutoff)
        .find(|trashed| trashed.item.id() == id)
        .map(|trashed| trashed.item.preview())
        .ok_or_else(|| "That deleted item is no longer in trash.".to_string())
}

/// Refuses an occupied id rather than overwriting or aliasing either item.
pub fn restore_item(payload: &VaultPayload, id: &str) -> VaultResult<VaultPayload> {
    let mut next = payload.clone();
    prune_expired_trash(&mut next);
    let position = next
        .trash
        .iter()
        .position(|trashed| trashed.item.id() == id)
        .ok_or("That deleted item is no longer in trash.")?;
    let mut trashed = next.trash.remove(position);
    next.insert_active_item(&mut trashed.item)
        .map_err(|_| occupied_id_error())?;
    Ok(next)
}

pub fn delete_trashed_item(
    payload: &VaultPayload,
    id: &str,
    deleted_at: u64,
) -> VaultResult<VaultPayload> {
    let mut next = payload.clone();
    prune_expired_trash(&mut next);
    let position = next
        .trash
        .iter()
        .position(|trashed| trashed.item.id() == id && trashed.deleted_at == deleted_at)
        .ok_or("That deleted item is no longer in trash.")?;
    let removed = next.trash.remove(position);
    forget_history_of(&mut next, &[removed.item.id().to_string()]);
    Ok(next)
}

pub fn empty_trash(payload: &VaultPayload, shown: &[(String, u64)]) -> Option<VaultPayload> {
    let mut next = payload.clone();
    let mut removed = Vec::new();
    next.trash.retain(|trashed| {
        let seen = shown
            .iter()
            .any(|(id, deleted_at)| trashed.item.id() == id && trashed.deleted_at == *deleted_at);
        if seen {
            removed.push(trashed.item.id().to_string());
        }
        !seen
    });
    if removed.is_empty() {
        return None;
    }
    forget_history_of(&mut next, &removed);
    Some(next)
}

fn forget_history_of(payload: &mut VaultPayload, removed_ids: &[String]) {
    let gone: Vec<&String> = removed_ids
        .iter()
        .filter(|id| {
            !payload.has_active_item(id)
                && !payload
                    .trash
                    .iter()
                    .any(|trashed| trashed.item.id() == id.as_str())
        })
        .collect();
    payload
        .history
        .retain(|entry| !gone.iter().any(|id| entry.item.id() == id.as_str()));
}

fn occupied_id_error() -> String {
    "A saved item with that id already exists. Restore refused rather than \
     overwriting it; remove or rename the newer item first."
        .to_string()
}

#[cfg(test)]
mod purge_tests {
    use super::*;
    use crate::history::capture_history;
    use crate::types::{Attachment, Card, DocumentMetadata};

    fn card(id: &str, number: &str) -> TaggedItem {
        let mut card = Card::default();
        card.id = id.to_string();
        card.title = format!("Fictional card {id}");
        card.number = number.to_string();
        TaggedItem::Card(card)
    }

    fn trashed(item: TaggedItem, deleted_at: u64) -> TrashedItem {
        TrashedItem { item, deleted_at }
    }

    fn history_ids(payload: &VaultPayload) -> Vec<String> {
        payload
            .history
            .iter()
            .map(|entry| entry.item.id().to_string())
            .collect()
    }

    #[test]
    fn deleting_forever_removes_only_the_entry_with_that_id_and_time() {
        let now = unix_timestamp();
        let mut payload = VaultPayload::default();
        payload
            .trash
            .push(trashed(card("one", "4000 0000 0000 0001"), now - 20));
        payload
            .trash
            .push(trashed(card("one", "4000 0000 0000 0002"), now - 10));
        payload
            .trash
            .push(trashed(card("two", "4000 0000 0000 0003"), now - 5));

        let next = delete_trashed_item(&payload, "one", now - 10).expect("deleted");

        let left: Vec<(String, u64)> = next
            .trash
            .iter()
            .map(|entry| (entry.item.id().to_string(), entry.deleted_at))
            .collect();
        assert_eq!(
            left,
            vec![("one".to_string(), now - 20), ("two".to_string(), now - 5)]
        );
    }

    #[test]
    fn deleting_forever_drops_the_item_history_unless_its_id_is_still_in_use() {
        let now = unix_timestamp();
        let mut payload = VaultPayload::default();
        capture_history(&mut payload, card("gone", "4000 0000 0000 0101"));
        capture_history(&mut payload, card("twice", "4000 0000 0000 0102"));
        capture_history(&mut payload, card("live", "4000 0000 0000 0103"));
        capture_history(&mut payload, card("other", "4000 0000 0000 0104"));
        payload
            .trash
            .push(trashed(card("gone", "4000 0000 0000 0201"), now - 30));
        payload
            .trash
            .push(trashed(card("twice", "4000 0000 0000 0202"), now - 20));
        payload
            .trash
            .push(trashed(card("twice", "4000 0000 0000 0203"), now - 15));
        payload
            .trash
            .push(trashed(card("live", "4000 0000 0000 0204"), now - 10));
        let mut live = card("live", "4000 0000 0000 0205");
        payload.insert_active_item(&mut live).expect("active");

        let next = delete_trashed_item(&payload, "gone", now - 30).expect("gone");
        let next = delete_trashed_item(&next, "twice", now - 20).expect("twice");
        let next = delete_trashed_item(&next, "live", now - 10).expect("live");

        assert_eq!(history_ids(&next), vec!["twice", "live", "other"]);
    }

    #[test]
    fn deleting_forever_refuses_a_missing_wrong_time_or_expired_entry() {
        let now = unix_timestamp();
        let expired = now - TRASH_RETENTION_SECONDS - 1;
        let mut payload = VaultPayload::default();
        payload
            .trash
            .push(trashed(card("one", "4000 0000 0000 0301"), now - 10));
        payload
            .trash
            .push(trashed(card("old", "4000 0000 0000 0302"), expired));
        let missing = Err("That deleted item is no longer in trash.".to_string());

        assert_eq!(
            delete_trashed_item(&payload, "fictional", now - 10).map(|_| ()),
            missing
        );
        assert_eq!(
            delete_trashed_item(&payload, "one", now - 11).map(|_| ()),
            missing
        );
        assert_eq!(
            delete_trashed_item(&payload, "old", expired).map(|_| ()),
            missing
        );
    }

    #[test]
    fn deleting_a_document_forever_takes_its_file_bytes_with_it() {
        let now = unix_timestamp();
        let mut document = DocumentMetadata::default();
        document.id = "doc".to_string();
        document.title = "Fictional lease".to_string();
        document.attachments.push(Attachment {
            id: "a1".to_string(),
            filename: "lease.txt".to_string(),
            content_type: "text/plain".to_string(),
            size: 9,
            data: b"fictional".to_vec(),
        });
        let mut payload = VaultPayload::default();
        payload
            .trash
            .push(trashed(TaggedItem::Document(document), now - 10));

        let next = delete_trashed_item(&payload, "doc", now - 10).expect("deleted");

        let stored = serde_json::to_vec(&next).expect("serialised");
        assert!(next.trash.is_empty());
        assert!(!stored
            .windows(b"lease.txt".len())
            .any(|part| part == b"lease.txt"));
    }

    #[test]
    fn emptying_the_trash_keeps_history_only_for_items_still_in_the_vault() {
        let now = unix_timestamp();
        let mut payload = VaultPayload::default();
        capture_history(&mut payload, card("gone", "4000 0000 0000 0401"));
        capture_history(&mut payload, card("live", "4000 0000 0000 0402"));
        payload
            .trash
            .push(trashed(card("gone", "4000 0000 0000 0403"), now - 20));
        payload
            .trash
            .push(trashed(card("live", "4000 0000 0000 0404"), now - 10));
        let mut live = card("live", "4000 0000 0000 0405");
        payload.insert_active_item(&mut live).expect("active");

        let shown = vec![
            ("gone".to_string(), now - 20),
            ("live".to_string(), now - 10),
        ];
        let next = empty_trash(&payload, &shown).expect("emptied");

        assert!(next.trash.is_empty());
        assert_eq!(history_ids(&next), vec!["live"]);
        assert!(empty_trash(&next, &shown).is_none());
    }

    #[test]
    fn emptying_the_trash_leaves_entries_the_person_was_not_shown() {
        let now = unix_timestamp();
        let mut payload = VaultPayload::default();
        capture_history(&mut payload, card("late", "4000 0000 0000 0501"));
        payload
            .trash
            .push(trashed(card("seen", "4000 0000 0000 0502"), now - 20));
        payload
            .trash
            .push(trashed(card("late", "4000 0000 0000 0503"), now - 1));

        let next = empty_trash(&payload, &[("seen".to_string(), now - 20)]).expect("emptied");

        let left: Vec<&str> = next.trash.iter().map(|entry| entry.item.id()).collect();
        assert_eq!(left, vec!["late"]);
        assert_eq!(history_ids(&next), vec!["late"]);
        assert!(empty_trash(&payload, &[("seen".to_string(), now - 21)]).is_none());
    }
}
