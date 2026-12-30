use sesame_core::backup::{csv_export_bytes, json_export_bytes};
use sesame_core::history::{
    capture_history, prune_expired_history, restore_version, MAX_VERSIONS_PER_ITEM,
};
use sesame_core::secret_fields::{redact, secret_keys, secret_value};
use sesame_core::snapshot::login_card_for;
use sesame_core::storage::merged_duplicate_payload;
use sesame_core::types::{MergeChoices, Passkey, TaggedItem, VaultEntry, VaultPayload};

fn passkey(name: &str) -> Passkey {
    let mut passkey = Passkey::default();
    passkey.credential_id = format!("fictional-credential-{name}");
    passkey.rp_id = "northwind.example".into();
    passkey.user_handle = "fictional-handle".into();
    passkey.username = "alex".into();
    passkey.private_key = format!("fictional-private-key-{name}");
    passkey.created_at = 1_780_000_000;
    passkey
}

fn login(id: &str, passkeys: &[&str]) -> VaultEntry {
    let mut entry = VaultEntry::default();
    entry.id = id.into();
    entry.title = "Northwind".into();
    entry.url = "https://northwind.example".into();
    entry.username = "alex".into();
    entry.password = "fictional-password".into();
    entry.revision = 1;
    entry.passkeys = passkeys.iter().map(|name| passkey(name)).collect();
    entry
}

fn vault(entries: Vec<VaultEntry>) -> VaultPayload {
    let mut payload = VaultPayload::default();
    payload.entries = entries;
    payload
}

fn keys(entry: &VaultEntry) -> Vec<&str> {
    entry
        .passkeys
        .iter()
        .map(|passkey| passkey.private_key.as_str())
        .collect()
}

#[test]
fn a_saved_vault_brings_its_passkeys_back() {
    let bytes = serde_json::to_vec(&vault(vec![login("one", &["phone"])])).expect("saved vault");
    let opened: VaultPayload = serde_json::from_slice(&bytes).expect("opened vault");

    let kept = &opened.entries[0].passkeys[0];
    assert_eq!(kept.credential_id, "fictional-credential-phone");
    assert_eq!(kept.rp_id, "northwind.example");
    assert_eq!(kept.user_handle, "fictional-handle");
    assert_eq!(kept.private_key, "fictional-private-key-phone");
    assert_eq!(kept.created_at, 1_780_000_000);
}

#[test]
fn a_vault_without_passkeys_is_written_the_way_older_versions_read_it() {
    let written = serde_json::to_string(&vault(vec![login("one", &[])])).expect("saved vault");

    assert!(!written.contains("passkeys"));
}

#[test]
fn merging_duplicates_keeps_each_passkey_once() {
    let payload = vault(vec![
        login("one", &["phone"]),
        login("two", &["phone", "laptop"]),
        login("three", &["tablet"]),
    ]);

    let merged = merged_duplicate_payload(
        &payload,
        "one",
        &["two".into(), "three".into()],
        &MergeChoices::default(),
    )
    .expect("merged vault");

    assert_eq!(merged.entries.len(), 1);
    assert_eq!(
        keys(&merged.entries[0]),
        [
            "fictional-private-key-phone",
            "fictional-private-key-laptop",
            "fictional-private-key-tablet"
        ]
    );
}

#[test]
fn restoring_an_older_version_keeps_a_passkey_made_after_it() {
    let mut payload = vault(vec![login("one", &["phone", "laptop"])]);
    let mut older = login("one", &["phone"]);
    older.title = "Northwind before".into();
    capture_history(&mut payload, TaggedItem::Login(older));
    let version = payload.history[0].id.clone();

    let (restored, _) = restore_version(&payload, &version).expect("restored version");

    assert_eq!(restored.entries[0].title, "Northwind before");
    assert_eq!(
        keys(&restored.entries[0]),
        [
            "fictional-private-key-phone",
            "fictional-private-key-laptop"
        ]
    );
}

#[test]
fn cleaning_up_versions_spares_the_last_copy_of_a_passkey() {
    let mut payload = vault(vec![login("one", &["laptop"])]);
    capture_history(&mut payload, TaggedItem::Login(login("one", &["phone"])));
    for _ in 0..MAX_VERSIONS_PER_ITEM + 3 {
        capture_history(&mut payload, TaggedItem::Login(login("one", &["laptop"])));
    }
    prune_expired_history(&mut payload);

    assert_eq!(payload.history.len(), MAX_VERSIONS_PER_ITEM + 1);
    assert!(payload.history.iter().any(|entry| matches!(
        &entry.item,
        TaggedItem::Login(login) if keys(login) == ["fictional-private-key-phone"]
    )));
}

#[test]
fn a_private_key_cannot_be_shown_copied_or_asked_for_by_name() {
    let entry = login("one", &["phone"]);

    let card = serde_json::to_string(&login_card_for(&[], &entry)).expect("login card");
    assert!(card.contains("northwind.example"));
    assert!(!card.contains("fictional-private-key"));
    assert!(!card.contains("fictional-credential"));

    assert_eq!(secret_keys(&entry), ["password"]);
    for name in ["passkey:0", "privateKey", "passkeys"] {
        assert!(secret_value(&entry, name).is_none(), "{name}");
    }

    let mut item = TaggedItem::Login(entry);
    redact(&mut item);
    let redacted = serde_json::to_string(&item).expect("redacted login");
    assert!(!redacted.contains("fictional-private-key"));
}

#[test]
fn the_complete_export_holds_passkeys_and_the_csv_export_does_not() {
    let payload = vault(vec![login("one", &["phone"])]);

    let json = json_export_bytes(&payload).expect("complete export");
    let document: serde_json::Value = serde_json::from_slice(&json).expect("export document");
    assert_eq!(
        document["logins"][0]["passkeys"][0]["privateKey"],
        "fictional-private-key-phone"
    );

    let csv = String::from_utf8(csv_export_bytes(&payload).expect("CSV export")).expect("text");
    assert!(!csv.contains("fictional-private-key"));
}
