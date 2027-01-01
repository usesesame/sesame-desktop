use super::account::{open, page, refresh};
use super::sync::opened;
use super::vault_key::sent;
use super::*;
use crate::backend::{IMPORT_SOURCES, KEEPASS_DATABASE};

#[test]
fn an_import_starts_from_the_chosen_format() {
    let (mut rt, held, _) = opened(Default::default());
    open(&mut rt, "settings-tab-data");
    assert!(input::node(&rt, "import-choose").is_none());

    click(&mut rt, "import-source");
    click(&mut rt, "import-source-option-1");
    assert!(page(&rt).contains("Bitwarden CSV brings only logins"));
    open(&mut rt, "settings-tab-about");
    open(&mut rt, "settings-tab-data");
    assert!(page(&rt).contains("Choose an app"));

    click(&mut rt, "import-source");
    click(&mut rt, "import-source-option-5");
    click(&mut rt, "import-choose");
    pump_worker(&mut rt);
    assert_eq!(sent(&held), ["firefox-csv"]);
    assert!(page(&rt).contains("Import up to 3 items"));
    assert!(page(&rt).contains("Sesame skips exact copies"));
    assert!(!page(&rt).contains("also when only the folder is different"));
    click(&mut rt, "include-matches");
    assert!(page(&rt).contains("Import 3 items"));
    click(&mut rt, "import-cancel");
    assert!(input::node(&rt, "import-commit").is_none());
}

fn import(rt: &mut TestRt) {
    open(rt, "settings-tab-data");
    click(rt, "import-source");
    click(rt, "import-source-option-5");
    click(rt, "import-choose");
    pump_worker(rt);
    type_into(rt, "import-proof", "fictional");
    click(rt, "import-commit");
    pump_worker(rt);
}

#[test]
fn a_finished_import_shows_the_vault_it_filled() {
    let (mut rt, held, _) = opened(Default::default());
    import(&mut rt);
    assert_eq!(sent(&held), ["firefox-csv", "import"]);
    assert_eq!(rt.program.page(), Some(Page::Vault));
    assert_eq!(
        alert(&rt).as_deref(),
        Some("Sesame imported the selected items")
    );
}

#[test]
fn a_refused_import_stays_where_the_password_was_asked() {
    let (mut rt, held, _) = opened(Default::default());
    held.lock().unwrap().refuse = Some(Failure::Denied);
    import(&mut rt);
    assert_eq!(rt.program.page(), Some(Page::Settings));
    assert_eq!(rt.program.workflows.settings_tab, SettingsTab::Data);
    assert_eq!(
        alert(&rt).as_deref(),
        Some("Check your master password and try again")
    );
    assert!(!page(&rt).contains("Sesame imported"));
}

#[test]
fn each_export_shows_its_own_warning_before_the_password() {
    let (mut rt, _, _) = opened(Default::default());
    open(&mut rt, "settings-tab-data");
    for (id, warning) in [
        ("export-file-0", "master password or recovery kit"),
        (
            "export-file-1",
            "a spreadsheet, which can run a saved value",
        ),
        ("export-file-2", "including attachments, passkeys and Trash"),
    ] {
        click(&mut rt, id);
        assert!(page(&rt).contains(warning), "{id}");
        assert!(input::node(&rt, "export-proof").is_some());
        click(&mut rt, "export-cancel");
    }
}

#[test]
fn a_csv_export_says_when_passkeys_stay_behind() {
    let (mut rt, _, _) = opened(Default::default());
    open(&mut rt, "settings-tab-data");
    for has_passkey in [false, true] {
        if has_passkey {
            let logins = Rc::make_mut(&mut rt.program.logins);
            *logins = sample::seeded();
            let login = Rc::make_mut(&mut logins[0]);
            login.options.get_or_insert_default().passkeys = vec![Default::default()];
        }
        click(&mut rt, "export-file-1");
        assert_eq!(page(&rt).contains("without their passkeys"), has_passkey);
        click(&mut rt, "export-cancel");
    }
}

#[test]
fn a_keepassxc_database_asks_for_its_password_before_the_file() {
    let (mut rt, held, _) = opened(Default::default());
    open(&mut rt, "settings-tab-data");
    let database = IMPORT_SOURCES
        .iter()
        .position(|(id, _)| *id == KEEPASS_DATABASE)
        .unwrap();
    let choose = |rt: &mut _, index: usize| {
        click(rt, "import-source");
        click(rt, &format!("import-source-option-{index}"));
    };
    choose(&mut rt, database);
    click(&mut rt, "import-choose");
    pump_worker(&mut rt);
    assert!(sent(&held).is_empty());

    type_into(&mut rt, "import-database-password", "fictional password");
    choose(&mut rt, database + 1);
    assert!(input::node(&rt, "import-database-password").is_none());
    assert!(rt.program.store.connected.proof.is_empty());

    choose(&mut rt, database);
    type_into(&mut rt, "import-database-password", "fictional password");
    click(&mut rt, "import-choose");
    pump_worker(&mut rt);
    assert_eq!(sent(&held), [KEEPASS_DATABASE]);
    assert!(rt.program.store.connected.proof.is_empty());
    assert!(input::node(&rt, "import-proof").is_some());
    assert!(page(&rt).contains("also when only the folder is different or a tag is new"));

    let plan = rt.program.store.connected.import_plan.as_mut().unwrap();
    let plan = Arc::get_mut(plan).unwrap();
    plan.already_saved = 0;
    plan.documents_already_saved = 2;
    refresh(&mut rt);
    assert!(page(&rt).contains("Import up to 3 items"));
    assert!(page(&rt).contains("Sesame skips documents that are exact copies."));
    click(&mut rt, "include-matches");
    assert!(page(&rt).contains("Import 3 items"));
    assert!(page(&rt).contains("Sesame adds these documents again"));

    click(&mut rt, "import-cancel");
    choose(&mut rt, database + 1);
    click(&mut rt, "import-choose");
    pump_worker(&mut rt);
    assert!(page(&rt).contains("also when only the folder is different or a tag is new"));
}

