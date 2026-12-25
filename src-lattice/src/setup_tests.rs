use super::{connect, sign_in::NativeSignIn, test_profile::*, test_window::*};
use latticeui::platform::session::{HostSession, HostState, Monitor};
use latticeui::secret::Secret;
use sesame_app::vault::random_id;
use sesame_lattice::host::{HostCore, LatticeVaultHost};
use sesame_lattice::paths::AppPaths;
use sesame_native_ui::backend::{Failure, PinChange, RecordVault, SignIn};
use sesame_native_ui::{Msg, Page, Window, load, stylist};
use std::sync::Arc;
use std::time::Duration;

fn open_window(dir: &TempDataDir, create: bool) -> (Window, HostSession, Arc<HostCore>) {
    let assets = load();
    let core = HostCore::new(AppPaths::from_data_dir(dir.0.clone()));
    let (monitor, session) = Monitor::from_host(HostState::Active);
    let mut window = connect(false, core.clone(), monitor, create)
        .window(stylist(assets.sheet, 1100., 820., false), assets.text);
    core.bind_reset_sender(window.runtime.reset_sender());
    window.runtime.view_mut().update().unwrap();
    (window, session, core)
}

fn displayed_kit(window: &Window) -> Secret {
    let doc = &window.runtime.view().doc;
    let mut kit = Secret::new();
    for part in doc
        .descendants(node(window, "setup-recovery-kit").unwrap())
        .into_iter()
        .filter_map(|n| doc.text(n))
    {
        kit.push_str(part);
    }
    assert_eq!(kit.len(), 29);
    kit
}

fn alert_says(window: &Window, words: &str) -> bool {
    let doc = &window.runtime.view().doc;
    node(window, "toast").is_some_and(|alert| {
        doc.descendants(alert)
            .into_iter()
            .any(|node| doc.text(node) == Some(words))
    })
}

fn settings(window: &mut Window) {
    window
        .runtime
        .sender()
        .send(Msg::Navigate(Page::Settings))
        .unwrap();
    window.runtime.advance(Duration::ZERO);
    window.runtime.view_mut().update().unwrap();
    click(window, "settings-tab-security");
    assert!(node(window, "settings-replace-recovery").is_none());
    assert!(node(window, "submit-change-password").is_none());
}

#[test]
fn create_resume_confirm_and_revoke_through_native_window() {
    #[cfg(target_os = "linux")]
    if run_in_test_wallet() {
        return;
    }
    let dir = TempDataDir::new("sign-in");
    let password = Secret::from(fictional_password());
    let old = {
        let (mut window, mut session, core) = open_window(&dir, true);
        click(&mut window, "setup-start");
        enter(&mut window, "setup-password", password.expose());
        enter(&mut window, "setup-confirm", password.expose());
        click(&mut window, "setup-create");
        wait_for(&mut window, |w| node(w, "setup-saved").is_some());
        assert!(window.runtime.program.page().is_none());
        let kit = displayed_kit(&window);
        session.notify(HostState::Blocked);
        session.notify(HostState::Active);
        assert!(window.runtime.advance(Duration::ZERO).session_reset);
        window.runtime.view_mut().update().unwrap();
        assert!(node(&window, "setup-recovery-kit").is_none());
        assert!(node(&window, "master-password").is_some());
        wait_for(&mut window, |_| {
            core.state.session.lock().unwrap().is_none()
        });
        kit
    };
    let kit = {
        let (mut w, _session, _core) = open_window(&dir, false);
        enter(&mut w, "master-password", password.expose());
        click(&mut w, "unlock-vault");
        wait_for(&mut w, |w| node(w, "setup-proof").is_some());
        assert!(w.runtime.program.page().is_none());
        click(&mut w, "setup-resume-recovery");
        wait_for(&mut w, |w| node(w, "setup-saved").is_some());
        let kit = displayed_kit(&w);
        assert_ne!(kit, old);
        click(&mut w, "setup-saved");
        assert!(node(&w, "setup-recovery-kit").is_none());
        enter(&mut w, "setup-proof", old.expose());
        click(&mut w, "setup-complete-recovery");
        wait_for(&mut w, |w| node(w, "setup-error").is_some());
        assert!(w.runtime.program.page().is_none());
        enter(&mut w, "setup-proof", kit.expose());
        click(&mut w, "setup-complete-recovery");
        wait_for(&mut w, |w| w.runtime.program.page() == Some(Page::Vault));
        settings(&mut w);
        click(&mut w, "open-pin");
        enter(&mut w, "device-password", password.expose());
        enter(&mut w, "device-pin", "135790");
        enter(&mut w, "device-confirm", "135791");
        click(&mut w, "save-device-pin");
        assert!(node(&w, "device-error").is_some());
        enter(&mut w, "device-confirm", "135790");
        click(&mut w, "save-device-pin");
        wait_for(&mut w, |w| alert_says(w, "PIN saved"));
        kit
    };
    {
        let (mut w, _session, _core) = open_window(&dir, false);
        click(&mut w, "unlock-method-pin");
        enter(&mut w, "unlock-pin", "135790");
        click(&mut w, "unlock-pin-submit");
        wait_for(&mut w, |w| w.runtime.program.page() == Some(Page::Vault));
        settings(&mut w);
        click(&mut w, "open-pin");
        enter(&mut w, "device-password", password.expose());
        click(&mut w, "save-device-pin");
        assert!(node(&w, "device-error").is_some());
        enter(&mut w, "device-recovery", kit.expose());
        click(&mut w, "save-device-pin");
        wait_for(&mut w, |w| node(w, "device-notice").is_some());
        assert!(node(&w, "device-notice").is_some());
    }
    let mut host = LatticeVaultHost::new(HostCore::new(AppPaths::from_data_dir(dir.0.clone())));
    assert!(host.unlock_pin("135790".into(), &|| true).is_err());
    assert!(host.refresh().is_err());
    host.unlock(password, &|| true).unwrap();
    host.lock();
    host.unlock_recovery(kit, &|| true).unwrap();
    host.lock();
}

