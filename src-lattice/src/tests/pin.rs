use super::fictional_password;
use super::{AppPaths, Failure, HostCore, LatticeVaultHost, RecordVault, TempDataDir};
use latticeui::platform::session::{HostState, Monitor};
use sesame_app::application::{self, DesktopEffects};
use sesame_app::vault::{SetUnlockPinRequest, random_id};
use sesame_native_ui::{Application, Window, load, stylist};
use std::cell::Cell;
use std::sync::Arc;
use std::time::Duration;
use zeroize::Zeroizing;

const PIN: &str = "135790";

struct Fixture {
    core: Arc<HostCore>,
    password: Zeroizing<String>,
    recovery: Zeroizing<String>,
    _dir: TempDataDir,
}

impl Fixture {
    fn new() -> Self {
        let dir = TempDataDir::new("pin").asking_for_password();
        let core = HostCore::new(AppPaths::from_data_dir(dir.0.clone()));
        let password = Zeroizing::new(fictional_password());
        let setup = application::unlock::create_vault_in_state(
            &core.state,
            core.as_ref(),
            password.clone(),
        )
        .unwrap();
        let recovery = Zeroizing::new(setup.recovery_kit);
        application::unlock::complete_recovery_setup_in_state(&core.state, recovery.clone())
            .unwrap();
        application::unlock::set_unlock_pin_in_state(
            &core.state,
            &core.presence,
            core.as_ref(),
            SetUnlockPinRequest {
                master_password: password.to_string(),
                pin: PIN.into(),
            },
        )
        .unwrap();
        core.state.lock_for_lifecycle().unwrap();
        Self {
            core,
            password,
            recovery,
            _dir: dir,
        }
    }

    fn restart(&self) -> LatticeVaultHost {
        LatticeVaultHost::new(HostCore::new(self.core.paths().clone()))
    }

    fn failures(&self) -> u32 {
        self.core
            .read_pin_throttle_state()
            .unwrap()
            .unwrap()
            .failures
    }
}

#[test]
fn pin_attempts_survive_restart_and_require_intact_device_state() {
    #[cfg(target_os = "linux")]
    if super::run_in_test_wallet() {
        return;
    }
    let fixture = Fixture::new();
    let mut host = fixture.restart();
    assert!(matches!(
        host.unlock_pin("invalid".into(), &|| true),
        Err(Failure::Storage)
    ));
    assert_eq!(fixture.failures(), 0);
    for failures in 1..=5 {
        let mut host = fixture.restart();
        assert!(matches!(
            host.unlock_pin("246801".into(), &|| true),
            Err(Failure::Denied)
        ));
        assert!(host.refresh().is_err());
        assert_eq!(fixture.failures(), failures);
    }
    assert!(matches!(
        fixture.restart().unlock_pin(PIN.into(), &|| true),
        Err(Failure::Said(text)) if text.starts_with("Too many incorrect PIN attempts.")
    ));
    assert_eq!(fixture.failures(), 5);
    let path = fixture.core.paths().pin_throttle_path();
    std::fs::write(&path, b"broken").unwrap();
    assert!(matches!(
        fixture.restart().unlock_pin(PIN.into(), &|| true),
        Err(Failure::Storage)
    ));
    std::fs::remove_file(path).unwrap();
    assert!(matches!(
        fixture.restart().unlock_pin(PIN.into(), &|| true),
        Err(Failure::Storage)
    ));
}

#[test]
fn cancelled_unlocks_leave_no_readable_session() {
    #[cfg(target_os = "linux")]
    if super::run_in_test_wallet() {
        return;
    }
    let fixture = Fixture::new();
    let mut host = fixture.restart();
    assert!(matches!(
        host.unlock_pin("246801".into(), &|| false),
        Err(Failure::Conflict)
    ));
    assert_eq!(fixture.failures(), 0);
    for method in ["password", "recovery", "pin"] {
        let mut host = fixture.restart();
        let admitted = Cell::new(false);
        let live = || !admitted.replace(true);
        let result = match method {
            "password" => host.unlock(fixture.password.as_str().into(), &live),
            "recovery" => host.unlock_recovery(fixture.recovery.as_str().into(), &live),
            _ => host.unlock_pin(PIN.into(), &live),
        };
        assert!(matches!(result, Err(Failure::Conflict)), "{method}");
        assert!(host.refresh().is_err(), "{method}");
    }
}

use super::test_window::*;

#[test]
fn a_pin_dropped_by_a_key_change_is_reported_as_off() {
    #[cfg(target_os = "linux")]
    if super::run_in_test_wallet() {
        return;
    }
    let fixture = Fixture::new();
    let mut host = LatticeVaultHost::new(fixture.core.clone());
    host.unlock(fixture.password.as_str().into(), &|| true)
        .unwrap();
    let shown = |host: &LatticeVaultHost| host.services().unwrap().unwrap().desktop.pin_enabled;
    assert_eq!(shown(&host), Some(true));
    let mut session = fixture.core.state.session.lock().unwrap();
    session.as_mut().unwrap().pin_wrap.take();
    drop(session);
    assert_eq!(shown(&host), Some(false));
}

