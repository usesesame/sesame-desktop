use ed25519_dalek::{Signer, SigningKey};
use latticeui::secret::Secret;
use sesame_app::application;
use sesame_app::vault::random_id;
use sesame_native_ui::backend::{
    BulkMutation, Change, Draft, Failure, Fields, FolderOp, KeyChange, Password, RecordVault,
    ReleaseKind, SecretField,
};
use sesame_native_ui::updater::{
    MinisignAlgorithm, SignedReceiptExpectation, SignedSizeGuard, UpdateError, UpdateTransport,
    blake2b_512, parse_minisign_signature, sha256_hex, verify_minisign_signature,
};
use zeroize::Zeroizing;

use crate::host::{HostCore, LatticeVaultHost};
use crate::paths::{APP_IDENTIFIER, AppPaths, VAULT_FILE};
use crate::updater_bridge::{DalekEd25519Verifier, pinned_release_pubkey, verify_update_for_host};

#[path = "test_profile.rs"]
pub(crate) mod test_profile;
#[path = "test_window.rs"]
pub(crate) mod test_window;
use test_profile::*;

pub(crate) fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((n >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(n & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

fn build_real_minisign_sig(
    signing_key: &SigningKey,
    key_id: [u8; 8],
    prehashed: bool,
    payload: &[u8],
    trusted_comment: &str,
) -> String {
    let algo = if prehashed { b"ED" } else { b"Ed" };
    let data_sig = if prehashed {
        let digest = blake2b_512(payload);
        signing_key.sign(&digest).to_bytes()
    } else {
        signing_key.sign(payload).to_bytes()
    };
    let mut sig_line = Vec::with_capacity(74);
    sig_line.extend_from_slice(algo);
    sig_line.extend_from_slice(&key_id);
    sig_line.extend_from_slice(&data_sig);

    let mut global_msg = Vec::with_capacity(64 + trusted_comment.len());
    global_msg.extend_from_slice(&data_sig);
    global_msg.extend_from_slice(trusted_comment.as_bytes());
    let global_sig = signing_key.sign(&global_msg).to_bytes();

    let raw = format!(
        "untrusted comment: signature from sesame test key\n{}\ntrusted comment: {trusted_comment}\n{}\n",
        encode_base64(&sig_line),
        encode_base64(&global_sig),
    );
    encode_base64(raw.as_bytes())
}

fn build_real_minisign_pubkey(signing_key: &SigningKey, key_id: [u8; 8]) -> String {
    let mut raw_key = Vec::with_capacity(42);
    raw_key.extend_from_slice(b"Ed");
    raw_key.extend_from_slice(&key_id);
    raw_key.extend_from_slice(&signing_key.verifying_key().to_bytes());
    let text = format!(
        "untrusted comment: minisign public key: TEST\n{}\n",
        encode_base64(&raw_key)
    );
    encode_base64(text.as_bytes())
}

#[test]
fn paths_match_tauri_app_identity_and_repo_assets_resolve() {
    let temp = TempDataDir::new("paths");
    let paths = AppPaths::from_data_dir(temp.0.join(APP_IDENTIFIER));
    assert_eq!(
        paths.vault_path(),
        temp.0.join(APP_IDENTIFIER).join(VAULT_FILE)
    );
    assert_eq!(
        paths.pin_throttle_path(),
        temp.0
            .join(APP_IDENTIFIER)
            .join(sesame_core::storage::PIN_THROTTLE_FILE)
    );
    assert_eq!(
        paths.recovery_health_path(),
        temp.0
            .join(APP_IDENTIFIER)
            .join(sesame_core::backup::RECOVERY_HEALTH_FILE)
    );
}

#[test]
fn a_lock_wipes_the_vault_while_another_job_is_still_running() {
    #[cfg(target_os = "linux")]
    if run_in_test_wallet() {
        return;
    }
    let temp = TempDataDir::new("lock-beside-a-job");
    let core = HostCore::new(AppPaths::from_data_dir(temp.0.clone()));
    let password = Zeroizing::new(fictional_password());
    application::unlock::create_vault_in_state(&core.state, core.as_ref(), password).unwrap();
    let open = |core: &HostCore| core.state.session.lock().unwrap().is_some();
    let revision = core
        .state
        .session
        .lock()
        .unwrap()
        .as_ref()
        .unwrap()
        .revision();
    let mut host = LatticeVaultHost::new(core.clone());
    let lock_now = host.session_revoker().unwrap();

    let wiped = core
        .write_session(&|| true, |core| {
            lock_now();
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while open(core) && std::time::Instant::now() < deadline {
                std::thread::yield_now();
            }
            Ok(!open(core))
        })
        .unwrap();
    assert!(wiped);
    assert!(core.state.has_closed());

    host.lock();
    assert!(!core.state.has_closed());
    let record = crate::rollback::read_record(&temp.0).unwrap();
    assert_eq!(record.revision, revision);
}

#[test]
fn a_wipe_that_starts_late_leaves_the_vault_that_was_opened_again() {
    #[cfg(target_os = "linux")]
    if run_in_test_wallet() {
        return;
    }
    let temp = TempDataDir::new("late-wipe");
    let core = HostCore::new(AppPaths::from_data_dir(temp.0.clone()));
    let password = Zeroizing::new(fictional_password());
    let setup =
        application::unlock::create_vault_in_state(&core.state, core.as_ref(), password.clone())
            .unwrap();
    application::unlock::complete_recovery_setup_in_state(
        &core.state,
        Zeroizing::new(setup.recovery_kit),
    )
    .unwrap();
    let late = core.wipe_what_is_open_now();
    let mut host = LatticeVaultHost::new(core.clone());
    host.lock();
    host.unlock(password.as_str().into(), &|| true).unwrap();

    late();

    assert!(core.state.session.lock().unwrap().is_some());
}

#[test]
fn lattice_vault_host_persists_full_lifecycle_on_disk() {
    #[cfg(target_os = "linux")]
    if run_in_test_wallet() {
        return;
    }
    let temp = TempDataDir::new("vault-lifecycle").asking_for_password();
    let core = HostCore::new(AppPaths::from_data_dir(temp.0.clone()));
    let password = Zeroizing::new(fictional_password());
    let setup =
        application::unlock::create_vault_in_state(&core.state, core.as_ref(), password.clone())
            .unwrap();
    let recovery_kit = Zeroizing::new(setup.recovery_kit);
    application::unlock::complete_recovery_setup_in_state(&core.state, recovery_kit.clone())
        .unwrap();
    core.state.lock_for_lifecycle().unwrap();

    let mut host = LatticeVaultHost::new(core.clone());
    assert!(matches!(
        host.unlock("wrong-password".into(), &|| true),
        Err(Failure::Denied)
    ));
    let snap = host.unlock(password.as_str().into(), &|| true).unwrap();
    assert!(snap.records.is_empty());

    let initial_stamp = core.current().unwrap().0;
    assert!(matches!(
        core.remove_local_vault(initial_stamp, password.as_str().into(), &|| false),
        Err(Failure::Conflict)
    ));
    let snap_with_folder = host
        .manage_folder(FolderOp::Create("Work".into()), &|| true)
        .unwrap();
    assert!(matches!(
        core.remove_local_vault(initial_stamp, password.as_str().into(), &|| true),
        Err(Failure::Conflict)
    ));
    assert!(core.paths().vault_path().is_file());
    let work_id = snap_with_folder
        .folders
        .iter()
        .find(|f| f.name == "Work")
        .unwrap()
        .id
        .clone();

    for name in ["Favourites", "NO FOLDER", "all items", "A\u{202e}B", "A\nB"] {
        for op in [
            FolderOp::Create(name.into()),
            FolderOp::Rename {
                id: work_id.clone(),
                name: name.into(),
            },
        ] {
            assert!(matches!(
                host.manage_folder(op, &|| true),
                Err(Failure::Conflict)
            ));
        }
    }
    host.lock();
    let reopened = host.unlock(password.as_str().into(), &|| true).unwrap();
    assert_eq!(reopened.folders.len(), 1);
    assert_eq!(reopened.folders[0].name, "Work");
    core.presence.revoke();
    let item_secret = Zeroizing::new(format!("secret-{}", random_id()));
    assert!(matches!(
        host.save(
            Draft {
                changes: Default::default(),
                target: None,
                fields: Fields {
                    options: None,
                    name: "Northwind".into(),
                    website: "https://northwind.example".into(),
                    username: "alex@northwind.example".into(),
                    folder: Some(work_id.clone()),
                    tags: "work, cloud".into(),
                    notes: "Fictional cutover note".into(),
                },
                password: Password::Create(item_secret.as_str().into()),
            },
            None,
            &|| true,
        ),
        Err(Failure::Denied)
    ));
    let created = host
        .save(
            Draft {
                changes: Default::default(),
                target: None,
                fields: Fields {
                    options: None,
                    name: "Northwind".into(),
                    website: "https://northwind.example".into(),
                    username: "alex@northwind.example".into(),
                    folder: Some(work_id.clone()),
                    tags: "work, cloud".into(),
                    notes: "Fictional cutover note".into(),
                },
                password: Password::Create(item_secret.as_str().into()),
            },
            Some(password.as_str().into()),
            &|| true,
        )
        .unwrap();
    assert_eq!(created.row.fields.name, "Northwind");
    assert!(created.row.has_password);

    core.presence.revoke();
    assert_eq!(
        host.release_secret(
            &created.id,
            created.row.revision,
            SecretField::Password,
            ReleaseKind::Reveal,
            None,
            &|| true,
        ),
        Err(Failure::Denied)
    );
    let mut proofs = vec![None, Some("".into())];
    if !cfg!(windows) {
        proofs.push(Some(password.as_str().into()));
    }
    for proof in proofs {
        assert!(matches!(
            host.release_secret(
                &created.id,
                created.row.revision,
                SecretField::Password,
                ReleaseKind::AutoType,
                proof,
                &|| true
            ),
            Err(Failure::Denied)
        ));
    }
    let revealed = host
        .release_secret(
            &created.id,
            created.row.revision,
            SecretField::Password,
            ReleaseKind::Reveal,
            Some(password.as_str().into()),
            &|| true,
        )
        .unwrap();
    assert_eq!(revealed.expose(), item_secret.as_str());

    let fav_snap = host.set_favourite(&created.id, true, &|| true).unwrap();
    assert!(fav_snap.records[0].row.favourite);

    let tagged = host
        .bulk_mutate(
            BulkMutation::AddTag {
                ids: vec![created.id.clone()],
                tag: "verified".into(),
            },
            &|| true,
        )
        .unwrap();
    assert!(tagged.records[0].row.fields.tags.contains("verified"));

    let renamed = host
        .manage_folder(
            FolderOp::Rename {
                id: work_id.clone(),
                name: "Engineering".into(),
            },
            &|| true,
        )
        .unwrap();
    assert!(renamed.folders.iter().any(|f| f.name == "Engineering"));

    let hits = host.search("northwind").unwrap();
    assert_eq!(hits, vec![created.id.clone()]);

    let stale_edit = host.save(
        Draft {
            changes: Default::default(),
            target: Some((created.id.clone(), 0)),
            fields: Fields {
                options: None,
                name: "Stale".into(),
                website: "https://northwind.example".into(),
                username: "alex@northwind.example".into(),
                folder: Some(work_id.clone()),
                tags: "work".into(),
                notes: String::new(),
            },
            password: Password::Unchanged,
        },
        None,
        &|| true,
    );
    assert!(matches!(stale_edit, Err(Failure::Conflict)));

    host.lock();
    let recovered = host
        .unlock_recovery(recovery_kit.as_str().into(), &|| true)
        .unwrap();
    assert_eq!(recovered.records.len(), 1);

    let next_password = Zeroizing::new(fictional_password());
    let stamp = core.current().unwrap().0;
    core.change_key_at(
        stamp,
        KeyChange::Password {
            current: Secret::new(),
            kit: recovery_kit.as_str().into(),
            next: next_password.as_str().into(),
        },
        &|| true,
        &|| Err(Failure::Busy),
    )
    .unwrap();
    let replacement = core.held_kit().unwrap().kit;
    host.lock();

    assert!(matches!(
        host.unlock(password.as_str().into(), &|| true),
        Err(Failure::Denied)
    ));
    assert!(matches!(
        host.unlock_recovery(recovery_kit.as_str().into(), &|| true),
        Err(Failure::Denied)
    ));
    assert!(!replacement.is_empty());
    assert_eq!(
        host.unlock_recovery(replacement, &|| true)
            .unwrap()
            .records
            .len(),
        1
    );
    host.lock();
    let reopened = host
        .unlock(next_password.as_str().into(), &|| true)
        .unwrap();
    assert_eq!(reopened.records.len(), 1);
    assert_eq!(reopened.records[0].row.fields.name, "Northwind");
    assert_eq!(reopened.folders[0].name, "Engineering");

    host.manage_folder(FolderOp::Create("École".into()), &|| true)
        .unwrap();
    for op in [
        FolderOp::Create("école".into()),
        FolderOp::Rename {
            id: work_id.clone(),
            name: "école".into(),
        },
    ] {
        assert!(matches!(
            host.manage_folder(op, &|| true),
            Err(Failure::Conflict)
        ));
    }
    let old = application::logins::change_folder_in_state(
        &core.state,
        application::logins::FolderChange::Create("Favourites"),
        &|| true,
    )
    .unwrap();
    let stored = old.folders.iter().find(|f| f.name == "Favourites").unwrap();
    let refreshed = host.refresh().unwrap();
    assert!(
        refreshed
            .folders
            .iter()
            .any(|f| f.id == stored.id && f.name == "Folder · Favourites")
    );
    let after_delete = host
        .bulk_mutate(
            BulkMutation::Delete {
                ids: vec![created.id],
            },
            &|| true,
        )
        .unwrap();
    assert!(after_delete.records.is_empty());
    let _ = host
        .manage_folder(FolderOp::Delete(work_id), &|| true)
        .unwrap();
    host.lock();
}

#[test]
fn real_ed25519_updater_verifies_ed_and_prehashed_ed() {
    let pinned = pinned_release_pubkey().unwrap();
    assert_eq!(
        pinned.key_id,
        [0xA5, 0x30, 0x9D, 0xEC, 0x80, 0x25, 0x18, 0xC4]
    );

    let signing_key = SigningKey::from_bytes(&[0x37u8; 32]);
    let key_id = [0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88];
    let pubkey_b64 = build_real_minisign_pubkey(&signing_key, key_id);
    let pubkey = sesame_native_ui::updater::parse_minisign_pubkey(&pubkey_b64).unwrap();
    let payload = b"MZ-real-cryptographic-ed25519-lattice-setup-bytes";
    let trusted = "timestamp:1766275200\tfile:Sesame_0.9.0_x64-setup.exe";

    let pure_b64 = build_real_minisign_sig(&signing_key, key_id, false, payload, trusted);
    let parsed_pure = parse_minisign_signature(&pure_b64).unwrap();
    assert_eq!(parsed_pure.algorithm, MinisignAlgorithm::PureEd25519);
    assert!(
        verify_minisign_signature(&pubkey, &parsed_pure, payload, &DalekEd25519Verifier).is_ok()
    );

    let prehashed_b64 = build_real_minisign_sig(&signing_key, key_id, true, payload, trusted);
    let parsed_prehashed = parse_minisign_signature(&prehashed_b64).unwrap();
    assert_eq!(
        parsed_prehashed.algorithm,
        MinisignAlgorithm::PrehashedBlake2bEd25519
    );
    assert!(
        verify_minisign_signature(&pubkey, &parsed_prehashed, payload, &DalekEd25519Verifier)
            .is_ok()
    );

    let mut tampered = payload.to_vec();
    tampered[0] ^= 0x80;
    assert_eq!(
        verify_minisign_signature(&pubkey, &parsed_prehashed, &tampered, &DalekEd25519Verifier),
        Err(UpdateError::SignatureVerificationFailed)
    );

    struct StaticTransport {
        manifest: String,
        receipt: SignedReceiptExpectation,
        bytes: Vec<u8>,
    }

    impl UpdateTransport for StaticTransport {
        fn fetch_manifest(&mut self) -> Result<String, UpdateError> {
            Ok(self.manifest.clone())
        }

        fn confirm_freshness(&mut self, _: &str) -> Result<SignedReceiptExpectation, UpdateError> {
            Ok(self.receipt.clone())
        }

        fn download_artifact(
            &mut self,
            _: &str,
            guard: &mut SignedSizeGuard,
        ) -> Result<Vec<u8>, UpdateError> {
            guard.check_announced_length(Some(self.bytes.len() as u64))?;
            guard.push_chunk(self.bytes.len())?;
            Ok(self.bytes.clone())
        }
    }

    let manifest = format!(
        r#"{{"version":"0.9.0","notes":"Lattice desktop cutover","platforms":{{"windows-x86_64-nsis":{{"url":"https://github.com/usesesame/sesame-desktop/releases/download/v0.9.0/Sesame_0.9.0_x64-setup.exe","signature":"{prehashed_b64}"}}}}}}"#
    );
    let mut transport = StaticTransport {
        manifest,
        receipt: SignedReceiptExpectation {
            expected_bytes: payload.len() as u64,
            expected_sha256: sha256_hex(payload),
        },
        bytes: payload.to_vec(),
    };
    let verified = verify_update_for_host(
        "windows",
        "x86_64",
        "0.8.2",
        &pubkey,
        &mut transport,
        &["--minimized".into()],
    )
    .unwrap();
    assert_eq!(verified.version, "0.9.0");
    assert_eq!(
        verified.installer_args,
        vec!["/P", "/UPDATE", "/R", "/ARGS", "--minimized"]
    );
    assert!(matches!(
        verify_update_for_host("linux", "x86_64", "0.8.2", &pubkey, &mut transport, &[]),
        Err(UpdateError::UnsupportedPlatform(_))
    ));
}

#[cfg(any(target_os = "linux", windows))]
mod files;
mod pin;
mod sync;
mod vault_key;

#[test]
fn alias_request_uses_saved_provider_and_stops_on_revocation() {
    #[cfg(target_os = "linux")]
    if run_in_test_wallet() {
        return;
    }
    use sesame_native_ui::backend::{Change, Provider};
    use std::cell::Cell;
    let dir = TempDataDir::new("aliases");
    let core = HostCore::new(AppPaths::from_data_dir(dir.0.clone()));
    let password = Zeroizing::new(fictional_password());
    let mut host = LatticeVaultHost::new(core.clone());
    let kit =
        application::unlock::create_vault_in_state(&core.state, core.as_ref(), password.clone())
            .unwrap();
    application::unlock::complete_recovery_setup_in_state(
        &core.state,
        Zeroizing::new(kit.recovery_kit),
    )
    .unwrap();
    let stamp = host.services().unwrap().unwrap().stamp;
    let token = Zeroizing::new(random_id());
    host.change(
        stamp,
        Change::SaveAlias(
            Provider::SimpleLogin,
            token.as_str().into(),
            String::new(),
            false,
        ),
        &|| true,
    )
    .unwrap();
    assert!(
        core.alias_with(stamp, None, &|| true, |_| async { panic!("stale") })
            .is_err()
    );
    host.lock();
    host.unlock(password.as_str().into(), &|| true).unwrap();
    let data = host.services().unwrap().unwrap();
    assert_eq!(data.provider, Some(Provider::SimpleLogin));
    let stamp = data.stamp;
    assert!(
        host.change(
            stamp,
            Change::SaveAlias(
                Provider::Addy,
                String::new().as_str().into(),
                "anonaddy.me".into(),
                false,
            ),
            &|| true,
        )
        .is_err()
    );
    let kept = host.services().unwrap().unwrap();
    assert_eq!(kept.provider, Some(Provider::SimpleLogin));
    assert!(kept.stamp == stamp);
    let alias = core
        .alias_with(stamp, None, &|| true, |request| async move {
            assert!(request.token.as_str() == token.as_str());
            assert_eq!(
                request.service,
                sesame_core::email_aliases::EmailAliasService::SimpleLogin
            );
            assert!(request.description.is_none());
            Ok("relay@example.test".to_owned())
        })
        .unwrap();
    assert_eq!(alias, "relay@example.test");
    use sesame_app::network::email_alias::AliasFailure;
    for refused in [
        AliasFailure::TokenRefused,
        AliasFailure::ServiceDown,
        AliasFailure::LimitReached,
        AliasFailure::RateLimited,
    ] {
        let said = core.alias_with(stamp, None, &|| true, |_| async move { Err(refused) });
        assert!(
            matches!(&said, Err(Failure::Said(text)) if **text == *refused.message()),
            "{refused:?} gave {said:?}"
        );
    }
    let active = Cell::new(true);
    let result = core.alias_with(stamp, None, &|| active.get(), |_| async {
        active.set(false);
        std::future::pending().await
    });
    assert!(matches!(result, Err(Failure::Conflict)));
    host.change(stamp, Change::RemoveAlias, &|| true).unwrap();
    assert!(host.services().unwrap().unwrap().provider.is_none());
    core.presence
        .grant_with_password_in(&core.state, password.as_str())
        .unwrap();
    application::logins::save_login_in_state(
        &core.state,
        &core.presence,
        sesame_core::LoginInput {
            id: None,
            title: "Harbor".into(),
            url: "https://harbor.example".into(),
            urls: vec![],
            tags: vec![],
            username: String::new(),
            email: String::new(),
            password: String::new(),
            folder: String::new(),
            folder_id: None,
            totp: Some("JBSWY3DPEHPK3PXP".into()),
            backup_codes: vec![],
            keep_backup_codes: false,
            recovery_email: String::new(),
            recovery_phone: String::new(),
            recovery_not_applicable: false,
            notes: String::new(),
            match_rule: None,
            custom_fields: None,
            kept_secrets: None,
        },
    )
    .unwrap();
    assert!(host.codes(stamp, &|| true).is_err());
    let stamp = host.services().unwrap().unwrap().stamp;
    let codes = host.codes(stamp, &|| true).unwrap();
    assert_eq!(codes.len(), 1);
    assert_eq!(codes[0].period, 30);
    assert_eq!(codes[0].value.len(), 6);
    host.lock();
    assert!(host.codes(stamp, &|| true).is_err());
}

#[test]
fn website_icons_require_a_current_password_before_contacting_sites() {
    #[cfg(target_os = "linux")]
    if run_in_test_wallet() {
        return;
    }
    let dir = TempDataDir::new("website-icons");
    let core = HostCore::new(AppPaths::from_data_dir(dir.0.clone()));
    let password = Zeroizing::new(fictional_password());
    let mut host = LatticeVaultHost::new(core.clone());
    let kit =
        application::unlock::create_vault_in_state(&core.state, core.as_ref(), password.clone())
            .unwrap();
    application::unlock::complete_recovery_setup_in_state(
        &core.state,
        Zeroizing::new(kit.recovery_kit),
    )
    .unwrap();
    let stamp = host.services().unwrap().unwrap().stamp;
    core.presence.revoke();
    assert!(core.presence.require(stamp.epoch).is_err());
    host.change(stamp, Change::StopWebsiteIcons { clear: false }, &|| true)
        .unwrap();
    for proof in ["", "wrong"] {
        assert!(matches!(
            host.change(stamp, Change::EnableWebsiteIcons(proof.into()), &|| true),
            Err(Failure::Denied)
        ));
    }
    let enable = || Change::EnableWebsiteIcons(password.as_str().into());
    let mut stale = stamp;
    stale.revision += 1;
    assert!(matches!(
        host.change(stale, enable(), &|| true),
        Err(Failure::Conflict)
    ));
    assert!(matches!(
        host.change(stamp, enable(), &|| false),
        Err(Failure::Conflict)
    ));
    assert!(!core.icon_snapshot(stamp.epoch).enabled);
    host.change(stamp, enable(), &|| true).unwrap();
    assert!(core.icon_snapshot(stamp.epoch).enabled);
    assert!(core.presence.require(stamp.epoch).is_err());
    host.lock();
    assert!(!core.icon_snapshot(stamp.epoch).enabled);
    host.unlock(password.as_str().into(), &|| true).unwrap();
    let services = host.services().unwrap().unwrap();
    assert!(services.desktop.icons.enabled);
    let stamp = services.stamp;
    host.change(stamp, Change::StopWebsiteIcons { clear: true }, &|| true)
        .unwrap();
    let cleared = core.icon_snapshot(stamp.epoch);
    assert!(cleared.enabled && !cleared.loading && cleared.images.is_empty());
    assert_eq!(cleared.bytes, 0);
    host.lock();
    host.unlock(password.as_str().into(), &|| true).unwrap();
    let services = host.services().unwrap().unwrap();
    assert!(services.desktop.icons.enabled);
    host.change(
        services.stamp,
        Change::StopWebsiteIcons { clear: false },
        &|| true,
    )
    .unwrap();
    host.lock();
    host.unlock(password.as_str().into(), &|| true).unwrap();
    assert!(!host.services().unwrap().unwrap().desktop.icons.enabled);
}

#[test]
fn website_icons_follow_only_a_choice_that_was_saved() {
    #[cfg(target_os = "linux")]
    if run_in_test_wallet() {
        return;
    }
    use sesame_native_ui::backend::Change;
    let dir = TempDataDir::new("website-icons-choice");
    let core = HostCore::new(AppPaths::from_data_dir(dir.0.clone()));
    let password = Zeroizing::new(fictional_password());
    let mut host = LatticeVaultHost::new(core.clone());
    let kit =
        application::unlock::create_vault_in_state(&core.state, core.as_ref(), password.clone())
            .unwrap();
    application::unlock::complete_recovery_setup_in_state(
        &core.state,
        Zeroizing::new(kit.recovery_kit),
    )
    .unwrap();
    let stamp = host.services().unwrap().unwrap().stamp;
    let enable = || Change::EnableWebsiteIcons(password.as_str().into());
    let preferences = dir
        .0
        .join(sesame_app::carried_preferences::CARRIED_PREFERENCES_FILE);
    std::fs::create_dir(&preferences).unwrap();
    assert!(matches!(
        host.change(stamp, enable(), &|| true),
        Err(Failure::Storage)
    ));
    assert!(!core.icon_snapshot(stamp.epoch).enabled);
    assert!(!host.services().unwrap().unwrap().desktop.icons.enabled);

    std::fs::remove_dir(&preferences).unwrap();
    host.change(stamp, enable(), &|| true).unwrap();
    std::fs::write(dir.0.join("website-icons-v1"), b"not a folder").unwrap();
    host.change(stamp, Change::StopWebsiteIcons { clear: false }, &|| true)
        .unwrap();
    assert!(!crate::preferences::load(&dir.0).site_icons);
    assert!(!host.services().unwrap().unwrap().desktop.icons.enabled);
}

#[test]
fn a_profile_moves_to_the_native_app_and_back() {
    #[cfg(target_os = "linux")]
    if run_in_test_wallet() {
        return;
    }
    use crate::profile::OpenProfile;
    use sesame_app::carried_preferences::{CARRIED_PREFERENCES_FILE, CarriedPreferences};
    use sesame_core::profile_lock::{PROFILE_IN_USE, ProfileLock};

    let dir = TempDataDir::new("switch-rehearsal");
    let paths = AppPaths::from_data_dir(dir.0.clone());
    let password = Zeroizing::new(fictional_password());
    let folder_names = |core: &std::sync::Arc<HostCore>| {
        let mut host = LatticeVaultHost::new(core.clone());
        let snapshot = host.unlock(password.as_str().into(), &|| true).unwrap();
        host.lock();
        let mut names: Vec<_> = snapshot.folders.into_iter().map(|f| f.name).collect();
        names.sort();
        names
    };
    let add_folder = |core: &std::sync::Arc<HostCore>, name: &str| {
        let mut host = LatticeVaultHost::new(core.clone());
        host.unlock(password.as_str().into(), &|| true).unwrap();
        host.manage_folder(FolderOp::Create(name.into()), &|| true)
            .unwrap();
        host.lock();
    };

    let current_app = ProfileLock::acquire(&dir.0).unwrap();
    let core = HostCore::new(paths.clone());
    let kit =
        application::unlock::create_vault_in_state(&core.state, core.as_ref(), password.clone())
            .unwrap();
    application::unlock::complete_recovery_setup_in_state(
        &core.state,
        Zeroizing::new(kit.recovery_kit),
    )
    .unwrap();
    core.state.lock_for_lifecycle().unwrap();
    add_folder(&core, "Before");
    CarriedPreferences {
        auto_lock_minutes: 1,
        ..Default::default()
    }
    .write_at(&dir.0.join(CARRIED_PREFERENCES_FILE))
    .unwrap();
    let before = std::fs::read(paths.vault_path()).unwrap();
    assert_eq!(OpenProfile::open(&paths).unwrap_err(), PROFILE_IN_USE);
    drop((current_app, core));

    let native = OpenProfile::open(&paths).unwrap();
    assert!(ProfileLock::acquire(&dir.0).is_err());
    let core = HostCore::new(paths.clone());
    assert_eq!(core.timeouts().0, 1);
    add_folder(&core, "Native");
    drop((native, core));

    let current_app = ProfileLock::acquire(&dir.0).unwrap();
    let core = HostCore::new(paths.clone());
    assert_eq!(folder_names(&core), ["Before", "Native"]);
    add_folder(&core, "Back");
    drop((current_app, core));

    let native = OpenProfile::open(&paths).unwrap();
    let core = HostCore::new(paths.clone());
    assert_eq!(folder_names(&core), ["Back", "Before", "Native"]);
    drop((native, core));

    let copies: Vec<_> = std::fs::read_dir(dir.0.join("backups"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.to_string_lossy().contains("before-switch"))
        .collect();
    assert_eq!(copies.len(), 2);
    let oldest = copies
        .iter()
        .find(|path| std::fs::read(path).unwrap() == before)
        .unwrap();
    std::fs::copy(oldest, paths.vault_path()).unwrap();
    assert_eq!(folder_names(&HostCore::new(paths)), ["Before"]);
}
