use super::*;
use crate::imports::{
    accept_import, parse_keepass_database, IMPORT_TOO_MANY_ENTRIES, KEEPASS_DATABASE,
    MAX_IMPORT_ITEMS,
};
use crate::snapshot::totp_from_value;
use crate::{
    backup::save_import,
    loader::{Credential, VaultLoader},
    UnlockedVault,
};

const PASSWORD: &str = "open sesame demo";
const VAULT_PASSWORD: &str = "fictional master password 01";
const VAULT: &[u8] = include_bytes!("../../tests/fixtures/compatibility/v0.1.0.sesame");
const EVERYTHING: &[u8] =
    include_bytes!("../../tests/fixtures/imports/keepassxc-2.7.6/everything.kdbx");
const CHACHA20_AND_AES_KDF: &[u8] =
    include_bytes!("../../tests/fixtures/imports/keepassxc-2.7.6/chacha20-aes-kdf.kdbx");
const ARGON2ID: &[u8] =
    include_bytes!("../../tests/fixtures/imports/keepassxc-2.7.6/argon2id.kdbx");
const TWOFISH: &[u8] = include_bytes!("../../tests/fixtures/imports/keepassxc-2.7.6/twofish.kdbx");
const KEY_FILE: &[u8] =
    include_bytes!("../../tests/fixtures/imports/keepassxc-2.7.6/key-file.kdbx");
const OLDER_FORMAT: &[u8] =
    include_bytes!("../../tests/fixtures/imports/keepassxc-2.7.6/older-format.kdbx");

fn imported() -> ParsedImport {
    parse_keepass_database(EVERYTHING, PASSWORD).expect("KeePassXC database")
}

fn refusal(database: &[u8], password: &str) -> String {
    parse_keepass_database(database, password)
        .err()
        .expect("refused")
}

fn imported_after(
    change: impl FnOnce(&str) -> String,
    files: &[(&str, usize)],
) -> VaultResult<ParsedImport> {
    let mut opened = kdbx::open(EVERYTHING, PASSWORD).expect("KeePassXC database");
    for (reference, size) in files {
        opened
            .files
            .insert(reference.to_string(), Zeroizing::new(vec![7; *size]));
    }
    let xml = std::str::from_utf8(&opened.content[opened.xml_start..]).expect("text");
    let document = change(xml);
    let document = read_document(&document)?;
    KeepassDatabase {
        revealed: reveal(&document, &mut opened.protected_values)?,
        document: &document,
        files: opened.files,
    }
    .import()
}

fn start_of(xml: &str, title: &str, tag: &str) -> usize {
    let title = xml
        .find(&format!("<Value>{title}</Value>"))
        .expect("login in the database");
    xml[..title].rfind(tag).expect("start")
}

fn id_of<'a>(xml: &'a str, title: &str) -> &'a str {
    let id = &xml[start_of(xml, title, "<UUID>") + "<UUID>".len()..];
    &id[..id.find('<').expect("end of the id")]
}

fn with_fields(xml: &str, title: &str, fields: &[(&str, &str)]) -> String {
    let (before, after) = xml.split_at(start_of(xml, title, "<String>"));
    let fields: String = fields
        .iter()
        .map(|(key, value)| format!("<String><Key>{key}</Key><Value>{value}</Value></String>"))
        .collect();
    format!("{before}{fields}{after}")
}

fn login<'a>(parsed: &'a ParsedImport, title: &str) -> &'a VaultEntry {
    parsed
        .entries
        .iter()
        .find(|entry| entry.title == title)
        .expect("imported login")
}

fn field<'a>(entry: &'a VaultEntry, label: &str) -> Option<(&'a str, &'a str)> {
    entry
        .custom_fields
        .iter()
        .find(|field| field.label == label)
        .map(|field| (field.value.as_str(), field.kind.as_str()))
}

