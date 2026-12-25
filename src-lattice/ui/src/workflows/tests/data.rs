use super::account::{open, page, refresh};
use super::sync::opened;
use super::vault_key::sent;
use super::*;

#[test]
fn an_import_starts_from_the_chosen_format() {
    let (mut rt, held, _) = opened(Default::default());
    open(&mut rt, "settings-tab-data");
    click(&mut rt, "import-choose");
    pump_worker(&mut rt);
    assert!(sent(&held).is_empty());

    click(&mut rt, "import-source");
    click(&mut rt, "import-source-option-1");
    assert!(page(&rt).contains("Sesame imports only logins from Bitwarden CSV"));
    open(&mut rt, "settings-tab-about");
    open(&mut rt, "settings-tab-data");
    assert!(page(&rt).contains("Choose a format"));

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
        ("export-file-1", "a spreadsheet can run a saved value"),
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
    assert_eq!(page(&rt).matches("Sesame saved the export.").count(), 1);
}