#[test]
fn setup_and_pin_requests_require_live_authorized_state() {
    #[cfg(target_os = "linux")]
    if run_in_test_wallet() {
        return;
    }
    let dir = TempDataDir::new("sign-in-proof");
    let core = HostCore::new(AppPaths::from_data_dir(dir.0.clone()));
    let mut host = NativeSignIn(core.clone());
    let password = Secret::from(fictional_password());
    let set = |password: Secret, pin: &str| PinChange::Set {
        password,
        pin: pin.into(),
    };
    assert!(host.create(password.clone(), &|| false).is_err());
    assert!(!core.paths().vault_path().exists());
    let kit = host.create(password.clone(), &|| true).unwrap();
    assert!(host.create(password.clone(), &|| true).is_err());
    assert!(
        host.change_pin(set(password.clone(), "135790"), &|| true)
            .is_err()
    );
    assert!(host.confirm(kit.clone(), &|| false).is_err());
    host.confirm(kit.clone(), &|| true).unwrap();
    assert!(host.replace_pending_kit(&|| true).is_err());
    assert!(
        host.change_pin(set(password.clone(), "111111"), &|| true)
            .is_err()
    );
    assert!(
        host.change_pin(set(random_id().into(), "135790"), &|| true)
            .is_err()
    );
    assert!(
        host.change_pin(set(password.clone(), "135790"), &|| false)
            .is_err()
    );
    assert!(!host.pin_enabled().unwrap() && !host.pin_ready());
    host.change_pin(set(password.clone(), "135790"), &|| true)
        .unwrap();
    assert!(
        host.change_pin(set(password.clone(), "246802"), &|| true)
            .is_err()
    );
    assert!(
        host.change_pin(
            PinChange::Remove {
                password: password.clone(),
                kit: Secret::new()
            },
            &|| true
        )
        .is_err()
    );
    assert!(host.pin_enabled().unwrap() && host.pin_ready());
    let admitted = std::cell::Cell::new(false);
    assert!(matches!(
        host.change_pin(PinChange::Remove { password, kit }, &|| !admitted
            .replace(true)),
        Err(Failure::Conflict)
    ));
    assert!(core.state.session.lock().unwrap().is_none());
}

#[test]
fn cancellation_after_creation_preserves_only_a_pending_file() {
    #[cfg(target_os = "linux")]
    if run_in_test_wallet() {
        return;
    }
    let dir = TempDataDir::new("sign-in-cancel");
    let core = HostCore::new(AppPaths::from_data_dir(dir.0.clone()));
    let mut host = NativeSignIn(core.clone());
    let password = Secret::from(fictional_password());
    let admitted = std::cell::Cell::new(false);
    assert!(matches!(
        host.create(password.clone(), &|| !admitted.replace(true)),
        Err(Failure::Conflict)
    ));
    assert!(core.state.session.lock().unwrap().is_none());
    assert!(matches!(
        host.open(password, &|| true),
        Ok(sesame_native_ui::backend::Admission::NeedsKit)
    ));
}

#[test]
fn unavailable_device_history_cannot_report_successful_pin_setup() {
    #[cfg(target_os = "linux")]
    if run_in_test_wallet() {
        return;
    }
    let dir = TempDataDir::new("sign-in-history");
    let core = HostCore::new(AppPaths::from_data_dir(dir.0.clone()));
    let mut host = NativeSignIn(core.clone());
    let password = Secret::from(fictional_password());
    let kit = host.create(password.clone(), &|| true).unwrap();
    host.confirm(kit, &|| true).unwrap();
    let path = core.paths().pin_throttle_path();
    if path.exists() {
        std::fs::remove_file(&path).unwrap();
    }
    std::fs::create_dir(&path).unwrap();
    assert!(matches!(
        host.change_pin(
            PinChange::Set {
                password: password.clone(),
                pin: "135790".into()
            },
            &|| true
        ),
        Err(Failure::Storage)
    ));
    let mut reopened = LatticeVaultHost::new(HostCore::new(AppPaths::from_data_dir(dir.0.clone())));
    core.state.lock_for_lifecycle().unwrap();
    assert!(reopened.unlock_pin("135790".into(), &|| true).is_err());
    reopened.unlock(password, &|| true).unwrap();
    reopened.lock();
}

mod item_actions;
mod mixed_records;

#[test]
fn the_window_stays_out_of_screenshots_until_capture_is_allowed() {
    use sesame_native_ui::approval::Bridge;

    let dir = TempDataDir::new("capture");
    let paths = AppPaths::from_data_dir(dir.0.clone());
    let core = HostCore::new(paths.clone());
    assert_eq!(core.excluded_from_capture(), cfg!(windows));
    sesame_app::desktop_settings::set_screen_capture_allowed_at(
        &paths.desktop_settings_path(),
        true,
    )
    .unwrap();
    assert!(!core.excluded_from_capture());
}