#[test]
fn a_keepassxc_login_keeps_its_folder_tags_addresses_dates_and_notes() {
    let parsed = imported();
    let folders: Vec<_> = parsed
        .entries
        .iter()
        .map(|entry| (entry.title.as_str(), entry.folder.as_str()))
        .collect();
    assert_eq!(
        folders,
        [
            ("Harbor", ""),
            ("Steam", "Work"),
            ("Lighthouse", "Work"),
            ("Quay", "Work/Servers"),
            ("Old boat", "Recycle Bin"),
        ]
    );
    let harbor = login(&parsed, "Harbor");
    assert_eq!(harbor.url, "https://harbor.example");
    assert_eq!(harbor.username, "alex@example.com");
    assert_eq!(harbor.notes.as_deref(), Some("Berth 12"));
    assert_eq!(harbor.tags, ["boats", "family"]);
    assert_eq!(
        harbor.urls,
        ["https://harbor.example", "https://login.harbor.example"]
    );
    assert_eq!(harbor.created_at, 1_680_674_828);
    assert_eq!(field(harbor, "Expires"), Some(("2028-02-03", "text")));
}

#[test]
fn added_keepassxc_fields_are_kept_and_protected_ones_stay_hidden() {
    let parsed = imported();
    let harbor = login(&parsed, "Harbor");
    assert_eq!(field(harbor, "Member number"), Some(("4417", "text")));
    assert_eq!(
        field(harbor, "Security answer"),
        Some(("fictional answer", "secret"))
    );
    let quay = login(&parsed, "Quay");
    assert_eq!(field(quay, "URL"), Some(("ssh://quay.example", "text")));
}

#[test]
fn a_keepassxc_passkey_goes_only_into_the_passkey() {
    let parsed = imported();
    let harbor = login(&parsed, "Harbor");
    let [passkey] = harbor.passkeys.as_slice() else {
        panic!("one passkey");
    };
    assert_eq!(passkey.rp_id, "harbor.example");
    assert_eq!(passkey.username, "alex@example.com");
    assert_eq!(passkey.credential_id, "ZmljdGlvbmFsLWNyZWRlbnRpYWw");
    assert_eq!(passkey.user_handle, "ZmljdGlvbmFsLXVzZXI");
    assert!(harbor
        .custom_fields
        .iter()
        .all(|field| !field.label.contains("PASSKEY") && !field.value.contains("PRIVATE KEY")));
}

#[test]
fn a_keepassxc_passkey_that_cannot_be_read_is_counted() {
    let parsed = imported_after(
        |xml| xml.replace("<Value>harbor.example</Value>", "<Value> </Value>"),
        &[],
    )
    .expect("changed database");
    assert_eq!(parsed.passkeys_not_imported, 2);
    assert!(parsed.entries.iter().all(|entry| entry.passkeys.is_empty()));
}

#[test]
fn keepassxc_codes_keep_their_length_and_interval() {
    let parsed = imported();
    let code = |title: &str| {
        let value = login(&parsed, title).totp.as_deref().expect("code");
        let totp = totp_from_value(value).expect("usable code");
        (totp.digits(), totp.step())
    };
    assert_eq!(code("Harbor"), (8, 60));
    assert_eq!(code("Lighthouse"), (8, 45));
    assert_eq!(code("Quay"), (6, 30));
    assert!(login(&parsed, "Quay")
        .totp
        .as_deref()
        .is_some_and(|value| value.contains("SHA256")));
}

#[test]
fn a_steam_code_stays_as_a_hidden_field() {
    let parsed = imported();
    let steam = login(&parsed, "Steam");
    assert_eq!(steam.totp, None);
    assert_eq!(
        field(steam, "TOTP Seed"),
        Some(("JBSWY3DPEHPK3PXP", "secret"))
    );
    assert_eq!(field(steam, "TOTP Settings"), Some(("30;S", "text")));
}

#[test]
fn a_code_sesame_cannot_use_is_hidden_even_when_keepassxc_shows_it() {
    let secrets = [
        (
            "otp",
            "otpauth://totp/Boat?secret=JBSWY3DPEHPK3PXP&amp;encoder=steam",
        ),
        ("TOTP Seed", "JBSWY3DPEHPK3PXP"),
        ("TimeOtp-Secret-Base32", "JBSWY3DPEHPK3PXP"),
        ("HmacOtp-Secret-Base32", "JBSWY3DPEHPK3PXP"),
    ];
    let parsed = imported_after(|xml| with_fields(xml, "Old boat", &secrets), &[])
        .expect("changed database");
    let boat = login(&parsed, "Old boat");
    assert_eq!(boat.totp, None);
    for (key, _) in secrets {
        assert_eq!(
            field(boat, key).map(|(_, kind)| kind),
            Some("secret"),
            "{key}"
        );
    }
}

