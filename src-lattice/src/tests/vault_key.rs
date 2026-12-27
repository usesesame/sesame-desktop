use super::{AppPaths, Failure, HostCore, LatticeVaultHost, RecordVault, TempDataDir};
use super::{fictional_password, random_id};
use latticeui::secret::Secret;
use sesame_app::application;
use sesame_app::application::recovery_replacement::TrustedTime;
use sesame_app::application::sync::SyncStore;
use sesame_app::sync::state::SyncState;
use sesame_native_ui::backend::{Change, KeyChange, ReleaseKind, SecretField};
use std::sync::Arc;
use zeroize::Zeroizing;

const START: u64 = 1_790_000_000;
const WAIT: u64 = 72 * 60 * 60;

struct Opened {
    core: Arc<HostCore>,
    host: LatticeVaultHost,
    password: String,
    kit: String,
    dir: TempDataDir,
}

fn opened(label: &str) -> Opened {
    let dir = TempDataDir::new(label);
    let core = HostCore::new(AppPaths::from_data_dir(dir.0.clone()));
    let password = fictional_password();
    let setup = application::unlock::create_vault_in_state(
        &core.state,
        core.as_ref(),
        Zeroizing::new(password.clone()),
    )
    .unwrap();
    application::unlock::complete_recovery_setup_in_state(
        &core.state,
        Zeroizing::new(setup.recovery_kit.clone()),
    )
    .unwrap();
    Opened {
        host: LatticeVaultHost::new(core.clone()),
        core,
        password,
        kit: setup.recovery_kit.clone(),
        dir,
    }
}

impl Opened {
    fn change(&self, change: KeyChange, now: Option<u64>) -> Result<(), Failure> {
        let stamp = self.core.current().unwrap().0;
        self.core.change_key_at(stamp, change, &|| true, &|| {
            now.map(|at| TrustedTime {
                earliest: at,
                latest: at,
            })
            .ok_or(Failure::Busy)
        })
    }

    fn proof(&self) -> Secret {
        self.password.as_str().into()
    }

    fn save_password(&mut self, value: &str) -> (String, u64) {
        let saved = self
            .host
            .save(
                super::Draft {
                    changes: Default::default(),
                    target: None,
                    fields: super::Fields {
                        name: "Harbor".into(),
                        website: "https://harbor.example".into(),
                        ..Default::default()
                    },
                    password: super::Password::Create(value.into()),
                },
                None,
                &|| true,
            )
            .unwrap();
        (saved.id, saved.row.revision)
    }
}

fn said(result: Result<(), Failure>) -> String {
    match result {
        Err(Failure::Said(text)) => text.to_string(),
        other => panic!("expected a reason, got {other:?}"),
    }
}

fn change(current: &str, kit: &str, next: &str) -> KeyChange {
    KeyChange::Password {
        current: current.into(),
        kit: kit.into(),
        next: next.into(),
    }
}

#[test]
fn a_refused_password_change_keeps_the_old_password_and_kit() {
    #[cfg(target_os = "linux")]
    if super::run_in_test_wallet() {
        return;
    }
    let mut vault = opened("key-refused");
    let next = fictional_password();
    let wrong = fictional_password();
    assert!(!said(vault.change(change(&wrong, &vault.kit, &next), None)).is_empty());
    assert!(
        !said(vault.change(
            change(&vault.password, "AAAA-AAAA-AAAA-AAAA-AAAA-AAAA", &next),
            None
        ))
        .is_empty()
    );
    assert!(!said(vault.change(change(&vault.password, &vault.kit, "short"), None)).is_empty());
    let stamp = vault.core.current().unwrap().0;
    assert!(matches!(
        vault.core.change_key_at(
            stamp,
            change(&vault.password, &vault.kit, &next),
            &|| false,
            &|| Err(Failure::Busy)
        ),
        Err(Failure::Conflict)
    ));
    let mut stale = stamp;
    stale.revision = stale.revision.wrapping_add(1);
    assert!(matches!(
        vault.core.change_key_at(
            stale,
            change(&vault.password, &vault.kit, &next),
            &|| true,
            &|| Err(Failure::Busy)
        ),
        Err(Failure::Conflict)
    ));
    assert!(vault.core.held_kit().is_none());
    vault.host.lock();
    std::thread::sleep(std::time::Duration::from_secs(1));
    let mut fresh =
        LatticeVaultHost::new(HostCore::new(AppPaths::from_data_dir(vault.dir.0.clone())));
    fresh.unlock(vault.proof(), &|| true).unwrap();
    fresh.lock();
    fresh
        .unlock_recovery(vault.kit.as_str().into(), &|| true)
        .unwrap();
    fresh.lock();
}

