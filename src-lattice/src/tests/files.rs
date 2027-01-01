use super::*;
use crate::attachments::CHOSEN;
use sesame_native_ui::backend::{
    ExportFormat, FileChange, IMPORT_SOURCES, ImportPlan, KEEPASS_DATABASE, Stamp,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;

struct Profile {
    dir: TempDataDir,
    outside: TempDataDir,
    password: Zeroizing<String>,
    host: LatticeVaultHost,
}

impl Profile {
    fn new(label: &str) -> Self {
        let dir = TempDataDir::new(label);
        let outside = TempDataDir::new(&format!("{label}-files"));
        let password = Zeroizing::new(fictional_password());
        let core = HostCore::new(AppPaths::from_data_dir(dir.0.clone()));
        let kit = application::unlock::create_vault_in_state(
            &core.state,
            core.as_ref(),
            password.clone(),
        )
        .unwrap();
        application::unlock::complete_recovery_setup_in_state(
            &core.state,
            Zeroizing::new(kit.recovery_kit),
        )
        .unwrap();
        Self {
            dir,
            outside,
            password,
            host: LatticeVaultHost::new(core),
        }
    }
    fn proof(&self) -> Secret {
        self.password.as_str().into()
    }
    fn stamp(&self) -> Stamp {
        self.host.services().unwrap().unwrap().stamp
    }
    fn file(&self, name: &str) -> PathBuf {
        self.outside.0.join(name)
    }
    fn change(&mut self, change: Change) -> Result<Option<String>, Failure> {
        let stamp = self.stamp();
        self.host.change(stamp, change, &|| true)?;
        Ok(self.host.report())
    }
    fn choosing(&mut self, path: &Path, change: Change) -> Result<Option<String>, Failure> {
        CHOSEN.set(Some(path.to_owned()));
        let result = self.change(change);
        assert!(CHOSEN.take().is_none(), "no file was asked for");
        result
    }
    fn preview(&mut self, format: &str, file: &Path) -> Result<Arc<ImportPlan>, Failure> {
        let source = IMPORT_SOURCES
            .iter()
            .position(|(id, _)| *id == format)
            .unwrap();
        CHOSEN.set(Some(file.to_owned()));
        let stamp = self.stamp();
        self.host
            .import_file(stamp, source, "open sesame demo".into(), &|| true)
    }
    fn logins(&self) -> usize {
        self.host.core().current().unwrap().1.entries.len()
    }
}

fn reason(failure: Failure) -> String {
    match failure {
        Failure::Said(reason) => reason.to_string(),
        other => panic!("no reason given: {other:?}"),
    }
}

#[test]
fn a_skipped_browser_step_stays_skipped() {
    let mut profile = Profile::new("browser-step");
    let unseen = |host: &LatticeVaultHost| {
        let desktop = host.services().unwrap().unwrap().desktop;
        assert!(!desktop.browser_paired);
        desktop.browser_unseen
    };
    assert!(unseen(&profile.host));
    profile.change(Change::BrowserStepSeen).unwrap();
    assert!(!unseen(&profile.host));
    let reopened = HostCore::new(AppPaths::from_data_dir(profile.dir.0.clone()));
    assert!(reopened.preferences().onboarding_dismissed);
}

#[test]
fn an_import_says_what_it_leaves_out_and_how_to_undo_it() {
    let mut profile = Profile::new("import-report");
    let export = profile.file("bitwarden.json");
    std::fs::write(
        &export,
        r#"{"encrypted":false,"items":[
            {"type":1,"name":"Harbor","login":{"username":"alex","password":"fictional-one","uris":[{"uri":"https://harbor.example"}]}},
            {"type":2,"name":"Pier","notes":"Fictional note","secureNote":{"type":0}},
            {"type":99,"name":"Unknown shape"}
        ]}"#,
    )
    .unwrap();
    let plan = profile.preview("bitwarden-json", &export).unwrap();
    assert_eq!(plan.file, "bitwarden.json");
    assert_eq!((plan.supplied, plan.left_out, plan.codes), (3, 1, false));
    let unsupported = plan
        .groups
        .iter()
        .find(|group| group.label == "Not supported yet")
        .unwrap();
    assert_eq!(
        unsupported.reasons,
        [("Item types Sesame can't import yet", 1)]
    );
    assert!(plan.notes[0].starts_with("Sesame will leave out 1 item."));
    let import = |plan, proof, include_duplicates| Change::Import {
        plan,
        proof,
        include_duplicates,
    };
    let proof = profile.proof();
    let said = profile.change(import(plan, proof, false)).unwrap().unwrap();
    assert!(
        said == "Sesame imported 1 login and 1 secure note. To undo this, restore the newest backup.",
        "{said}"
    );

    let csv = profile.file("chrome.csv");
    let marina = "name,url,username,password\nMarina,https://marina.example,alex,fictional-two\n";
    std::fs::write(&csv, marina).unwrap();
    let plan = profile.preview("chrome-csv", &csv).unwrap();
    let proof = profile.proof();
    profile.change(import(plan, proof, false)).unwrap();
    std::fs::write(
        &csv,
        format!("{marina}Quay,https://quay.example,alex,fictional-three\n"),
    )
    .unwrap();
    let plan = profile.preview("chrome-csv", &csv).unwrap();
    assert_eq!((plan.already_saved, plan.left_out), (1, 0));
    let before = (profile.stamp().revision, 2);
    let proof = profile.proof();
    let said = profile.change(import(plan, proof, false)).unwrap().unwrap();
    assert!(
        said.starts_with("Sesame imported 1 login. It skipped 1 exact match."),
        "{said}"
    );
    assert_eq!(profile.logins(), 3);
    let backups = profile.host.services().unwrap().unwrap().backups.unwrap();
    assert_eq!(backups.len(), 3);
    let proof = profile.proof();
    profile
        .change(Change::VerifyBackup(backups[0].clone(), proof))
        .unwrap();
    let newest = profile.host.services().unwrap().unwrap().verified.unwrap();
    assert_eq!((newest.revision, newest.logins), before);

    std::fs::write(&csv, "this is not an export").unwrap();
    let refused = profile.preview("bitwarden-json", &csv).err().unwrap();
    assert!(!reason(refused).is_empty());
}