fn saved_and_opened_again(parsed: ParsedImport) -> ParsedImport {
    let directory = std::env::temp_dir().join(format!("sesame-keepass-{}", random_id()));
    std::fs::create_dir(&directory).expect("vault folder");
    let path = directory.join("vault.sesame");
    std::fs::write(&path, VAULT).expect("vault file");
    let open = || {
        let file = std::fs::read(&path).expect("vault bytes");
        VaultLoader::load(&file, Credential::MasterPassword(VAULT_PASSWORD)).expect("opened vault")
    };
    let mut session = UnlockedVault::from_opened(path.clone(), &open()).expect("session");
    let mut payload = session.open_payload().expect("payload").clone();
    payload.entries = parsed.entries;
    save_import(&mut session, payload).expect("saved import");
    let entries = open().payload.entries.clone();
    std::fs::remove_dir_all(directory).expect("removed vault folder");
    ParsedImport {
        entries,
        ..ParsedImport::default()
    }
}

#[test]
fn a_secret_under_an_untidy_field_name_is_hidden_after_the_vault_is_opened_again() {
    let untidy = [
        ("TOTP Seed ", 2),
        (" otp", 2),
        ("OTP", 2),
        ("totp seed", 2),
        ("timeotp-secret-base32 ", 2),
        ("HMACOTP-SECRET", 2),
        ("TOTP  Seed", 2),
        ("TOTP_Seed", 2),
        ("TOTP Seed #2", 2),
        ("TimeOtp - Secret - Base32", 2),
        ("TOTP", 2),
        ("TOTP Secret", 2),
        ("OTP Secret", 2),
        ("2FA Secret", 2),
        ("Password ", 1),
        ("password", 1),
        ("Pass - Word", 1),
        ("Password #2", 1),
        ("Private Key", 1),
        ("private_key 3", 1),
        ("OTP ٢", 2),
        ("TOTP Seed #２", 2),
        ("Password ２", 1),
        ("Private Key ３", 1),
    ];
    for (name, codes_kept_hidden) in untidy {
        let parsed = imported_after(
            |xml| with_fields(xml, "Old boat", &[(name, "JBSWY3DPEHPK3PXP")]),
            &[],
        )
        .expect("changed database");
        assert_eq!(parsed.codes_kept_hidden, codes_kept_hidden, "{name}");

        let saved = saved_and_opened_again(parsed);
        assert_eq!(
            field(login(&saved, "Old boat"), name.trim()),
            Some(("JBSWY3DPEHPK3PXP", "secret")),
            "{name}"
        );
    }
}

#[test]
fn a_password_that_points_at_another_login_is_replaced_by_the_real_one() {
    assert_eq!(
        login(&imported(), "Lighthouse").password,
        "fictional-harbor"
    );
}

fn with_entry(xml: &str, fields: &[(&str, &str)]) -> String {
    let (before, after) = xml.split_at(start_of(xml, "Old boat", "<Entry>"));
    let fields: String = fields
        .iter()
        .map(|(key, value)| format!("<String><Key>{key}</Key><Value>{value}</Value></String>"))
        .collect();
    format!("{before}<Entry>{fields}</Entry>{after}")
}

#[test]
fn a_copy_that_points_at_another_login_gets_its_username_and_password() {
    let parsed = imported_after(
        |xml| {
            let lighthouse = keepass_id(id_of(xml, "Lighthouse")).expect("id");
            let harbor = keepass_id(id_of(xml, "Harbor")).expect("id");
            with_entry(
                xml,
                &[
                    ("Title", "Copy"),
                    ("UserName", &format!("{{REF:U@I:{harbor}}}")),
                    ("Password", &format!("{{REF:P@I:{lighthouse}}}")),
                ],
            )
        },
        &[],
    )
    .expect("changed database");
    let copy = login(&parsed, "Copy");
    assert_eq!(copy.username, "alex@example.com");
    assert_eq!(copy.password, "fictional-harbor");
    assert_eq!(parsed.references_not_followed, 0);
}

