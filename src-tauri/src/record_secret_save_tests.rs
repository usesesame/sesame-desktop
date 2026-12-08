use serde::de::DeserializeOwned;
use serde_json::{json, Value};

use crate::commands::test_support::TestVault;
use crate::commands::{
    save_card_in_state, save_custom_record_in_state, save_document_in_state,
    save_identity_in_state, save_secure_note_in_state, save_software_license_in_state,
    save_ssh_key_in_state, save_wifi_network_in_state,
};
use crate::release::{ReleasePresence, PRESENCE_REQUIRED, SECRET_BURST_SHORT_LIMIT};
use crate::vault::{Card, Identity, LegacyField, SecureNote, VaultPayload};
use sesame_app::test_support::grant;

type Save = fn(&TestVault, &ReleasePresence, Value) -> Result<(), String>;

fn input<T: DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).expect("record input")
}

fn card(vault: &TestVault, presence: &ReleasePresence, value: Value) -> Result<(), String> {
    save_card_in_state(input(value), &vault.state, presence).map(|_| ())
}

fn wifi(vault: &TestVault, presence: &ReleasePresence, value: Value) -> Result<(), String> {
    save_wifi_network_in_state(input(value), &vault.state, presence).map(|_| ())
}

fn ssh(vault: &TestVault, presence: &ReleasePresence, value: Value) -> Result<(), String> {
    save_ssh_key_in_state(input(value), &vault.state, presence).map(|_| ())
}

fn licence(vault: &TestVault, presence: &ReleasePresence, value: Value) -> Result<(), String> {
    save_software_license_in_state(input(value), &vault.state, presence).map(|_| ())
}

fn document(vault: &TestVault, presence: &ReleasePresence, value: Value) -> Result<(), String> {
    save_document_in_state(input(value), &vault.state, presence).map(|_| ())
}

fn record(vault: &TestVault, presence: &ReleasePresence, value: Value) -> Result<(), String> {
    save_custom_record_in_state(input(value), &vault.state, presence).map(|_| ())
}

fn note(vault: &TestVault, presence: &ReleasePresence, value: Value) -> Result<(), String> {
    save_secure_note_in_state(input(value), &vault.state, presence).map(|_| ())
}

fn identity(vault: &TestVault, presence: &ReleasePresence, value: Value) -> Result<(), String> {
    save_identity_in_state(input(value), &vault.state, presence).map(|_| ())
}

fn every_kind_with_a_secret() -> Vec<(&'static str, Save, Value)> {
    vec![
        (
            "card number",
            card,
            json!({"id": "fictional-card", "title": "Fictional card", "number": "4000 0000 0000 0002"}),
        ),
        (
            "card security code",
            card,
            json!({"id": "fictional-card", "title": "Fictional card", "securityCode": "000"}),
        ),
        (
            "Wi-Fi password",
            wifi,
            json!({"id": "fictional-wifi", "title": "Fictional cafe", "password": "fictional-guess"}),
        ),
        (
            "SSH private key",
            ssh,
            json!({"id": "fictional-ssh", "title": "Fictional key", "privateKey": "fictional-guess"}),
        ),
        (
            "SSH passphrase",
            ssh,
            json!({"id": "fictional-ssh", "title": "Fictional key", "passphrase": "fictional-guess"}),
        ),
        (
            "licence key",
            licence,
            json!({"id": "fictional-licence", "title": "Fictional editor", "licenseKey": "fictional-guess"}),
        ),
        (
            "document number",
            document,
            json!({"id": "fictional-document", "title": "Fictional passport", "documentNumber": "X0000000"}),
        ),
        (
            "secret custom field",
            record,
            json!({"id": "fictional-record", "title": "Fictional record", "fields": [
                {"label": "Fictional PIN", "value": "0000", "kind": "secret"}
            ]}),
        ),
        (
            "locked note text",
            note,
            json!({"id": "fictional-note", "title": "Fictional note", "content": "fictional guess", "locked": true}),
        ),
        (
            "locked note text sent as unlocked",
            note,
            json!({"id": "fictional-note", "title": "Fictional note", "content": "fictional guess", "locked": false}),
        ),
    ]
}

