    struct Forked {
        devices: TwoDevices,
        honest: (u64, Vec<Value>),
    }

    impl Forked {
        fn new() -> Self {
            let devices = two_synced_devices();
            let honest = {
                let mut world = devices.world.lock().expect("world");
                let honest = (world.revision, world.headers.clone());
                world.revision = 0;
                world.headers.clear();
                honest
            };
            Self { devices, honest }
        }

        fn heal(&self) {
            let mut world = self.devices.world.lock().expect("world");
            world.revision = self.honest.0;
            world.headers = self.honest.1.clone();
        }

        fn store(&self) -> &SyncStore {
            &self.devices.desktop_store
        }

        fn requests(&self) -> usize {
            self.devices.server.requests().len()
        }

        fn client(&self) -> SyncClient {
            SyncClient::for_tests(
                &self.devices.server.base(),
                RECIPIENT_TOKEN,
                &self.devices.instance,
            )
        }

        fn scheduled_run(
            &self,
            coordinator: &crate::sync::coordinator::Coordinator,
        ) -> crate::sync::coordinator::Phase {
            crate::application::sync_transfer::hold_stored_fork(self.store(), coordinator);
            if coordinator.begin() {
                let result = self.devices.run(false);
                crate::application::sync_transfer::finish_run_in_state(
                    &self.devices.desktop.state,
                    Some(self.store()),
                    coordinator,
                    result,
                );
            }
            coordinator.status().phase
        }

        fn check_again(
            &self,
            coordinator: &crate::sync::coordinator::Coordinator,
            password: &str,
        ) -> Result<(), String> {
            crate::application::sync::clear_fork_alarm_in_state(
                &self.devices.desktop.state,
                self.store(),
                coordinator,
                password,
            )
        }
    }

    fn halted_on_a_fork() -> crate::sync::coordinator::Phase {
        crate::sync::coordinator::Phase::Halted(crate::sync::coordinator::Halt::Fork)
    }

    #[test]
    fn a_fork_is_stored_before_the_run_reports_it_and_stops_sync_after_a_restart() {
        let forked = Forked::new();
        let coordinator = crate::sync::coordinator::Coordinator::new();

        assert_eq!(forked.scheduled_run(&coordinator), halted_on_a_fork());
        assert!(forked.store().fork_alarm().is_some());
        forked.heal();
        let restarted = crate::sync::coordinator::Coordinator::new();
        let requests = forked.requests();

        crate::application::sync_transfer::hold_stored_fork(forked.store(), &restarted);
        assert_eq!(restarted.status().phase, halted_on_a_fork());
        assert!(!restarted.begin());
        assert_eq!(forked.scheduled_run(&restarted), halted_on_a_fork());
        restarted.resume();
        assert_eq!(restarted.status().phase, halted_on_a_fork());
        let direct = forked.devices.run(false).expect_err("a stored fork stops the run");
        assert!(
            matches!(direct, crate::sync::failure::SyncFailure::Fork(_)),
            "{direct:?}"
        );
        assert_eq!(forked.requests(), requests);
    }

    #[test]
    fn a_fork_first_seen_by_a_key_action_or_the_conflict_details_is_stored() {
        let forked = Forked::new();
        let state = &forked.devices.desktop.state;
        let effects = FakeEffects::new(PathBuf::new());
        let prepared = crate::sync::key_change::PreparedKeyChange::default();
        let mut refusals = Vec::new();
        let earlier_kit = state.begin_new_kit().expect("earlier take");
        state.show_new_kit(earlier_kit);

        refusals.push(block_on(take_new_key_in_state(
            state,
            forked.store(),
            &effects,
            &forked.client(),
            PASSWORD.into(),
        ))
        .map(|_| ()));
        assert!(
            state.new_kit_on_screen(),
            "a failed take ended the wait for a kit still on screen"
        );
        state.confirm_new_kit(earlier_kit);
        assert!(!state.new_kit_on_screen(), "a failed take left its own wait");
        assert!(forked.store().fork_alarm().is_some(), "{}", refusals.len());
        forked.store().forget_fork_alarm().expect("cleared");
        refusals.push(block_on(
            crate::application::sync::upgrade_device_key_in_state(
                state,
                forked.store(),
                &forked.client(),
            ),
        ));
        assert!(forked.store().fork_alarm().is_some(), "{}", refusals.len());
        forked.store().forget_fork_alarm().expect("cleared");
        refusals.push(
            block_on(crate::application::sync_transfer::sync_conflict_details_in_state(
                state,
                forked.store(),
                &forked.client(),
            ))
            .map(|_| ()),
        );
        assert!(forked.store().fork_alarm().is_some(), "{}", refusals.len());
        forked.store().forget_fork_alarm().expect("cleared");
        refusals.push(block_on(
            crate::application::sync_transfer::rekey_without_in_state(
                state,
                forked.store(),
                &effects,
                &forked.client(),
                crate::application::sync_transfer::RekeyRequest {
                    prepared: &prepared,
                    subject: None,
                    master_password: PASSWORD,
                    adopt_locally: false,
                    shown_kit: None,
                },
            ),
        ));

        assert!(forked.store().fork_alarm().is_some());
        assert_eq!(refusals.len(), 4);
        for refusal in refusals {
            let message = refusal.expect_err("the fork stops the action");
            assert!(
                message.starts_with(crate::sync::failure::FORK_PREFIX),
                "{message}"
            );
        }
    }

    #[test]
    fn manual_actions_refuse_while_the_fork_alarm_stands_before_any_request() {
        let forked = Forked::new();
        forked.heal();
        forked
            .store()
            .note_fork(&crate::sync::failure::SyncFailure::Fork(
                "Fictional disagreement about revision 2".into(),
            ));
        forked.devices.desktop.seed(|payload| {
            payload.vault_name = "Fictional edit during the alarm".into();
        });
        let requests = forked.requests();
        let state = &forked.devices.desktop.state;
        let effects = FakeEffects::new(PathBuf::new());

        let uploaded = block_on(upload_vault_in_state(state, forked.store(), &forked.client()));
        let downloaded = block_on(download_vault_in_state(
            state,
            forked.store(),
            &forked.client(),
            &effects,
        ));
        let resolved = block_on(resolve_conflict_in_state(
            state,
            &crate::test_support::granted_presence(&forked.devices.desktop),
            forked.store(),
            &effects,
            &forked.client(),
            "this".into(),
        ));
        let details = block_on(
            crate::application::sync_transfer::sync_conflict_details_in_state(
                state,
                forked.store(),
                &forked.client(),
            ),
        );
        let prepared = crate::sync::key_change::PreparedKeyChange::default();
        let rekeyed = |subject: Option<&str>| {
            block_on(crate::application::sync_transfer::rekey_without_in_state(
                state,
                forked.store(),
                &effects,
                &forked.client(),
                crate::application::sync_transfer::RekeyRequest {
                    prepared: &prepared,
                    subject,
                    master_password: PASSWORD,
                    adopt_locally: true,
                    shown_kit: None,
                },
            ))
        };
        let laptop_id = forked
            .devices
            .laptop_store
            .load_state()
            .expect("laptop state")
            .expect("laptop synced")
            .device_id;
        let removed = rekeyed(Some(&laptop_id));
        let rotated = rekeyed(None);
        let upgraded = block_on(crate::application::sync::upgrade_device_key_in_state(
            state,
            forked.store(),
            &forked.client(),
        ));
        let took_key = block_on(take_new_key_in_state(
            state,
            forked.store(),
            &effects,
            &forked.client(),
            PASSWORD.into(),
        ))
        .map(|_| ());

        for failure in [uploaded.err(), downloaded.err()] {
            assert!(
                matches!(failure, Some(crate::sync::failure::SyncFailure::Fork(_))),
                "{failure:?}"
            );
        }
        for message in [
            resolved.err(),
            details.err(),
            removed.err(),
            rotated.err(),
            upgraded.err(),
            took_key.err(),
        ] {
            assert_eq!(
                message.as_deref(),
                Some("sync_fork:Fictional disagreement about revision 2")
            );
        }
        assert_eq!(forked.requests(), requests);
    }

    #[test]
    fn a_manual_download_that_finds_a_fork_stores_the_alarm() {
        let forked = Forked::new();

        let failure = block_on(download_vault_in_state(
            &forked.devices.desktop.state,
            forked.store(),
            &forked.client(),
            &FakeEffects::new(PathBuf::new()),
        ))
        .expect_err("a rollback is a fork");

        assert!(
            matches!(failure, crate::sync::failure::SyncFailure::Fork(_)),
            "{failure:?}"
        );
        assert!(forked.store().fork_alarm().is_some());
    }

    #[test]
    fn checking_again_needs_the_master_password_and_a_fork_that_is_still_there_stops_sync_again() {
        let forked = Forked::new();
        let coordinator = crate::sync::coordinator::Coordinator::new();
        assert_eq!(forked.scheduled_run(&coordinator), halted_on_a_fork());

        assert_eq!(
            forked.check_again(&coordinator, WRONG_PASSWORD).err().as_deref(),
            Some(crate::application::sync::WRONG_MASTER_PASSWORD)
        );
        assert!(forked.store().fork_alarm().is_some());
        assert_eq!(coordinator.status().phase, halted_on_a_fork());
        let session = forked
            .devices
            .desktop
            .state
            .session
            .lock()
            .expect("session lock")
            .take();
        assert_eq!(
            forked.check_again(&coordinator, PASSWORD).err().as_deref(),
            Some(crate::application::sync::CHECK_AGAIN_LOCKED)
        );
        *forked
            .devices
            .desktop
            .state
            .session
            .lock()
            .expect("session lock") = session;
        assert!(forked.store().fork_alarm().is_some());

        forked.check_again(&coordinator, PASSWORD).expect("the alarm is cleared");
        assert_eq!(forked.store().fork_alarm(), None);
        assert_eq!(forked.scheduled_run(&coordinator), halted_on_a_fork());
        assert!(forked.store().fork_alarm().is_some());

        forked.heal();
        forked.check_again(&coordinator, PASSWORD).expect("the alarm is cleared");
        assert_eq!(
            forked.scheduled_run(&coordinator),
            crate::sync::coordinator::Phase::Idle
        );
        assert_eq!(forked.store().fork_alarm(), None);
    }

    #[test]
    fn turning_sync_off_forgets_the_fork_alarm() {
        for force in [false, true] {
            let forked = Forked::new();
            forked
                .store()
                .note_fork(&crate::sync::failure::SyncFailure::Fork("Fictional".into()));
            if force {
                crate::application::sync::forget_sync_in_state(
                    &forked.devices.desktop.state,
                    forked.store(),
                    PASSWORD,
                )
                .expect("Sync is off");
            } else {
                forked.store().forget_everything().expect("Sync is off");
            }

            assert_eq!(forked.store().fork_alarm(), None, "{force}");
            assert!(
                !crate::sync::state::tagged_files_exist(&forked.store().fork_alarm_path()),
                "{force}"
            );
        }
    }

    #[test]
    fn a_damaged_fork_alarm_still_stops_sync_and_can_be_cleared() {
        let forked = Forked::new();
        forked.heal();
        let path = forked.store().fork_alarm_path();
        forked
            .store()
            .note_fork(&crate::sync::failure::SyncFailure::Fork("Fictional".into()));
        std::fs::write(&path, b"edited by hand").expect("damaged alarm");
        assert_eq!(
            forked.store().fork_alarm().as_deref(),
            Some(crate::sync::fork_alarm::STORED_FORK)
        );
        for leftover in std::fs::read_dir(path.parent().expect("data folder"))
            .expect("data folder")
            .flatten()
            .map(|entry| entry.path())
            .filter(|entry| {
                entry
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with("sync-fork-alarm.json"))
            })
        {
            if leftover != path {
                std::fs::remove_file(&leftover).expect("leftover removed");
            }
        }
        assert!(forked.store().fork_alarm().is_some(), "an alarm without its tag still counts");
        let coordinator = crate::sync::coordinator::Coordinator::new();
        assert_eq!(forked.scheduled_run(&coordinator), halted_on_a_fork());

        forked.check_again(&coordinator, PASSWORD).expect("the alarm is cleared");
        assert_eq!(forked.store().fork_alarm(), None);
        assert_eq!(
            forked.scheduled_run(&coordinator),
            crate::sync::coordinator::Phase::Idle
        );
    }

    #[test]
    fn the_status_shows_a_stored_fork_after_the_server_stops_showing_it() {
        let forked = Forked::new();
        let coordinator = crate::sync::coordinator::Coordinator::new();
        assert_eq!(forked.scheduled_run(&coordinator), halted_on_a_fork());
        let stored = forked.store().fork_alarm();
        forked.heal();

        let view = block_on(crate::application::sync::sync_status_in_state(
            &forked.devices.desktop.state,
            forked.store(),
            forked.store().load_join_state().expect("state"),
            true,
            &forked.client(),
        ))
        .expect("status");

        assert!(stored.is_some());
        assert_eq!(view.alarm, stored);
    }

    #[test]
    fn a_status_view_that_sees_a_fork_stores_the_alarm() {
        let forked = Forked::new();

        let view = block_on(crate::application::sync::sync_status_in_state(
            &forked.devices.desktop.state,
            forked.store(),
            forked.store().load_join_state().expect("state"),
            true,
            &forked.client(),
        ))
        .expect("status");

        assert!(view.alarm.is_some());
        assert_eq!(forked.store().fork_alarm(), view.alarm);
        let restarted = crate::sync::coordinator::Coordinator::new();
        forked.heal();
        assert_eq!(forked.scheduled_run(&restarted), halted_on_a_fork());
    }