fn submit_pin(window: &mut Window, pin: &str) {
    if node(window, "unlock-pin").is_none() {
        click(window, "unlock-method-pin");
    }
    enter(window, "unlock-pin", pin);
    click(window, "unlock-pin-submit");
    wait_for(window, |w| {
        ["unlock-error", "restore-result", "account-0"]
            .iter()
            .any(|id| node(w, id).is_some())
    });
}

#[test]
fn native_window_edits_locks_and_reopens_a_pin_vault() {
    #[cfg(target_os = "linux")]
    if super::run_in_test_wallet() {
        return;
    }
    let fixture = Fixture::new();
    let mut host = fixture.restart();
    host.unlock(fixture.password.as_str().into(), &|| true)
        .unwrap();
    let core = host.core().clone();
    let secret = Zeroizing::new(random_id());
    let login = sesame_app::test_support::login_input(None, "https://northwind.example", &secret);
    core.presence
        .grant_with_password_in(&core.state, &fixture.password)
        .unwrap();
    let saved =
        application::logins::save_login_in_state(&core.state, &core.presence, login).unwrap();
    let assets = load();
    let (monitor, mut session) = Monitor::from_host(HostState::Active);
    let mut window = Application::locked_records(false, host, monitor)
        .window(stylist(assets.sheet, 1100., 750., false), assets.text);
    core.bind_reset_sender(window.runtime.reset_sender());
    window.runtime.view_mut().update().unwrap();
    let locked = || application::records::vault_snapshot_in_state(&core.state).is_err();
    assert!(locked());
    submit_pin(&mut window, "246801");
    assert!(locked());
    assert_eq!(fixture.failures(), 1);
    assert_eq!(window.runtime.program.entry_count(), 0);
    submit_pin(&mut window, PIN);
    assert_eq!(fixture.failures(), 0);
    click(&mut window, "account-0");
    click(&mut window, "edit-login");
    enter(&mut window, "login-title", "Harbor Library");
    click(&mut window, "save-login");
    wait_for(&mut window, |w| !w.runtime.program.saving());
    assert_eq!(
        window.runtime.program.selected_title(),
        Some("Harbor Library")
    );
    session.notify(HostState::Blocked);
    session.notify(HostState::Active);
    assert!(window.runtime.advance(Duration::ZERO).session_reset);
    window.runtime.view_mut().update().unwrap();
    assert_eq!(window.runtime.program.entry_count(), 0);
    wait_for(&mut window, |_| locked());
    submit_pin(&mut window, PIN);
    click(&mut window, "account-0");
    assert_eq!(
        window.runtime.program.selected_title(),
        Some("Harbor Library")
    );
    assert!(
        application::logins::reveal_login_secret_in_state(&core.state, &core.presence, &saved.id)
            .is_err()
    );
    core.presence
        .grant_with_password_in(&core.state, &fixture.password)
        .unwrap();
    let actual =
        application::logins::reveal_login_secret_in_state(&core.state, &core.presence, &saved.id)
            .unwrap();
    assert!(actual.as_str() == secret.as_str());
}

#[test]
#[cfg(target_os = "linux")]
fn a_pin_whose_key_left_the_wallet_hands_over_to_the_master_password() {
    if super::run_in_test_wallet() {
        return;
    }
    let fixture = Fixture::new();
    let core = HostCore::new(fixture.core.paths().clone());
    let assets = load();
    let (monitor, _session) = Monitor::from_host(HostState::Active);
    let mut window =
        Application::locked_records(false, LatticeVaultHost::new(core.clone()), monitor)
            .window(stylist(assets.sheet, 1100., 750., false), assets.text);
    core.bind_reset_sender(window.runtime.reset_sender());
    window.runtime.view_mut().update().unwrap();
    let cleared = std::process::Command::new("secret-tool")
        .args(["clear", "application", "app.usesesame.desktop"])
        .args(["purpose", "device-protection-v1"])
        .status()
        .unwrap();
    assert!(cleared.success());
    submit_pin(&mut window, PIN);
    assert!(node(&window, "unlock-pin").is_none());
    enter(&mut window, "master-password", &fixture.password);
    click(&mut window, "unlock-vault");
    wait_for(&mut window, |_| {
        application::records::vault_snapshot_in_state(&core.state).is_ok()
    });
}

#[test]
fn unfinished_setup_never_enters_the_ordinary_vault() {
    #[cfg(target_os = "linux")]
    if super::run_in_test_wallet() {
        return;
    }
    let dir = TempDataDir::new("unfinished");
    let core = HostCore::new(AppPaths::from_data_dir(dir.0.clone()));
    let mut host = LatticeVaultHost::new(core.clone());
    let password = Zeroizing::new(fictional_password());
    let setup =
        application::unlock::create_vault_in_state(&core.state, core.as_ref(), password.clone())
            .unwrap();
    let _kit = Zeroizing::new(setup.recovery_kit);
    let refresh_denied = host.refresh().is_err();
    assert!(matches!(
        host.manage_folder(
            sesame_native_ui::backend::FolderOp::Create("Pending".into()),
            &|| true
        ),
        Err(Failure::Denied)
    ));
    assert!(host.search("Pending").is_err());
    assert!(
        application::records::vault_snapshot_in_state(&core.state)
            .unwrap()
            .folders
            .is_empty()
    );
    host.lock();
    assert!(host.unlock(password.as_str().into(), &|| true).is_err());
    assert!(refresh_denied);
    assert!(application::records::vault_snapshot_in_state(&core.state).is_err());
}
