use sesame_core::imports::{
    import_browser_csv_entries, import_firefox_csv_entries, import_keepass_csv_entries,
    parse_import_entries,
};

const KEEPASSXC: &str = include_str!("fixtures/imports/keepassxc-2.7.6.csv");

fn chrome(csv: &str) -> Vec<sesame_core::types::VaultEntry> {
    import_browser_csv_entries(csv, "Chrome")
        .expect("Chrome import")
        .0
}

#[test]
fn a_password_keeps_the_whitespace_it_was_exported_with() {
    let entries =
        chrome("name,url,username,password\nExample,https://example.test,person,\"  spaced  \"\n");
    assert_eq!(entries[0].password, "  spaced  ");
}

#[test]
fn a_password_keeps_an_interior_comma_and_quote() {
    let entries =
        chrome("name,url,username,password\nExample,https://example.test,person,\"a,b\"\"c\"\n");
    assert_eq!(entries[0].password, "a,b\"c");
}

#[test]
fn a_password_keeps_an_embedded_newline() {
    let entries = chrome(
        "name,url,username,password\nExample,https://example.test,person,\"line1\nline2\"\n",
    );
    assert_eq!(entries[0].password, "line1\nline2");
}

#[test]
fn surrounding_whitespace_is_still_cleaned_off_the_fields_that_are_not_secret() {
    let entries = chrome(
        "name,url,username,password\n\"  Example  \",https://example.test,\"  person  \",secret\n",
    );
    assert_eq!(entries[0].title, "Example");
    assert_eq!(entries[0].username, "person");
}

#[test]
fn a_row_with_nothing_in_it_is_skipped_rather_than_imported_empty() {
    let entries = chrome("name,url,username,password\n,https://example.test,,\nReal,https://real.test,person,secret\n");
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].title, "Real");
}

#[test]
fn a_file_without_the_expected_columns_is_refused_with_a_readable_message() {
    let Err(error) = import_browser_csv_entries("colour,size\nred,large\n", "Chrome") else {
        panic!("a shopping list is not a password export");
    };
    assert!(error.to_string().contains("Chrome"), "{error}");
}

#[test]
fn headers_are_matched_regardless_of_case_and_spacing() {
    let entries =
        chrome("Name, URL , Username ,Password\nExample,https://example.test,person,secret\n");
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].password, "secret");
}

#[test]
fn firefox_and_keepass_exports_are_read_by_their_own_column_names() {
    let firefox = import_firefox_csv_entries(
        "url,username,password,httpRealm,formActionOrigin,guid,timeCreated,timeLastUsed,timePasswordChanged\nhttps://example.test,person,secret,,,,,,\n",
    )
    .expect("Firefox import")
    .0;
    assert_eq!(firefox[0].password, "secret");

    let keepass = import_keepass_csv_entries(
        "\"Group\",\"Title\",\"Username\",\"Password\",\"URL\",\"Notes\"\n\"Root\",\"Example\",\"person\",\"  secret  \",\"https://example.test\",\"\"\n",
    )
    .expect("KeePass import")
    .0;
    assert_eq!(keepass[0].password, "  secret  ");
}

fn keepass(csv: &str) -> Vec<sesame_core::types::VaultEntry> {
    parse_import_entries(csv, "keepass-csv")
        .expect("KeePass import")
        .entries
}

#[test]
fn a_keepassxc_export_keeps_its_groups_as_folders() {
    let entries = keepass(KEEPASSXC);
    let folders: Vec<_> = entries
        .iter()
        .map(|entry| (entry.title.as_str(), entry.folder.as_str()))
        .collect();
    assert_eq!(
        folders,
        [
            ("Harbor", ""),
            ("Quay", "Work"),
            ("Lighthouse", "Work/Servers"),
            ("Ferry", "Travel, 2026"),
            ("Steam", "Travel, 2026"),
            ("Old pier", "Recycle Bin"),
        ]
    );
}

