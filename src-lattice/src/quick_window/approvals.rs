use super::*;
use crate::{
    host::LatticeVaultHost,
    paths::AppPaths,
    tests::{test_profile::*, test_window::*},
};
use latticeui::platform::{
    App, Event as PlatformEvent, WindowCommand,
    session::{HostSession, HostState, Monitor},
    shell::ShellEvent,
};
use sesame_app::{
    application::{
        cli_broker::{CliApprovalRequestEvent, CliUnlockRequestEvent},
        cli_requests::{self, CliContext, CliHost},
        terminal_allowances::TerminalOrigin,
        unlock,
    },
    cli_protocol::{CliErrorCode, CliReply},
    release::ReleasePresence,
};
use sesame_native_ui::{
    Application, Window as NativeWindow,
    backend::{Draft, Fields, Password, RecordVault},
    load, stylist,
};
use std::sync::{Mutex, atomic::AtomicBool};

pub(super) fn focused(window: &mut NativeWindow, active: bool) {
    window.event(&PlatformEvent::Focus(active));
    window.runtime.advance(Duration::ZERO);
    window.runtime.view_mut().update().unwrap();
}

pub(super) fn allow(window: &mut NativeWindow) {
    std::thread::sleep(Duration::from_millis(780));
    window.runtime.advance(Duration::from_millis(780));
    click(window, "live-choice-0");
}

#[track_caller]
fn sign_in(window: &mut NativeWindow, password: &str) {
    enter(window, "master-password", password);
    click(window, "unlock-vault");
    wait_for(window, |w| w.runtime.program.page().is_some());
}

pub(crate) struct Opened {
    pub core: Arc<HostCore>,
    pub row: String,
    pub window: NativeWindow,
    pub session: HostSession,
    pub password: zeroize::Zeroizing<String>,
}

pub(crate) fn unlocked_window(dir: &TempDataDir) -> Opened {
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
                    website: "https://orchard.example.com".into(),
                    ..Default::default()
                },
                password: Password::Create("fictional-orchard-password".into()),
            },
            None,
            &|| true,
        )
        .unwrap();
    host.lock();
    let assets = load();
    let (monitor, session) = Monitor::from_host(HostState::Active);
    let mut window = Application::locked_records(false, host, monitor)
        .window(stylist(assets.sheet, 1100., 820., false), assets.text);
    window.bind_broker(core.clone());
    window.runtime.view_mut().update().unwrap();
    focused(&mut window, true);
    sign_in(&mut window, &password);
    Opened {
        core,
        row: row.id.to_string(),
        window,
        session,
        password,
    }
}

fn newest(item: Option<String>) -> sesame_native_ui::backend::ActivityQuery {
    sesame_native_ui::backend::ActivityQuery {
        limit: 50,
        item,
        ..Default::default()
    }
}