#[test]
fn a_pointer_to_another_kind_of_field_or_a_protected_value_stays_a_pointer() {
    let parsed = imported_after(
        |xml| {
            let harbor = keepass_id(id_of(xml, "Harbor")).expect("id");
            let password = format!("{{REF:P@I:{harbor}}}");
            let notes = format!("{{REF:N@I:{harbor}}}");
            let username = format!("{{REF:U@I:{harbor}}}");
            let xml = xml.replace(
                "<Value>Berth 12</Value>",
                "<Value ProtectInMemory=\"True\">Berth 12</Value>",
            );
            with_entry(
                &xml,
                &[
                    ("Title", &password),
                    ("UserName", &notes),
                    ("URL", &password),
                    ("KP2A_URL", &password),
                    ("Notes", &notes),
                    ("Shared", &password),
                    ("Owner", &username),
                    ("KPEX_PASSKEY_PRIVATE_KEY_PEM", &password),
                    ("KPEX_PASSKEY_USERNAME", &password),
                ],
            )
        },
        &[],
    )
    .expect("changed database");
    assert_eq!(parsed.references_not_followed, 9);
    let copy = parsed
        .entries
        .iter()
        .find(|entry| entry.title.starts_with("{REF:"))
        .expect("login that only points");
    assert!(copy.username.starts_with("{REF:N@I:"), "{}", copy.username);
    let notes = copy.notes.as_deref().expect("notes");
    assert!(notes.starts_with("{REF:N@I:"), "{notes}");
    assert_eq!(copy.url, "");
    for label in ["URL", "KP2A_URL", "Shared"] {
        let (value, _) = field(copy, label).expect(label);
        assert!(value.starts_with("{REF:P@I:"), "{label}: {value}");
    }
    let (owner, _) = field(copy, "Owner").expect("added field");
    assert!(owner.starts_with("{REF:U@I:"), "{owner}");
}

#[test]
fn a_protected_extra_address_stays_hidden() {
    let parsed = imported_after(
        |xml| {
            with_fields(xml, "Old boat", &[("KP2A_URL_9", "https://boat.example")]).replace(
                "<Value>https://boat.example</Value>",
                "<Value ProtectInMemory=\"True\">https://boat.example</Value>",
            )
        },
        &[],
    )
    .expect("changed database");
    let boat = login(&parsed, "Old boat");
    assert_eq!(
        field(boat, "KP2A_URL_9"),
        Some(("https://boat.example", "secret"))
    );
    assert!(!boat.url.contains("boat.example"));
    assert!(boat.urls.iter().all(|url| !url.contains("boat.example")));
}

#[test]
fn a_protected_address_stays_hidden_next_to_a_readable_one_with_the_same_name() {
    for hidden_first in [true, false] {
        let mut addresses = ["https://berth.example", "https://quay.example"];
        if !hidden_first {
            addresses.reverse();
        }
        let parsed = imported_after(
            |xml| {
                with_fields(
                    xml,
                    "Old boat",
                    &addresses.map(|address| ("KP2A_URL_9", address)),
                )
                .replace(
                    "<Value>https://berth.example</Value>",
                    "<Value ProtectInMemory=\"True\">https://berth.example</Value>",
                )
            },
            &[],
        )
        .expect("changed database");
        let boat = login(&parsed, "Old boat");
        assert_eq!(
            field(boat, "KP2A_URL_9"),
            Some(("https://berth.example", "secret"))
        );
        assert_eq!(boat.url, "https://quay.example");
        assert!(boat.urls.iter().all(|url| !url.contains("berth.example")));
    }
}

#[test]
fn a_protected_main_address_is_hidden_only_next_to_a_readable_one_sesame_can_open() {
    let hidden = "https://berth.example";
    let readable = "https://quay.example";
    let unusable = "ssh://quay.example";
    for (addresses, website, kept) in [
        (vec![hidden, readable], readable, Some((hidden, "secret"))),
        (vec![readable, hidden], readable, Some((hidden, "secret"))),
        (vec![hidden], hidden, None),
        (vec![hidden, unusable], hidden, Some((unusable, "text"))),
    ] {
        let fields: Vec<_> = [("Title", "Pier")]
            .into_iter()
            .chain(addresses.iter().map(|address| ("URL", *address)))
            .collect();
        let parsed = imported_after(
            |xml| {
                with_entry(xml, &fields).replace(
                    "<Value>https://berth.example</Value>",
                    "<Value ProtectInMemory=\"True\">https://berth.example</Value>",
                )
            },
            &[],
        )
        .expect("changed database");
        let saved = saved_and_opened_again(parsed);
        let pier = login(&saved, "Pier");
        assert_eq!(pier.url, website, "{addresses:?}");
        assert!(
            pier.urls.iter().all(|url| url == website),
            "{addresses:?}: {:?}",
            pier.urls
        );
        assert_eq!(field(pier, "URL"), kept, "{addresses:?}");
    }
}

