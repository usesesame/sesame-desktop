#![cfg(feature = "test-support")]
use sesame_app::application::history::{
    delete_trashed_item_in_state, restore_history_version_in_state,
};
use sesame_app::application::logins::save_login_in_state;
use sesame_app::application::record_writes::save_record_in_state;
use sesame_app::release::{ReleasePresence, PRESENCE_REQUIRED};
use sesame_app::test_support::{login_input, TestVault};
use sesame_app::vault::history::MAX_VERSIONS_PER_ITEM;
use sesame_app::vault::types::{Card, CardInput, CustomFieldEntry};
use sesame_app::vault::{VaultFile, VaultPayload, VaultResult};
use sesame_core::api::open_vault_with_password;

use sesame_core::{
    history::{capture_history, prune_expired_history, HISTORY_RETENTION_SECONDS},
    types::{TaggedItem, VaultEntry},
    util::unix_timestamp,
};

const SEED: &str = "JBSWY3DPEHPK3PXPJBSWY3DPEHPK3PXP";
fn card_from_input(input: CardInput) -> VaultResult<Card> {
    let mut card = Card::default();
    card.id = input.id.unwrap_or_default();
    card.title = input.title.trim().to_string();
    card.number = input.number.trim().to_string();
    card.security_code = input.security_code.trim().to_string();
    Ok(card)
}

fn card_input(title: &str) -> CardInput {
    CardInput {
        id: Some("fictional-card".to_string()),
        title: title.to_string(),
        cardholder_name: String::new(),
        number: String::new(),
        expiry_month: String::new(),
        expiry_year: String::new(),
        security_code: String::new(),
        brand: String::new(),
        notes: String::new(),
        tags: Vec::new(),
        kept_secrets: Vec::new(),
    }
}

fn stored_payload(path: &std::path::Path) -> VaultPayload {
    let bytes = std::fs::read(path).expect("vault bytes");
    let file: VaultFile = serde_json::from_slice(&bytes).expect("vault file");
    open_vault_with_password(&file, "fictional master password")
        .expect("opened")
        .payload
        .clone()
}

#[test]
fn repeated_empty_saves_cannot_erase_restorable_secrets() {
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    vault.seed(|payload| {
        let entry = &mut payload.entries[0];
        entry.totp = Some(SEED.to_string());
        entry.backup_codes = vec!["FICT-BACKUP-0001".to_string()];
        entry.custom_fields = vec![CustomFieldEntry {
            label: "Security answer".to_string(),
            value: "fictional-security-answer".to_string(),
            kind: "secret".to_string(),
        }];
        let mut card = Card::default();
        card.id = "fictional-card".to_string();
        card.title = "Fictional card".to_string();
        card.number = "4000000000000002".to_string();
        card.security_code = "737".to_string();
        payload.cards.push(card);
    });

    let presence = ReleasePresence::default();
    presence.set_strict_secret_presence(true);
    assert_eq!(
        presence.require(vault.state.session_epoch()),
        Err(PRESENCE_REQUIRED.to_string())
    );
    assert_eq!(
        delete_trashed_item_in_state(&vault.state, &presence, "fictional-login", 0).map(|_| ()),
        Err(PRESENCE_REQUIRED.to_string()),
        "the permanent delete command itself asks for the master password"
    );

    for round in 0..=MAX_VERSIONS_PER_ITEM + 1 {
        let mut input = login_input(Some("fictional-login"), "https://northwind.example", "");
        input.title = format!("Northwind {round}");
        input.totp = Some(String::new());
        input.keep_backup_codes = false;
        input.custom_fields = Some(Vec::new());
        save_login_in_state(&vault.state, &presence, input).expect("no presence asked");
        save_record_in_state(
            card_input(&format!("Fictional card {round}")),
            &vault.state,
            &presence,
            "locked",
            card_from_input,
            None,
        )
        .expect("no presence asked");

        if round == 0 {
            std::thread::sleep(std::time::Duration::from_millis(1_100));
        }
    }

    vault.reopen();
    let current = stored_payload(vault.path());
    let previous = stored_payload(&vault.path().with_extension("sesame.prev"));
    let login = current
        .entries
        .iter()
        .find(|entry| entry.id == "fictional-login")
        .expect("login");
    let card = current
        .cards
        .iter()
        .find(|card| card.id == "fictional-card")
        .expect("card");
    assert_eq!(login.totp, None);
    assert!(login.backup_codes.is_empty());
    assert!(login.custom_fields.is_empty());
    assert_eq!(login.password, "fictional-stored-secret");
    assert!(card.number.is_empty());
    assert!(card.security_code.is_empty());
    for payload in [&current, &previous] {
        assert!(payload
            .history
            .iter()
            .any(|e| matches!(&e.item,TaggedItem::Login(item) if item.totp.is_some())));
        assert!(payload
            .history
            .iter()
            .any(|e| matches!(&e.item,TaggedItem::Card(item) if !item.number.is_empty())));
    }
    for entry in &current.history {
        let protected = match &entry.item {
            TaggedItem::Login(item) => item.totp.is_some(),
            TaggedItem::Card(item) => !item.number.is_empty(),
            _ => false,
        };
        if protected {
            restore_history_version_in_state(&vault.state, &entry.id).expect("restore");
        }
    }
    let restored = stored_payload(vault.path());
    assert_eq!(restored.entries[0].totp.as_deref(), Some(SEED));
    assert_eq!(restored.entries[0].backup_codes, ["FICT-BACKUP-0001"]);
    assert_eq!(
        restored.entries[0].custom_fields[0].value,
        "fictional-security-answer"
    );
    assert_eq!(restored.cards[0].number, "4000000000000002");
    assert_eq!(restored.cards[0].security_code, "737");
}