#[test]
fn a_new_kit_stays_until_confirmed_and_a_lock_forgets_it() {
    #[cfg(target_os = "linux")]
    if super::run_in_test_wallet() {
        return;
    }
    let mut vault = opened("key-held");
    let next = fictional_password();
    vault
        .change(
            change(&vault.password, &vault.kit.to_lowercase(), &next),
            None,
        )
        .unwrap();
    let first = vault.core.held_kit().unwrap().kit;
    assert_eq!(first.expose().len(), 29);
    assert_ne!(first.expose(), vault.kit);
    let shown = vault.host.services().unwrap().unwrap().desktop.new_kit;
    assert!(shown.is_some_and(|held| held.kit == first));
    assert!(
        vault
            .core
            .presence
            .require(vault.core.state.session_epoch())
            .is_err()
    );
    vault.change(KeyChange::KitSaved, None).unwrap();
    assert!(vault.core.held_kit().is_none());

    let last = fictional_password();
    vault
        .change(change("", first.expose(), &last), None)
        .unwrap();
    assert!(vault.core.held_kit().is_some());
    vault.host.lock();
    assert!(vault.core.held_kit().is_none());
    assert!(vault.host.unlock(next.as_str().into(), &|| true).is_err());
    vault.host.unlock(last.as_str().into(), &|| true).unwrap();
    assert!(vault.core.held_kit().is_none());
    vault.host.lock();
}

fn told_unsaved(vault: &Opened) -> bool {
    vault.host.services().unwrap().unwrap().desktop.kit_unsaved
}

fn with_a_lost_kit(label: &str) -> (Opened, String, String) {
    let mut vault = opened(label);
    assert!(!told_unsaved(&vault));
    let next = fictional_password();
    vault
        .change(change(&vault.password, &vault.kit, &next), None)
        .unwrap();
    let lost = vault.core.held_kit().unwrap().kit.expose().to_owned();
    assert!(!told_unsaved(&vault));
    vault.host.lock();
    vault.host.unlock(next.as_str().into(), &|| true).unwrap();
    assert!(told_unsaved(&vault));
    (vault, next, lost)
}

#[test]
fn a_kit_lost_to_a_lock_is_told_until_the_person_says_they_have_it() {
    #[cfg(target_os = "linux")]
    if super::run_in_test_wallet() {
        return;
    }
    let (mut vault, next, lost) = with_a_lost_kit("kit-lost");
    let noted = vault.dir.0.join(crate::unsaved_kit::FILE_NAME);
    let body = std::fs::read_to_string(&noted).unwrap();
    for secret in [&lost, &vault.kit, &next] {
        assert!(!body.contains(secret.as_str()));
        assert!(!body.contains(&secret.replace('-', "")));
    }
    vault.host.lock();
    let mut later =
        LatticeVaultHost::new(HostCore::new(AppPaths::from_data_dir(vault.dir.0.clone())));
    later.unlock(next.as_str().into(), &|| true).unwrap();
    assert!(later.services().unwrap().unwrap().desktop.kit_unsaved);
    later.lock();
    vault.host.unlock(next.as_str().into(), &|| true).unwrap();
    vault.change(KeyChange::KitSaved, None).unwrap();
    assert!(!told_unsaved(&vault) && !noted.exists());
    vault.host.lock();
    vault.host.unlock(next.as_str().into(), &|| true).unwrap();
    assert!(!told_unsaved(&vault));
    vault.host.lock();
}

#[test]
fn a_confirmed_kit_is_never_called_lost() {
    #[cfg(target_os = "linux")]
    if super::run_in_test_wallet() {
        return;
    }
    let mut vault = opened("kit-confirmed");
    let next = fictional_password();
    vault
        .change(change(&vault.password, &vault.kit, &next), None)
        .unwrap();
    vault.change(KeyChange::KitSaved, None).unwrap();
    vault.host.lock();
    vault.host.unlock(next.as_str().into(), &|| true).unwrap();
    assert!(!told_unsaved(&vault));
    vault.host.lock();
}