fn kept_edits() -> Vec<(&'static str, Save, Value)> {
    vec![
        (
            "card",
            card,
            json!({"id": "fictional-card", "title": "Renamed card", "keptSecrets": ["number", "securityCode"]}),
        ),
        (
            "Wi-Fi",
            wifi,
            json!({"id": "fictional-wifi", "title": "Renamed cafe", "keptSecrets": ["password"]}),
        ),
        (
            "SSH key",
            ssh,
            json!({"id": "fictional-ssh", "title": "Renamed key", "keptSecrets": ["privateKey", "passphrase"]}),
        ),
        (
            "licence",
            licence,
            json!({"id": "fictional-licence", "title": "Renamed editor", "keptSecrets": ["licenseKey"]}),
        ),
        (
            "document",
            document,
            json!({"id": "fictional-document", "title": "Renamed passport", "keptSecrets": ["documentNumber"]}),
        ),
        (
            "custom record",
            record,
            json!({"id": "fictional-record", "title": "Renamed record", "fields": [
                {"label": "Fictional PIN", "value": "", "kind": "secret"}
            ], "keptSecrets": ["field:0"]}),
        ),
        (
            "locked note",
            note,
            json!({"id": "fictional-note", "title": "Renamed note", "content": "", "locked": true, "keptSecrets": ["content"]}),
        ),
        (
            "identity with a legacy secret",
            identity,
            json!({"id": "fictional-identity", "label": "Renamed identity"}),
        ),
    ]
}

fn legacy_secret() -> Vec<LegacyField> {
    vec![LegacyField {
        label: "Fictional legacy PIN".to_string(),
        value: "fictional-legacy-secret".to_string(),
        secret: true,
    }]
}

fn seeded() -> TestVault {
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    let presence = ReleasePresence::default();
    for (_, save, value) in [
        (
            card as Save,
            json!({"id": "fictional-card", "title": "Fictional card", "number": "4000 0000 0000 0101", "securityCode": "731"}),
        ),
        (
            wifi,
            json!({"id": "fictional-wifi", "title": "Fictional cafe", "password": "fictional-wifi-secret"}),
        ),
        (
            ssh,
            json!({"id": "fictional-ssh", "title": "Fictional key", "privateKey": "fictional-key", "passphrase": "fictional-passphrase"}),
        ),
        (
            licence,
            json!({"id": "fictional-licence", "title": "Fictional editor", "licenseKey": "FICT-0000"}),
        ),
        (
            document,
            json!({"id": "fictional-document", "title": "Fictional passport", "documentNumber": "X7Q42K9"}),
        ),
        (
            record,
            json!({"id": "fictional-record", "title": "Fictional record", "fields": [
                {"label": "Fictional PIN", "value": "4821", "kind": "secret"}
            ]}),
        ),
        (
            note,
            json!({"id": "fictional-note", "title": "Fictional note", "content": "fictional locked body", "locked": true}),
        ),
    ]
    .into_iter()
    .map(|(save, value)| ("", save, value))
    {
        save(&vault, &presence, value).expect("seeded record");
    }
    vault.seed(|payload: &mut VaultPayload| {
        let mut person = Identity::default();
        person.id = "fictional-identity".to_string();
        person.label = "Fictional identity".to_string();
        person.legacy_fields = legacy_secret();
        payload.identities.push(person);
        for card in &mut payload.cards {
            card.legacy_fields = legacy_secret();
        }
        for note in &mut payload.secure_notes {
            note.legacy_fields = legacy_secret();
        }
    });
    vault.reopen();
    vault
}

fn strict() -> ReleasePresence {
    let presence = ReleasePresence::default();
    presence.set_strict_secret_presence(true);
    presence
}

fn bytes(vault: &TestVault) -> Vec<u8> {
    std::fs::read(vault.path()).expect("vault bytes")
}

fn history_len(vault: &TestVault) -> usize {
    vault
        .state
        .session
        .lock()
        .expect("session lock")
        .as_ref()
        .expect("session")
        .open_payload()
        .expect("payload")
        .history
        .len()
}

#[test]
fn strict_mode_refuses_every_record_save_that_supplies_a_secret_and_writes_nothing() {
    for (name, save, value) in every_kind_with_a_secret() {
        let vault = seeded();
        let presence = strict();
        let before = bytes(&vault);
        let history = history_len(&vault);
        let epoch = vault.state.session_epoch();
        assert_eq!(
            save(&vault, &presence, value),
            Err(PRESENCE_REQUIRED.to_string()),
            "{name}"
        );
        assert_eq!(bytes(&vault), before, "{name}");
        assert_eq!(history_len(&vault), history, "{name}");
        assert_eq!(vault.state.session_epoch(), epoch, "{name}");
    }
}