#[test]
fn a_keepass_import_files_logins_in_their_groups_and_says_what_the_csv_lacks() {
    let mut profile = Profile::new("keepass-import");
    profile
        .host
        .manage_folder(FolderOp::Create("Work".into()), &|| true)
        .unwrap();
    let csv = profile.file("passwords.csv");
    std::fs::write(
        &csv,
        concat!(
            "\"Group\",\"Title\",\"Username\",\"Password\",\"URL\",\"Notes\",\"TOTP\",\"Icon\",\"Last Modified\",\"Created\"\n",
            "\"Passwords\",\"Harbor\",\"alex\",\"fictional one\",\"https://harbor.example\",\"\",\"\",\"0\",\"2026-01-02T03:04:05Z\",\"2019-03-04T05:06:07Z\"\n",
            "\"Passwords/Work\",\"Quay\",\"alex\",\"fictional two\",\"https://quay.example\",\"\",\"\",\"0\",\"2026-01-02T03:04:05Z\",\"2022-01-02T03:04:05Z\"\n",
            "\"Passwords/Travel, 2026\",\"Ferry\",\"alex\",\"fictional three\",\"https://ferry.example\",\"\",\"\",\"0\",\"2026-01-02T03:04:05Z\",\"2026-01-02T03:04:05Z\"\n",
        ),
    )
    .unwrap();
    let plan = profile.preview("keepass-csv", &csv).unwrap();
    assert!(plan.from_keepass && !plan.encrypted);
    assert_eq!((plan.supplied, plan.left_out), (3, 0));
    assert_eq!(
        plan.notes,
        [
            "A KeePass CSV leaves out attachments, passkeys, tags and fields you added. Choose KeePassXC instead to bring them.",
            "Either way, older versions of your logins stay behind.",
        ]
    );
    let proof = profile.proof();
    profile
        .change(Change::Import {
            plan,
            proof,
            include_duplicates: false,
        })
        .unwrap();
    let guard = profile.host.core().state.session.lock().unwrap();
    let payload = guard.as_ref().unwrap().open_payload().unwrap();
    let mut folders: Vec<_> = payload.folders.iter().map(|f| f.name.as_str()).collect();
    folders.sort_unstable();
    assert_eq!(folders, ["Travel, 2026", "Work"]);
    let quay = payload.entries.iter().find(|e| e.title == "Quay").unwrap();
    assert_eq!(
        sesame_core::snapshot::folder_name_for(&payload, quay),
        "Work"
    );
}

#[test]
fn a_keepassxc_database_brings_everything_and_says_what_stays_behind() {
    let mut profile = Profile::new("keepassxc-import");
    let database = profile.file("Passwords.kdbx");
    std::fs::write(&database, include_bytes!("fixtures/keepassxc-2.7.6.kdbx")).unwrap();
    let plan = profile.preview(KEEPASS_DATABASE, &database).unwrap();
    assert_eq!((plan.supplied, plan.left_out, plan.total), (6, 1, 7));
    assert!(plan.encrypted);
    let notes: Vec<_> = plan.notes.iter().skip(1).collect();
    assert_eq!(
        notes,
        [
            "Sesame can't use 1 passkey from this file. Keep KeePassXC until you have made a new one.",
            "Sesame will leave out 1 attached file or field. Save it from KeePassXC separately.",
            "Older versions of your logins stay in KeePassXC.",
            "Sesame can't use the 2FA secret of 1 login and keeps it as a hidden field.",
        ]
    );
    let proof = profile.proof();
    let said = profile
        .change(Change::Import {
            plan,
            proof,
            include_duplicates: false,
        })
        .unwrap()
        .unwrap();
    assert!(said.contains("5 logins and 2 documents"), "{said}");
}