#[test]
fn a_keepassxc_export_adds_only_a_hidden_field_for_a_code_sesame_cannot_use() {
    for entry in keepass(KEEPASSXC) {
        let fields: Vec<_> = entry
            .custom_fields
            .iter()
            .map(|field| (field.label.as_str(), field.kind.as_str()))
            .collect();
        if entry.title == "Steam" {
            assert_eq!(fields, [("TOTP", "secret")]);
            assert!(entry.custom_fields[0].value.contains("encoder=steam"));
            assert_eq!(entry.totp, None);
        } else {
            assert!(fields.is_empty(), "{}: {fields:?}", entry.title);
            assert_eq!(entry.totp.is_some(), entry.title == "Ferry");
        }
    }
    let unreadable =
        &keepass("Title,Username,Password,URL,TOTP\nBoat,alex,fictional-one,,not a code\n")[0];
    assert_eq!(unreadable.totp, None);
    assert_eq!(unreadable.custom_fields[0].value, "not a code");
}

#[test]
fn a_keepassxc_export_keeps_when_a_login_was_made_and_last_changed() {
    let entries = keepass(KEEPASSXC);
    let quay = entries
        .iter()
        .find(|entry| entry.title == "Quay")
        .expect("login");
    assert_eq!(quay.created_at, 1_641_092_645);
    assert_eq!(quay.password_updated_at, 1_793_588_645);
}

#[test]
fn a_keepass_date_that_is_unreadable_or_in_the_future_counts_as_today() {
    let entries = keepass(
        "\"Group\",\"Title\",\"Username\",\"Password\",\"URL\",\"Last Modified\",\"Created\"\n\"Root\",\"Example\",\"person\",\"secret\",\"\",\"9999-01-01T00:00:00Z\",\"yesterday\"\n",
    );
    assert_eq!(entries[0].created_at, entries[0].updated_at);
    assert_eq!(entries[0].password_updated_at, entries[0].updated_at);
}

#[test]
fn keepass_groups_without_a_shared_top_group_keep_their_whole_path() {
    let entries = keepass(
        "\"Group\",\"Title\",\"Username\",\"Password\",\"URL\",\"Account number\"\n\"Home/Bills\",\"Water\",\"person\",\"secret\",\"\",\"fictional-7\"\n\"Work\",\"Mail\",\"person\",\"secret\",\"\",\"\"\n",
    );
    assert_eq!(entries[0].folder, "Home/Bills");
    assert_eq!(entries[1].folder, "Work");
    assert_eq!(entries[0].custom_fields[0].value, "fictional-7");
}

#[test]
fn a_long_database_name_does_not_swallow_the_group_below_it() {
    let name = "D".repeat(120);
    let entries = keepass(&format!(
        "\"Group\",\"Title\",\"Username\",\"Password\",\"URL\"\n\"{name}/Work\",\"Example\",\"person\",\"secret\",\"\"\n"
    ));
    assert_eq!(entries[0].folder, "Work");
}

#[test]
fn a_very_long_keepass_group_is_shortened_instead_of_stopping_the_import() {
    let group = "Deep/".repeat(60);
    let entries = keepass(&format!(
        "\"Group\",\"Title\",\"Username\",\"Password\",\"URL\"\n\"{group}\",\"Example\",\"person\",\"secret\",\"\"\n"
    ));
    assert!(entries[0].folder.starts_with("Deep/Deep/"));
    assert!(entries[0].folder.chars().count() <= 100);

    let cut_at_a_space = format!("{} boats", "D".repeat(99));
    let entries = keepass(&format!(
        "\"Group\",\"Title\",\"Username\",\"Password\",\"URL\"\n\"Root/{cut_at_a_space}\",\"Example\",\"person\",\"secret\",\"\"\n"
    ));
    assert_eq!(entries[0].folder, "D".repeat(99));
}

#[test]
fn an_unreasonably_large_file_is_refused_before_it_is_parsed() {
    let huge = format!(
        "name,url,username,password\n{}",
        "x".repeat(26 * 1024 * 1024)
    );
    let Err(error) = parse_import_entries(&huge, "chrome-csv") else {
        panic!("a file past the ceiling must be refused");
    };
    assert!(error.to_string().contains("too large"), "{error}");
}

