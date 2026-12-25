    const DEPARTED_KEY: [u8; 32] = [5u8; 32];

    struct AfterLeaving {
        devices: TwoDevices,
        departed: DeviceIdentity,
        old_key: [u8; 32],
    }

    impl AfterLeaving {
        fn side(&self, on_laptop: bool) -> (&TestVault, &SyncStore, SyncClient) {
            let (vault, store, token) = if on_laptop {
                (&self.devices.laptop, &self.devices.laptop_store, ACTING_TOKEN)
            } else {
                (&self.devices.desktop, &self.devices.desktop_store, RECIPIENT_TOKEN)
            };
            let base = self.devices.server.base();
            let client = SyncClient::for_tests(&base, token, &self.devices.instance);
            (vault, store, client)
        }

        fn take(&self, on_laptop: bool) -> Result<String, String> {
            self.take_result(on_laptop).map(|taken| taken.recovery_kit)
        }

        fn take_result(
            &self,
            on_laptop: bool,
        ) -> Result<crate::application::sync_transfer::SyncTakeKeyResult, String> {
            let (vault, store, client) = self.side(on_laptop);
            let taken = block_on(take_new_key_in_state(
                &vault.state,
                store,
                &FakeEffects::new(PathBuf::new()),
                &client,
                PASSWORD.into(),
            ))?;
            vault.state.confirm_new_kit(taken.kit_generation);
            Ok(taken)
        }

        fn state(&self, on_laptop: bool) -> SyncState {
            let (_, store, _) = self.side(on_laptop);
            store.load_state().expect("state").expect("saved state")
        }

        fn needs_new_key(&self, on_laptop: bool) -> bool {
            let (vault, store, client) = self.side(on_laptop);
            block_on(crate::application::sync::sync_status_in_state(
                &vault.state,
                store,
                store.load_join_state().expect("state"),
                true,
                &client,
            ))
            .expect("status")
            .needs_new_key
        }

        fn world(&self) -> std::sync::MutexGuard<'_, FakeSyncWorld> {
            self.devices.world.lock().expect("world")
        }

        fn newest_opens_with(&self, key: &[u8; 32]) -> bool {
            let (document, ciphertext) = self.world().snapshot.clone().expect("snapshot");
            let header: Header = serde_json::from_value(document).expect("header");
            crate::application::sync_transfer::decrypt_remote(key, &header, &ciphertext).is_ok()
        }

        fn kit_opens(&self, on_laptop: bool, kit: &str) -> bool {
            let (vault, _, _) = self.side(on_laptop);
            let key = vault_key(vault);
            let session = vault.state.session.lock().expect("session");
            recovery_opens(session.as_ref().expect("unlocked"), kit, &key)
        }

        fn put_on_the_departed_key(&self, on_laptop: bool) {
            let (vault, store, _) = self.side(on_laptop);
            {
                let mut session = vault.state.session.lock().expect("session");
                let unlocked = session.as_mut().expect("unlocked");
                let payload = unlocked.open_payload().expect("payload").clone();
                adopt_with(
                    unlocked,
                    &DEPARTED_KEY,
                    payload,
                    PASSWORD,
                    None,
                    &store.identity_path(),
                )
                .expect("the departed key");
            }
            let mut world = self.world();
            let entries = world.entries.clone();
            let epoch = world.epoch;
            store
                .change_state(|state| {
                    state.entries = entries;
                    state.activated_epoch = epoch;
                    Ok(())
                })
                .expect("saved");
            let device_id = store
                .load_state()
                .expect("state")
                .expect("saved state")
                .device_id;
            world.activated.insert(device_id, epoch);
        }
    }

    fn after_leaving_with(older_member: Option<&DeviceIdentity>) -> AfterLeaving {
        let departed = DeviceIdentity::generate().expect("departed identity");
        let mut others = vec![&departed];
        others.extend(older_member);
        let devices = synced_devices_with(&others);
        let old_key = vault_key(&devices.laptop);
        {
            let mut world = devices.world.lock().expect("world");
            let list = DeviceList::verify(&world.entries).expect("list");
            let entry = remove_entry(&departed, &list, &departed.device_id).expect("leave");
            let packages = crate::application::sync_transfer::survivor_packages(
                &departed,
                &list,
                &world.vault_id,
                &DEPARTED_KEY,
                &[&departed.device_id],
                entry.epoch_after,
                &entry.digest(),
            )
            .expect("packages");
            world.epoch = entry.epoch_after;
            world.entries.push(entry);
            for package in packages {
                world
                    .packages
                    .insert(package.recipient_device_id.clone(), package);
            }
        }
        AfterLeaving {
            devices,
            departed,
            old_key,
        }
    }

    fn after_leaving() -> AfterLeaving {
        after_leaving_with(None)
    }

    #[test]
    fn a_device_that_left_cannot_read_what_is_saved_after_it() {
        use crate::sync::coordinator::Outcome;

        let fixture = after_leaving();
        fixture.devices.desktop.seed(|payload| {
            payload.vault_name = "Fictional edit after a device left".into();
        });
        let uploads = fixture.devices.uploads();

        let stopped = fixture.devices.run(false).expect_err("no key to upload with");
        assert!(needs_new_key(&stopped), "{stopped:?}");
        assert!(fixture.needs_new_key(false));
        assert_eq!(fixture.devices.uploads(), uploads);

        let kit = fixture.take(false).expect("the desktop makes a new key");
        let new_key = vault_key(&fixture.devices.desktop);
        assert_ne!(new_key, DEPARTED_KEY);
        assert_ne!(new_key, fixture.old_key);
        assert!(fixture.kit_opens(false, &kit));
        assert!(!fixture.needs_new_key(false));
        assert_eq!(fixture.world().epoch, 3);
        assert_eq!(fixture.state(false).activated_epoch, 3);
        assert_eq!(
            fixture.devices.run(false),
            Ok(Outcome::Uploaded { revision: 2 })
        );
        assert!(fixture.newest_opens_with(&new_key));
        assert!(!fixture.newest_opens_with(&DEPARTED_KEY));
        assert!(!fixture.newest_opens_with(&fixture.old_key));

        fixture.take(true).expect("the laptop takes that key");
        assert_eq!(vault_key(&fixture.devices.laptop), new_key);
        assert_eq!(fixture.world().epoch, 3);
        assert_eq!(
            fixture.devices.run(true),
            Ok(Outcome::Downloaded { revision: 2 })
        );
        assert!(!fixture
            .world()
            .packages
            .get(&fixture.departed.device_id)
            .is_some_and(|package| package.vault_epoch == 3));
    }

    #[test]
    fn a_broken_package_from_a_departed_device_does_not_block_the_others() {
        let fixture = after_leaving();
        for package in fixture.world().packages.values_mut() {
            package.ciphertext = URL_SAFE_NO_PAD.encode([0u8; 48]);
        }

        fixture.take(false).expect("the desktop makes a new key");

        assert_eq!(fixture.world().epoch, 3);
        assert_ne!(vault_key(&fixture.devices.desktop), fixture.old_key);
    }

    #[test]
    fn a_vault_already_on_a_departed_devices_key_moves_to_a_new_one() {
        let fixture = after_leaving();
        fixture.put_on_the_departed_key(false);
        assert_eq!(vault_key(&fixture.devices.desktop), DEPARTED_KEY);
        fixture.devices.desktop.seed(|payload| {
            payload.vault_name = "Fictional edit under the departed key".into();
        });
        let uploads = fixture.devices.uploads();

        let stopped = fixture.devices.run(false).expect_err("that key is not trusted");
        assert!(needs_new_key(&stopped), "{stopped:?}");
        assert!(fixture.needs_new_key(false));
        assert_eq!(fixture.devices.uploads(), uploads);

        fixture.take(false).expect("the desktop makes a new key");
        assert_ne!(vault_key(&fixture.devices.desktop), DEPARTED_KEY);
        fixture.devices.run(false).expect("uploads again");
        assert!(!fixture.newest_opens_with(&DEPARTED_KEY));
    }

    fn laptop_saved_a_newer_version_under_the_departed_key(fixture: &AfterLeaving) {
        fixture.put_on_the_departed_key(true);
        fixture.put_on_the_departed_key(false);
        fixture.devices.laptop.seed(|payload| {
            payload.vault_name = "Fictional newer version".into();
        });
        let (vault, store, _) = fixture.side(true);
        let laptop = store.this_identity(&vault.state).expect("laptop identity");
        let payload = {
            let session = vault.state.session.lock().expect("session");
            session
                .as_ref()
                .expect("unlocked")
                .open_payload()
                .expect("payload")
                .clone()
        };
        let mut world = fixture.world();
        let list = DeviceList::verify(&world.entries).expect("list");
        let previous: Header =
            serde_json::from_value(world.headers.last().expect("header").clone()).expect("header");
        let plan = plan_header(&laptop.device_id, &list, Some(&previous)).expect("plan");
        let padded = crate::vault::crypto::serialize_payload(&payload).expect("padded");
        let blob = crate::vault::crypto::encrypt_bytes(&DEPARTED_KEY, &padded, &plan.aad())
            .expect("sealed");
        let nonce = URL_SAFE_NO_PAD.decode(&blob.nonce).expect("nonce");
        let ciphertext = URL_SAFE_NO_PAD.decode(&blob.ciphertext).expect("bytes");
        let header = build_header(&laptop, &plan, &nonce, &ciphertext);
        let (document, _) = served_header(&header, &world.instance);
        world.revision = header.revision;
        world.headers.push(document.clone());
        world.snapshot = Some((document, blob.ciphertext));
    }

    #[test]
    fn a_newer_version_under_a_departed_key_is_downloaded_before_the_key_changes() {
        use crate::sync::coordinator::Outcome;

        let fixture = after_leaving();
        laptop_saved_a_newer_version_under_the_departed_key(&fixture);

        let taken = fixture.take_result(false).expect("a new key");

        assert!(!taken.kept_other_version);
        assert_eq!(
            vault_name_of(&fixture.devices.desktop),
            "Fictional newer version"
        );
        assert_eq!(fixture.state(false).head_revision(), 2);
        assert_eq!(
            fixture.devices.run(false),
            Ok(Outcome::Uploaded { revision: 3 })
        );
        assert!(!fixture.newest_opens_with(&DEPARTED_KEY));
    }

    fn both_devices_edited(fixture: &AfterLeaving) {
        laptop_saved_a_newer_version_under_the_departed_key(fixture);
        fixture.devices.desktop.seed(|payload| {
            payload.vault_name = "Fictional edit on the desktop".into();
        });
    }

    fn the_other_version_is_kept_and_the_desktop_can_upload(fixture: &AfterLeaving) {
        use crate::sync::coordinator::Outcome;

        assert_eq!(
            vault_name_of(&fixture.devices.desktop),
            "Fictional edit on the desktop"
        );
        let directory = fixture.devices.desktop_store.backup_dir();
        let (_, kept) = crate::sync::conflict_backup::newest_from_other_device(
            &directory,
            &vault_key(&fixture.devices.desktop),
            2,
        )
        .expect("a copy the new key opens");
        assert_eq!(kept.payload().vault_name, "Fictional newer version");
        let from_the_other_device = std::fs::read_dir(&directory)
            .expect("recovery copy folder")
            .map(|entry| entry.expect("entry").file_name())
            .filter(|name| name.to_string_lossy().contains("other-device"))
            .count();
        assert_eq!(from_the_other_device, 1);
        assert_eq!(
            fixture.devices.run(false),
            Ok(Outcome::Uploaded { revision: 3 })
        );
        assert!(fixture.newest_opens_with(&vault_key(&fixture.devices.desktop)));
        assert!(!fixture.newest_opens_with(&DEPARTED_KEY));
    }

    #[test]
    fn a_newer_version_is_kept_as_a_copy_when_this_device_has_its_own_edits() {
        let fixture = after_leaving();
        both_devices_edited(&fixture);

        let taken = fixture.take_result(false).expect("a new key");

        assert!(taken.kept_other_version);
        the_other_version_is_kept_and_the_desktop_can_upload(&fixture);
    }

    #[test]
    fn a_kept_version_opens_with_the_new_key_after_a_lost_answer() {
        let fixture = after_leaving();
        both_devices_edited(&fixture);
        fixture.world().drop_rekey_answer = true;
        fixture.take(false).expect_err("the answer was lost");

        let taken = fixture.take_result(false).expect("the change is finished");

        assert!(taken.kept_other_version);
        the_other_version_is_kept_and_the_desktop_can_upload(&fixture);
    }

    #[test]
    fn a_kept_version_opens_with_the_new_key_after_a_change_that_never_arrived() {
        let fixture = after_leaving();
        both_devices_edited(&fixture);
        fixture.world().drop_rekey_unapplied = true;
        fixture.take(false).expect_err("nothing reached the service");
        fixture.world().drop_rekey_unapplied = false;

        let taken = fixture.take_result(false).expect("a new key");

        assert!(taken.kept_other_version);
        the_other_version_is_kept_and_the_desktop_can_upload(&fixture);
    }

    #[test]
    fn a_kept_version_opens_with_the_new_key_when_another_device_made_it() {
        let fixture = after_leaving();
        both_devices_edited(&fixture);
        fixture.world().conflict_next_rekey = true;
        fixture.take(false).expect_err("another device was first");
        fixture.take(true).expect("the laptop makes the new key");

        let taken = fixture.take_result(false).expect("the desktop takes it");

        assert!(taken.kept_other_version);
        assert_eq!(
            vault_key(&fixture.devices.desktop),
            vault_key(&fixture.devices.laptop)
        );
        the_other_version_is_kept_and_the_desktop_can_upload(&fixture);
    }

    #[test]
    fn a_kept_version_is_still_found_when_receipt_of_the_new_key_was_refused() {
        let fixture = after_leaving();
        both_devices_edited(&fixture);
        fixture.world().conflict_next_rekey = true;
        fixture.take(false).expect_err("another device was first");
        fixture.take(true).expect("the laptop makes the new key");
        fixture.world().refuse_activation = true;
        fixture.take(false).expect_err("the service is unavailable");
        fixture.world().refuse_activation = false;

        let taken = fixture.take_result(false).expect("the desktop finishes");

        assert!(taken.kept_other_version);
        the_other_version_is_kept_and_the_desktop_can_upload(&fixture);
    }

    #[test]
    fn a_removal_or_key_change_waits_until_a_departed_devices_key_is_replaced() {
        let fixture = after_leaving();
        laptop_saved_a_newer_version_under_the_departed_key(&fixture);
        let (vault, store, client) = fixture.side(false);
        let laptop = fixture.state(true).device_id;
        let entries = fixture.world().entries.len();
        for subject in [Some(laptop.as_str()), None] {
            let refused = block_on(crate::application::sync_transfer::rekey_without_in_state(
                &vault.state,
                store,
                &FakeEffects::new(PathBuf::new()),
                &client,
                crate::application::sync_transfer::RekeyRequest {
                    prepared: &crate::sync::key_change::PreparedKeyChange::default(),
                    subject,
                    master_password: PASSWORD,
                    adopt_locally: true,
                    shown_kit: None,
                },
            ));
            assert_eq!(
                refused.err().as_deref(),
                Some("This device has not taken the new vault key yet. Open Sync and take it.")
            );
        }
        assert_eq!(fixture.world().entries.len(), entries);

        fixture.take(false).expect("the desktop makes a new key");
        assert_eq!(
            vault_name_of(&fixture.devices.desktop),
            "Fictional newer version"
        );
    }

    #[test]
    fn a_wrong_password_changes_nothing_after_a_device_left() {
        let fixture = after_leaving();
        let (vault, store, client) = fixture.side(false);
        let refused = block_on(take_new_key_in_state(
            &vault.state,
            store,
            &FakeEffects::new(PathBuf::new()),
            &client,
            "a wrong fictional password".into(),
        ));
        assert!(refused.is_err());
        assert_eq!(vault_key(&fixture.devices.desktop), fixture.old_key);
        assert_eq!(fixture.world().epoch, 2);
        let requests = fixture.devices.server.paths();
        assert!(!requests.iter().any(|path| path == "/v1/sync/activate"));
    }

    #[test]
    fn an_upload_is_not_sent_once_a_key_change_is_unfinished() {
        let fixture = after_removal();
        {
            let mut world = fixture.world();
            world.entries.pop().expect("the removal");
            world.epoch = 1;
        }
        fixture.devices.desktop.seed(|payload| {
            payload.vault_name = "Fictional edit".into();
        });
        let uploads = fixture.devices.uploads();
        let journal = fixture.devices.desktop_store.journal_path();
        *fixture.devices.desktop.state.test_pause.lock().expect("pause") =
            Some(Arc::new(move |_: &crate::vault::VaultState, point: &str| {
                if point == "uploadSealing" {
                    std::fs::write(&journal, b"fictional journal").expect("journal");
                }
            }));

        let refused = block_on(upload_vault_in_state(
            &fixture.devices.desktop.state,
            &fixture.devices.desktop_store,
            &fixture.client(false),
        ));

        assert!(refused.is_err());
        assert_eq!(fixture.devices.uploads(), uploads);
        assert_eq!(fixture.survivor_state().pending_upload, None);
    }

    #[test]
    fn a_member_with_the_older_package_key_does_not_block_the_new_key() {
        let older = DeviceIdentity::generate()
            .expect("older identity")
            .without_hybrid_key();
        let fixture = after_leaving_with(Some(&older));

        fixture.take(false).expect("the desktop makes a new key");

        let package = fixture.world().packages[&older.device_id].clone();
        assert_eq!(package.vault_epoch, 3);
        let opened = older
            .open_key_package(
                &URL_SAFE_NO_PAD.decode(&package.ciphertext).expect("sealed"),
                &package.vault_id,
                3,
            )
            .expect("the older device opens it");
        assert_eq!(opened, vault_key(&fixture.devices.desktop));
    }

    #[test]
    fn a_device_that_loses_the_race_for_the_new_key_takes_the_winners() {
        let fixture = after_leaving();
        fixture.world().conflict_next_rekey = true;

        let lost = fixture.take(false).expect_err("another device was first");

        assert_eq!(
            lost,
            crate::application::sync_transfer::CHANGED_BY_ANOTHER_DEVICE
        );
        assert_eq!(vault_key(&fixture.devices.desktop), fixture.old_key);
        assert!(!fixture.devices.desktop_store.pending_key_change());
        fixture.take(true).expect("the laptop makes the new key");
        fixture.take(false).expect("the desktop takes it");
        assert_eq!(
            vault_key(&fixture.devices.desktop),
            vault_key(&fixture.devices.laptop)
        );
        assert_eq!(fixture.world().epoch, 3);
    }

    #[test]
    fn a_new_key_whose_answer_was_lost_is_finished_with_a_kit_that_opens_the_vault() {
        let fixture = after_leaving();
        fixture.world().drop_rekey_answer = true;

        fixture.take(false).expect_err("the answer was lost");

        assert_eq!(vault_key(&fixture.devices.desktop), fixture.old_key);
        assert!(fixture.needs_new_key(false));
        let kit = fixture.take(false).expect("the saved change is finished");
        assert!(!kit.is_empty());
        assert!(fixture.kit_opens(false, &kit));
        assert_ne!(vault_key(&fixture.devices.desktop), DEPARTED_KEY);
        assert_eq!(fixture.world().epoch, 3);
    }

    #[test]
    fn a_new_key_that_never_reached_the_service_is_made_again() {
        let fixture = after_leaving();
        fixture.put_on_the_departed_key(false);
        fixture.world().drop_rekey_unapplied = true;
        fixture.take(false).expect_err("nothing reached the service");
        fixture.world().drop_rekey_unapplied = false;

        let kit = fixture.take(false).expect("a new key");

        assert!(fixture.kit_opens(false, &kit));
        assert_eq!(fixture.world().epoch, 3);
        assert_ne!(vault_key(&fixture.devices.desktop), DEPARTED_KEY);
    }

    #[test]
    fn a_late_upload_answer_never_undoes_a_key_change() {
        let fixture = after_removal();
        let (state, removal) = {
            let mut world = fixture.world();
            let removal = world.entries.pop().expect("the removal");
            world.epoch = 1;
            (fixture.survivor_state(), removal)
        };
        assert_eq!(state.activated_epoch, 1);
        fixture.devices.desktop.seed(|payload| {
            payload.vault_name = "Fictional edit sent before the removal".into();
        });
        let mut entries = state.entries.clone();
        entries.push(removal);
        let store = SyncStore::new(fixture.devices._scratch[1].path.clone());
        let newer = entries.clone();
        fixture.world().before_upload_answer = Some(Box::new(move || {
            store
                .change_state(|state| {
                    state.entries = newer;
                    state.activated_epoch = 2;
                    state.pending_upload = None;
                    Ok(())
                })
                .expect("newer state");
        }));

        block_on(upload_vault_in_state(
            &fixture.devices.desktop.state,
            &fixture.devices.desktop_store,
            &fixture.client(false),
        ))
        .expect("the upload was accepted");

        let saved = fixture.survivor_state();
        assert_eq!(saved.activated_epoch, 2);
        assert_eq!(saved.entries, entries);
        assert_eq!(saved.head_revision(), state.head_revision() + 1);
        assert_eq!(saved.pending_upload, None);
    }

    #[test]
    fn an_upload_is_not_sent_once_the_key_changed_under_it() {
        let fixture = after_removal();
        {
            let mut world = fixture.world();
            world.entries.pop().expect("the removal");
            world.epoch = 1;
        }
        let store = SyncStore::new(fixture.devices._scratch[1].path.clone());
        fixture.devices.desktop.seed(|payload| {
            payload.vault_name = "Fictional edit".into();
        });
        let uploads = fixture.devices.uploads();
        *fixture.devices.desktop.state.test_pause.lock().expect("pause") =
            Some(Arc::new(move |_: &crate::vault::VaultState, point: &str| {
                if point == "uploadSealing" {
                    store
                        .change_state(|state| {
                            state.activated_epoch = 2;
                            Ok(())
                        })
                        .expect("newer state");
                }
            }));

        let refused = block_on(upload_vault_in_state(
            &fixture.devices.desktop.state,
            &fixture.devices.desktop_store,
            &fixture.client(false),
        ))
        .expect_err("the key changed");

        assert_eq!(
            String::from(refused),
            crate::application::sync_transfer::CHANGED_BEFORE_UPLOAD
        );
        assert_eq!(fixture.devices.uploads(), uploads);
        let saved = fixture.survivor_state();
        assert_eq!(saved.activated_epoch, 2);
        assert_eq!(saved.pending_upload, None);
    }