#[test]
fn a_backup_restores_with_a_named_safety_copy_and_clear_refusals() {
    #[cfg(target_os = "linux")]
    if run_in_test_wallet() {
        return;
    }
    let mut profile = Profile::new("backup-report");
    let path = profile.file("away.sesame");
    let proof = profile.proof();
    profile
        .choosing(&path, Change::Export(ExportFormat::Backup, proof))
        .unwrap();
    let health = |profile: &Profile| {
        profile
            .host
            .services()
            .unwrap()
            .unwrap()
            .desktop
            .backup_health
            .unwrap()
    };
    let exported = health(&profile).exported.unwrap();
    assert!(!exported.1.is_empty());
    profile
        .host
        .manage_folder(FolderOp::Create("Newer".into()), &|| true)
        .unwrap();

    let pick = |profile: &mut Profile, path: &Path| {
        profile.choosing(path, Change::PickBackup)?;
        Ok::<_, Failure>(profile.host.services()?.unwrap().backups.unwrap().remove(0))
    };
    let file = pick(&mut profile, &path).unwrap();
    assert!(file.external);
    assert!(matches!(
        profile.change(Change::VerifyBackup(
            file.clone(),
            "fictional wrong secret".into()
        )),
        Err(Failure::Denied)
    ));
    let proof = profile.proof();
    profile.change(Change::VerifyBackup(file, proof)).unwrap();
    assert_eq!(health(&profile).verified.unwrap().0, exported.0);

    let restore = |profile: &Profile, file, allow_older| Change::RestoreBackup {
        file,
        proof: profile.proof(),
        secret: profile.proof(),
        allow_older,
    };
    let verified = profile.host.services().unwrap().unwrap().verified.unwrap();
    let change = restore(&profile, verified.file, false);
    assert!(profile.change(change).is_err());
    assert_eq!(profile.host.core().current().unwrap().1.folders.len(), 1);

    let file = pick(&mut profile, &path).unwrap();
    let proof = profile.proof();
    profile
        .change(Change::VerifyBackup(file.clone(), proof))
        .unwrap();
    let change = restore(&profile, file, true);
    let stamp = profile.stamp();
    profile.host.change(stamp, change, &|| true).unwrap();
    let said = profile.host.report().unwrap();
    let copy = said
        .split_once("previous vault as ")
        .unwrap()
        .1
        .split_once(". It holds")
        .unwrap()
        .0;
    assert!(profile.dir.0.join("backups").join(copy).is_file(), "{said}");
    let proof = profile.proof();
    let restored = profile.host.unlock(proof, &|| true).unwrap();
    assert!(restored.folders.is_empty());

    let mut other = Profile::new("backup-other");
    let theirs = profile.file("other.sesame");
    let proof = other.proof();
    other
        .choosing(&theirs, Change::Export(ExportFormat::Backup, proof))
        .unwrap();
    let file = pick(&mut profile, &theirs).unwrap();
    let refused = profile
        .change(Change::VerifyBackup(file, other.proof()))
        .err()
        .unwrap();
    assert!(reason(refused).contains("different vault"));

    let damaged = profile.file("damaged.sesame");
    std::fs::write(&damaged, b"not a vault").unwrap();
    assert!(!reason(pick(&mut profile, &damaged).err().unwrap()).is_empty());
}