#[test]
fn addresses_sesame_cannot_open_keep_their_own_protection_under_the_same_name() {
    for hidden_first in [true, false] {
        let mut addresses = ["ssh://berth.example", "ssh://quay.example"];
        if !hidden_first {
            addresses.reverse();
        }
        let parsed = imported_after(
            |xml| {
                with_fields(
                    xml,
                    "Old boat",
                    &addresses.map(|address| ("KP2A_URL_9", address)),
                )
                .replace(
                    "<Value>ssh://berth.example</Value>",
                    "<Value ProtectInMemory=\"True\">ssh://berth.example</Value>",
                )
            },
            &[],
        )
        .expect("changed database");
        let boat = login(&parsed, "Old boat");
        let kind_of = |address: &str| {
            boat.custom_fields
                .iter()
                .find(|field| field.value == address)
                .map(|field| field.kind.as_str())
        };
        assert_eq!(kind_of("ssh://berth.example"), Some("secret"));
        assert_eq!(kind_of("ssh://quay.example"), Some("text"));
    }
}

#[test]
fn a_whole_private_key_in_an_added_field_is_hidden_whatever_the_field_is_called() {
    let pem = |kind: &str| format!("-----BEGIN {kind}-----ZmljdGlvbmFs-----END {kind}-----");
    for (name, key) in [
        ("KPEX_PASKEY_PRIVATE_KEY", pem("PRIVATE KEY")),
        ("Server", pem("OPENSSH PRIVATE KEY")),
        ("Mail", pem("PGP PRIVATE KEY BLOCK")),
        (
            "Server",
            "PuTTY-User-Key-File-3: ssh-ed25519 Private-Lines: 1 ZmljdGlvbmFs".to_string(),
        ),
    ] {
        let parsed = imported_after(|xml| with_fields(xml, "Old boat", &[(name, &key)]), &[])
            .expect("changed database");
        let boat = login(&parsed, "Old boat");
        assert_eq!(field(boat, name), Some((key.as_str(), "secret")));
        assert_eq!(parsed.codes_kept_hidden, 1);
    }
}

#[test]
fn an_ordinary_field_that_only_resembles_a_code_stays_readable() {
    let parsed = imported_after(
        |xml| with_fields(xml, "Old boat", &[("OTP 说明", "fictional hint")]),
        &[],
    )
    .expect("changed database");
    assert_eq!(
        field(login(&parsed, "Old boat"), "OTP 说明"),
        Some(("fictional hint", "text"))
    );
    assert_eq!(parsed.codes_kept_hidden, 1);
}

#[test]
fn a_second_password_field_stays_hidden() {
    let parsed = imported_after(
        |xml| {
            with_entry(
                xml,
                &[
                    ("Title", "Twice"),
                    ("Password", "fictional-one"),
                    ("Password", "fictional-two"),
                ],
            )
        },
        &[],
    )
    .expect("changed database");
    let twice = login(&parsed, "Twice");
    assert_eq!(twice.password, "fictional-one");
    assert_eq!(field(twice, "Password"), Some(("fictional-two", "secret")));
    assert_eq!(parsed.codes_kept_hidden, 1);
}

#[test]
fn only_logins_left_without_a_usable_code_count_as_keeping_one_hidden() {
    let second_code = [("HmacOtp-Secret-Base32", "JBSWY3DPEHPK3PXP")];
    for (title, counted) in [("Harbor", 1), ("Old boat", 2)] {
        let parsed = imported_after(|xml| with_fields(xml, title, &second_code), &[])
            .expect("changed database");
        assert_eq!(parsed.codes_kept_hidden, counted, "{title}");
    }
}

