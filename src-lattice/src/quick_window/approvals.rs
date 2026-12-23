use super::*;
use crate::{
    host::LatticeVaultHost,
    paths::AppPaths,
    tests::{test_profile::*, test_window::*},
};
use latticeui::platform::{
    App, Event as PlatformEvent,
    session::{HostState, Monitor},
};
use sesame_app::application::unlock;
use sesame_native_ui::{
    Application, Window as NativeWindow,
    backend::{Draft, Fields, Password, RecordVault},
    load, stylist,
};

fn focused(window: &mut NativeWindow, active: bool) {
    window.event(&PlatformEvent::Focus(active));
    window.runtime.advance(Duration::ZERO);
    window.runtime.view_mut().update().unwrap();
}

fn allow(window: &mut NativeWindow) {
    std::thread::sleep(Duration::from_millis(780));
    window.runtime.advance(Duration::from_millis(780));
    click(window, "live-choice-0");
}

#[test]
fn native_approvals_need_focus_and_quick_access_records_only_a_delivered_copy() {
    #[cfg(target_os = "linux")]
    if run_in_test_wallet() {
        return;
    }
    let dir = TempDataDir::new("picker-approvals");
    let core = HostCore::new(AppPaths::from_data_dir(dir.0.clone()));
    let password = zeroize::Zeroizing::new(fictional_password());
    let setup =
        unlock::create_vault_in_state(&core.state, core.as_ref(), password.clone()).unwrap();
    unlock::complete_recovery_setup_in_state(
        &core.state,
        zeroize::Zeroizing::new(setup.recovery_kit),
    )
    .unwrap();
    let mut host = LatticeVaultHost::new(core.clone());
    let row = host
        .save(
            Draft {
                target: None,
                changes: Default::default(),
                fields: Fields {
                    name: "Orchard".into(),
                    username: "reader@example.invalid".into(),
                    ..Default::default()
                },
                password: Password::Create(latticeui::secret::Secret::new()),
            },
            None,
            &|| true,
        )
        .unwrap();
    host.lock();
    let assets = load(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap(),
    )
    .unwrap();
    let (monitor, _session) = Monitor::from_host(HostState::Active);
    let mut window = Application::locked_records(false, host, monitor)
        .window(stylist(assets.sheet, 1100., 820., false), assets.text);
    window.bind_broker(core.clone());
    window.runtime.view_mut().update().unwrap();
    focused(&mut window, true);
    enter(&mut window, "master-password", &password);
    click(&mut window, "unlock-vault");
    wait_for(&mut window, |w| w.runtime.program.page().is_some());
    let stamp = core.current().unwrap().0;
    let keys = Keys::from([(Arc::from(row.id.as_str()), 0)]);
    let search = || quick::search_quick_access_items_in_state(&core.state, "Orchard").unwrap();
    for (serial, id, index, choice) in [
        (0, 0, 0, None),
        (7, 6, 0, Some(0)),
        (7, 7, 1, None),
        (7, 7, 0, Some(99)),
    ] {
        assert!(selected_row(search(), serial, id, index, choice).is_err());
    }
    let (item, choice) = selected_row(search(), 7, 7, 0, Some(0)).unwrap();
    assert_eq!(item.actions[0].field, "username");
    assert!(finish_selection(&core, stamp, &Keys::new(), &item, choice, &|| true).is_err());
    let mut stale = stamp;
    stale.revision += 1;
    assert!(finish_selection(&core, stale, &keys, &item, choice, &|| true).is_err());
    let releases = || {
        core.activity_page(stamp, 0, false)
            .unwrap()
            .rows
            .iter()
            .filter(|r| r.action == "Quick access" && r.outcome == "Released")
            .count()
    };
    let before = releases();
    let pending = std::sync::atomic::AtomicBool::new(true);
    std::thread::scope(|scope| {
        let prompt = scope.spawn(|| {
            core.bridge.ask(
                "Browser",
                "Fictional page".into(),
                vec!["Allow".into()],
                false,
                &|| true,
            )
        });
        wait_for(&mut window, |w| node(w, "live-choice-0").is_some());
        click(&mut window, "live-choice-0");
        assert!(node(&window, "live-decline").is_some());
        focused(&mut window, false);
        allow(&mut window);
        assert!(node(&window, "live-decline").is_some());
        focused(&mut window, true);
        allow(&mut window);
        assert_eq!(prompt.join().unwrap().unwrap().index, 0);

        let terminal = scope.spawn(|| {
            core.bridge.ask(
                "Terminal",
                "Fictional request".into(),
                vec!["Allow".into()],
                true,
                &|| pending.load(Ordering::Acquire),
            )
        });
        wait_for(&mut window, |w| node(w, "live-proof").is_some());
        enter(&mut window, "live-proof", "fictional");
        focused(&mut window, false);
        focused(&mut window, true);
        allow(&mut window);
        assert!(node(&window, "live-decline").is_some());
        pending.store(false, Ordering::Release);
        wait_for(&mut window, |w| node(w, "live-decline").is_none());
        assert!(terminal.join().unwrap().is_none());

        for result in [None, Some(false), Some(true)] {
            let copy =
                scope.spawn(|| finish_selection(&core, stamp, &keys, &item, choice, &|| true));
            wait_for(&mut window, |w| node(w, "live-choice-0").is_some());
            if let Some(ok) = result {
                allow(&mut window);
                let until = Instant::now() + Duration::from_secs(3);
                loop {
                    window.runtime.advance(Duration::from_millis(5));
                    let jobs = window.clipboard();
                    if !jobs.is_empty() {
                        assert_eq!(jobs.len(), 1);
                        window.clipboard_written(ok);
                        break;
                    }
                    assert!(
                        !copy.is_finished() && Instant::now() < until,
                        "missing clipboard job"
                    );
                    std::thread::sleep(Duration::from_millis(5));
                }
            } else {
                click(&mut window, "live-decline");
                assert!(window.clipboard().is_empty());
            }
            assert_eq!(copy.join().unwrap().is_ok(), result != Some(false));
            assert_eq!(releases(), before + usize::from(result == Some(true)));
        }
    });
}