#[test]
fn readable_exports_and_attachments_need_the_password_and_stay_outside_the_vault_folder() {
    let mut profile = Profile::new("readable-export");
    {
        let mut guard = profile.host.core().state.session.lock().unwrap();
        let session = guard.as_mut().unwrap();
        let mut payload = session.open_payload().unwrap().clone();
        let mut entry = sesame_core::VaultEntry::default();
        entry.id = "fictional-login-1".into();
        entry.title = "Harbor".into();
        entry.password = "fictional-export-password".into();
        payload.entries.push(entry);
        let mut document = sesame_core::DocumentMetadata::default();
        document.id = "fictional-document-1".into();
        document.title = "Mooring contract".into();
        payload.documents.push(document);
        sesame_core::storage::commit_payload_change(session, payload).unwrap();
    }
    let json = profile.file("vault.json");
    assert!(matches!(
        profile.choosing(
            &json,
            Change::Export(ExportFormat::Json, "fictional wrong password".into())
        ),
        Err(Failure::Denied)
    ));
    assert!(!json.exists());
    let inside = profile.dir.0.join("vault.json");
    let proof = profile.proof();
    assert!(matches!(
        profile.choosing(&inside, Change::Export(ExportFormat::Json, proof)),
        Err(Failure::InvalidFile)
    ));
    let proof = profile.proof();
    profile
        .choosing(&json, Change::Export(ExportFormat::Json, proof))
        .unwrap();
    assert!(
        std::fs::read_to_string(&json)
            .unwrap()
            .contains("fictional-export-password")
    );
    let csv = profile.file("logins.csv");
    let proof = profile.proof();
    profile
        .choosing(&csv, Change::Export(ExportFormat::Csv, proof))
        .unwrap();
    assert!(
        std::fs::read_to_string(&csv)
            .unwrap()
            .contains("fictional-export-password")
    );

    let source = profile.file("contract.txt");
    std::fs::write(&source, b"Fictional mooring terms").unwrap();
    let document = |action, proof| Change::Document {
        id: "fictional-document-1".into(),
        action,
        proof,
    };
    assert!(matches!(
        profile.choosing(
            &source,
            document(FileChange::Attach, "fictional wrong password".into())
        ),
        Err(Failure::Denied)
    ));
    let proof = profile.proof();
    profile
        .choosing(&source, document(FileChange::Attach, proof))
        .unwrap();
    let attached = |profile: &Profile| {
        let guard = profile.host.core().state.session.lock().unwrap();
        let item = guard
            .as_ref()
            .unwrap()
            .open_item("fictional-document-1")
            .unwrap();
        let sesame_core::TaggedItem::Document(document) = &*item else {
            panic!("wrong kind")
        };
        document
            .attachments
            .iter()
            .map(|file| file.id.clone())
            .collect::<Vec<_>>()
    };
    let files = attached(&profile);
    assert_eq!(files.len(), 1);
    let copy = profile.file("copy.txt");
    let proof = profile.proof();
    profile
        .choosing(&copy, document(FileChange::Save(files[0].clone()), proof))
        .unwrap();
    assert_eq!(std::fs::read(&copy).unwrap(), b"Fictional mooring terms");
    let proof = profile.proof();
    profile
        .change(document(FileChange::Remove(files[0].clone()), proof))
        .unwrap();
    assert!(attached(&profile).is_empty());
}

#[test]
fn a_deleted_item_is_gone_for_good_only_with_the_password() {
    let mut profile = Profile::new("purge");
    {
        let mut guard = profile.host.core().state.session.lock().unwrap();
        let session = guard.as_mut().unwrap();
        let mut payload = session.open_payload().unwrap().clone();
        for id in ["fictional-login-1", "fictional-login-2"] {
            let mut entry = sesame_core::VaultEntry::default();
            entry.id = id.into();
            entry.title = "Harbor".into();
            payload.entries.push(entry);
        }
        sesame_core::storage::commit_payload_change(session, payload).unwrap();
    }
    profile
        .host
        .bulk_mutate(
            BulkMutation::Delete {
                ids: vec!["fictional-login-1".into(), "fictional-login-2".into()],
            },
            &|| true,
        )
        .unwrap();
    let trash = |profile: &Profile| {
        let services = profile.host.services().unwrap().unwrap();
        services
            .trash
            .into_iter()
            .map(|item| (item.item_id, item.deleted_at.unwrap()))
            .collect::<Vec<_>>()
    };
    let shown = trash(&profile);
    assert_eq!(shown.len(), 2);
    let purge = |shown: &[(String, u64)], all, proof| Change::Purge {
        shown: shown.to_vec(),
        all,
        proof,
    };
    assert!(matches!(
        profile.change(purge(&shown[..1], false, "fictional wrong password".into())),
        Err(Failure::Denied)
    ));
    let proof = profile.proof();
    assert!(matches!(
        profile.change(purge(&shown[..1], true, proof)),
        Err(Failure::Conflict)
    ));
    assert_eq!(trash(&profile).len(), 2);
    let proof = profile.proof();
    profile.change(purge(&shown[..1], false, proof)).unwrap();
    let left = trash(&profile);
    assert_eq!(left, shown[1..]);
    let proof = profile.proof();
    profile.change(purge(&left, true, proof)).unwrap();
    assert!(trash(&profile).is_empty());
}