#[test]
fn a_csv_past_the_item_cap_fails_before_the_trailing_row_is_read() {
    let mut csv = String::from("name,url,username,password\n");
    for _ in 0..100_001 {
        csv.push_str("Example,,,\n");
    }
    csv.push_str("\"a row that never terminates\n");
    let error = parse_import_entries(&csv, "chrome-csv")
        .err()
        .expect("the item cap must refuse the import");
    assert!(error.contains("too many entries"), "{error}");
}

#[test]
fn a_json_past_the_item_cap_fails_before_the_trailing_item_is_converted() {
    let mut json = String::from("{\"items\":[");
    for index in 0..=100_001 {
        if index > 0 {
            json.push(',');
        }
        if index == 100_001 {
            json.push_str("{\"type\":1,\"name\":\"a\",\"notes\":\"");
            json.push_str(&"x".repeat(64 * 1024 + 1));
            json.push_str("\",\"login\":{}}");
        } else {
            json.push_str("{\"type\":1,\"name\":\"a\",\"login\":{}}");
        }
    }
    json.push_str("]}");
    let error = parse_import_entries(&json, "bitwarden-json")
        .err()
        .expect("the item cap must refuse the import");
    assert!(error.contains("too many entries"), "{error}");
}

#[test]
fn a_field_past_the_field_limit_is_refused_with_its_name() {
    let oversized = "x".repeat(64 * 1024 + 1);
    let csv =
        format!("name,url,username,password\n{oversized},https://example.test,person,secret\n");
    let error = parse_import_entries(&csv, "chrome-csv")
        .err()
        .expect("an oversized field must be refused");
    assert!(error.contains("login name"), "{error}");

    let json = format!(
        r#"{{"items":[{{"type":1,"name":"Example","notes":"{oversized}","login":{{"username":"person","password":"secret"}}}}]}}"#
    );
    let error = parse_import_entries(&json, "bitwarden-json")
        .err()
        .expect("an oversized field must be refused");
    assert!(error.contains("notes"), "{error}");
}

#[test]
fn an_oversized_secret_is_refused_with_its_name() {
    let oversized = "x".repeat(64 * 1024 + 1);
    let csv =
        format!("name,url,username,password\nExample,https://example.test,person,{oversized}\n");
    let error = parse_import_entries(&csv, "chrome-csv")
        .err()
        .expect("an oversized password must be refused");
    assert!(error.contains("password"), "{error}");

    let json = format!(
        r#"{{"items":[{{"type":5,"name":"Deploy key","sshKey":{{"privateKey":"{oversized}","publicKey":"ssh-ed25519 AAAAC3NzaC1lZDI1NTE5 comment"}}}}]}}"#
    );
    let error = parse_import_entries(&json, "bitwarden-json")
        .err()
        .expect("an oversized private key must be refused");
    assert!(error.contains("private key"), "{error}");
}

#[test]
fn exact_values_keep_their_control_characters_through_the_import() {
    let export = r#"{
      "items": [
        {
          "type": 1,
          "name": "Example",
          "login": {
            "username": "person",
            "password": "line1\nline2\tend",
            "totp": "abc\tdef",
            "uris": [{ "uri": "https://example.test" }]
          },
          "fields": [
            { "name": "Backup codes", "value": "AB\tCD", "type": 0 }
          ]
        },
        {
          "type": 5,
          "name": "Deploy key",
          "sshKey": {
            "privateKey": "-----BEGIN KEY-----\nrow\tone\nrow two\n-----END KEY-----",
            "publicKey": "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5 comment"
          }
        }
      ]
    }"#;
    let parsed = parse_import_entries(export, "bitwarden-json").expect("Bitwarden import");
    let login = &parsed.entries[0];
    assert_eq!(login.password, "line1\nline2\tend");
    assert_eq!(login.totp.as_deref(), Some("abc\tdef"));
    assert_eq!(login.backup_codes, vec!["AB\tCD".to_string()]);
    let key = &parsed.ssh_keys[0];
    assert_eq!(
        key.private_key,
        "-----BEGIN KEY-----\nrow\tone\nrow two\n-----END KEY-----"
    );
}