#[test]
fn native_approvals_need_focus_and_quick_access_records_only_a_delivered_copy() {
    #[cfg(target_os = "linux")]
    if run_in_test_wallet() {
        return;
    }
    let dir = TempDataDir::new("picker-approvals");
    let Opened {
        core,
        row,
        mut window,
        session: _session,
        password,
    } = unlocked_window(&dir);
    let stamp = core.current().unwrap().0;
    let keys = Keys::from([(Arc::from(row.as_str()), 0)]);
    let search = || quick::search_quick_access_items_in_state(&core.state, "Orchard").unwrap();
    for (serial, id, index, choice) in [
        (0, 0, 0, None),
        (7, 6, 0, Some(0)),
        (7, 7, 1, None),
        (7, 7, 0, Some(99)),
    ] {
        assert!(selected_row(search(), serial, id, index, choice).is_err());
    }
    let plain = search()[0]
        .actions
        .iter()
        .position(|action| action.field == "username")
        .unwrap();
    let (item, choice) = selected_row(search(), 7, 7, 0, Some(plain)).unwrap();
    assert!(
        finish_selection(&core, stamp, &Keys::new(), &item, choice, &|| true, &|| {
            true
        })
        .is_err()
    );
    let mut stale = stamp;
    stale.revision += 1;
    assert!(finish_selection(&core, stale, &keys, &item, choice, &|| true, &|| true).is_err());
    let secret = item
        .actions
        .iter()
        .position(|action| action.guarded)
        .unwrap();
    let releases = || {
        core.activity_page(stamp, newest(None))
            .unwrap()
            .rows
            .iter()
            .filter(|r| !r.refused && r.after.as_deref() == Some(" from quick access"))
            .count()
    };
    let before = releases();
    let pending = std::sync::atomic::AtomicBool::new(true);
    let generation = core.bridge.generation.load(Ordering::Acquire);
    let (core, keys, item) = (&core, &keys, &item);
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

        let deliver = |window: &mut NativeWindow, copied: bool| {
            let until = Instant::now() + Duration::from_secs(3);
            loop {
                window.runtime.advance(Duration::from_millis(5));
                let jobs = window.clipboard();
                if !jobs.is_empty() {
                    assert_eq!(jobs.len(), 1);
                    window.clipboard_written(copied);
                    return;
                }
                assert!(Instant::now() < until, "missing clipboard job");
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        for copied in [false, true] {
            focused(&mut window, false);
            let copy = scope
                .spawn(|| finish_selection(core, stamp, keys, item, choice, &|| true, &|| true));
            for _ in 0..20 {
                window.runtime.advance(Duration::from_millis(5));
                assert!(window.clipboard().is_empty());
                std::thread::sleep(Duration::from_millis(5));
            }
            assert!(node(&window, "live-choice-0").is_none());
            focused(&mut window, true);
            deliver(&mut window, copied);
            assert_eq!(
                copy.join().unwrap(),
                if copied { Ok(true) } else { Err(()) }
            );
            assert_eq!(releases(), before + usize::from(copied));
        }

        focused(&mut window, false);
        core.bridge.quick_closed.store(false, Ordering::Release);
        assert!(picker_open(core, stamp.epoch, generation));
        let copy = scope.spawn(|| {
            let open = || picker_open(core, stamp.epoch, generation);
            let session = || same_session(core, stamp.epoch, generation);
            finish_selection(core, stamp, keys, item, choice, &open, &session)
        });
        focused(&mut window, true);
        let until = Instant::now() + Duration::from_secs(3);
        while window.clipboard().is_empty() {
            assert!(Instant::now() < until, "missing clipboard job");
            window.runtime.advance(Duration::from_millis(5));
            std::thread::sleep(Duration::from_millis(5));
        }
        core.bridge.quick_active.store(true, Ordering::Release);
        assert!(super::launch(core.clone(), stamp, false, Keys::new()));
        core.bridge.quick_active.store(false, Ordering::Release);
        window.clipboard_written(true);
        assert_eq!(copy.join().unwrap(), Ok(true));
        assert!(core.current().is_ok());
        assert_eq!(releases(), before + 1);

        core.presence.set_strict_secret_presence(true);
        for proof in [
            None,
            Some("fictional wrong password"),
            Some(password.as_str()),
        ] {
            core.presence.revoke();
            let copy = scope.spawn(|| {
                finish_selection(core, stamp, keys, item, Some(secret), &|| true, &|| true)
            });
            wait_for(&mut window, |w| node(w, "live-proof").is_some());
            assert!(window.clipboard().is_empty());
            let right = proof == Some(password.as_str());
            if let Some(proof) = proof {
                enter(&mut window, "live-proof", proof);
                allow(&mut window);
                if right {
                    deliver(&mut window, true);
                }
            } else {
                click(&mut window, "live-decline");
            }
            assert_eq!(
                copy.join().unwrap(),
                match proof {
                    None => Ok(false),
                    Some(_) if right => Ok(true),
                    Some(_) => Err(()),
                }
            );
            assert_eq!(releases(), before + 1 + usize::from(right));
        }

        core.presence.set_strict_secret_presence(false);
        core.bridge.quick_closed.store(false, Ordering::Release);
        let generation = core.bridge.generation.load(Ordering::Acquire);
        let copy = scope.spawn(move || {
            let open = || picker_open(core, stamp.epoch, generation);
            let session = || same_session(core, stamp.epoch, generation);
            finish_selection(core, stamp, keys, item, choice, &open, &session)
        });
        focused(&mut window, true);
        let until = Instant::now() + Duration::from_secs(3);
        while window.clipboard().is_empty() {
            assert!(Instant::now() < until, "missing clipboard job");
            window.runtime.advance(Duration::from_millis(5));
            std::thread::sleep(Duration::from_millis(5));
        }
        core.bridge.revoke();
        window.clipboard_written(true);
        assert_eq!(copy.join().unwrap(), Err(()));
        assert!(core.current().is_err());
    });
}