#[test]
fn a_kit_saved_to_a_file_is_never_called_lost() {
    #[cfg(target_os = "linux")]
    if super::run_in_test_wallet() {
        return;
    }
    let mut vault = opened("kit-file");
    let files = TempDataDir::new("kit-file-elsewhere");
    let next = fictional_password();
    vault
        .change(change(&vault.password, &vault.kit, &next), None)
        .unwrap();
    let kit = vault.core.held_kit().unwrap().kit;
    let mut save = |kit: Secret, proof: &str, name: &str| {
        let path = files.0.join(name);
        crate::attachments::CHOSEN.set(Some(path.clone()));
        let stamp = vault.core.current().unwrap().0;
        let saved = vault
            .host
            .change(stamp, Change::SaveKit(kit, proof.into()), &|| true);
        (saved.is_ok(), path.exists())
    };
    let noted = vault.dir.0.join(crate::unsaved_kit::FILE_NAME);
    assert_eq!(
        save(kit.clone(), &vault.password, "refused.txt"),
        (false, false)
    );
    assert!(noted.exists());
    assert_eq!(save(kit, &next, "kept.txt"), (true, true));
    assert!(!noted.exists());
    vault.host.lock();
    vault.host.unlock(next.as_str().into(), &|| true).unwrap();
    assert!(!told_unsaved(&vault));
    vault.host.lock();
}

#[test]
fn opening_with_the_kit_shows_it_was_never_lost() {
    #[cfg(target_os = "linux")]
    if super::run_in_test_wallet() {
        return;
    }
    let (mut vault, next, lost) = with_a_lost_kit("kit-found");
    vault.host.lock();
    assert!(
        vault
            .host
            .unlock_recovery(vault.kit.as_str().into(), &|| true)
            .is_err()
    );
    vault.host.unlock(next.as_str().into(), &|| true).unwrap();
    assert!(told_unsaved(&vault));
    vault.host.lock();
    vault
        .host
        .unlock_recovery(lost.as_str().into(), &|| true)
        .unwrap();
    assert!(!told_unsaved(&vault));
    vault.host.lock();
}

#[test]
fn a_note_about_another_kit_or_a_damaged_one_says_nothing() {
    #[cfg(target_os = "linux")]
    if super::run_in_test_wallet() {
        return;
    }
    let (mut vault, next, _) = with_a_lost_kit("kit-other");
    let noted = vault.dir.0.join(crate::unsaved_kit::FILE_NAME);
    let right = std::fs::read(&noted).unwrap();
    for wrong in [
        br#"{"kitNonce":"another"}"#.to_vec(),
        br#"{"kitNonce":""}"#.to_vec(),
        b"{".to_vec(),
        Vec::new(),
        vec![b' '; 4096],
    ] {
        std::fs::write(&noted, wrong).unwrap();
        assert!(!told_unsaved(&vault));
    }
    std::fs::write(&noted, right).unwrap();
    assert!(told_unsaved(&vault));
    let stamp = vault.core.current().unwrap().0;
    vault
        .core
        .remove_local_vault(stamp, next.as_str().into(), &|| true)
        .unwrap();
    assert!(!noted.exists());
}

#[test]
fn a_requested_kit_waits_72_hours_and_can_be_cancelled() {
    #[cfg(target_os = "linux")]
    if super::run_in_test_wallet() {
        return;
    }
    let mut vault = opened("key-request");
    assert!(matches!(
        vault.change(
            KeyChange::RequestKit(random_id().as_str().into()),
            Some(START)
        ),
        Err(Failure::Denied)
    ));
    assert!(matches!(
        vault.change(KeyChange::RequestKit(vault.proof()), None),
        Err(Failure::Busy)
    ));
    assert!(vault.core.kit_request().is_none());
    vault
        .change(KeyChange::RequestKit(vault.proof()), Some(START))
        .unwrap();
    let request = vault.core.kit_request().unwrap();
    assert!(!request.ready && request.time_confirmed);
    vault
        .change(KeyChange::RequestKit(vault.proof()), Some(START + WAIT))
        .unwrap();
    assert_eq!(
        vault.core.kit_request().unwrap().requested,
        request.requested
    );
    let issue = |vault: &Opened, prune| KeyChange::IssueKit {
        proof: vault.proof(),
        prune,
    };
    assert!(!said(vault.change(issue(&vault, false), Some(START + WAIT - 1))).is_empty());
    assert!(vault.change(issue(&vault, false), None).is_err());
    assert!(vault.core.held_kit().is_none());
    vault.change(KeyChange::CancelRequest, None).unwrap();
    assert!(vault.core.kit_request().is_none());
    assert!(
        vault
            .change(issue(&vault, false), Some(START + 2 * WAIT))
            .is_err()
    );
    assert!(vault.core.held_kit().is_none());

    vault
        .change(KeyChange::RequestKit(vault.proof()), Some(START))
        .unwrap();
    vault
        .change(issue(&vault, true), Some(START + WAIT))
        .unwrap();
    let held = vault.core.held_kit().unwrap();
    assert!(held.warning.is_none(), "{:?}", held.warning);
    assert!(vault.core.kit_request().is_none());
    vault.change(KeyChange::KitSaved, None).unwrap();
    vault.host.lock();
    assert!(
        vault
            .host
            .unlock_recovery(vault.kit.as_str().into(), &|| true)
            .is_err()
    );
    vault.host.unlock_recovery(held.kit, &|| true).unwrap();
    vault.host.lock();
    vault.host.unlock(vault.proof(), &|| true).unwrap();
    vault.host.lock();
}