#[test]
fn control_and_bidi_characters_are_stripped_from_display_text() {
    let csv = "name,url,username,password,note\n\"Ex\u{0007}ám\u{202E}ple😀\",https://example.test,\"per\u{000A}son\",secret,\"no\u{0085}te\u{2066}s\"\n";
    let parsed = parse_import_entries(csv, "chrome-csv").expect("Chrome import");
    let entry = &parsed.entries[0];
    assert_eq!(entry.title, "Exámple😀");
    assert_eq!(entry.username, "person");
    assert_eq!(entry.password, "secret");
    assert_eq!(entry.notes.as_deref(), Some("notes"));
}

#[test]
fn a_bitwarden_secure_note_keeps_its_line_breaks() {
    let export = r#"{
      "items": [
        { "type": 2, "name": "Recovery", "notes": "line one\nline two" }
      ]
    }"#;
    let parsed = parse_import_entries(export, "bitwarden-json").expect("Bitwarden import");
    assert_eq!(parsed.secure_notes.len(), 1);
    assert_eq!(parsed.secure_notes[0].content, "line one\nline two");
}

#[test]
fn a_login_note_keeps_its_line_breaks() {
    let export = r#"{
      "items": [
        { "type": 1, "name": "Example", "notes": "first line\nsecond line",
          "login": { "username": "person", "password": "secret", "uris": [{ "uri": "https://example.test" }] } }
      ]
    }"#;
    let parsed = parse_import_entries(export, "bitwarden-json").expect("Bitwarden import");
    assert_eq!(
        parsed.entries[0].notes.as_deref(),
        Some("first line\nsecond line")
    );
}

#[test]
fn a_bitwarden_identity_address_keeps_its_line_breaks() {
    let export = r#"{
      "items": [
        { "type": 4, "name": "Home", "identity": { "address1": "12 Example Street\nFlat 3" } }
      ]
    }"#;
    let parsed = parse_import_entries(export, "bitwarden-json").expect("Bitwarden import");
    assert_eq!(parsed.identities.len(), 1);
    assert_eq!(
        parsed.identities[0].address_line1,
        "12 Example Street\nFlat 3"
    );
}

#[test]
fn tabs_survive_in_a_note_and_line_separators_do_not() {
    let csv = "name,url,username,password,note\nExample,https://example.test,person,secret,\"col\tumn\u{2028}end\u{2029}\u{FEFF}\"\n";
    let parsed = parse_import_entries(csv, "chrome-csv").expect("Chrome import");
    assert_eq!(parsed.entries[0].notes.as_deref(), Some("col\tumnend"));
}

#[test]
fn bidi_and_zero_width_characters_are_stripped_from_single_line_fields() {
    let username = "per\u{200E}so\u{200F}n\u{061C}\u{200B}\u{200C}\u{200D}\u{FEFF}\u{2028}\u{2029}";
    let csv =
        format!("name,url,username,password\nExample,https://example.test,{username},secret\n");
    let parsed = parse_import_entries(&csv, "chrome-csv").expect("Chrome import");
    assert_eq!(parsed.entries[0].username, "person\u{200C}\u{200D}");
}

#[test]
fn a_persian_style_display_name_keeps_its_zero_width_non_joiner() {
    let csv = "name,url,username,password\n\"کتاب\u{200C}ها\",https://example.test,person,secret\n";
    let parsed = parse_import_entries(csv, "chrome-csv").expect("Chrome import");
    assert_eq!(parsed.entries[0].title, "کتاب\u{200C}ها");
}

