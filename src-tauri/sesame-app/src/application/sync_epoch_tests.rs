    struct AfterRemoval {
        devices: TwoDevices,
        removed: DeviceIdentity,
        old_key: [u8; 32],
        new_key: [u8; 32],
        removal_index: u64,
    }

    impl AfterRemoval {
        fn client(&self, on_laptop: bool) -> SyncClient {
            let token = if on_laptop {
                ACTING_TOKEN
            } else {
                RECIPIENT_TOKEN
            };
            SyncClient::for_tests(&self.devices.server.base(), token, &self.devices.instance)
        }

        fn world(&self) -> std::sync::MutexGuard<'_, FakeSyncWorld> {
            self.devices.world.lock().expect("world")
        }

        fn survivor_state(&self) -> SyncState {
            self.devices
                .desktop_store
                .load_state()
                .expect("state")
                .expect("saved state")
        }

        fn requests_to(&self, method: &str, path: &str) -> usize {
            self.devices
                .server
                .requests()
                .iter()
                .filter(|request| request.method == method && request.path == path)
                .count()
        }

        fn take_key_on_survivor(&self) -> Result<(), String> {
            let generation = self.take_key_leaving_the_kit_on_screen()?;
            self.devices.desktop.state.confirm_new_kit(generation);
            Ok(())
        }

        fn take_key_leaving_the_kit_on_screen(&self) -> Result<u64, String> {
            block_on(take_new_key_in_state(
                &self.devices.desktop.state,
                &self.devices.desktop_store,
                &FakeEffects::new(PathBuf::new()),
                &self.client(false),
                PASSWORD.into(),
            ))
            .map(|taken| taken.kit_generation)
        }

        fn forge_header_from_the_removed_device(&self, name: &str) -> Header {
            self.forge_header_from(&self.removed, self.removal_index, name)
        }

        fn hold_back_as_the_next_winner(&self, upload: impl FnOnce()) -> Header {
            let (snapshot, revision, served) = {
                let world = self.world();
                (world.snapshot.clone(), world.revision, world.headers.len())
            };
            upload();
            let mut world = self.world();
            assert_eq!(world.headers.len(), served + 1);
            let landed = world.snapshot.clone().expect("the winner's snapshot");
            world.headers.pop();
            world.snapshot = snapshot;
            world.revision = revision;
            let winner: Header = serde_json::from_value(landed.0.clone()).expect("winner");
            world.winner_next_upload = Some(landed);
            winner
        }

        fn forge_header_from(&self, signer: &DeviceIdentity, before_index: u64, name: &str) -> Header {
            let payload = {
                let session = self.devices.desktop.state.session.lock().expect("session");
                let mut payload = session
                    .as_ref()
                    .expect("unlocked")
                    .open_payload()
                    .expect("payload")
                    .clone();
                payload.vault_name = name.to_string();
                payload
            };
            let mut world = self.world();
            let before_removal: Vec<DeviceListEntry> = world
                .entries
                .iter()
                .filter(|entry| entry.index < before_index)
                .cloned()
                .collect();
            let list = DeviceList::verify(&before_removal).expect("list before the removal");
            let previous: Header = serde_json::from_value(
                world.headers.last().expect("an earlier header").clone(),
            )
            .expect("previous header");
            let plan = plan_header(&signer.device_id, &list, Some(&previous))
                .expect("plan at an index before the removal");
            let padded = crate::vault::crypto::serialize_payload(&payload).expect("padded");
            let blob = crate::vault::crypto::encrypt_bytes(&self.old_key, &padded, &plan.aad())
                .expect("sealed under the old key");
            let nonce = URL_SAFE_NO_PAD.decode(&blob.nonce).expect("nonce");
            let ciphertext = URL_SAFE_NO_PAD
                .decode(&blob.ciphertext)
                .expect("ciphertext");
            let header = build_header(signer, &plan, &nonce, &ciphertext);
            let (document, _) = served_header(&header, &world.instance);
            world.revision = header.revision;
            world.headers.push(document.clone());
            world.snapshot = Some((document, URL_SAFE_NO_PAD.encode(&ciphertext)));
            header
        }
    }

    fn remove_with_the_laptop(
        devices: &TwoDevices,
        subject: &str,
        new_key: [u8; 32],
    ) -> Result<(), String> {
        remove_with(devices, true, subject, new_key)
    }

    fn remove_with(
        devices: &TwoDevices,
        on_laptop: bool,
        subject: &str,
        new_key: [u8; 32],
    ) -> Result<(), String> {
        let (vault, store, token) = if on_laptop {
            (&devices.laptop, &devices.laptop_store, ACTING_TOKEN)
        } else {
            (&devices.desktop, &devices.desktop_store, RECIPIENT_TOKEN)
        };
        let prepared = crate::sync::key_change::PreparedKeyChange::default();
        let (_, recovery) = prepare_recovery(&new_key).expect("prepared");
        prepared.stage(&new_key, recovery, std::time::Instant::now());
        let client = SyncClient::for_tests(&devices.server.base(), token, &devices.instance);
        block_on(crate::application::sync_transfer::rekey_without_in_state(
            &vault.state,
            store,
            &FakeEffects::new(PathBuf::new()),
            &client,
            crate::application::sync_transfer::RekeyRequest {
                prepared: &prepared,
                subject: Some(subject),
                master_password: PASSWORD,
                adopt_locally: true,
                shown_kit: None,
            },
        ))
    }

    fn after_removal_with(before: impl FnOnce(&TwoDevices)) -> AfterRemoval {
        after_removal_among(&[], before)
    }

    fn after_removal_among(
        members: &[&DeviceIdentity],
        before: impl FnOnce(&TwoDevices),
    ) -> AfterRemoval {
        let removed = DeviceIdentity::generate().expect("removed identity");
        let mut others = vec![&removed];
        others.extend_from_slice(members);
        let devices = synced_devices_with(&others);
        before(&devices);
        let old_key = vault_key(&devices.laptop);
        let new_key = [6u8; 32];
        let removal_index = {
            let mut world = devices.world.lock().expect("world");
            world.fail_next_upload = true;
            world.entries.len() as u64 + 1
        };
        remove_with_the_laptop(&devices, &removed.device_id, new_key)
            .expect("the laptop removes the third device");
        assert_eq!(vault_key(&devices.laptop), new_key);
        assert_eq!(devices.world.lock().expect("world").epoch, 2);
        AfterRemoval {
            devices,
            removed,
            old_key,
            new_key,
            removal_index,
        }
    }

    fn after_removal() -> AfterRemoval {
        after_removal_with(|_| {})
    }

    fn needs_new_key(failure: &crate::sync::failure::SyncFailure) -> bool {
        failure.outcome()
            == crate::sync::coordinator::Outcome::Halt(crate::sync::coordinator::Halt::NeedsNewKey)
    }

    fn lie_that_the_survivor_took_the_key(fixture: &AfterRemoval) {
        let mut world = fixture.world();
        world.reported_activated = Some(2);
    }

    #[test]
    fn a_survivor_on_the_old_key_uploads_nothing_when_the_server_says_it_took_the_new_key() {
        let fixture = after_removal();
        lie_that_the_survivor_took_the_key(&fixture);
        fixture.devices.desktop.seed(|payload| {
            payload.vault_name = "Fictional edit after the removal".into();
        });
        let before = fixture.survivor_state();
        let uploads = fixture.devices.uploads();

        let failure = fixture.devices.run(false).expect_err("the stale survivor is stopped");

        assert!(needs_new_key(&failure), "{failure:?}");
        assert_eq!(fixture.devices.uploads(), uploads);
        assert_eq!(fixture.survivor_state(), before);
        let direct = block_on(upload_vault_in_state(
            &fixture.devices.desktop.state,
            &fixture.devices.desktop_store,
            &fixture.client(false),
        ))
        .expect_err("a manual upload is stopped too");
        assert!(needs_new_key(&direct), "{direct:?}");
        assert_eq!(fixture.devices.uploads(), uploads);
    }

    #[test]
    fn a_false_vault_epoch_does_not_let_a_stale_survivor_upload() {
        let fixture = after_removal();
        {
            let mut world = fixture.world();
            world.reported_activated = Some(1);
            world.reported_epoch = Some(1);
        }
        fixture.devices.desktop.seed(|payload| {
            payload.vault_name = "Fictional edit after the removal".into();
        });
        let uploads = fixture.devices.uploads();

        let failure = fixture.devices.run(false).expect_err("the stale survivor is stopped");

        assert!(needs_new_key(&failure), "{failure:?}");
        assert_eq!(fixture.devices.uploads(), uploads);
    }

    #[test]
    fn a_survivor_on_the_old_key_applies_nothing_the_removed_device_signed() {
        let fixture = after_removal();
        lie_that_the_survivor_took_the_key(&fixture);
        fixture.forge_header_from_the_removed_device("Fictional vault the removed device wrote");
        let bytes = std::fs::read(fixture.devices.desktop.path()).expect("vault bytes");
        let before = fixture.survivor_state();
        let checkpoints = posted_checkpoints(&fixture.devices).len();

        let failure = fixture.devices.run(false).expect_err("nothing is applied");
        assert!(needs_new_key(&failure), "{failure:?}");
        let manual = block_on(download_vault_in_state(
            &fixture.devices.desktop.state,
            &fixture.devices.desktop_store,
            &fixture.client(false),
            &FakeEffects::new(PathBuf::new()),
        ))
        .expect_err("a manual download is stopped too");
        assert!(needs_new_key(&manual), "{manual:?}");
        for keep in ["this", "other"] {
            let resolved = block_on(resolve_conflict_in_state(
                &fixture.devices.desktop.state,
                &crate::test_support::granted_presence(&fixture.devices.desktop),
                &fixture.devices.desktop_store,
                &FakeEffects::new(PathBuf::new()),
                &fixture.client(false),
                keep.into(),
            ));
            assert!(resolved.is_err(), "{keep}");
        }
        let details = block_on(
            crate::application::sync_transfer::sync_conflict_details_in_state(
                &fixture.devices.desktop.state,
                &fixture.devices.desktop_store,
                &fixture.client(false),
            ),
        );
        assert!(details.is_err());

        assert_ne!(
            vault_name_of(&fixture.devices.desktop),
            "Fictional vault the removed device wrote"
        );
        assert_eq!(
            std::fs::read(fixture.devices.desktop.path()).expect("vault bytes"),
            bytes
        );
        assert_eq!(fixture.survivor_state(), before);
        assert_eq!(posted_checkpoints(&fixture.devices).len(), checkpoints);
    }

    #[test]
    fn a_survivor_on_the_old_key_signs_no_checkpoint_when_the_server_says_it_took_the_new_key() {
        let fixture = after_removal();
        lie_that_the_survivor_took_the_key(&fixture);
        let checkpoints = posted_checkpoints(&fixture.devices).len();

        let failure = fixture.devices.run(false).expect_err("the idle run says to take the key");

        assert!(needs_new_key(&failure), "{failure:?}");
        assert_eq!(posted_checkpoints(&fixture.devices).len(), checkpoints);
    }

    #[test]
    fn a_survivor_on_the_old_key_leaves_no_evidence_checkpoint_when_the_server_says_it_took_the_new_key(
    ) {
        let fixture = after_removal();
        lie_that_the_survivor_took_the_key(&fixture);
        {
            let mut world = fixture.world();
            world.revision = 0;
            world.headers.clear();
        }
        let checkpoints = posted_checkpoints(&fixture.devices).len();

        let failure = fixture.devices.run(false).expect_err("a rollback is still a fork");

        assert!(
            matches!(failure, crate::sync::failure::SyncFailure::Fork(_)),
            "{failure:?}"
        );
        assert_eq!(posted_checkpoints(&fixture.devices).len(), checkpoints);
    }

    #[test]
    fn a_survivor_on_the_old_key_seals_no_new_key_when_the_server_says_it_took_the_new_key() {
        let fixture = after_removal();
        lie_that_the_survivor_took_the_key(&fixture);
        let identity = fixture
            .devices
            .desktop_store
            .this_identity(&fixture.devices.desktop.state)
            .expect("identity");

        let left = block_on(leave_vault_in_state(
            &fixture.devices.desktop.state,
            &fixture.devices.desktop_store,
            &FakeEffects::new(PathBuf::new()),
            &fixture.client(false),
            &identity.device_id,
            PASSWORD,
        ));

        assert_eq!(
            left.err().as_deref(),
            Some(crate::sync::failure::NOT_ACTIVATED)
        );
        assert_eq!(fixture.requests_to("POST", "/v1/sync/devices/remove"), 1);
        let upgraded = block_on(crate::application::sync::upgrade_device_key_in_state(
            &fixture.devices.desktop.state,
            &fixture.devices.desktop_store,
            &fixture.client(false),
        ));
        assert_eq!(
            upgraded.err().as_deref(),
            Some(crate::sync::failure::NOT_ACTIVATED)
        );
        let laptop_id = fixture
            .devices
            .laptop_store
            .this_identity(&fixture.devices.laptop.state)
            .expect("laptop identity")
            .device_id;
        for subject in [Some(laptop_id.as_str()), None] {
            let prepared = crate::sync::key_change::PreparedKeyChange::default();
            let (_, recovery) = prepare_recovery(&[9u8; 32]).expect("prepared");
            prepared.stage(&[9u8; 32], recovery, std::time::Instant::now());
            let rekeyed = block_on(crate::application::sync_transfer::rekey_without_in_state(
                &fixture.devices.desktop.state,
                &fixture.devices.desktop_store,
                &FakeEffects::new(PathBuf::new()),
                &fixture.client(false),
                crate::application::sync_transfer::RekeyRequest {
                    prepared: &prepared,
                    subject,
                    master_password: PASSWORD,
                    adopt_locally: true,
                    shown_kit: None,
                },
            ));
            assert_eq!(
                rekeyed.err().as_deref(),
                Some(crate::sync::failure::NOT_ACTIVATED),
                "{subject:?}"
            );
        }
        assert_eq!(fixture.requests_to("POST", "/v1/sync/devices/remove"), 1);
        assert_eq!(fixture.requests_to("POST", "/v1/sync/devices/rotate"), 0);
        assert!(!fixture.devices.desktop_store.pending_key_change());
    }

    #[test]
    fn the_status_of_a_survivor_on_the_old_key_says_to_take_the_new_key_whatever_the_server_says() {
        let fixture = after_removal();
        lie_that_the_survivor_took_the_key(&fixture);
        let local = fixture.devices.desktop_store.load_join_state().expect("state");

        let view = block_on(crate::application::sync::sync_status_in_state(
            &fixture.devices.desktop.state,
            &fixture.devices.desktop_store,
            local,
            true,
            &fixture.client(false),
        ))
        .expect("status");

        assert!(view.needs_new_key);
    }

    #[test]
    fn a_survivor_takes_the_new_key_when_the_server_already_says_it_did() {
        let fixture = after_removal();
        lie_that_the_survivor_took_the_key(&fixture);

        fixture
            .take_key_on_survivor()
            .expect("the survivor decides from its own epoch");

        assert_eq!(vault_key(&fixture.devices.desktop), fixture.new_key);
        assert_eq!(fixture.survivor_state().activated_epoch, 2);
    }

    #[test]
    fn a_survivor_that_holds_the_current_key_is_not_told_to_take_it_by_the_server() {
        let fixture = after_removal();
        fixture
            .take_key_on_survivor()
            .expect("the survivor takes the key");
        fixture.world().reported_activated = Some(0);
        let local = fixture.devices.desktop_store.load_join_state().expect("state");

        let view = block_on(crate::application::sync::sync_status_in_state(
            &fixture.devices.desktop.state,
            &fixture.devices.desktop_store,
            local,
            true,
            &fixture.client(false),
        ))
        .expect("status");
        let again = fixture.take_key_on_survivor();
        fixture.devices.desktop.seed(|payload| {
            payload.vault_name = "Fictional edit on the new key".into();
        });
        let uploads = fixture.devices.uploads();
        let run = fixture.devices.run(false);

        assert!(!view.needs_new_key);
        assert_eq!(
            again.err().as_deref(),
            Some("This device already has the current vault key.")
        );
        assert_eq!(
            run,
            Ok(crate::sync::coordinator::Outcome::Uploaded { revision: 2 })
        );
        assert_eq!(fixture.devices.uploads(), uploads + 1);
    }

    #[test]
    fn a_survivor_cut_after_its_vault_took_the_key_and_before_the_state_did_finishes_on_retry() {
        for answer_lost in [false, true] {
            let fixture = after_removal();
            {
                let mut world = fixture.world();
                world.refuse_activation = !answer_lost;
                world.drop_activation_answer = answer_lost;
            }
            fixture
                .take_key_on_survivor()
                .expect_err("the activation does not come back");
            assert_eq!(vault_key(&fixture.devices.desktop), fixture.new_key);
            assert_eq!(fixture.survivor_state().activated_epoch, 1, "{answer_lost}");
            lie_that_the_survivor_took_the_key(&fixture);
            fixture.devices.desktop.seed(|payload| {
                payload.vault_name = "Fictional edit after the cut".into();
            });
            let uploads = fixture.devices.uploads();

            let stopped = fixture.devices.run(false);
            {
                let mut world = fixture.world();
                world.refuse_activation = false;
                world.drop_activation_answer = false;
            }
            let packages = fixture.requests_to("GET", "/v1/sync/key-package");
            fixture
                .take_key_on_survivor()
                .expect("the retry finishes from the journal");

            assert!(stopped.is_err(), "{answer_lost}");
            assert_eq!(fixture.devices.uploads(), uploads, "{answer_lost}");
            assert_eq!(fixture.requests_to("GET", "/v1/sync/key-package"), packages);
            assert_eq!(fixture.survivor_state().activated_epoch, 2, "{answer_lost}");
            assert_eq!(vault_key(&fixture.devices.desktop), fixture.new_key);
        }
    }

    #[test]
    fn a_device_that_rotated_the_key_uploads_even_when_the_server_says_it_did_not_activate() {
        let devices = two_synced_devices();
        let new_key = [8u8; 32];
        let prepared = crate::sync::key_change::PreparedKeyChange::default();
        let (_, recovery) = prepare_recovery(&new_key).expect("prepared");
        prepared.stage(&new_key, recovery, std::time::Instant::now());
        devices.world.lock().expect("world").fail_next_upload = true;
        block_on(crate::application::sync_transfer::rekey_without_in_state(
            &devices.laptop.state,
            &devices.laptop_store,
            &FakeEffects::new(PathBuf::new()),
            &SyncClient::for_tests(&devices.server.base(), ACTING_TOKEN, &devices.instance),
            crate::application::sync_transfer::RekeyRequest {
                prepared: &prepared,
                subject: None,
                master_password: PASSWORD,
                adopt_locally: true,
                shown_kit: None,
            },
        ))
        .expect("the laptop rotates the vault key");
        let saved = devices
            .laptop_store
            .load_state()
            .expect("state")
            .expect("saved state");
        devices.world.lock().expect("world").reported_activated = Some(0);
        let uploads = devices.uploads();

        let run = devices.run(true);

        assert_eq!(vault_key(&devices.laptop), new_key);
        assert_eq!(saved.activated_epoch, 2);
        assert_eq!(
            run,
            Ok(crate::sync::coordinator::Outcome::Uploaded { revision: 2 })
        );
        assert_eq!(devices.uploads(), uploads + 1);
    }

    #[test]
    fn a_remover_cut_before_it_took_its_own_key_uploads_nothing_and_finishes_from_the_journal() {
        let removed = DeviceIdentity::generate().expect("removed identity");
        let devices = synced_devices_with(&[&removed]);
        let old_key = vault_key(&devices.laptop);
        let new_key = [6u8; 32];
        let blocked = devices
            .laptop_store
            .backup_dir()
            .parent()
            .expect("data folder")
            .join("blocked");
        std::fs::write(&blocked, b"not a directory").expect("blocking file");
        let original = {
            let mut session = devices.laptop.state.session.lock().expect("session lock");
            let unlocked = session.as_mut().expect("unlocked");
            std::mem::replace(&mut unlocked.path, blocked.join("vault.sesame"))
        };
        remove_with_the_laptop(&devices, &removed.device_id, new_key)
            .expect_err("the local adoption cannot write the vault");
        {
            let mut session = devices.laptop.state.session.lock().expect("session lock");
            session.as_mut().expect("unlocked").path = original;
        }
        assert_eq!(devices.world.lock().expect("world").epoch, 2);
        assert_eq!(vault_key(&devices.laptop), old_key);
        let saved = devices
            .laptop_store
            .load_state()
            .expect("state")
            .expect("saved state");
        assert_eq!(saved.activated_epoch, 1);
        devices.laptop.seed(|payload| {
            payload.vault_name = "Fictional edit on the remover".into();
        });
        let uploads = devices.uploads();

        let stopped = devices.run(true);
        let view = block_on(crate::application::sync::sync_status_in_state(
            &devices.laptop.state,
            &devices.laptop_store,
            devices.laptop_store.load_join_state().expect("state"),
            true,
            &SyncClient::for_tests(&devices.server.base(), ACTING_TOKEN, &devices.instance),
        ))
        .expect("status");
        let taken = block_on(take_new_key_in_state(
            &devices.laptop.state,
            &devices.laptop_store,
            &FakeEffects::new(PathBuf::new()),
            &SyncClient::for_tests(&devices.server.base(), ACTING_TOKEN, &devices.instance),
            PASSWORD.into(),
        ));

        assert!(stopped.is_err());
        assert_eq!(devices.uploads(), uploads);
        assert!(view.needs_new_key);
        taken.expect("the remover takes the key its journal holds");
        assert_eq!(vault_key(&devices.laptop), new_key);
        let saved = devices
            .laptop_store
            .load_state()
            .expect("state")
            .expect("saved state");
        assert_eq!(saved.activated_epoch, 2);
    }

    fn waits_for_the_new_key(failure: &crate::sync::failure::SyncFailure) -> bool {
        failure.outcome()
            == crate::sync::coordinator::Outcome::Halt(
                crate::sync::coordinator::Halt::WaitingForNewKey,
            )
    }

    #[test]
    fn a_survivor_on_the_new_key_publishes_over_a_version_the_removed_device_signed_without_opening_it(
    ) {
        use crate::sync::coordinator::Outcome;

        let fixture = after_removal();
        fixture
            .take_key_on_survivor()
            .expect("the survivor takes the key");
        let survivor_name = vault_name_of(&fixture.devices.desktop);
        let forged =
            fixture.forge_header_from_the_removed_device("Fictional vault the removed device wrote");
        let bytes = std::fs::read(fixture.devices.desktop.path()).expect("vault bytes");
        let view = block_on(crate::application::sync::sync_status_in_state(
            &fixture.devices.desktop.state,
            &fixture.devices.desktop_store,
            fixture.devices.desktop_store.load_join_state().expect("state"),
            true,
            &fixture.client(false),
        ))
        .expect("status");

        let published = fixture.devices.run(false);
        let downloaded = fixture.devices.run(true);

        assert_eq!(view.alarm, None);
        assert_eq!(
            view.refresh_error.as_deref(),
            Some(crate::application::sync::OLDER_KEY_HEAD)
        );
        assert_eq!(
            published,
            Ok(Outcome::Uploaded {
                revision: i64::try_from(forged.revision + 1).expect("revision")
            })
        );
        assert_eq!(
            std::fs::read(fixture.devices.desktop.path()).expect("vault bytes"),
            bytes
        );
        let head = fixture.survivor_state().head.expect("published head");
        assert_eq!(head.previous_digest, forged.digest());
        assert_eq!(head.vault_epoch, 2);
        assert_eq!(head.device_id, fixture.survivor_state().device_id);
        assert_eq!(
            downloaded,
            Ok(Outcome::Downloaded {
                revision: i64::try_from(forged.revision + 1).expect("revision")
            })
        );
        assert_eq!(vault_name_of(&fixture.devices.laptop), survivor_name);
        assert_ne!(survivor_name, "Fictional vault the removed device wrote");
    }

    #[test]
    fn a_publish_over_a_version_from_a_removed_device_that_failed_is_sent_again_on_the_next_run() {
        use crate::sync::coordinator::Outcome;

        let fixture = after_removal();
        fixture
            .take_key_on_survivor()
            .expect("the survivor takes the key");
        let forged =
            fixture.forge_header_from_the_removed_device("Fictional vault the removed device wrote");
        fixture.world().fail_next_upload = true;

        let failed = fixture.devices.run(false);
        let staged = fixture.survivor_state().pending_upload.is_some();
        let retried = fixture.devices.run(false);

        assert!(failed.is_err(), "{failed:?}");
        assert!(staged);
        assert_eq!(
            retried,
            Ok(Outcome::Uploaded {
                revision: i64::try_from(forged.revision + 1).expect("revision")
            })
        );
        assert_eq!(fixture.survivor_state().pending_upload, None);
    }

    #[test]
    fn a_version_a_member_wrote_before_the_removal_is_never_written_over_and_reaches_the_survivor() {
        use crate::sync::coordinator::Outcome;

        let fixture = after_removal_with(|devices| {
            devices.laptop.seed(|payload| {
                payload.vault_name = "Fictional edit before the removal".into();
            });
            assert_eq!(devices.run(true), Ok(Outcome::Uploaded { revision: 2 }));
        });
        fixture
            .take_key_on_survivor()
            .expect("the survivor takes the key");
        let forged =
            fixture.forge_header_from_the_removed_device("Fictional vault the removed device wrote");

        let waiting = fixture.devices.run(false).expect_err("a member's version sits between");
        let published = fixture.devices.run(true);
        let downloaded = fixture.devices.run(false);

        assert!(waits_for_the_new_key(&waiting), "{waiting:?}");
        assert_eq!(
            published,
            Ok(Outcome::Uploaded {
                revision: i64::try_from(forged.revision + 1).expect("revision")
            })
        );
        assert_eq!(
            downloaded,
            Ok(Outcome::Downloaded {
                revision: i64::try_from(forged.revision + 1).expect("revision")
            })
        );
        assert_eq!(
            vault_name_of(&fixture.devices.desktop),
            "Fictional edit before the removal"
        );
    }

    #[test]
    fn a_survivor_that_loses_the_race_to_publish_over_is_not_shown_a_conflict() {
        let fixture = after_removal();
        fixture
            .take_key_on_survivor()
            .expect("the survivor takes the key");
        fixture.forge_header_from_the_removed_device("Fictional vault the removed device wrote");
        fixture.world().conflict_next_upload = true;

        let lost = fixture.devices.run(false).expect_err("another device published first");

        assert!(
            !matches!(
                lost.outcome(),
                crate::sync::coordinator::Outcome::Halt(
                    crate::sync::coordinator::Halt::Conflict { .. }
                )
            ),
            "{lost:?}"
        );
        assert!(waits_for_the_new_key(&lost), "{lost:?}");
    }

    #[test]
    fn a_survivor_that_never_synced_a_version_waits_instead_of_publishing_over_one() {
        let fixture = after_removal();
        fixture
            .take_key_on_survivor()
            .expect("the survivor takes the key");
        fixture.forge_header_from_the_removed_device("Fictional vault the removed device wrote");
        let mut state = fixture.survivor_state();
        state.head = None;
        state.receipt = None;
        fixture
            .devices
            .desktop_store
            .save_state(&state)
            .expect("saved");
        let uploads = fixture.devices.uploads();

        let failure = block_on(upload_vault_in_state(
            &fixture.devices.desktop.state,
            &fixture.devices.desktop_store,
            &fixture.client(false),
        ))
        .expect_err("nothing to build on");

        assert!(waits_for_the_new_key(&failure), "{failure:?}");
        assert_eq!(fixture.devices.uploads(), uploads);
    }

    #[test]
    fn a_version_written_just_before_a_removal_waits_and_the_next_one_under_the_new_key_downloads() {
        use crate::sync::coordinator::Outcome;

        let fixture = after_removal_with(|devices| {
            devices.laptop.seed(|payload| {
                payload.vault_name = "Fictional edit before the removal".into();
            });
            assert_eq!(devices.run(true), Ok(Outcome::Uploaded { revision: 2 }));
        });
        fixture
            .take_key_on_survivor()
            .expect("the survivor takes the key");

        let waiting = fixture.devices.run(false).expect_err("the newest is under the old key");
        let published = fixture.devices.run(true);
        let downloaded = fixture.devices.run(false);

        assert!(waits_for_the_new_key(&waiting), "{waiting:?}");
        assert_eq!(published, Ok(Outcome::Uploaded { revision: 3 }));
        assert_eq!(downloaded, Ok(Outcome::Downloaded { revision: 3 }));
        assert_eq!(
            vault_name_of(&fixture.devices.desktop),
            "Fictional edit before the removal"
        );
    }

    #[test]
    fn an_upload_built_on_a_state_with_the_old_key_is_refused_before_it_is_sealed() {
        let fixture = after_removal();
        lie_that_the_survivor_took_the_key(&fixture);
        fixture.devices.desktop.seed(|payload| {
            payload.vault_name = "Fictional edit on the old key".into();
        });
        let stale = fixture.survivor_state();
        let client = fixture.client(false);
        let refreshed =
            block_on(crate::application::sync::refresh(&client, &stale)).expect("refreshed");
        let uploads = fixture.devices.uploads();

        let failure = block_on(crate::application::sync_transfer::upload_on_in_state(
            &fixture.devices.desktop.state,
            &fixture.devices.desktop_store,
            stale.head.clone(),
            &stale,
            &client,
            refreshed,
        ))
        .expect_err("the old key seals nothing");

        assert!(needs_new_key(&failure), "{failure:?}");
        assert_eq!(fixture.devices.uploads(), uploads);
    }

    #[test]
    fn a_checkpoint_is_signed_only_once_this_device_holds_the_verified_epoch() {
        let fixture = after_removal();
        lie_that_the_survivor_took_the_key(&fixture);
        let client = fixture.client(false);
        let stale = fixture.survivor_state();
        let refreshed =
            block_on(crate::application::sync::refresh(&client, &stale)).expect("refreshed");
        let checkpoints = posted_checkpoints(&fixture.devices).len();

        block_on(
            crate::application::sync_transfer::record_checkpoint_if_due_in_state(
                &fixture.devices.desktop.state,
                &fixture.devices.desktop_store,
                &client,
                &stale,
                &refreshed,
            ),
        );
        let after_stale = posted_checkpoints(&fixture.devices).len();
        fixture
            .take_key_on_survivor()
            .expect("the survivor takes the key");
        let current = fixture.survivor_state();
        let refreshed =
            block_on(crate::application::sync::refresh(&client, &current)).expect("refreshed");
        block_on(
            crate::application::sync_transfer::record_checkpoint_if_due_in_state(
                &fixture.devices.desktop.state,
                &fixture.devices.desktop_store,
                &client,
                &current,
                &refreshed,
            ),
        );

        assert_eq!(after_stale, checkpoints);
        assert_eq!(posted_checkpoints(&fixture.devices).len(), checkpoints + 1);
    }

    #[test]
    fn a_copy_of_the_sync_state_read_before_a_newer_save_is_never_written_over_it() {
        let fixture = after_removal();
        let stale = fixture.survivor_state();
        fixture
            .take_key_on_survivor()
            .expect("the survivor takes the key");
        let mut older = stale.clone();
        older.entries.truncate(1);
        fixture
            .devices
            .desktop_store
            .save_state_over(&stale, &older)
            .expect("saved");
        assert_eq!(fixture.survivor_state().activated_epoch, 2);

        let read = fixture.survivor_state();
        let mut newer = read.clone();
        newer.payload_digest = "fictional-newer-digest".into();
        fixture
            .devices
            .desktop_store
            .save_state(&newer)
            .expect("saved");
        let client = fixture.client(false);
        let refreshed =
            block_on(crate::application::sync::refresh(&client, &read)).expect("refreshed");
        let checkpoints = posted_checkpoints(&fixture.devices).len();
        block_on(
            crate::application::sync_transfer::record_checkpoint_if_due_in_state(
                &fixture.devices.desktop.state,
                &fixture.devices.desktop_store,
                &client,
                &read,
                &refreshed,
            ),
        );

        assert_eq!(posted_checkpoints(&fixture.devices).len(), checkpoints + 1);
        let saved = fixture.survivor_state();
        assert_eq!(saved.payload_digest, newer.payload_digest);
        assert_eq!(saved.entries, newer.entries);
        assert!(saved.last_checkpoint.is_some());
    }

    #[test]
    fn a_removal_that_never_landed_says_so_whatever_activated_epoch_the_server_reports() {
        let removed = DeviceIdentity::generate().expect("removed identity");
        let devices = synced_devices_with(&[&removed]);
        let old_key = vault_key(&devices.laptop);
        devices.world.lock().expect("world").drop_rekey_unapplied = true;
        remove_with_the_laptop(&devices, &removed.device_id, [6u8; 32])
            .expect_err("the answer never comes back");
        assert!(devices.laptop_store.pending_key_change());
        {
            let mut world = devices.world.lock().expect("world");
            world.drop_rekey_unapplied = false;
            world.reported_activated = Some(0);
        }

        let taken = block_on(take_new_key_in_state(
            &devices.laptop.state,
            &devices.laptop_store,
            &FakeEffects::new(PathBuf::new()),
            &SyncClient::for_tests(&devices.server.base(), ACTING_TOKEN, &devices.instance),
            PASSWORD.into(),
        ));

        assert_eq!(
            taken.err().as_deref(),
            Some(crate::application::sync_transfer::KEY_CHANGE_NOT_DONE)
        );
        assert_eq!(devices.world.lock().expect("world").epoch, 1);
        assert_eq!(vault_key(&devices.laptop), old_key);
    }

    #[test]
    fn a_survivor_waiting_on_a_lost_member_removes_it_and_then_publishes_over_its_version() {
        use crate::sync::coordinator::Outcome;

        let lost = DeviceIdentity::generate().expect("lost identity");
        let fixture = after_removal_among(&[&lost], |_| {});
        fixture
            .take_key_on_survivor()
            .expect("the survivor takes the key");
        let forged = fixture.forge_header_from(&lost, fixture.removal_index, "Fictional vault the lost device wrote");
        let waiting = fixture.devices.run(false).expect_err("a member wrote the newest version");
        let view = block_on(crate::application::sync::sync_status_in_state(
            &fixture.devices.desktop.state,
            &fixture.devices.desktop_store,
            fixture.devices.desktop_store.load_join_state().expect("state"),
            true,
            &fixture.client(false),
        ))
        .expect("status while waiting");
        let survivor_name = vault_name_of(&fixture.devices.desktop);

        let uploads = fixture.devices.uploads();
        let removed = remove_with(&fixture.devices, false, &lost.device_id, [8u8; 32]);
        let uploads_after_removal = fixture.devices.uploads();
        let published = fixture.devices.run(false);

        assert!(waits_for_the_new_key(&waiting), "{waiting:?}");
        assert_eq!(view.alarm, None);
        assert_eq!(
            view.refresh_error.as_deref(),
            Some(crate::application::sync::OLDER_KEY_HEAD)
        );
        assert_eq!(removed, Ok(()));
        assert_eq!(uploads_after_removal, uploads, "the removal built a version on its stale head");
        assert_eq!(fixture.survivor_state().activated_epoch, 3);
        assert!(matches!(published, Ok(Outcome::Uploaded { .. })), "{published:?}");
        let head = fixture.survivor_state().head.expect("published head");
        assert_eq!(head.previous_digest, forged.digest());
        assert_eq!(head.vault_epoch, 3);
        assert_eq!(vault_name_of(&fixture.devices.desktop), survivor_name);
        assert_ne!(survivor_name, "Fictional vault the lost device wrote");
    }

    #[test]
    fn a_survivor_waiting_on_a_member_takes_a_later_key_and_then_publishes_over_its_version() {
        use crate::sync::coordinator::Outcome;

        let lost = DeviceIdentity::generate().expect("lost identity");
        let fixture = after_removal_among(&[&lost], |_| {});
        fixture
            .take_key_on_survivor()
            .expect("the survivor takes the key");
        let forged = fixture.forge_header_from(&lost, fixture.removal_index, "Fictional vault the lost device wrote");
        let waiting = fixture.devices.run(false).expect_err("a member wrote the newest version");
        remove_with_the_laptop(&fixture.devices, &lost.device_id, [8u8; 32])
            .expect("the laptop removes the lost device");
        let view = block_on(crate::application::sync::sync_status_in_state(
            &fixture.devices.desktop.state,
            &fixture.devices.desktop_store,
            fixture.devices.desktop_store.load_join_state().expect("state"),
            true,
            &fixture.client(false),
        ))
        .expect("status while waiting");

        let taken = fixture.take_key_on_survivor();
        let published = fixture.devices.run(false);

        assert!(waits_for_the_new_key(&waiting), "{waiting:?}");
        assert!(view.needs_new_key);
        assert_eq!(view.vault_epoch, 3);
        assert_eq!(taken, Ok(()));
        assert_eq!(fixture.survivor_state().activated_epoch, 3);
        assert!(matches!(published, Ok(Outcome::Uploaded { .. })), "{published:?}");
        let head = fixture.survivor_state().head.expect("published head");
        assert_eq!(head.previous_digest, forged.digest());
        assert_eq!(head.vault_epoch, 3);
    }

    #[test]
    fn a_survivor_whose_head_is_under_the_old_key_publishes_again_when_the_server_reports_the_old_epoch(
    ) {
        use crate::sync::coordinator::Outcome;

        let fixture = after_removal();
        fixture
            .take_key_on_survivor()
            .expect("the survivor takes the key");
        let before = fixture.survivor_state().head.expect("a head");
        fixture.world().reported_epoch = Some(before.vault_epoch);

        let published = fixture.devices.run(false);

        assert_eq!(before.vault_epoch, 1);
        assert_eq!(
            published,
            Ok(Outcome::Uploaded {
                revision: i64::try_from(before.revision + 1).expect("revision")
            })
        );
        let head = fixture.survivor_state().head.expect("published head");
        assert_eq!(head.vault_epoch, 2);
        assert_eq!(head.previous_digest, before.digest());
    }

    #[test]
    fn a_survivor_uploads_nothing_under_the_new_key_until_the_new_kit_is_written_down() {
        use crate::sync::coordinator::Outcome;

        let fixture = after_removal();
        let generation = fixture
            .take_key_leaving_the_kit_on_screen()
            .expect("the survivor takes the key");
        let uploads = fixture.devices.uploads();

        let run = fixture.devices.run(false);
        let manual = block_on(upload_vault_in_state(
            &fixture.devices.desktop.state,
            &fixture.devices.desktop_store,
            &fixture.client(false),
        ));
        let uploads_while_shown = fixture.devices.uploads();
        fixture.devices.desktop.state.confirm_new_kit(generation);
        let published = fixture.devices.run(false);

        assert_eq!(run, Ok(Outcome::AlreadyCurrent));
        assert_eq!(
            String::from(manual.expect_err("the kit is still on screen")),
            crate::application::sync_transfer::NEW_KIT_ON_SCREEN
        );
        assert_eq!(uploads_while_shown, uploads);
        assert!(matches!(published, Ok(Outcome::Uploaded { .. })), "{published:?}");
        assert_eq!(fixture.survivor_state().head.expect("head").vault_epoch, 2);
    }

    #[test]
    fn a_survivor_that_loses_the_race_to_publish_again_downloads_the_winner() {
        use crate::sync::coordinator::Outcome;

        let fixture = after_removal();
        let winner = fixture.hold_back_as_the_next_winner(|| {
            assert!(matches!(fixture.devices.run(true), Ok(Outcome::Uploaded { .. })));
        });
        fixture
            .take_key_on_survivor()
            .expect("the survivor takes the key");

        let lost = fixture.devices.run(false);

        assert_eq!(
            lost,
            Ok(Outcome::Downloaded {
                revision: i64::try_from(winner.revision).expect("revision")
            })
        );
        assert_eq!(
            fixture.survivor_state().head.expect("head").digest(),
            winner.digest()
        );
    }

    #[test]
    fn a_survivor_that_loses_the_race_to_publish_over_downloads_the_winner() {
        use crate::sync::coordinator::Outcome;

        let fixture = after_removal();
        fixture
            .take_key_on_survivor()
            .expect("the survivor takes the key");
        fixture.forge_header_from_the_removed_device("Fictional vault the removed device wrote");
        let winner = fixture.hold_back_as_the_next_winner(|| {
            assert!(matches!(fixture.devices.run(true), Ok(Outcome::Uploaded { .. })));
        });

        let lost = fixture.devices.run(false);

        assert_eq!(
            lost,
            Ok(Outcome::Downloaded {
                revision: i64::try_from(winner.revision).expect("revision")
            })
        );
        assert_eq!(
            fixture.survivor_state().head.expect("head").digest(),
            winner.digest()
        );
    }

    #[test]
    fn a_save_after_sync_was_turned_off_leaves_no_state_behind() {
        let fixture = after_removal();
        let read = fixture.survivor_state();
        let mut next = read.clone();
        next.payload_digest = "fictional-later-digest".into();
        std::fs::remove_file(fixture.devices.desktop_store.state_path()).expect("turned off");

        fixture
            .devices
            .desktop_store
            .save_state_over(&read, &next)
            .expect("nothing to write over");

        assert_eq!(fixture.devices.desktop_store.load_state().expect("state"), None);
    }

    #[test]
    fn an_edit_that_loses_a_race_is_still_shown_as_a_conflict() {
        let fixture = after_removal();
        fixture
            .take_key_on_survivor()
            .expect("the survivor takes the key");
        fixture.devices.desktop.seed(|payload| {
            payload.vault_name = "Fictional edit on the survivor".into();
        });
        fixture.world().conflict_next_upload = true;

        let lost = fixture.devices.run(false).expect_err("another device uploaded first");

        assert!(
            matches!(
                lost.outcome(),
                crate::sync::coordinator::Outcome::Halt(
                    crate::sync::coordinator::Halt::Conflict { .. }
                )
            ),
            "{lost:?}"
        );
        assert_eq!(
            vault_name_of(&fixture.devices.desktop),
            "Fictional edit on the survivor"
        );
    }

    #[test]
    fn a_key_taken_while_an_upload_is_under_way_stops_it_before_the_vault_is_sealed() {
        let fixture = after_removal();
        fixture
            .take_key_on_survivor()
            .expect("the survivor takes the key");
        fixture.devices.desktop.seed(|payload| {
            payload.vault_name = "Fictional edit before the next key".into();
        });
        let uploads = fixture.devices.uploads();
        *fixture.devices.desktop.state.test_pause.lock().expect("pause") =
            Some(std::sync::Arc::new(|state: &crate::vault::VaultState, point: &str| {
                if point == "uploadSealing" {
                    let _ = state.begin_new_kit();
                }
            }));

        let refused = block_on(upload_vault_in_state(
            &fixture.devices.desktop.state,
            &fixture.devices.desktop_store,
            &fixture.client(false),
        ));

        assert_eq!(
            String::from(refused.expect_err("a key change began")),
            crate::application::sync_transfer::NEW_KIT_ON_SCREEN
        );
        assert_eq!(fixture.devices.uploads(), uploads);
    }

    #[test]
    fn a_second_key_take_is_refused_while_one_is_under_way() {
        let fixture = after_removal();
        let under_way = fixture
            .devices
            .desktop
            .state
            .begin_new_kit()
            .expect("first take");
        let activated = fixture.survivor_state().activated_epoch;

        let refused = fixture.take_key_leaving_the_kit_on_screen();

        assert_eq!(
            refused,
            Err(crate::application::sync_transfer::TAKE_UNDER_WAY.to_string())
        );
        assert_eq!(fixture.survivor_state().activated_epoch, activated);
        fixture.devices.desktop.state.withdraw_new_kit(under_way);
        assert!(!fixture.devices.desktop.state.new_kit_on_screen());
    }

    #[test]
    fn each_kit_wait_ends_only_with_its_own_kit() {
        let state = crate::vault::VaultState::default();
        let first = state.begin_new_kit().expect("first take");
        assert_eq!(state.begin_new_kit(), None, "a second take began while one was under way");
        state.withdraw_new_kit(first);
        assert!(!state.new_kit_on_screen());

        let shown = state.begin_new_kit().expect("take");
        state.show_new_kit(shown);
        let next = state.begin_new_kit().expect("a take while a kit is on screen");
        state.confirm_new_kit(shown);
        assert!(state.new_kit_on_screen(), "confirming an older kit ended the wait for a newer one");
        state.show_new_kit(next);
        state.confirm_new_kit(shown);
        assert!(state.new_kit_on_screen());
        state.confirm_new_kit(next);
        assert!(!state.new_kit_on_screen());

        let lost = state.begin_new_kit().expect("take");
        state.withdraw_new_kit(lost);
        assert!(!state.new_kit_on_screen());

        let reloaded = state.begin_new_kit().expect("take");
        state.forget_new_kits();
        state.show_new_kit(reloaded);
        assert!(!state.new_kit_on_screen(), "a kit the reloaded window never got still holds Sync");
        assert!(state.begin_new_kit().is_some());
    }

    #[test]
    fn keeping_this_device_in_a_conflict_waits_until_the_new_kit_is_written_down() {
        let fixture = after_removal();
        fixture
            .take_key_leaving_the_kit_on_screen()
            .expect("the survivor takes the key");
        let uploads = fixture.devices.uploads();

        let resolved = block_on(resolve_conflict_in_state(
            &fixture.devices.desktop.state,
            &crate::test_support::granted_presence(&fixture.devices.desktop),
            &fixture.devices.desktop_store,
            &FakeEffects::new(PathBuf::new()),
            &fixture.client(false),
            "this".into(),
        ));

        assert_eq!(
            resolved.err().as_deref(),
            Some(crate::application::sync_transfer::NEW_KIT_ON_SCREEN)
        );
        assert_eq!(fixture.devices.uploads(), uploads);
    }

    #[test]
    fn the_new_kit_wait_starts_before_the_new_key_is_saved() {
        let fixture = after_removal();
        let seen = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let noted = std::sync::Arc::clone(&seen);
        *fixture.devices.desktop.state.test_pause.lock().expect("pause") =
            Some(std::sync::Arc::new(move |state: &crate::vault::VaultState, point: &str| {
                if point == "adoptionSealed" {
                    noted.store(state.new_kit_on_screen(), std::sync::atomic::Ordering::SeqCst);
                }
            }));

        fixture
            .take_key_leaving_the_kit_on_screen()
            .expect("the survivor takes the key");

        assert!(seen.load(std::sync::atomic::Ordering::SeqCst));
        assert!(fixture.devices.desktop.state.new_kit_on_screen());
    }

    #[test]
    fn a_survivor_waiting_for_a_version_under_the_new_key_keeps_waiting_while_the_kit_is_on_screen() {
        use crate::sync::coordinator::Outcome;

        let fixture = after_removal_with(|devices| {
            devices.laptop.seed(|payload| {
                payload.vault_name = "Fictional edit before the removal".into();
            });
            assert_eq!(devices.run(true), Ok(Outcome::Uploaded { revision: 2 }));
        });
        fixture
            .take_key_leaving_the_kit_on_screen()
            .expect("the survivor takes the key");

        let waiting = fixture.devices.run(false).expect_err("the newest is under the old key");

        assert!(waits_for_the_new_key(&waiting), "{waiting:?}");
    }

    #[test]
    fn a_sync_save_after_the_identity_is_gone_leaves_no_state_behind() {
        let fixture = after_removal();
        let state = fixture.survivor_state();
        std::fs::remove_file(fixture.devices.desktop_store.state_path()).expect("state removed");
        std::fs::remove_file(fixture.devices.desktop_store.identity_path()).expect("turned off");

        let saved = fixture.devices.desktop_store.change_state(|current| {
            current.payload_digest = state.payload_digest.clone();
            Ok(())
        });

        assert!(saved.is_err());
        assert_eq!(fixture.devices.desktop_store.load_state().expect("state"), None);
    }