#[test]
fn quick_access_copies_from_behind_another_app_but_guarded_items_bring_sesame_forward() {
    #[cfg(target_os = "linux")]
    if run_in_test_wallet() {
        return;
    }
    let dir = TempDataDir::new("background-copy");
    let Opened {
        core,
        row,
        mut window,
        session: _session,
        password,
    } = unlocked_window(&dir);
    let stamp = core.current().unwrap().0;
    let keys = Keys::from([(Arc::from(row.as_str()), 0)]);
    let item = quick::search_quick_access_items_in_state(&core.state, "Orchard")
        .unwrap()
        .remove(0);
    let choice = |guarded| item.actions.iter().position(|a| a.guarded == guarded);
    window.copies_in_background(true);
    focused(&mut window, false);
    let (core, keys, item) = (&core, &keys, &item);
    let pick =
        |choice| move || finish_selection(core, stamp, keys, item, choice, &|| true, &|| true);
    let copied = |window: &mut NativeWindow| {
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            window.runtime.advance(Duration::from_millis(5));
            if window.clipboard().len() == 1 {
                window.clipboard_written(true);
                return;
            }
            assert!(Instant::now() < until, "missing clipboard job");
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    std::thread::scope(|scope| {
        for guarded in [false, true, false] {
            let copy = scope.spawn(pick(choice(guarded)));
            copied(&mut window);
            assert_eq!(copy.join().unwrap(), Ok(false));
            assert_eq!(window.take_window_command(), None);
        }
        assert!(core.bridge.copy("fictional", 30_000).is_err());

        core.presence.set_strict_secret_presence(true);
        core.presence.revoke();
        for keeps_focus in [true, false] {
            core.presence.revoke();
            let copy = scope.spawn(pick(choice(true)));
            let mut raised = None;
            let until = Instant::now() + Duration::from_secs(5);
            while raised.is_none() {
                assert!(Instant::now() < until, "Sesame stayed behind");
                window.runtime.advance(Duration::from_millis(5));
                raised = window.take_window_command();
                std::thread::sleep(Duration::from_millis(5));
            }
            assert_eq!(raised, Some(WindowCommand::ShowAndFocus));
            assert!(window.clipboard().is_empty());
            focused(&mut window, true);
            wait_for(&mut window, |w| node(w, "live-proof").is_some());
            enter(&mut window, "live-proof", password.as_str());
            allow(&mut window);
            if keeps_focus {
                copied(&mut window);
                assert_eq!(copy.join().unwrap(), Ok(true));
            } else {
                focused(&mut window, false);
                assert_eq!(copy.join().unwrap(), Err(()));
            }
            window.take_window_command();
            focused(&mut window, false);
        }
    });
}

struct Caller<'a> {
    core: &'a HostCore,
    presence: &'a ReleasePresence,
    connected: &'a AtomicBool,
    sent: Mutex<Vec<CliReply>>,
}