#[test]
fn a_saved_export_is_confirmed_once() {
    let (mut rt, _, _) = opened(Default::default());
    open(&mut rt, "settings-tab-data");
    rt.program.store.connected.success = Some("Sesame saved the export.".into());
    refresh(&mut rt);
    assert_eq!(page(&rt).matches("Sesame saved the export").count(), 1);
}

#[test]
fn a_result_that_asks_for_something_stays_on_the_page() {
    let (mut rt, _, _) = opened(Default::default());
    open(&mut rt, "settings-tab-data");
    let words = "This desktop is disconnected. Revoke it in the server console.";
    rt.program.store.connected.success = Some(words.into());
    refresh(&mut rt);
    assert_eq!(alert(&rt), None);
    assert!(input::node(&rt, "service-success").is_some());
    for wait in [9, 9] {
        rt.advance(Duration::from_secs(wait));
        refresh(&mut rt);
    }
    assert!(input::node(&rt, "service-success").is_some());
    assert_eq!(page(&rt).matches(words).count(), 1);
}

#[test]
fn the_backups_page_saves_an_encrypted_copy_and_nothing_readable() {
    let (mut rt, held, _) = opened(Default::default());
    held.lock().unwrap().backups = Some(vec![]);
    let services = &mut rt.program.store.connected;
    services.data.as_mut().unwrap().backups = Some(vec![]);
    click(&mut rt, "nav-history");
    click(&mut rt, "nav-backups");
    assert!(page(&rt).contains("No backups yet"));
    assert!(page(&rt).contains("Keeps your items if this disk fails."));

    let serial = rt.program.store.connected.serial;
    for format in [backend::ExportFormat::Csv, backend::ExportFormat::Json] {
        let begin = ServiceAction::BeginExport(format);
        rt.program
            .service_action(serial, begin, &mut Context::default());
        assert!(rt.program.store.connected.export.is_none());
    }

    click(&mut rt, "backup-save-copy");
    assert!(page(&rt).contains("master password or recovery kit"));
    click(&mut rt, "export-save");
    pump_worker(&mut rt);
    assert!(sent(&held).is_empty());

    type_secret(&mut rt, "export-proof", "fictional");
    held.lock().unwrap().refuse = Some(backend::Failure::Denied);
    click(&mut rt, "export-save");
    pump_worker(&mut rt);
    assert!(sent(&held).is_empty());
    assert_eq!(
        alert(&rt).as_deref(),
        Some("Check your master password and try again")
    );

    click(&mut rt, "backup-save-copy");
    type_secret(&mut rt, "export-proof", "fictional");
    click(&mut rt, "export-save");
    pump_worker(&mut rt);
    assert_eq!(sent(&held), ["export-backup"]);
    assert!(page(&rt).contains("Sesame saved the export"));
    assert!(input::node(&rt, "export-proof").is_none());
}

#[test]
fn leaving_backups_forgets_the_typed_password() {
    let (mut rt, held, _) = opened(Default::default());
    held.lock().unwrap().backups = Some(vec![]);
    let services = &mut rt.program.store.connected;
    services.data.as_mut().unwrap().backups = Some(vec![]);
    click(&mut rt, "nav-history");
    click(&mut rt, "nav-backups");
    click(&mut rt, "backup-save-copy");
    type_secret(&mut rt, "export-proof", "fictional");
    click(&mut rt, "nav-trash");
    let services = &rt.program.store.connected;
    assert!(services.export.is_none() && services.proof.is_empty());
}

#[test]
fn a_backup_can_be_checked_again_and_says_where_it_is() {
    let (mut rt, held, _) = opened(Default::default());
    let file = backend::LocalBackup {
        name: "sesame-2026-12-20.sesame".into(),
        when: "20 Dec 2026, 09:00".into(),
        bytes: 2_049,
        external: false,
        modified: 1,
    };
    held.lock().unwrap().backups = Some(vec![file.clone()]);
    let services = rt.program.store.connected.data.as_mut().unwrap();
    services.backups = Some(vec![file.clone()]);
    click(&mut rt, "nav-history");
    click(&mut rt, "nav-backups");
    let seen = page(&rt);
    assert!(seen.contains("1 backup on this computer. Keep one on another drive too."));
    assert!(seen.contains("3 KB") && !seen.contains("sesame-2026-12-20.sesame"));
    assert!(input::node(&rt, "backup-restore-0").is_none());
    click(&mut rt, "backup-verify-0");
    assert!(page(&rt).contains("Nothing changes until you restore it."));
    assert!(page(&rt).contains("sesame-2026-12-20.sesame"));
    click(&mut rt, "backup-cancel");
    let services = rt.program.store.connected.data.as_mut().unwrap();
    services.verified = Some(backend::BackupInfo {
        file,
        logins: 12,
        revision: 1,
    });
    click(&mut rt, "nav-history");
    click(&mut rt, "nav-backups");
    assert!(page(&rt).contains("12 logins inside"));
    assert!(input::node(&rt, "backup-verify-0").is_some());
    assert!(input::node(&rt, "backup-restore-0").is_some());
}
