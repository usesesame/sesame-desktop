mod support;

use sesame_core::snapshot::{
    duplicate_key, entries_by_duplicate_key, entry_contents_match, is_duplicate_key_eligible,
    should_skip_exact_duplicate,
};
use sesame_core::types::{CustomFieldEntry, Folder, LegacyField};
use support::login;

#[test]
fn the_same_account_written_differently_gets_the_same_key() {
    let plain = login("https://example.test", "Person@Example.test", "secret");
    let dressed = login(
        "https://Example.TEST/login?next=1",
        "person@example.test",
        "secret",
    );
    assert_eq!(duplicate_key(&plain), duplicate_key(&dressed));
}

#[test]
fn different_accounts_on_one_site_stay_separate() {
    let first = login("https://example.test", "alice", "secret");
    let second = login("https://example.test", "bob", "secret");
    assert_ne!(duplicate_key(&first), duplicate_key(&second));
}

#[test]
fn an_entry_with_neither_address_nor_username_is_not_matched_against_anything() {
    let empty = login("", "", "secret");
    assert!(!is_duplicate_key_eligible(&empty));
    assert!(is_duplicate_key_eligible(&login(
        "https://example.test",
        "",
        "secret"
    )));
    assert!(is_duplicate_key_eligible(&login("", "person", "secret")));
}

#[test]
fn importing_the_same_row_twice_skips_the_second_copy() {
    let existing = vec![login("https://example.test", "person", "secret")];
    let index = entries_by_duplicate_key(&existing);
    let again = login("https://example.test", "person", "secret");
    assert!(should_skip_exact_duplicate(&again, &index, &[]));
}

#[test]
fn a_changed_password_for_a_known_account_is_not_skipped() {
    let existing = vec![login("https://example.test", "person", "old-secret")];
    let index = entries_by_duplicate_key(&existing);
    let rotated = login("https://example.test", "person", "new-secret");
    assert!(
        !should_skip_exact_duplicate(&rotated, &index, &[]),
        "a rotated password would have been discarded"
    );
}

#[test]
fn an_account_that_is_not_in_the_vault_is_never_skipped() {
    let existing = vec![login("https://example.test", "person", "secret")];
    let index = entries_by_duplicate_key(&existing);
    assert!(!should_skip_exact_duplicate(
        &login("https://other.test", "person", "secret"),
        &index,
        &[]
    ));
    assert!(!should_skip_exact_duplicate(
        &login("https://example.test", "someone", "secret"),
        &index,
        &[]
    ));
}

#[test]
fn contents_match_only_when_every_carried_field_agrees() {
    let left = login("https://example.test", "person", "secret");
    assert!(entry_contents_match(&left, &left.clone()));

    let mut noted = left.clone();
    noted.notes = Some("a note".into());
    assert!(!entry_contents_match(&left, &noted));

    let mut coded = left.clone();
    coded.totp = Some("GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ".into());
    assert!(!entry_contents_match(&left, &coded));
}

#[test]
fn an_import_differing_only_in_extra_fields_is_not_skipped() {
    let existing = vec![login("https://example.test", "person", "secret")];
    let index = entries_by_duplicate_key(&existing);

    let mut custom = login("https://example.test", "person", "secret");
    custom.custom_fields.push(CustomFieldEntry {
        label: "pet".into(),
        value: "cat".into(),
        kind: "text".into(),
    });
    assert!(!should_skip_exact_duplicate(&custom, &index, &[]));

    let mut custom_kind = existing[0].clone();
    custom_kind.custom_fields = custom.custom_fields.clone();
    custom_kind.custom_fields[0].kind = "secret".into();
    assert!(!entry_contents_match(&custom_kind, &custom));

    let mut custom_value = custom.clone();
    custom_value.custom_fields[0].value = "dog".into();
    assert!(!entry_contents_match(&custom_value, &custom));

    let mut legacy = login("https://example.test", "person", "secret");
    legacy.legacy_fields.push(LegacyField {
        label: "pin".into(),
        value: "fictional-1234".into(),
        secret: true,
    });
    assert!(!should_skip_exact_duplicate(&legacy, &index, &[]));

    let mut addressed = login("https://example.test", "person", "secret");
    addressed.urls.push("https://login.example.test".into());
    assert!(!should_skip_exact_duplicate(&addressed, &index, &[]));

    let mut emailed = login("https://example.test", "person", "secret");
    emailed.email = "person@example.test".into();
    assert!(!should_skip_exact_duplicate(&emailed, &index, &[]));

    assert!(should_skip_exact_duplicate(
        &login("https://example.test", "person", "secret"),
        &index,
        &[]
    ));
}

#[test]
fn an_import_that_brings_a_tag_or_another_folder_is_not_skipped() {
    let mut saved = login("https://example.test", "person", "secret");
    saved.tags = vec!["boats".into(), "added in Sesame".into()];
    saved.folder_id = Some("fictional-folder".into());
    let folders = [Folder {
        id: "fictional-folder".into(),
        name: "Work".into(),
    }];
    let existing = vec![saved];
    let index = entries_by_duplicate_key(&existing);
    let skips = |tag: &str, folder: &str| {
        let mut imported = login("https://example.test", "person", "secret");
        imported.tags = vec![tag.into()];
        imported.folder = folder.into();
        should_skip_exact_duplicate(&imported, &index, &folders)
    };
    assert!(skips("boats", "work"));
    assert!(skips("boats", ""));
    assert!(!skips("family", "Work"));
    assert!(!skips("boats", "Home"));
}
