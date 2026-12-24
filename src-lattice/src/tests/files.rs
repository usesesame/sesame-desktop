use super::*;
use crate::attachments::CHOSEN;
use sesame_native_ui::backend::{ExportFormat, FileChange, IMPORT_SOURCES, ImportPlan, Stamp};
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
        self.host.import_file(stamp, source, &|| true)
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
        said.starts_with("Sesame imported 1 login and 1 secure note. To undo this, restore "),
        "{said}"
    );
    let copy = said
        .split_once("restore ")
        .unwrap()
        .1
        .trim_end_matches(" in Backups.");
    assert!(profile.dir.0.join("backups").join(copy).is_file(), "{copy}");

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
    assert_eq!((plan.duplicates, plan.left_out), (1, 0));
    let proof = profile.proof();
    let said = profile.change(import(plan, proof, false)).unwrap().unwrap();
    assert!(
        said.starts_with("Sesame imported 1 login. It skipped 1 exact match."),
        "{said}"
    );
    assert_eq!(profile.logins(), 3);

    std::fs::write(&csv, "this is not an export").unwrap();
    let refused = profile.preview("bitwarden-json", &csv).err().unwrap();
    assert!(!reason(refused).is_empty());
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
