use super::*;
use crate::paths::AppPaths;
use crate::quick_window::approvals::unlocked_window;
use crate::tests::test_profile::TempDataDir;
#[cfg(target_os = "linux")]
use crate::tests::test_profile::run_in_test_wallet;
use crate::tests::test_window::{click, enter, wait_for};
use latticeui::platform::App;
use std::cell::{Cell, RefCell};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const NEW: &str = "9.9.9";

fn finish(
    core: &HostCore,
    token: &Weak<()>,
    live: &dyn Fn() -> bool,
    newest: Result<Option<&str>, &str>,
    install: impl FnOnce() -> Result<(), String>,
    restart: impl FnOnce(),
) -> Result<(), String> {
    let newest = newest
        .map(|version| version.map(String::from))
        .map_err(String::from);
    let update = Update {
        core,
        token,
        installed: "1.0.0",
        version: NEW,
        live,
        report: &|_| (),
    };
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(update.finish(async { newest }, install, restart))
}

#[test]
fn only_the_newest_release_that_is_still_wanted_is_installed() {
    let dir = TempDataDir::new("update-refused");
    let core = HostCore::new(AppPaths::from_data_dir(dir.0.clone()));
    let wanted = Arc::new(());
    let token = Arc::downgrade(&wanted);
    let steps = RefCell::new(Vec::new());
    let attempt = |newest, live: &dyn Fn() -> bool, installs: Result<(), String>| {
        steps.borrow_mut().clear();
        let install = || {
            assert_eq!(token.strong_count(), 2);
            steps.borrow_mut().push("install");
            installs
        };
        let restart = || steps.borrow_mut().push("restart");
        let finished = finish(&core, &token, live, newest, install, restart);
        (finished, steps.borrow().clone())
    };
    let refused = |reason: &str| (Err(reason.to_owned()), vec![]);
    let yes = || true;
    for newest in [None, Some("9.9.8"), Some("9.9.10")] {
        assert_eq!(attempt(Ok(newest), &yes, Ok(())), refused(REJECTED));
    }
    assert_eq!(attempt(Err("No."), &yes, Ok(())), refused("No."));
    assert_eq!(attempt(Ok(Some(NEW)), &|| false, Ok(())), refused(REJECTED));
    assert_eq!(
        attempt(Ok(Some(NEW)), &yes, Err("Full.".into())),
        (Err("Full.".into()), vec!["install"])
    );
    assert_eq!(
        attempt(Ok(Some(NEW)), &yes, Ok(())),
        (Ok(()), vec!["install", "restart"])
    );
}

#[test]
fn an_update_cancelled_at_the_last_moment_is_not_installed() {
    let dir = TempDataDir::new("update-cancelled");
    let core = HostCore::new(AppPaths::from_data_dir(dir.0.clone()));
    let held = Arc::new(());
    let token = Arc::downgrade(&held);
    let wanted = Cell::new(Some(held));
    let cancelled_right_after_this = || wanted.take().is_some();
    let finished = finish(
        &core,
        &token,
        &cancelled_right_after_this,
        Ok(Some(NEW)),
        || panic!("installed a cancelled update"),
        || panic!("restarted after a cancelled update"),
    );
    assert_eq!(finished, Err(CANCELLED.into()));
}

#[test]
fn an_update_restarts_sesame_only_after_open_edits_are_closed() {
    #[cfg(target_os = "linux")]
    if run_in_test_wallet() {
        return;
    }
    restarts_after(|window| {
        click(window, "cancel-login");
        click(window, "discard");
    });
}

#[test]
fn an_update_restarts_sesame_when_the_vault_locks_over_open_edits() {
    #[cfg(target_os = "linux")]
    if run_in_test_wallet() {
        return;
    }
    restarts_after(|window| {
        let lock = sesame_native_ui::Msg::Lock;
        window.runtime.sender().send(lock).unwrap();
    });
}

fn restarts_after(close_edits: impl FnOnce(&mut sesame_native_ui::Window)) {
    let dir = TempDataDir::new("update-edits");
    let mut opened = unlocked_window(&dir);
    let core = opened.core.clone();
    let steps = Arc::new(Mutex::new(Vec::new()));
    let taken = || steps.lock().unwrap().clone();
    let (begin, begun) = std::sync::mpsc::channel::<()>();
    let worker = {
        let (core, steps) = (core.clone(), steps.clone());
        std::thread::spawn(move || {
            let wanted = Arc::new(());
            let install = || {
                begun.recv().unwrap();
                steps.lock().unwrap().push("install");
                Ok(())
            };
            let restart = || steps.lock().unwrap().push("restart");
            let token = Arc::downgrade(&wanted);
            finish(&core, &token, &|| true, Ok(Some(NEW)), install, restart)
        })
    };
    let window = &mut opened.window;
    click(window, "account-0");
    click(window, "edit-login");
    enter(window, "login-title", "Fictional draft");
    wait_for(window, |_| core.background.is_editing());
    begin.send(()).unwrap();
    wait_for(window, |_| taken() == ["install"]);
    let later = Instant::now() + Duration::from_millis(500);
    while Instant::now() < later {
        assert!(!window.tick(Instant::now()).close);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(window.runtime.program.editing());
    assert_eq!(taken(), ["install"]);

    close_edits(window);
    let deadline = Instant::now() + Duration::from_secs(5);
    while !window.tick(Instant::now()).close {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(worker.join().unwrap(), Ok(()));
    assert_eq!(taken(), ["install", "restart"]);
    assert!(window.runtime.program.page().is_none());
}

#[test]
fn a_download_reports_each_percent_once() {
    let seen = std::cell::RefCell::new(Vec::new());
    let report = |progress: UpdateProgress| seen.borrow_mut().push(progress);
    let received = each_percent("9.9.9", 1000, &report);
    for bytes in [0, 4, 9, 10, 500, 505, 1000] {
        received(bytes);
    }
    let steps: Vec<_> = seen.borrow().iter().map(|seen| seen.step).collect();
    assert_eq!(steps, [0, 1, 50, 100].map(UpdateStep::Downloading));
    assert_eq!(seen.borrow()[0].version, "9.9.9");
}