#[test]
fn a_single_line_display_field_keeps_its_zero_width_joiner() {
    let csv =
        "name,url,username,password\nExample,https://example.test,\"fam\u{200D}ily\",secret\n";
    let parsed = parse_import_entries(csv, "chrome-csv").expect("Chrome import");
    assert_eq!(parsed.entries[0].username, "fam\u{200D}ily");
}

#[test]
fn a_note_keeps_a_zero_width_joiner_emoji_sequence() {
    let csv = "name,url,username,password,note\nExample,https://example.test,person,secret,\"\u{1F469}\u{200D}\u{1F4BB} codes\"\n";
    let parsed = parse_import_entries(csv, "chrome-csv").expect("Chrome import");
    assert_eq!(
        parsed.entries[0].notes.as_deref(),
        Some("\u{1F469}\u{200D}\u{1F4BB} codes")
    );
}

#[test]
fn secrets_keep_their_zero_width_characters_byte_for_byte() {
    let export = r#"{
      "items": [
        {
          "type": 1,
          "name": "Example",
          "login": {
            "username": "person",
            "password": "before\u0007\u200C\u200D\u202Eafter",
            "totp": "ABCDEF\t\u200C\u200D",
            "uris": [{ "uri": "https://example.test" }]
          },
          "fields": [
            { "name": "Recovery note", "value": "note\u200C\u200D\u0007secret", "type": 1 }
          ]
        },
        {
          "type": 5,
          "name": "Deploy key",
          "sshKey": {
            "privateKey": "-----BEGIN KEY-----\n\u200C\u200D\trow\n-----END KEY-----",
            "publicKey": "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5\u200D comment"
          }
        }
      ]
    }"#;
    let parsed = parse_import_entries(export, "bitwarden-json").expect("Bitwarden import");
    let login = &parsed.entries[0];
    assert_eq!(
        login.password,
        "before\u{0007}\u{200C}\u{200D}\u{202E}after"
    );
    assert_eq!(login.totp.as_deref(), Some("ABCDEF\t\u{200C}\u{200D}"));
    assert_eq!(
        login.custom_fields[0].value,
        "note\u{200C}\u{200D}\u{0007}secret"
    );
    assert_eq!(login.custom_fields[0].kind, "secret");
    let key = &parsed.ssh_keys[0];
    assert_eq!(
        key.private_key,
        "-----BEGIN KEY-----\n\u{200C}\u{200D}\trow\n-----END KEY-----"
    );
    assert_eq!(
        key.public_key,
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5\u{200D} comment"
    );
}

#[test]
fn an_unknown_source_is_refused_rather_than_guessed_at() {
    assert!(parse_import_entries("name,url,username,password\n", "not-a-real-manager").is_err());
}

const BITWARDEN_SSH_AND_PASSKEY: &str = r#"{
  "folders": [],
  "items": [
    {
      "type": 5,
      "name": "Deploy key",
      "notes": "build server",
      "sshKey": {
        "privateKey": "-----BEGIN OPENSSH PRIVATE KEY----- fictional",
        "publicKey": "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5 deploy@build",
        "keyFingerprint": "SHA256:zzz"
      }
    },
    {
      "type": 1,
      "name": "Example",
      "login": {
        "username": "person",
        "password": "secret",
        "uris": [{ "uri": "https://example.test" }],
        "fido2Credentials": [
          { "credentialId": "one", "rpId": "example.test" },
          { "credentialId": "two", "rpId": "example.test" }
        ]
      }
    }
  ]
}"#;

#[test]
fn a_bitwarden_ssh_key_becomes_an_ssh_key_item() {
    let parsed = parse_import_entries(BITWARDEN_SSH_AND_PASSKEY, "bitwarden-json")
        .expect("Bitwarden JSON import");
    assert_eq!(parsed.ssh_keys.len(), 1);
    let key = &parsed.ssh_keys[0];
    assert_eq!(key.title, "Deploy key");
    assert_eq!(key.key_type, "ssh-ed25519");
    assert!(key.private_key.contains("fictional"));
    assert_eq!(
        key.public_key,
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5 deploy@build"
    );
    assert_eq!(key.notes, "build server");
}

