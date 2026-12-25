use super::account::{open, page, refresh};
use super::sync::opened;
use super::vault_key::sent;
use super::*;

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
    click(&mut rt, "include-matches");
    assert!(page(&rt).contains("Import 3 items"));
    click(&mut rt, "import-cancel");
    assert!(input::node(&rt, "import-commit").is_none());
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
        ("export-file-2", "including attachments and Trash"),
    ] {
        click(&mut rt, id);
        assert!(page(&rt).contains(warning), "{id}");
        assert!(input::node(&rt, "export-proof").is_some());
        click(&mut rt, "export-cancel");
    }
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