#[test]
fn the_password_setting_decides_when_a_secret_needs_the_password() {
    #[cfg(target_os = "linux")]
    if super::run_in_test_wallet() {
        return;
    }
    let mut vault = opened("key-asking");
    let secret = random_id();
    let (id, revision) = vault.save_password(&secret);
    vault.core.presence.revoke();
    let reveal = |vault: &mut Opened, proof: Option<Secret>| {
        vault.host.release_secret(
            &id,
            revision,
            SecretField::Password,
            ReleaseKind::Reveal,
            proof,
            &|| true,
        )
    };
    assert!(reveal(&mut vault, None).unwrap().expose() == secret);
    vault
        .change(KeyChange::AskPassword(true, Secret::new()), None)
        .unwrap();
    assert!(
        vault
            .host
            .services()
            .unwrap()
            .unwrap()
            .desktop
            .asks_password
    );
    assert!(matches!(reveal(&mut vault, None), Err(Failure::Denied)));
    assert!(matches!(
        reveal(&mut vault, Some(random_id().as_str().into())),
        Err(Failure::Denied)
    ));
    let proof = vault.proof();
    assert!(reveal(&mut vault, Some(proof)).unwrap().expose() == secret);
    assert!(reveal(&mut vault, None).is_ok());
    let reopened = HostCore::new(AppPaths::from_data_dir(vault.dir.0.clone()));
    assert!(reopened.presence.strict_secret_presence());
    vault.core.presence.revoke();
    for wrong in [Secret::new(), Secret::from(random_id())] {
        assert!(
            vault
                .change(KeyChange::AskPassword(false, wrong), None)
                .is_err()
        );
        assert!(vault.core.presence.strict_secret_presence());
    }
    vault
        .change(KeyChange::AskPassword(false, vault.proof()), None)
        .unwrap();
    vault.core.presence.revoke();
    assert!(reveal(&mut vault, None).is_ok());
    vault.host.lock();
}

#[test]
fn a_synced_vault_says_when_its_key_was_kept() {
    #[cfg(target_os = "linux")]
    if super::run_in_test_wallet() {
        return;
    }
    for synced in [false, true] {
        let vault = opened(if synced { "key-synced" } else { "key-alone" });
        if synced {
            SyncStore::new(vault.dir.0.clone())
                .save_state(&SyncState::new(
                    "fictionalVault00000001",
                    "fictionalDevice00001",
                ))
                .unwrap();
        }
        let warns = |vault: &Opened| {
            let note = vault.core.held_kit().unwrap().note;
            assert!(note.starts_with("Your old kit no longer opens this vault"));
            note.ends_with("old password or kit, also change the vault key in Sync settings.")
        };
        let next = fictional_password();
        vault
            .change(change(&vault.password, &vault.kit, &next), None)
            .unwrap();
        assert_eq!(warns(&vault), synced);
        vault.change(KeyChange::KitSaved, None).unwrap();
        vault
            .change(KeyChange::RequestKit(next.as_str().into()), Some(START))
            .unwrap();
        vault
            .change(
                KeyChange::IssueKit {
                    proof: next.as_str().into(),
                    prune: false,
                },
                Some(START + WAIT),
            )
            .unwrap();
        assert_eq!(warns(&vault), synced);
    }
}