#[test]
fn versions_of_a_deleted_item_stay_listed_until_it_is_purged() {
    use sesame_native_ui::backend::Version;
    let mut profile = Profile::new("deleted-history");
    {
        let mut guard = profile.host.core().state.session.lock().unwrap();
        let session = guard.as_mut().unwrap();
        let mut payload = session.open_payload().unwrap().clone();
        let mut entry = sesame_core::VaultEntry::default();
        entry.id = "fictional-login-1".into();
        entry.title = "Harbor".into();
        payload.entries.push(entry.clone());
        sesame_core::history::capture_history(&mut payload, sesame_core::TaggedItem::Login(entry));
        sesame_core::storage::commit_payload_change(session, payload).unwrap();
    }
    let history = |profile: &Profile| profile.host.services().unwrap().unwrap().history;
    let shown = history(&profile);
    assert_eq!(
        (shown[0].title.as_str(), shown[0].removed),
        ("Harbor", false)
    );
    let ids = vec!["fictional-login-1".to_owned()];
    profile
        .host
        .bulk_mutate(BulkMutation::Delete { ids: ids.clone() }, &|| true)
        .unwrap();
    let shown = history(&profile);
    assert_eq!(shown.len(), 1);
    assert_eq!(
        (shown[0].title.as_str(), shown[0].removed),
        ("Removed login", true)
    );
    assert!(shown[0].in_trash);
    let version = shown[0].version.clone();
    assert!(matches!(&version, Version::History(_)));
    let stamp = profile.stamp();
    let preview = profile
        .host
        .preview(stamp, version.clone(), &|| true)
        .unwrap();
    assert_eq!(preview.title, "Harbor");
    assert!(profile.change(Change::Restore(version)).is_err());
    profile.change(Change::RestoreItems(ids)).unwrap();
    assert_eq!(history(&profile)[0].title, "Harbor");
}