#[test]
fn a_new_record_with_a_secret_is_refused_too() {
    let vault = seeded();
    let presence = strict();
    let before = bytes(&vault);
    assert_eq!(
        card(
            &vault,
            &presence,
            json!({"title": "New fictional card", "number": "4000 0000 0000 0200"})
        ),
        Err(PRESENCE_REQUIRED.to_string())
    );
    assert_eq!(bytes(&vault), before);
}

#[test]
fn an_edit_that_keeps_every_secret_needs_no_grant() {
    for (name, save, value) in kept_edits() {
        let vault = seeded();
        let presence = strict();
        save(&vault, &presence, value).unwrap_or_else(|error| panic!("{name}: {error}"));
    }
    let vault = seeded();
    let presence = strict();
    identity(
        &vault,
        &presence,
        json!({"id": "fictional-identity", "label": "Renamed identity"}),
    )
    .expect("identity kept");
    let payload = vault
        .state
        .session
        .lock()
        .expect("session lock")
        .as_ref()
        .expect("session")
        .open_payload()
        .expect("payload")
        .clone();
    let kept = &payload.identities[0].legacy_fields;
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].value, "fictional-legacy-secret");
}

#[test]
fn the_history_list_cannot_confirm_a_guessed_security_code() {
    let vault = seeded();
    let presence = strict();
    let history = history_len(&vault);
    for guess in ["000", "731", "999"] {
        assert_eq!(
            card(
                &vault,
                &presence,
                json!({"id": "fictional-card", "title": "Fictional card", "number": "", "securityCode": guess, "keptSecrets": ["number"]})
            ),
            Err(PRESENCE_REQUIRED.to_string()),
            "{guess}"
        );
    }
    assert_eq!(history_len(&vault), history);
    let stored: Card = vault
        .state
        .session
        .lock()
        .expect("session lock")
        .as_ref()
        .expect("session")
        .open_payload()
        .expect("payload")
        .cards[0]
        .clone();
    assert_eq!(stored.security_code, "731");
}

#[test]
fn a_grant_covers_one_record_save_with_a_secret() {
    let vault = seeded();
    let presence = strict();
    grant(&vault, &presence);
    wifi(
        &vault,
        &presence,
        json!({"id": "fictional-wifi", "title": "Fictional cafe", "password": "fictional-new"}),
    )
    .expect("granted save");
    assert_eq!(
        wifi(
            &vault,
            &presence,
            json!({"id": "fictional-wifi", "title": "Fictional cafe", "password": "fictional-newer"})
        ),
        Err(PRESENCE_REQUIRED.to_string())
    );
}

#[test]
fn everyday_mode_counts_each_record_save_with_a_secret_as_one_read() {
    let vault = seeded();
    let presence = ReleasePresence::default();
    for attempt in 0..SECRET_BURST_SHORT_LIMIT {
        licence(
            &vault,
            &presence,
            json!({"id": "fictional-licence", "title": "Fictional editor", "licenseKey": format!("FICT-{attempt:04}")}),
        )
        .expect("within the burst limit");
    }
    let before = bytes(&vault);
    assert_eq!(
        licence(
            &vault,
            &presence,
            json!({"id": "fictional-licence", "title": "Fictional editor", "licenseKey": "FICT-9999"})
        ),
        Err(PRESENCE_REQUIRED.to_string())
    );
    assert_eq!(bytes(&vault), before);
    licence(
        &vault,
        &presence,
        json!({"id": "fictional-licence", "title": "Renamed editor", "keptSecrets": ["licenseKey"]}),
    )
    .expect("an edit that keeps the key is not a read");
}

#[test]
fn a_locked_vault_is_refused_with_the_unlock_message() {
    let vault = seeded();
    let presence = ReleasePresence::default();
    *vault.state.session.lock().expect("session lock") = None;
    assert_eq!(
        wifi(
            &vault,
            &presence,
            json!({"id": "fictional-wifi", "title": "Fictional cafe", "password": "fictional-new"})
        ),
        Err("Unlock your vault before saving a network.".to_string())
    );
}

