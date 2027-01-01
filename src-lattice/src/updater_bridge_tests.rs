use super::*;
use crate::paths::AppPaths;
use crate::tests::test_profile::TempDataDir;
use std::cell::Cell;

const NEW: &str = "9.9.9";

fn finish(
    core: &HostCore,
    token: &Weak<()>,
    live: &dyn Fn() -> bool,
    newest: Result<Option<&str>, &str>,
    install: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    let newest = newest
        .map(|version| version.map(String::from))
        .map_err(String::from);
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(update(core, token, live).finish(async { newest }, install))
}

fn update<'a>(core: &'a HostCore, token: &'a Weak<()>, live: &'a dyn Fn() -> bool) -> Update<'a> {
    Update {
        core,
        token,
        installed: "1.0.0",
        version: NEW,
        live,
        report: &|_| (),
    }
}

#[test]
fn only_the_newest_release_that_is_still_wanted_is_installed() {
    let dir = TempDataDir::new("update-refused");
    let core = HostCore::new(AppPaths::from_data_dir(dir.0.clone()));
    let wanted = Arc::new(());
    let token = Arc::downgrade(&wanted);
    let installs = Cell::new(0);
    let attempt = |newest, live: &dyn Fn() -> bool, result: Result<(), String>| {
        installs.set(0);
        let install = || {
            assert_eq!(token.strong_count(), 2);
            installs.set(installs.get() + 1);
            result
        };
        (finish(&core, &token, live, newest, install), installs.get())
    };
    let refused = |reason: &str| (Err(reason.to_owned()), 0);
    let yes = || true;
    for newest in [None, Some("9.9.8"), Some("9.9.10")] {
        assert_eq!(attempt(Ok(newest), &yes, Ok(())), refused(REJECTED));
    }
    assert_eq!(attempt(Err("No."), &yes, Ok(())), refused("No."));
    assert_eq!(attempt(Ok(Some(NEW)), &|| false, Ok(())), refused(REJECTED));
    let full = || Err("Full.".into());
    assert_eq!(attempt(Ok(Some(NEW)), &yes, full()), (full(), 1));
    assert_eq!(attempt(Ok(Some(NEW)), &yes, Ok(())), (Ok(()), 1));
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
    );
    assert_eq!(finished, Err(CANCELLED.into()));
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

#[cfg(target_os = "linux")]
mod on_linux {
    use super::*;
    use crate::quick_window::approvals::{shows, unlocked_window};
    use crate::tests::test_profile::run_in_test_wallet;
    use crate::tests::test_window::{click, enter, node};
    use latticeui::platform::App;
    use sesame_native_ui::{Msg, Window};
    use std::time::{Duration, Instant};

    const INSTALLED: &str = "Sesame 9.9.9 is installed. Quit and reopen Sesame to use it.";

    fn run(window: &mut Window, until: impl Fn(&Window) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            assert!(!window.tick(Instant::now()).close);
            window.runtime.view_mut().update().unwrap();
            if until(window) {
                return;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn start_a_draft(window: &mut Window) {
        click(window, "account-0");
        click(window, "edit-login");
        enter(window, "login-title", "Fictional draft");
    }

    #[test]
    fn a_closed_password_prompt_leaves_the_vault_and_the_draft_open() {
        if run_in_test_wallet() {
            return;
        }
        let dir = TempDataDir::new("update-declined");
        let mut opened = unlocked_window(&dir);
        let core = opened.core.clone();
        let window = &mut opened.window;
        start_a_draft(window);
        let wanted = Arc::new(());
        let token = Arc::downgrade(&wanted);
        let closed = || Err(CANCELLED.into());
        let finished = finish(&core, &token, &|| true, Ok(Some(NEW)), closed);
        assert_eq!(finished, Err(CANCELLED.into()));
        let later = Instant::now() + Duration::from_millis(300);
        run(window, |_| Instant::now() > later);
        assert!(core.opened().is_some());
        assert!(window.runtime.program.editing());
        assert!(!shows(window, INSTALLED));
    }

    #[test]
    fn an_installed_update_leaves_the_draft_open_and_is_shown_after_a_lock() {
        if run_in_test_wallet() {
            return;
        }
        let dir = TempDataDir::new("update-installed");
        let mut opened = unlocked_window(&dir);
        let core = opened.core.clone();
        let window = &mut opened.window;
        start_a_draft(window);
        let wanted = Arc::new(());
        let token = Arc::downgrade(&wanted);
        let finished = finish(&core, &token, &|| true, Ok(Some(NEW)), || Ok(()));
        assert_eq!(finished, Ok(()));
        let update = update(&core, &token, &|| true);
        assert_eq!(update.installed(false), INSTALLED);
        run(window, |window| node(window, "sidebar-update").is_some());
        assert!(window.runtime.program.editing());
        assert!(core.opened().is_some());
        assert!(look(&core));
        window.runtime.sender().send(Msg::Lock).unwrap();
        run(window, |window| shows(window, INSTALLED));
    }

    #[test]
    fn an_update_installed_while_the_vault_locks_is_still_shown() {
        if run_in_test_wallet() {
            return;
        }
        let dir = TempDataDir::new("update-locked");
        let mut opened = unlocked_window(&dir);
        let core = opened.core.clone();
        let window = &mut opened.window;
        window.runtime.sender().send(Msg::Lock).unwrap();
        let wanted = Arc::new(());
        let token = Arc::downgrade(&wanted);
        update(&core, &token, &|| true).installed(false);
        run(window, |window| shows(window, INSTALLED));
    }
}