#[test]
fn a_bitwarden_ssh_key_is_no_longer_counted_as_unsupported() {
    let parsed = parse_import_entries(BITWARDEN_SSH_AND_PASSKEY, "bitwarden-json")
        .expect("Bitwarden JSON import");
    assert_eq!(parsed.intentionally_omitted_items, 0);
    assert_eq!(parsed.fidelity.unsupported_items.intentionally_omitted, 0);
}

#[test]
fn a_bitwarden_export_with_only_ssh_keys_is_accepted() {
    let export = r#"{
      "items": [
        { "type": 5, "name": "Deploy key", "notes": "",
          "sshKey": { "privateKey": "fictional-private", "publicKey": "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5 deploy@build" } }
      ]
    }"#;
    let parsed = parse_import_entries(export, "bitwarden-json").expect("SSH-only Bitwarden import");
    assert_eq!(parsed.ssh_keys.len(), 1);
}

#[test]
fn bitwarden_attachments_are_reported_rather_than_dropped_in_silence() {
    let export = r#"{
      "items": [
        { "type": 1, "name": "Example", "notes": "",
          "attachments": [ { "id": "a1", "fileName": "scan.pdf" } ],
          "login": { "username": "person", "password": "secret", "uris": [ { "uri": "https://example.test" } ] } }
      ]
    }"#;
    let parsed = parse_import_entries(export, "bitwarden-json").expect("Bitwarden import");
    assert_eq!(parsed.entries.len(), 1);
    assert_eq!(parsed.fidelity.logins.intentionally_omitted, 1);
}

#[test]
fn bitwarden_passkeys_are_reported_rather_than_dropped_in_silence() {
    let parsed = parse_import_entries(BITWARDEN_SSH_AND_PASSKEY, "bitwarden-json")
        .expect("Bitwarden JSON import");
    assert_eq!(parsed.passkeys_not_imported, 2);
    assert_eq!(parsed.fidelity.passkeys.intentionally_omitted, 2);
    // The login carrying them still imports normally.
    assert_eq!(parsed.entries.len(), 1);
    assert_eq!(parsed.entries[0].password, "secret");
}

const OTPAUTH_LIST: &str = "\
otpauth://totp/GitHub:me%40example.test?secret=JBSWY3DPEHPK3PXP&issuer=GitHub&digits=6&period=30
# a comment line that is not a link
otpauth://totp/Fastmail?secret=JBSWY3DPEHPK3PXP&digits=8&period=60
";

#[test]
fn an_otpauth_list_becomes_code_only_entries() {
    let parsed = parse_import_entries(OTPAUTH_LIST, "otpauth-txt").expect("otpauth import");
    assert_eq!(parsed.entries.len(), 2);
    let github = &parsed.entries[0];
    assert_eq!(github.title, "GitHub");
    assert_eq!(github.username, "me@example.test");
    // A code has no password to save, which is the whole point of the format.
    assert!(github.password.is_empty());
    assert!(github.totp.is_some());
    assert_eq!(parsed.entries[1].title, "Fastmail");
}

#[test]
fn a_file_with_no_links_is_refused_with_a_readable_message() {
    let error = parse_import_entries("nothing to see here\n", "otpauth-txt")
        .err()
        .expect("should be refused");
    assert!(error.contains("otpauth://"), "unexpected message: {error}");
}

const AEGIS_JSON: &str = r#"{
  "db": { "entries": [
    { "type": "totp", "name": "me@example.test", "issuer": "GitHub",
      "info": { "secret": "JBSWY3DPEHPK3PXP", "digits": 6, "period": 30, "algo": "SHA256" } },
    { "type": "hotp", "name": "counter", "issuer": "Legacy",
      "info": { "secret": "JBSWY3DPEHPK3PXP" } }
  ] }
}"#;