#[test]
fn the_unlocked_note_body_stays_ungated() {
    let vault = seeded();
    let presence = strict();
    note(
        &vault,
        &presence,
        json!({"title": "Fictional open note", "content": "fictional open body", "locked": false}),
    )
    .expect("open note saved");
    let notes: Vec<SecureNote> = vault
        .state
        .session
        .lock()
        .expect("session lock")
        .as_ref()
        .expect("session")
        .open_payload()
        .expect("payload")
        .secure_notes
        .clone();
    assert!(notes
        .iter()
        .any(|note| note.content == "fictional open body" && !note.locked));
}

fn payload(vault: &TestVault) -> VaultPayload {
    vault
        .state
        .session
        .lock()
        .expect("session lock")
        .as_ref()
        .expect("session")
        .open_payload()
        .expect("payload")
        .clone()
}

fn trash_note(vault: &TestVault) {
    crate::application::record_writes::delete_record_in_state::<SecureNote>(
        &vault.state,
        "fictional-note",
        "note",
        "Unlock your vault before deleting a note.",
        "Choose a note to delete.",
    )
    .expect("moved to trash");
}

#[test]
fn a_new_record_cannot_take_the_id_of_a_trashed_locked_note() {
    let vault = seeded();
    let presence = strict();
    note(
        &vault,
        &presence,
        json!({"id": "fictional-note", "title": "Fictional renamed note", "content": "", "locked": true, "keptSecrets": ["content"]}),
    )
    .expect("rename keeps the body");
    trash_note(&vault);
    let before = bytes(&vault);
    for (save, value) in [
        (
            note as Save,
            json!({"id": "fictional-note", "title": "Fictional guess", "content": "fictional locked body", "locked": false}),
        ),
        (
            note,
            json!({"id": "fictional-note", "title": "Fictional guess", "content": "fictional other body", "locked": false}),
        ),
        (
            card,
            json!({"id": "fictional-note", "title": "Fictional card"}),
        ),
    ] {
        assert_eq!(
            save(&vault, &presence, value),
            Err("A saved item with that id already exists.".to_string())
        );
        assert_eq!(bytes(&vault), before);
    }
}

#[test]
fn a_new_login_cannot_take_the_id_of_a_trashed_item() {
    let vault = seeded();
    trash_note(&vault);
    let mut input = sesame_app::test_support::login_input(
        Some("fictional-note"),
        "https://northwind.example",
        "",
    );
    input.title = "Fictional login".to_string();
    let before = bytes(&vault);
    assert_eq!(
        crate::application::logins::save_login_in_state(&vault.state, &strict(), input).map(|_| ()),
        Err("A saved item with that id already exists.".to_string())
    );
    assert_eq!(bytes(&vault), before);
}

#[test]
fn restoring_an_unlocked_version_keeps_the_note_locked() {
    let vault = seeded();
    let presence = ReleasePresence::default();
    grant(&vault, &presence);
    crate::application::record_writes::set_secure_note_lock_in_state(
        "fictional-note",
        false,
        &vault.state,
        &presence,
    )
    .expect("unlocked with the check");
    note(
        &vault,
        &strict(),
        json!({"id": "fictional-note", "title": "Fictional note", "content": "fictional open body", "locked": false}),
    )
    .expect("open body saved");
    grant(&vault, &presence);
    note(
        &vault,
        &presence,
        json!({"id": "fictional-note", "title": "Fictional note", "content": "fictional sealed body", "locked": true}),
    )
    .expect("locked again");
    let open_version = payload(&vault)
        .history
        .iter()
        .find(|entry| matches!(&entry.item, crate::vault::TaggedItem::SecureNote(note) if !note.locked && note.content == "fictional open body"))
        .map(|entry| entry.id.clone())
        .expect("the open version");

    crate::application::history::restore_history_version_in_state(&vault.state, &open_version)
        .expect("restored");

    let restored = payload(&vault).secure_notes[0].clone();
    assert_eq!(restored.content, "fictional open body");
    assert!(
        restored.locked,
        "a restore removed the note lock without a check"
    );
}