#[test]
fn the_count_limit_only_removes_versions_whose_secret_slots_are_still_present() {
    let mut payload = VaultPayload::default();
    let mut live = VaultEntry::default();
    live.id = "a".into();
    live.password = "fictional-live".into();
    payload.entries.push(live.clone());
    let mut other = live.clone();
    other.id = "b".into();
    payload.entries.push(other.clone());
    capture_history(&mut payload, TaggedItem::Login(other));
    for field in ["totp", "backup", "custom", "password"] {
        let mut old = live.clone();
        match field {
            "totp" => old.totp = Some(SEED.into()),
            "backup" => old.backup_codes = vec![live.password.clone()],
            "custom" => old.custom_fields.push(CustomFieldEntry {
                kind: "secret".into(),
                label: "Example".into(),
                value: live.password.clone(),
            }),
            _ => old.password = "fictional-former".into(),
        }
        capture_history(&mut payload, TaggedItem::Login(old));
    }
    for _ in 0..MAX_VERSIONS_PER_ITEM + 3 {
        capture_history(&mut payload, TaggedItem::Login(live.clone()));
    }
    assert_eq!(payload.history.len(), MAX_VERSIONS_PER_ITEM + 5);
    assert_eq!(payload.history[0].item.id(), "b");
    for entry in &mut payload.history[1..5] {
        entry.captured_at = unix_timestamp() - HISTORY_RETENTION_SECONDS;
    }
    prune_expired_history(&mut payload);
    assert_eq!(payload.history.len(), MAX_VERSIONS_PER_ITEM + 1);
}

#[test]
fn unchanged_card_secrets_do_not_disable_the_count_limit() {
    let vault = TestVault::with_login("example", "https://example.test");
    vault.seed(|payload| {
        let mut card = Card::default();
        card.id = "fictional-card".into();
        card.number = "4000000000000002".into();
        payload.cards.push(card.clone());
        for _ in 0..MAX_VERSIONS_PER_ITEM {
            capture_history(payload, TaggedItem::Card(card.clone()));
        }
        let now = unix_timestamp();
        for entry in &mut payload.history {
            entry.captured_at = now;
        }
    });
    let mut input = card_input("Updated title");
    input.kept_secrets.push("number".into());
    save_record_in_state(
        input,
        &vault.state,
        &ReleasePresence::default(),
        "locked",
        card_from_input,
        None,
    )
    .expect("edit");
    let payload = stored_payload(vault.path());
    assert_eq!(payload.cards[0].number, "4000000000000002");
    assert_eq!(payload.history.len(), MAX_VERSIONS_PER_ITEM);
}