#[test]
fn a_pointer_that_leads_nowhere_is_counted() {
    let parsed = imported_after(
        |xml| {
            let harbor = keepass_id(id_of(xml, "Harbor")).expect("id");
            let itself = format!("<Value>{{REF:N@I:{harbor}}}</Value>");
            with_fields(
                &xml.replace("<Value>Berth 12</Value>", &itself),
                "Old boat",
                &[
                    ("Missing", "{REF:P@I:00000000000000000000000000000000}"),
                    ("Inside", "call {ref:U@T:Harbor}"),
                    ("Plain", "no pointer"),
                ],
            )
        },
        &[],
    )
    .expect("changed database");
    assert_eq!(parsed.references_not_followed, 3);
}

#[test]
fn only_the_current_version_of_a_keepassxc_login_comes_in() {
    let parsed = imported();
    assert_eq!(parsed.entries.len(), 5);
    assert_eq!(login(&parsed, "Harbor").password, "fictional-harbor");
    assert!(parsed
        .entries
        .iter()
        .all(|entry| entry.password != "older-fictional"));
    assert_eq!(parsed.accounting.omitted(), 1);
}

#[test]
fn attached_files_go_into_documents_named_after_the_login() {
    let parsed = imported();
    let documents: Vec<_> = parsed
        .documents
        .iter()
        .map(|ImportedDocument { folder, document }| {
            let files: Vec<_> = document
                .attachments
                .iter()
                .map(|file| {
                    (
                        file.filename.as_str(),
                        std::str::from_utf8(&file.data).expect("text file"),
                    )
                })
                .collect();
            (folder.as_str(), document.title.as_str(), files)
        })
        .collect();
    assert_eq!(
        documents,
        [
            (
                "",
                "Harbor files",
                vec![
                    ("map.txt", "Fictional map"),
                    ("page 1.txt", "Page 1"),
                    ("page 2.txt", "Page 2"),
                    ("page 3.txt", "Page 3"),
                    ("page 4.txt", "Page 4"),
                ]
            ),
            ("", "Harbor files 2", vec![("terms.txt", "Fictional terms")]),
        ]
    );
}

#[test]
fn files_that_are_too_large_or_empty_are_counted() {
    assert_eq!(imported().parts_not_imported, 1);
    let parsed = imported_after(str::to_string, &[("0", 0), ("1", MAX_ATTACHMENT_BYTES)])
        .expect("changed files");
    assert_eq!(parsed.parts_not_imported, 2);
}

#[test]
fn a_document_for_a_long_login_name_can_still_be_edited() {
    let long = format!("<Value>{}</Value>", "H".repeat(400));
    let parsed = imported_after(|xml| xml.replace("<Value>Harbor</Value>", &long), &[])
        .expect("changed database");
    assert_eq!(parsed.documents.len(), 2);
    assert!(parsed
        .documents
        .iter()
        .all(|imported| imported.document.title.chars().count() <= 160));
}

#[test]
fn more_files_than_a_vault_can_hold_stop_the_import() {
    let with_copies = |count: usize| {
        let copies = "<Binary><Key>copy</Key><Value Ref=\"0\"/></Binary>".repeat(count);
        imported_after(
            |xml| xml.replacen("<Binary>", &format!("{copies}<Binary>"), 1),
            &[("0", MAX_ATTACHMENT_BYTES)],
        )
    };
    assert!(with_copies(5).is_ok());
    let error = with_copies(7).err().expect("refused");
    assert!(error.contains("don't fit"), "{error}");
}

#[test]
fn a_login_with_hundreds_of_files_keeps_them_all_without_wasting_memory() {
    let copies = "<Binary><Key>copy</Key><Value Ref=\"0\"/></Binary>".repeat(500);
    let parsed = imported_after(
        |xml| xml.replacen("<Binary>", &format!("{copies}<Binary>"), 1),
        &[("0", 1)],
    )
    .expect("changed database");
    let files: Vec<_> = parsed
        .documents
        .iter()
        .map(|imported| &imported.document.attachments)
        .collect();
    assert_eq!(files.iter().map(|files| files.len()).sum::<usize>(), 506);
    assert!(files
        .iter()
        .all(|files| files.capacity() <= 2 * MAX_ATTACHMENTS_PER_DOCUMENT));
}