#[test]
fn the_history_list_names_the_body_whenever_the_lock_changed() {
    let vault = seeded();
    let presence = ReleasePresence::default();
    note(
        &vault,
        &strict(),
        json!({"id": "fictional-note", "title": "Fictional renamed note", "content": "", "locked": true, "keptSecrets": ["content"]}),
    )
    .expect("rename keeps the body");
    grant(&vault, &presence);
    crate::application::record_writes::set_secure_note_lock_in_state(
        "fictional-note",
        false,
        &vault.state,
        &presence,
    )
    .expect("unlocked with the check");
    let snapshot = vault
        .state
        .session
        .lock()
        .expect("session lock")
        .as_ref()
        .expect("session")
        .snapshot();
    let newest = snapshot
        .history
        .iter()
        .filter(|entry| entry.item_id == "fictional-note")
        .max_by_key(|entry| entry.captured_at)
        .expect("the locked version");
    assert!(
        newest.changed.contains(&"content".to_string()),
        "{:?}",
        newest.changed
    );
}

fn ghost_in_history(vault: &TestVault) {
    vault.seed(|payload: &mut VaultPayload| {
        let mut ghost = Card::default();
        ghost.id = "fictional-ghost".to_string();
        ghost.title = "Fictional earlier card".to_string();
        ghost.number = "4000 0000 0000 0200".to_string();
        payload.history.push(crate::vault::HistoryEntry {
            id: "fictional-ghost-version".to_string(),
            item: crate::vault::TaggedItem::Card(ghost),
            captured_at: 1,
            operation: Default::default(),
        });
    });
}

#[test]
fn a_new_record_or_login_cannot_take_an_id_held_only_in_history() {
    let vault = seeded();
    ghost_in_history(&vault);
    let before = bytes(&vault);
    assert_eq!(
        card(
            &vault,
            &strict(),
            json!({"id": "fictional-ghost", "title": "Fictional guess"})
        ),
        Err("A saved item with that id already exists.".to_string())
    );
    let mut input = sesame_app::test_support::login_input(
        Some("fictional-ghost"),
        "https://northwind.example",
        "",
    );
    input.title = "Fictional login".to_string();
    assert_eq!(
        crate::application::logins::save_login_in_state(&vault.state, &strict(), input).map(|_| ()),
        Err("A saved item with that id already exists.".to_string())
    );
    assert_eq!(bytes(&vault), before);
}

fn race_under_session_lock<T: Send>(
    vault: &TestVault,
    lock: bool,
    action: impl FnOnce() -> Result<T, String> + Send,
) -> Result<T, String> {
    let started = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|scope| {
        let mut guard = vault.state.session.lock().expect("session lock");
        let running = scope.spawn(|| {
            started.store(true, std::sync::atomic::Ordering::SeqCst);
            action()
        });
        while !started.load(std::sync::atomic::Ordering::SeqCst) {
            std::thread::yield_now();
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
        if lock {
            *guard = None;
        } else {
            vault.state.advance_session_epoch();
        }
        drop(guard);
        running.join().expect("joined")
    })
}

#[test]
fn a_record_save_checks_under_the_session_lock_so_a_write_or_lock_in_between_refuses() {
    for lock in [false, true] {
        let vault = seeded();
        let presence = strict();
        grant(&vault, &presence);
        let before = bytes(&vault);
        let result = race_under_session_lock(&vault, lock, || {
            card(
                &vault,
                &presence,
                json!({"id": "fictional-card", "title": "Fictional card", "number": "4000 0000 0000 0333", "securityCode": "123"}),
            )
        });
        if lock {
            assert!(result.is_err());
        } else {
            assert_eq!(result, Err(PRESENCE_REQUIRED.to_string()));
        }
        assert_eq!(bytes(&vault), before);
    }
}

#[test]
fn removing_a_note_lock_checks_under_the_session_lock_so_a_write_in_between_refuses() {
    for lock in [false, true] {
        let vault = seeded();
        let presence = strict();
        grant(&vault, &presence);
        let before = bytes(&vault);
        let result = race_under_session_lock(&vault, lock, || {
            crate::application::record_writes::set_secure_note_lock_in_state(
                "fictional-note",
                false,
                &vault.state,
                &presence,
            )
            .map(|_| ())
        });
        let expected = if lock {
            "Unlock your vault before changing a note lock."
        } else {
            PRESENCE_REQUIRED
        };
        assert_eq!(result.err().as_deref(), Some(expected));
        assert_eq!(bytes(&vault), before);
    }
}