#[test]
fn security_lists_cards_and_duplicates_and_merges_only_the_chosen_logins() {
    use sesame_core::MergeDuplicateLoginsRequest;
    use sesame_native_ui::backend::{ActivityQuery, CardEnds};
    let mut profile = Profile::new("security-lists");
    let export = profile.file("bitwarden.json");
    let login = |name: &str, site: &str, password: &str| {
        format!(
            r#"{{"type":1,"name":"{name}","login":{{"username":"alex","password":"{password}","uris":[{{"uri":"https://{site}"}}]}}}}"#
        )
    };
    let card = |name: &str, year: i32| {
        format!(
            r#"{{"type":3,"name":"{name}","card":{{"cardholderName":"Alex Example","number":"4111111111111111","expMonth":"1","expYear":"{year}"}}}}"#
        )
    };
    let items = [
        login("Harbor", "harbor.example", "fictional-one"),
        login("Harbor old", "harbor.example", "fictional-two"),
        login("Harbor work", "harbor.example", "fictional-three"),
        login("Quay", "quay.example", "fictional-four"),
        card("Old card", 2020),
        card("New card", 2090),
    ];
    std::fs::write(
        &export,
        format!(r#"{{"encrypted":false,"items":[{}]}}"#, items.join(",")),
    )
    .unwrap();
    let plan = profile.preview("bitwarden-json", &export).unwrap();
    let proof = profile.proof();
    profile
        .change(Change::Import {
            plan,
            proof,
            include_duplicates: true,
        })
        .unwrap();

    let services = profile.host.services().unwrap().unwrap();
    let ends: Vec<_> = services
        .desktop
        .extras
        .values()
        .filter_map(|extra| extra.card)
        .collect();
    assert_eq!(ends, [CardEnds::Expired]);
    let [group] = services.desktop.duplicates.as_slice() else {
        panic!("one group expected");
    };
    assert_eq!(group.len(), 3);
    let id = |title: &str| {
        group
            .iter()
            .find(|login| login.title == title)
            .unwrap()
            .id
            .clone()
    };
    let (keep, remove, other) = (id("Harbor"), id("Harbor old"), id("Harbor work"));
    let stamp = services.stamp;
    let outsider = profile
        .host
        .core()
        .current()
        .unwrap()
        .1
        .entries
        .iter()
        .find(|entry| entry.title == "Quay")
        .unwrap()
        .id
        .clone();
    let mut comparison = profile
        .host
        .compare(stamp, vec![keep.clone(), remove.clone()], &|| true)
        .unwrap();
    assert_eq!(comparison.entries.len(), 2);
    comparison.fields.retain(|field| field.differs);
    assert!(
        comparison
            .fields
            .iter()
            .any(|field| field.field == "password"
                && field.options.iter().all(|o| o.value.is_none()))
    );
    let choices = sesame_core::MergeChoices {
        title: Some(keep.clone()),
        password: Some(remove.clone()),
        ..Default::default()
    };
    let merge = |keep_id: &String, remove_ids: Vec<String>, proof| {
        Change::MergeLogins(
            Box::new(MergeDuplicateLoginsRequest {
                keep_id: keep_id.clone(),
                remove_ids,
                choices: choices.clone(),
            }),
            proof,
        )
    };
    let proof = profile.proof();
    let refused = profile.change(merge(&keep, vec![outsider], proof));
    assert_eq!(refused.err(), Some(Failure::Conflict));
    let proof = profile.proof();
    let repeated = vec![remove.clone(), remove.clone()];
    assert_eq!(
        profile.change(merge(&keep, repeated, proof)).err(),
        Some(Failure::Conflict)
    );
    assert_eq!(profile.logins(), 4);
    {
        let mut guard = profile.host.core().state.session.lock().unwrap();
        let session = guard.as_mut().unwrap();
        let mut payload = session.open_payload().unwrap().clone();
        let earlier = payload
            .entries
            .iter()
            .find(|entry| entry.id == remove)
            .unwrap()
            .clone();
        sesame_core::history::capture_history(
            &mut payload,
            sesame_core::TaggedItem::Login(earlier),
        );
        sesame_core::storage::commit_payload_change(session, payload).unwrap();
    }
    let proof = profile.proof();
    let said = profile
        .change(merge(&keep, vec![remove.clone()], proof))
        .unwrap()
        .unwrap();
    assert!(said.starts_with("Sesame merged the logins. To undo this, restore "));
    let left: Vec<_> = profile
        .host
        .core()
        .current()
        .unwrap()
        .1
        .entries
        .iter()
        .map(|entry| entry.id.clone())
        .collect();
    assert_eq!(left.len(), 3);
    assert!(left.contains(&keep) && left.contains(&other) && !left.contains(&remove));
    let services = profile.host.services().unwrap().unwrap();
    assert!(services.trash.is_empty());
    let merged = services
        .history
        .iter()
        .find(|row| row.item_id == remove)
        .unwrap();
    assert!(merged.removed && !merged.in_trash);

    let revision = profile.stamp().revision;
    let proof = profile.proof();
    let kept = profile
        .host
        .release_secret(
            &keep,
            revision,
            SecretField::Password,
            ReleaseKind::Reveal,
            Some(proof),
            &|| true,
        )
        .unwrap();
    assert_eq!(kept.expose(), "fictional-two");
    let query = |item: Option<&String>| ActivityQuery {
        limit: 5,
        item: item.cloned(),
        ..Default::default()
    };
    let stamp = profile.stamp();
    let page = profile
        .host
        .activity(stamp, query(Some(&keep)), &|| true)
        .unwrap();
    assert_eq!((page.total, page.rows.len()), (1, 1));
    let row = &page.rows[0];
    assert_eq!(
        (
            row.before.as_str(),
            row.title.as_str(),
            row.after.as_deref()
        ),
        ("Showed the password of ", "this login", Some(""))
    );
    assert_eq!((row.day.as_str(), row.refused), ("Today", false));
    assert_eq!(row.item.as_ref(), Some(&keep));
    let page = profile
        .host
        .activity(stamp, query(Some(&other)), &|| true)
        .unwrap();
    assert_eq!(page.total, 0);
    let page = profile.host.activity(stamp, query(None), &|| true).unwrap();
    assert!(page.rows.iter().any(|row| row.title == "Harbor"));
    assert!(page.since.is_some() && page.notice.is_none());
}

#[test]
fn a_breach_check_needs_the_password_when_the_vault_asks_for_it() {
    let mut profile = Profile::new("breach-proof");
    let csv = profile.file("chrome.csv");
    std::fs::write(
        &csv,
        "name,url,username,password\nMarina,https://marina.example,alex,fictional-two\n",
    )
    .unwrap();
    let plan = profile.preview("chrome-csv", &csv).unwrap();
    let proof = profile.proof();
    profile
        .change(Change::Import {
            plan,
            proof,
            include_duplicates: false,
        })
        .unwrap();
    let core = profile.host.core().clone();
    core.presence.set_strict_secret_presence(true);
    core.presence.revoke();
    let id = core.current().unwrap().1.entries[0].id.clone();
    let wrong = || Some(Secret::from("wrong password"));
    for proof in [None, wrong()] {
        assert_eq!(
            profile.change(Change::CheckLogin(id.clone(), proof)).err(),
            Some(Failure::Denied)
        );
    }
    for proof in [None, wrong()] {
        assert_eq!(
            profile.change(Change::BreachCheck(proof)).err(),
            Some(Failure::Denied)
        );
    }
    let services = profile.host.services().unwrap().unwrap();
    assert!(!services.desktop.breach.running && !services.desktop.breach.finished);
    assert_eq!(profile.change(Change::StopBreachCheck).err(), None);
}

#[test]
fn breach_findings_last_until_the_password_changes_or_the_vault_locks() {
    use sesame_app::application::breach_scan as scan;
    use sesame_native_ui::backend::UseKind;
    let mut profile = Profile::new("breach-kept");
    let core = profile.host.core().clone();
    let edit = |change: &dyn Fn(&mut Vec<sesame_core::VaultEntry>)| {
        let mut guard = core.state.session.lock().unwrap();
        let session = guard.as_mut().unwrap();
        let mut payload = session.open_payload().unwrap().clone();
        change(&mut payload.entries);
        sesame_core::storage::commit_payload_change(session, payload).unwrap();
    };
    edit(&|entries| {
        for id in ["harbor", "quay", "pier"] {
            let mut entry = sesame_core::VaultEntry::default();
            entry.id = id.into();
            entry.title = id.into();
            entry.password = format!("fictional-{id}");
            entries.push(entry);
        }
    });
    let stamp = profile.stamp();
    let run = scan::start_breach_scan_in_state(&core.state, &core.presence, &core.scan)
        .unwrap()
        .run
        .unwrap();
    use scan::BreachVerdict::{Breached, Unknown};
    let checks =
        [("harbor", Breached), ("quay", Breached), ("pier", Unknown)].map(|(id, verdict)| {
            scan::LoginBreachCheck {
                id: id.into(),
                verdict,
                count: 7,
            }
        });
    core.finish_breach_check(
        stamp,
        run.generation,
        scan::ScanOutcome {
            cancelled: false,
            checks: checks.into(),
        },
    );
    let found = |profile: &Profile| {
        let breach = profile.host.services().unwrap().unwrap().desktop.breach;
        let ids: Vec<_> = breach.findings.iter().map(|(id, _)| id.clone()).collect();
        (ids, breach.message, breach.finished)
    };
    let both = "2 passwords appear in known breaches. Replace these first. 1 password could not be checked because the service did not answer.";
    let expected = (vec!["harbor".into(), "quay".into()], both.into(), true);
    assert_eq!(found(&profile), expected);

    let open_site = |profile: &mut Profile| {
        let before = profile.stamp().epoch;
        let used = Change::RecordUse("harbor".into(), UseKind::Website);
        profile.change(used).unwrap();
        assert_ne!(profile.stamp().epoch, before);
    };
    open_site(&mut profile);
    assert_eq!(found(&profile), expected);

    application::DesktopEffects::cancel_breach_scan(core.as_ref());
    assert_eq!(found(&profile), expected);
    scan::start_breach_scan_in_state(&core.state, &core.presence, &core.scan).unwrap();
    core.scan.cancel();
    let (ids, message, _) = found(&profile);
    assert_eq!(ids, expected.0);
    assert_eq!(
        message,
        format!("The check stopped before it finished. {both}")
    );
    open_site(&mut profile);
    assert_eq!(found(&profile), expected);

    let (epoch, snapshot) = (profile.stamp().epoch, core.current().unwrap().1);
    let session = core.state.session.lock().unwrap();
    std::thread::scope(|scope| {
        scope.spawn(|| core.breach_summary(epoch, &snapshot));
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert!(core.last_scan.try_lock().is_ok());
        drop(session);
    });

    edit(&|entries| entries[0].password = "fictional-replacement".into());
    open_site(&mut profile);
    let (ids, message, _) = found(&profile);
    assert_eq!(ids, ["quay"]);
    assert_eq!(
        message,
        "1 password appears in known breaches. Replace it first. 1 password could not be checked because the service did not answer."
    );
    edit(&|entries| entries.retain(|entry| entry.id != "quay"));
    open_site(&mut profile);
    let (ids, message, _) = found(&profile);
    assert!(ids.is_empty());
    assert!(message.contains("Check again to confirm."), "{message}");

    let stamp = profile.stamp();
    let run = scan::start_breach_scan_in_state(&core.state, &core.presence, &core.scan)
        .unwrap()
        .run
        .unwrap();
    let unknown = scan::unknown_scan_outcome(&run.logins);
    core.finish_breach_check(stamp, run.generation, unknown);
    let offline = "2 passwords could not be checked because the service did not answer.";
    assert_eq!(found(&profile), (vec![], offline.into(), true));
    open_site(&mut profile);
    assert_eq!(found(&profile), (vec![], offline.into(), true));

    application::lifecycle::lock_and_notify(&core.state, core.as_ref()).unwrap();
    assert!(core.last_scan.lock().unwrap().is_none());
}

#[test]
fn a_restore_or_a_deletion_forgets_the_breach_findings() {
    use sesame_app::application::breach_scan as scan;
    #[cfg(target_os = "linux")]
    if run_in_test_wallet() {
        return;
    }
    let mut profile = Profile::new("breach-closed");
    let core = profile.host.core().clone();
    {
        let mut guard = core.state.session.lock().unwrap();
        let session = guard.as_mut().unwrap();
        let mut payload = session.open_payload().unwrap().clone();
        let mut entry = sesame_core::VaultEntry::default();
        entry.id = "harbor".into();
        entry.title = "Harbor".into();
        entry.password = "fictional-harbor".into();
        payload.entries.push(entry);
        sesame_core::storage::commit_payload_change(session, payload).unwrap();
    }
    let check = |profile: &Profile| {
        let stamp = profile.stamp();
        let run = scan::start_breach_scan_in_state(&core.state, &core.presence, &core.scan)
            .unwrap()
            .run
            .unwrap();
        let checks = vec![scan::LoginBreachCheck {
            id: "harbor".into(),
            verdict: scan::BreachVerdict::Breached,
            count: 7,
        }];
        core.finish_breach_check(
            stamp,
            run.generation,
            scan::ScanOutcome {
                cancelled: false,
                checks,
            },
        );
        assert!(core.last_scan.lock().unwrap().is_some());
    };
    let path = profile.file("away.sesame");
    let proof = profile.proof();
    profile
        .choosing(&path, Change::Export(ExportFormat::Backup, proof))
        .unwrap();
    check(&profile);
    profile.choosing(&path, Change::PickBackup).unwrap();
    let listed = profile.host.services().unwrap().unwrap().backups.unwrap();
    let file = listed.into_iter().next().unwrap();
    let proof = profile.proof();
    profile
        .change(Change::VerifyBackup(file.clone(), proof))
        .unwrap();
    assert!(core.last_scan.lock().unwrap().is_some());
    let restore = Change::RestoreBackup {
        file,
        proof: profile.proof(),
        secret: profile.proof(),
        allow_older: true,
    };
    let stamp = profile.stamp();
    profile.host.change(stamp, restore, &|| true).unwrap();
    assert!(core.last_scan.lock().unwrap().is_none());

    let proof = profile.proof();
    profile.host.unlock(proof, &|| true).unwrap();
    check(&profile);
    let stamp = profile.stamp();
    let delete = Change::DeleteLocalVault(profile.proof());
    profile.host.change(stamp, delete, &|| true).unwrap();
    assert!(!profile.dir.0.join("vault.sesame").exists());
    assert!(core.last_scan.lock().unwrap().is_none());
}

#[test]
fn malformed_alias_settings_are_refused_with_the_reason() {
    use sesame_native_ui::backend::Provider;
    let mut profile = Profile::new("alias-token");
    let refused = profile.change(Change::SaveAlias(
        Provider::SimpleLogin,
        "two words".into(),
        String::new(),
        false,
    ));
    let said = reason(refused.unwrap_err());
    assert!(said.contains("does not look like an API token"), "{said}");
}

#[test]
fn an_update_goes_on_through_a_save_and_stops_at_a_lock() {
    use crate::updater_bridge::still_wanted;
    use sesame_native_ui::backend::UseKind;
    let mut profile = Profile::new("update-live");
    let core = profile.host.core().clone();
    {
        let mut guard = core.state.session.lock().unwrap();
        let session = guard.as_mut().unwrap();
        let mut payload = session.open_payload().unwrap().clone();
        let mut entry = sesame_core::VaultEntry::default();
        entry.id = "harbor".into();
        payload.entries.push(entry);
        sesame_core::storage::commit_payload_change(session, payload).unwrap();
    }
    let token = Arc::new(());
    let (unlock, epoch) = core.opened().unwrap();
    let wanted = |token: &Arc<()>| still_wanted(&core, &Arc::downgrade(token), unlock);
    let used = Change::RecordUse("harbor".into(), UseKind::Website);
    profile.change(used).unwrap();
    assert_ne!(core.opened().unwrap().1, epoch);
    assert!(wanted(&token));
    core.bridge.revoke();
    assert!(wanted(&token));
    assert!(!still_wanted(&core, &std::sync::Weak::new(), unlock));
    application::lifecycle::lock_and_notify(&core.state, core.as_ref()).unwrap();
    assert!(!wanted(&token));
}

#[test]
fn a_report_is_saved_exactly_as_shown_and_only_while_it_is_open() {
    let mut profile = Profile::new("report");
    profile.host.core().record_event("app", "started");
    let stamp = profile.stamp();
    let report = profile.host.prepare_report(stamp, &|| true).unwrap();
    assert!(report.text.contains("started"), "{}", report.text);
    assert!(!report.text.contains(profile.dir.0.to_str().unwrap()));
    assert!(!report.text.contains(profile.password.as_str()));
    let save = |profile: &mut Profile, path: PathBuf, id: &str| {
        CHOSEN.set(Some(path));
        let saved = profile.host.save_report(stamp, id.into(), &|| true);
        CHOSEN.take();
        saved
    };
    let file = profile.file("report.json");
    assert_eq!(
        save(&mut profile, file.clone(), &report.id).unwrap(),
        "report.json"
    );
    assert_eq!(std::fs::read_to_string(&file).unwrap(), &*report.text);
    let inside = profile.dir.0.join("report.json");
    assert!(save(&mut profile, inside.clone(), &report.id).is_err());
    assert!(!inside.exists());
    let other = profile.file("other.json");
    assert!(save(&mut profile, other.clone(), "another-report").is_err());
    profile.change(Change::ClearDiagnostics).unwrap();
    assert!(save(&mut profile, other.clone(), &report.id).is_err());
    assert!(!other.exists());
}