#[test]
fn aegis_time_based_codes_import_and_counter_based_ones_are_counted() {
    let parsed = parse_import_entries(AEGIS_JSON, "aegis-json").expect("aegis import");
    assert_eq!(parsed.entries.len(), 1);
    assert_eq!(parsed.entries[0].title, "GitHub");
    assert_eq!(parsed.entries[0].username, "me@example.test");
    assert_eq!(parsed.intentionally_omitted_items, 1);
    assert_eq!(parsed.fidelity.unsupported_items.intentionally_omitted, 1);
    assert_eq!(parsed.fidelity.logins.intentionally_omitted, 0);
}

const TWOFAS_JSON: &str = r#"{
  "services": [
    { "name": "GitHub", "secret": "JBSWY3DPEHPK3PXP",
      "otp": { "account": "me@example.test", "issuer": "GitHub", "digits": 6, "period": 30, "tokenType": "TOTP" } },
    { "name": "NoOtpBlock", "secret": "JBSWY3DPEHPK3PXP" }
  ]
}"#;

#[test]
fn twofas_services_import_with_and_without_an_otp_block() {
    let parsed = parse_import_entries(TWOFAS_JSON, "2fas-json").expect("2fas import");
    assert_eq!(parsed.entries.len(), 2);
    assert_eq!(parsed.entries[0].title, "GitHub");
    assert_eq!(parsed.entries[1].title, "NoOtpBlock");
}

#[test]
fn a_malformed_secret_is_counted_rather_than_saved_as_a_broken_code() {
    let broken =
        r#"{ "services": [ { "name": "Bad", "secret": "!!!!", "otp": { "account": "x" } } ] }"#;
    let error = parse_import_entries(broken, "2fas-json")
        .err()
        .expect("should be refused");
    assert!(error.contains("no time-based codes"), "unexpected: {error}");
}

#[test]
fn a_link_with_no_label_is_named_rather_than_dropped_in_silence() {
    let parsed = parse_import_entries(
        "otpauth://totp/?secret=JBSWY3DPEHPK3PXP&digits=6&period=30\n",
        "otpauth-txt",
    )
    .expect("otpauth import");
    assert_eq!(parsed.entries.len(), 1);
    assert_eq!(parsed.entries[0].title, "Imported code");
    assert!(parsed.entries[0].totp.is_some());
}

#[test]
fn an_aegis_hash_algorithm_survives_the_import() {
    let parsed = parse_import_entries(AEGIS_JSON, "aegis-json").expect("aegis import");
    let totp = parsed.entries[0].totp.as_deref().expect("totp");
    // Without this the code imports cleanly and then generates the wrong digits
    // forever, because otpauth treats a missing algorithm as SHA1.
    assert!(totp.contains("algorithm=SHA256"), "algorithm lost: {totp}");
}

#[test]
fn an_unknown_hash_algorithm_is_refused_rather_than_read_as_sha1() {
    let export = r#"{ "db": { "entries": [
        { "type": "totp", "name": "me", "issuer": "Odd",
          "info": { "secret": "JBSWY3DPEHPK3PXP", "algo": "MD5" } } ] } }"#;
    let error = parse_import_entries(export, "aegis-json")
        .err()
        .expect("should be refused");
    assert!(error.contains("no time-based codes"), "unexpected: {error}");
}

#[test]
fn a_password_protected_2fas_export_says_so() {
    let export = r#"{ "services": [], "servicesEncrypted": "abc123", "schemaVersion": 4 }"#;
    let error = parse_import_entries(export, "2fas-json")
        .err()
        .expect("should be refused");
    assert!(error.contains("password protected"), "unexpected: {error}");
}

#[test]
fn an_encoded_colon_in_a_label_does_not_split_the_issuer() {
    let parsed = parse_import_entries(
        "otpauth://totp/ACME%3A%20Inc:me@example.test?secret=JBSWY3DPEHPK3PXP\n",
        "otpauth-txt",
    )
    .expect("otpauth import");
    assert_eq!(parsed.entries[0].title, "ACME: Inc");
    assert_eq!(parsed.entries[0].username, "me@example.test");
}