#[test]
fn more_documents_than_an_import_can_hold_stop_it() {
    let files =
        "<Binary><Key>a</Key><Value Ref=\"0\"/></Binary>".repeat(MAX_ATTACHMENTS_PER_DOCUMENT + 1);
    let xml = format!("<Entry>{files}</Entry>");
    let document = Document::parse(&xml).expect("entry with files");
    let database = KeepassDatabase {
        document: &document,
        files: HashMap::from([("0".to_string(), Zeroizing::new(vec![7]))]),
        revealed: HashMap::new(),
    };
    let mut parsed = ParsedImport::default();
    parsed
        .documents
        .resize_with(MAX_IMPORT_ITEMS - 1, Default::default);
    let login = VaultEntry::default();
    let refused = database.attach_files(document.root_element(), &login, &mut parsed, &mut 0);
    assert_eq!(refused.err().as_deref(), Some(IMPORT_TOO_MANY_ENTRIES));
    assert_eq!(parsed.documents.len(), MAX_IMPORT_ITEMS);

    parsed.documents.push(Default::default());
    let error = accept_import(parsed, KEEPASS_DATABASE).err();
    assert_eq!(error.as_deref(), Some(IMPORT_TOO_MANY_ENTRIES));
}

#[test]
fn a_damaged_keepassxc_document_is_refused_with_a_message() {
    for damaged in [
        "<KeePassFile><Root>",
        "<Other/>",
        "<!DOCTYPE a [<!ENTITY b \"c\">]><KeePassFile>&b;</KeePassFile>",
    ] {
        let error = imported_after(|_| damaged.to_string(), &[]).err();
        assert_eq!(error.as_deref(), Some(UNREADABLE));
    }
}

#[test]
fn every_way_keepassxc_locks_a_database_opens_except_twofish() {
    for database in [CHACHA20_AND_AES_KDF, ARGON2ID] {
        let parsed = parse_keepass_database(database, PASSWORD).expect("KeePassXC database");
        let quay = login(&parsed, "Quay");
        assert_eq!(quay.password, "fictional-quay");
        assert_eq!(
            field(quay, "Security answer"),
            Some(("fictional answer", "secret"))
        );
        assert_eq!(
            parsed.documents[0].document.attachments[0].data,
            b"Fictional terms"
        );
    }
    assert!(refusal(TWOFISH, PASSWORD).contains("choose AES or ChaCha20"));
}

#[test]
fn a_wrong_password_and_a_key_file_get_the_same_plain_answer() {
    for (database, password) in [
        (EVERYTHING, "open sesame"),
        (EVERYTHING, ""),
        (KEY_FILE, PASSWORD),
    ] {
        let message = refusal(database, password);
        assert!(message.starts_with("That password doesn't open this database."));
        assert!(message.contains("key file"));
    }
}

#[test]
fn a_database_that_would_keep_sesame_busy_for_hours_is_refused() {
    for (database, setting) in [
        (ARGON2ID, b"I\x08\0\0\0"),
        (ARGON2ID, b"M\x08\0\0\0"),
        (CHACHA20_AND_AES_KDF, b"R\x08\0\0\0"),
    ] {
        let mut changed = database.to_vec();
        let start = setting.len()
            + changed
                .windows(setting.len())
                .position(|window| window == setting)
                .expect("setting");
        changed[start..start + 8].copy_from_slice(&(1_u64 << 50).to_le_bytes());
        assert!(refusal(&changed, PASSWORD).contains("lower the decryption time"));
    }
}

#[test]
fn an_older_database_says_how_to_save_it_again() {
    assert!(refusal(OLDER_FORMAT, PASSWORD).contains("choose KDBX 4"));
}

#[test]
fn another_kind_of_file_is_not_a_database() {
    for other in [&b""[..], b"title,password\nHarbor,fictional\n"] {
        assert_eq!(
            refusal(other, PASSWORD),
            "That file isn't a KeePassXC database."
        );
    }
}

#[test]
fn a_change_anywhere_in_a_database_is_noticed() {
    let step = ARGON2ID.len() / 60;
    for position in (0..ARGON2ID.len()).step_by(step) {
        let mut changed = ARGON2ID.to_vec();
        changed[position] ^= 1;
        assert!(
            parse_keepass_database(&changed, PASSWORD).is_err(),
            "byte {position}"
        );
        assert!(parse_keepass_database(&ARGON2ID[..position], PASSWORD).is_err());
    }
}