impl CliHost for Caller<'_> {
    fn peer_connected(&self) -> bool {
        self.connected.load(Ordering::Acquire)
    }
    fn send(&self, reply: &CliReply) -> bool {
        self.sent.lock().unwrap().push(reply.clone());
        self.peer_connected()
    }
    fn unlock_requested(&self, _: &CliUnlockRequestEvent) {}
    fn unlock_ended(&self, _: &'static str) {}
    fn approval_requested(&self, event: &CliApprovalRequestEvent) {
        crate::terminal::answer(self.core, self.presence, &|| self.peer_connected(), event);
    }
    fn approval_cancelled(&self, _: &str, _: &'static str) {}
    fn allowances_changed(&self) {}
}

#[derive(Debug, PartialEq)]
enum Ending {
    Listed,
    Silent,
    Refused(CliErrorCode),
}

fn request_list(core: &HostCore, serial: usize, connected: &AtomicBool) -> Ending {
    let presence = ReleasePresence::default();
    presence.set_strict_secret_presence(true);
    let host = Caller {
        core,
        presence: &presence,
        connected,
        sent: Mutex::default(),
    };
    let context = CliContext::new(
        &core.state,
        &presence,
        core,
        &core.cli,
        &core.terminal,
        &host,
    );
    let payload = format!(r#"{{"type":"list","version":1,"requestId":"{serial:032x}"}}"#);
    cli_requests::serve_cli_request(&context, payload.as_bytes(), &TerminalOrigin::default());
    let sent = host.sent.into_inner().unwrap();
    let last = sent.last().unwrap();
    if let Some(code) = last.error_code() {
        Ending::Refused(code)
    } else if String::from_utf8_lossy(&last.to_bytes().unwrap()).contains(r#""type":"waiting""#) {
        Ending::Silent
    } else {
        Ending::Listed
    }
}

pub(crate) fn shows(window: &NativeWindow, text: &str) -> bool {
    let doc = &window.runtime.view().doc;
    doc.descendants(doc.root())
        .into_iter()
        .filter_map(|n| doc.text(n))
        .any(|value| value.contains(text))
}

#[derive(Clone, Copy, Debug)]
enum Step {
    Ignore,
    Decline,
    Disconnect,
    TrayLock,
    SessionLock,
    Allow,
}

#[test]
fn terminal_requests_report_how_they_ended_and_back_off_unless_allowed() {
    #[cfg(target_os = "linux")]
    if run_in_test_wallet() {
        return;
    }
    let dir = TempDataDir::new("terminal-endings");
    let Opened {
        core,
        mut window,
        mut session,
        password,
        ..
    } = unlocked_window(&dir);
    let refused = Ending::Refused;
    let cases = [
        (false, Step::Ignore, refused(CliErrorCode::Timeout), true),
        (false, Step::Decline, refused(CliErrorCode::Cancelled), true),
        (false, Step::Disconnect, Ending::Silent, true),
        (true, Step::Ignore, refused(CliErrorCode::Timeout), true),
        (true, Step::Decline, refused(CliErrorCode::Cancelled), true),
        (true, Step::Disconnect, Ending::Silent, true),
        (true, Step::Allow, Ending::Listed, false),
        (false, Step::TrayLock, refused(CliErrorCode::Stale), false),
        (true, Step::TrayLock, refused(CliErrorCode::Stale), false),
        (
            false,
            Step::SessionLock,
            refused(CliErrorCode::Stale),
            false,
        ),
        (true, Step::SessionLock, refused(CliErrorCode::Stale), false),
    ];
    let mut wrong = Vec::new();
    for (index, (second, step, expected, backs_off)) in cases.into_iter().enumerate() {
        let serial = index * 2 + 1;
        core.cli.note_approved();
        core.cli.shorten_approval_timeout(match step {
            Step::Ignore => Duration::from_secs(5),
            _ => Duration::from_secs(20),
        });
        let connected = AtomicBool::new(true);
        let ending = std::thread::scope(|scope| {
            let request = scope.spawn(|| request_list(&core, serial, &connected));
            wait_for(&mut window, |w| {
                shows(w, "A terminal wants the names of all your items")
            });
            if second {
                allow(&mut window);
                wait_for(&mut window, |w| shows(w, "Answer a terminal request"));
            }
            match step {
                Step::Ignore => {}
                Step::Decline => click(&mut window, "live-decline"),
                Step::Disconnect => connected.store(false, Ordering::Release),
                Step::TrayLock => {
                    window.event(&PlatformEvent::Shell(ShellEvent::TrayLock));
                }
                Step::SessionLock => {
                    session.notify(HostState::Blocked);
                    assert!(window.runtime.advance(Duration::ZERO).session_reset);
                    session.notify(HostState::Active);
                    window.bind_broker(core.clone());
                    focused(&mut window, true);
                }
                Step::Allow => allow(&mut window),
            }
            wait_for(&mut window, |w| {
                request.is_finished() && node(w, "live-decline").is_none()
            });
            request.join().unwrap()
        });
        let blocked = core.cli.start(&format!("{:032x}", serial + 1)).is_err();
        if window.runtime.program.page().is_none() {
            sign_in(&mut window, &password);
        }
        if matches!(step, Step::TrayLock | Step::SessionLock) {
            let last = sesame_app::application::release_record::release_record_page_in_state(
                &core.state,
                Default::default(),
            )
            .unwrap()
            .entries
            .remove(0);
            if last.outcome != sesame_core::release_record::Outcome::Locked {
                wrong.push(format!("{step:?} was recorded as {:?}", last.outcome));
            }
        }
        if ending != expected || blocked != backs_off {
            wrong.push(format!(
                "second dialog {second}, {step:?}: {ending:?}, backs off {blocked}"
            ));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

fn settle(window: &mut NativeWindow, core: &HostCore) {
    wait_for(window, |_| core.state.session.lock().unwrap().is_none());
    let until = std::time::Instant::now() + Duration::from_millis(100);
    wait_for(window, |_| std::time::Instant::now() > until);
}

fn tray_lock(window: &mut NativeWindow) {
    window.event(&PlatformEvent::Shell(ShellEvent::TrayLock));
    window.runtime.view_mut().update().unwrap();
}

#[test]
fn a_password_typed_straight_after_locking_still_signs_in() {
    #[cfg(target_os = "linux")]
    if run_in_test_wallet() {
        return;
    }
    let dir = TempDataDir::new("lock-once");
    let Opened {
        core,
        mut window,
        session: _session,
        password,
        ..
    } = unlocked_window(&dir);

    tray_lock(&mut window);
    enter(&mut window, "master-password", &password);
    settle(&mut window, &core);
    sesame_app::application::lifecycle::unlock_vault_in_state(
        &core.state,
        &core.presence,
        core.as_ref(),
        password.clone(),
    )
    .unwrap();
    LatticeVaultHost::new(core.clone()).lock();
    settle(&mut window, &core);
    click(&mut window, "unlock-vault");
    wait_for(&mut window, |w| w.runtime.program.page().is_some());

    let live = AtomicBool::new(true);
    std::thread::scope(|scope| {
        let (entered, started) = std::sync::mpsc::channel();
        let (release, resume) = std::sync::mpsc::channel::<()>();
        let (core, live) = (&core, &live);
        let working = scope.spawn(move || {
            core.write_session(&|| live.load(Ordering::Acquire), |_| {
                entered.send(()).unwrap();
                resume.recv().unwrap();
                Ok(())
            })
        });
        started.recv().unwrap();
        tray_lock(&mut window);
        live.store(false, Ordering::Release);
        enter(&mut window, "master-password", &password);
        release.send(()).unwrap();
        assert!(working.join().unwrap().is_err());
    });
    settle(&mut window, &core);
    click(&mut window, "unlock-vault");
    std::thread::sleep(Duration::from_millis(40));
    tray_lock(&mut window);
    enter(&mut window, "master-password", &password);
    settle(&mut window, &core);
    click(&mut window, "unlock-vault");
    wait_for(&mut window, |w| w.runtime.program.page().is_some());

    let cancelled = std::cell::Cell::new(true);
    assert!(
        core.write_session(&|| cancelled.replace(false), |_| Ok(()))
            .is_err()
    );
    assert!(window.runtime.advance(Duration::ZERO).session_reset);
}

#[test]
fn a_job_that_waited_through_a_lock_leaves_the_next_password_alone() {
    #[cfg(target_os = "linux")]
    if run_in_test_wallet() {
        return;
    }
    let dir = TempDataDir::new("lock-behind-a-job");
    let Opened {
        core,
        mut window,
        session: _session,
        password,
        ..
    } = unlocked_window(&dir);

    std::thread::scope(|scope| {
        let (entered, started) = std::sync::mpsc::channel();
        let (release, resume) = std::sync::mpsc::channel::<()>();
        let core = &core;
        scope.spawn(move || {
            core.write_session(&|| true, |_| {
                entered.send(()).unwrap();
                resume.recv().unwrap();
                Ok(())
            })
        });
        started.recv().unwrap();
        click(&mut window, "nav-authenticator");
        std::thread::sleep(Duration::from_millis(100));
        tray_lock(&mut window);
        wait_for(&mut window, |_| {
            core.state.session.lock().unwrap().is_none()
        });
        enter(&mut window, "master-password", &password);
        release.send(()).unwrap();
    });
    wait_for(&mut window, |_| !core.state.has_closed());
    settle(&mut window, &core);
    click(&mut window, "unlock-vault");
    wait_for(&mut window, |w| w.runtime.program.page().is_some());
}

#[test]
fn a_lock_from_elsewhere_still_clears_the_window() {
    #[cfg(target_os = "linux")]
    if run_in_test_wallet() {
        return;
    }
    let dir = TempDataDir::new("lock-elsewhere");
    let Opened {
        core,
        mut window,
        session: _session,
        ..
    } = unlocked_window(&dir);
    sesame_app::application::lifecycle::lock_if_unlocked(&core.state, core.as_ref()).unwrap();
    assert!(window.runtime.advance(Duration::ZERO).session_reset);
    assert!(window.runtime.program.page().is_none());
}

#[test]
fn a_lock_still_reaches_a_window_that_was_reset_by_another_event() {
    #[cfg(target_os = "linux")]
    if run_in_test_wallet() {
        return;
    }
    let dir = TempDataDir::new("lock-again");
    let Opened {
        core,
        mut window,
        session: _session,
        password,
        ..
    } = unlocked_window(&dir);
    for event in [
        PlatformEvent::Shell(ShellEvent::QuickAccess),
        PlatformEvent::Focus(true),
    ] {
        LatticeVaultHost::new(core.clone()).lock();
        assert!(core.state.session.lock().unwrap().is_none());
        assert!(window.event(&event).session_reset);
        assert!(window.runtime.program.page().is_none());
        window.runtime.view_mut().update().unwrap();
        enter(&mut window, "master-password", &password);
        click(&mut window, "unlock-vault");
        wait_for(&mut window, |w| w.runtime.program.page().is_some());
    }
    LatticeVaultHost::new(core.clone()).lock();
    assert!(window.runtime.advance(Duration::ZERO).session_reset);
    assert!(window.runtime.program.page().is_none());
}
