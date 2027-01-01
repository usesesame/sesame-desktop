use super::login_session_tests::{FakeSession, TestBus};
use super::*;
use crate::test_profile::{TempDataDir, fictional_password, run_in_test_wallet};
use crate::test_window::{click, enter, node, wait_for};
use latticeui::platform::App;
use sesame_core::profile_lock::{PROFILE_IN_USE, ProfileLock};
use sesame_native_ui::{Msg, Page};
use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const VAULT: &[u8] = b"fictional vault saved by the current app";
const CHILD: &str = "SESAME_TEST_OWN_HOME";

fn in_own_home() -> Option<PathBuf> {
    in_own_home_on("unix:path=/nonexistent")
}

fn in_own_home_on(system_bus: &str) -> Option<PathBuf> {
    in_own_home_with(system_bus, "")
}

fn in_own_home_with(system_bus: &str, temporary: &str) -> Option<PathBuf> {
    if env::var_os(CHILD).is_some() {
        return Some(env::home_dir().unwrap());
    }
    let home = TempDataDir::new("home");
    for folder in ["runtime", "data"] {
        fs::create_dir(home.0.join(folder)).unwrap();
    }
    let finished = std::process::Command::new(env::current_exe().unwrap())
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", &home.0)
        .env("TMPDIR", home.0.join(temporary))
        .env("XDG_RUNTIME_DIR", home.0.join("runtime"))
        .env("XDG_DATA_HOME", home.0.join("data"))
        .env("DBUS_SYSTEM_BUS_ADDRESS", system_bus)
        .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent")
        .env(CHILD, "1")
        .current_dir(&home.0)
        .arg("--exact")
        .arg(std::thread::current().name().unwrap())
        .output()
        .unwrap();
    let output = String::from_utf8_lossy(&finished.stdout);
    assert!(
        finished.status.success() && output.contains("1 passed"),
        "{output}{}",
        String::from_utf8_lossy(&finished.stderr)
    );
    None
}

fn arguments<const N: usize>(args: [&str; N]) -> impl Iterator<Item = OsString> {
    args.map(OsString::from).into_iter()
}

fn profile_at(folder: &Path) -> AppPaths {
    fs::create_dir_all(folder).unwrap();
    let paths = AppPaths::from_data_dir(folder.to_path_buf());
    fs::write(paths.vault_path(), VAULT).unwrap();
    paths
}

fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

fn diagnostics(folder: &Path) -> String {
    let file = sesame_app::diagnostics::log::DIAGNOSTIC_FILE;
    fs::read_to_string(folder.join("logs").join(file)).unwrap()
}

fn copies(paths: &AppPaths) -> Vec<Vec<u8>> {
    fs::read_dir(paths.data_dir().join("backups"))
        .into_iter()
        .flatten()
        .map(|entry| fs::read(entry.unwrap().path()).unwrap())
        .collect()
}

#[test]
fn the_trial_refuses_every_way_into_the_installed_profile() {
    let Some(home) = in_own_home() else { return };
    let usual = home.join(".local/share").join(APP_IDENTIFIER);
    let chosen = home.join("data").join(APP_IDENTIFIER);
    let refused = |flag: &str, folder: &Path| {
        let parsed = parse_args(arguments([flag, folder.to_str().unwrap()])).unwrap();
        assert_eq!(preview(parsed), Err(NOT_APART.into()), "{flag} {folder:?}");
    };

    for installed in [&usual, &chosen] {
        let parent = installed.parent().unwrap();
        fs::create_dir_all(parent).unwrap();
        refused("--new-profile", installed);
        assert!(!installed.exists());
        let linked_parent = home.join("linked-parent");
        symlink(parent, &linked_parent).unwrap();
        refused("--new-profile", &linked_parent.join(APP_IDENTIFIER));
        assert!(!installed.exists());
        let elsewhere = home.join("elsewhere");
        symlink(&elsewhere, installed).unwrap();
        refused("--new-profile", &elsewhere);
        assert!(!elsewhere.exists());
        fs::remove_file(installed).unwrap();

        profile_at(installed);
        profile_at(&installed.join("backups/older"));
        fs::write(parent.join("vault.sesame"), VAULT).unwrap();
        let linked = home.join("linked");
        symlink(installed, &linked).unwrap();
        let linked_vault = home.join("linked-vault");
        fs::create_dir(&linked_vault).unwrap();
        symlink(
            installed.join("vault.sesame"),
            linked_vault.join("vault.sesame"),
        )
        .unwrap();
        let linked_backups = home.join("linked-backups");
        profile_at(&linked_backups);
        symlink(installed.join("backups"), linked_backups.join("backups")).unwrap();
        let relative = installed.strip_prefix(&home).unwrap();
        for folder in [
            installed.as_path(),
            &installed.join("backups/older"),
            &installed.join("backups/.."),
            parent,
            relative,
            &linked,
            &linked_parent.join(APP_IDENTIFIER),
            &linked_vault,
            &linked_backups,
        ] {
            refused("--data-dir", folder);
        }
        refused("--new-profile", &installed.join("new"));
        refused("--new-profile", &linked.join("new"));
        assert_eq!(names(installed), ["backups", "vault.sesame"]);
        for used in [linked, linked_parent, linked_vault.join("vault.sesame")] {
            fs::remove_file(used).unwrap();
        }
        fs::remove_dir(linked_vault).unwrap();
        fs::remove_dir_all(linked_backups).unwrap();

        let disk = home.join("disk");
        fs::rename(installed.join("backups"), &disk).unwrap();
        symlink(&disk, installed.join("backups")).unwrap();
        let copied = home.join("copied");
        profile_at(&copied);
        symlink(&disk, copied.join("backups")).unwrap();
        refused("--data-dir", &copied);
        assert_eq!(names(&disk), ["older"]);
        for used in [&copied, &disk] {
            fs::remove_dir_all(used).unwrap();
        }
        fs::remove_file(installed.join("backups")).unwrap();
    }

    let installed = profile_at(&usual);
    let backups = installed.data_dir().join("backups");
    fs::create_dir(&backups).unwrap();
    let trial = home.join(".local/share/sesame-lattice-trial");
    let own = profile_at(&trial.join("profile"));
    fs::write(trial.join(".trial"), b"").unwrap();
    symlink(&backups, own.data_dir().join("backups")).unwrap();
    let parsed = parse_args(arguments(["--trial"])).unwrap();
    assert_eq!(preview(parsed), Err(NOT_APART.into()));
    assert!(names(&backups).is_empty());

    let apart = home.join("fictional");
    let parsed = parse_args(arguments(["--new-profile", apart.to_str().unwrap()])).unwrap();
    let stopped = preview(parsed).unwrap_err();
    assert!(stopped.contains("Window failed"), "{stopped}");
    assert!(apart.is_dir());
}

#[test]
fn the_demo_refuses_a_temporary_folder_inside_the_installed_profile() {
    let inside = format!("data/{APP_IDENTIFIER}/backups");
    let Some(home) = in_own_home_with("unix:path=/nonexistent", &inside) else {
        return;
    };
    let installed = profile_at(&home.join("data").join(APP_IDENTIFIER));
    let backups = home.join(&inside);
    profile_at(&backups.join("older"));
    assert_eq!(env::temp_dir(), backups);
    let parsed = parse_args(arguments(["--demo"])).unwrap();
    assert_eq!(preview(parsed), Err(NOT_APART.into()));
    assert_eq!(names(installed.data_dir()), ["backups", "vault.sesame"]);
    assert_eq!(names(&backups), ["older"]);
    assert_eq!(names(&backups.join("older")), ["vault.sesame"]);
    for vault in [installed.vault_path(), backups.join("older/vault.sesame")] {
        assert_eq!(fs::read(vault).unwrap(), VAULT);
    }
}

fn shows(window: &Window, words: &str) -> bool {
    let doc = &window.runtime.view().doc;
    doc.descendants(doc.root())
        .into_iter()
        .any(|node| doc.text(node).is_some_and(|text| text.contains(words)))
}

fn reach(window: &mut Window, id: &str) {
    let until = Instant::now() + Duration::from_secs(20);
    while node(window, id).is_none() {
        assert!(Instant::now() < until, "missing {id}");
        std::thread::sleep(Duration::from_millis(5));
        window.runtime.advance(Duration::from_millis(5));
        window.runtime.view_mut().update().unwrap();
    }
}

fn settings_tab(window: &mut Window, tab: &str) {
    let settings = Msg::Navigate(Page::Settings);
    window.runtime.sender().send(settings).unwrap();
    wait_for(window, |window| node(window, tab).is_some());
    click(window, tab);
}

fn unlocked_demo(demo: &demo::Demo) -> (Window, HostSession, OpenProfile) {
    let (monitor, session) = Monitor::from_host(HostState::Active);
    let (mut window, _, profile) = open_demo(demo, None, monitor).unwrap();
    window.runtime.view_mut().update().unwrap();
    assert!(shows(&window, demo::HINT));
    enter(&mut window, "master-password", demo::PASSWORD);
    click(&mut window, "unlock-vault");
    wait_for(&mut window, |window| {
        window.runtime.program.page() == Some(Page::Vault)
    });
    (window, session, profile)
}

#[test]
fn the_demo_starts_with_no_outside_connection_and_website_icons_off() {
    if run_in_test_wallet() {
        return;
    }
    let demo = demo::Demo::open().unwrap();
    let (mut window, _session, _profile) = unlocked_demo(&demo);
    let runtime = names(Path::new(&env::var_os("XDG_RUNTIME_DIR").unwrap()));
    assert!(
        runtime.iter().all(|name| !name.contains("sesame")),
        "{runtime:?}"
    );
    settings_tab(&mut window, "settings-tab-general");
    assert!(shows(&window, "The system tray is unavailable."));
    assert!(shows(&window, "Unavailable for this vault."));
    let icons = node(&window, "toggle-website-icons").unwrap();
    let doc = &window.runtime.view().doc;
    let switch = doc.element(icons).unwrap();
    assert_eq!(switch.get_attr("aria-checked"), Some("false"));
}

fn internet_sockets() -> Vec<String> {
    let open: Vec<_> = fs::read_dir("/proc/self/fd")
        .unwrap()
        .filter_map(|entry| fs::read_link(entry.ok()?.path()).ok())
        .collect();
    ["tcp", "tcp6", "udp", "udp6"]
        .iter()
        .filter_map(|kind| fs::read_to_string(format!("/proc/self/net/{kind}")).ok())
        .flat_map(|table| table.lines().map(str::to_owned).collect::<Vec<_>>())
        .filter(|line| {
            line.split_whitespace()
                .nth(9)
                .is_some_and(|inode| open.contains(&format!("socket:[{inode}]").into()))
        })
        .collect()
}

#[test]
fn the_demo_never_goes_online_by_itself() {
    if run_in_test_wallet() {
        return;
    }
    let control = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    assert_eq!(internet_sockets().len(), 1);
    drop(control);
    let stop = AtomicBool::new(false);
    let seen = std::thread::scope(|scope| {
        let watcher = scope.spawn(|| {
            let mut seen = Vec::new();
            while !stop.load(Ordering::Acquire) {
                seen.extend(internet_sockets());
            }
            seen
        });
        let demo = demo::Demo::open().unwrap();
        let (mut window, _session, _profile) = unlocked_demo(&demo);
        for page in [
            Page::Authenticator,
            Page::Security,
            Page::Tools,
            Page::Backups,
            Page::Activity,
            Page::History,
            Page::Trash,
            Page::Settings,
            Page::Vault,
        ] {
            window.runtime.sender().send(Msg::Navigate(page)).unwrap();
            let until = Instant::now() + Duration::from_millis(200);
            wait_for(&mut window, |window| {
                window.runtime.program.page() == Some(page) && Instant::now() > until
            });
        }
        stop.store(true, Ordering::Release);
        watcher.join().unwrap()
    });
    assert!(seen.is_empty(), "{seen:?}");
}

#[test]
fn a_new_vault_in_the_demo_does_not_show_the_demo_password() {
    if run_in_test_wallet() {
        return;
    }
    let demo = demo::Demo::open().unwrap();
    let (mut window, _session, _profile) = unlocked_demo(&demo);
    settings_tab(&mut window, "settings-tab-data");
    click(&mut window, "delete-local-vault");
    enter(&mut window, "delete-vault-proof", demo::PASSWORD);
    click(&mut window, "confirm-delete-vault");
    reach(&mut window, "setup-create");
    let password = fictional_password();
    enter(&mut window, "setup-password", &password);
    enter(&mut window, "setup-confirm", &password);
    click(&mut window, "setup-create");
    wait_for(&mut window, |window| node(window, "setup-saved").is_some());
    click(&mut window, "setup-interrupt-recovery");
    reach(&mut window, "master-password");
    assert!(!shows(&window, demo::HINT));
}

#[test]
fn website_icons_share_the_cache_folder_of_the_current_app() {
    let Some(home) = in_own_home() else { return };
    let paths = AppPaths::installed().unwrap();
    assert_eq!(paths.data_dir(), home.join("data").join(APP_IDENTIFIER));
    assert_eq!(
        paths.website_icons_dir(),
        home.join(".cache")
            .join(APP_IDENTIFIER)
            .join("website-icons-v1")
    );
}

#[test]
fn the_installed_app_refuses_trial_arguments_before_it_touches_a_profile() {
    let Some(home) = in_own_home() else { return };
    let paths = profile_at(&home.join("data").join(APP_IDENTIFIER));
    for argument in [
        "--trial",
        "--demo",
        "--data-dir",
        "--new-profile",
        "--data-dir=fictional",
    ] {
        let refused = installed(arguments(["--minimized", argument, "fictional"])).unwrap_err();
        assert!(refused.contains("Start the trial instead"), "{refused}");
    }
    assert_eq!(names(paths.data_dir()), ["vault.sesame"]);
    for (argument, minimized, asks_for) in [
        ("--minimized", true, ActivationKind::Show),
        ("--quick-access", false, ActivationKind::QuickAccess),
        ("other", false, ActivationKind::Show),
    ] {
        let expected = Launch {
            minimized,
            asks_for,
        };
        assert_eq!(launch(arguments([argument])), Ok(expected));
    }
}

#[test]
fn the_installed_app_opens_the_profile_with_its_lock_and_a_copy() {
    let Some(home) = in_own_home() else { return };
    let paths = profile_at(&home.join("data").join(APP_IDENTIFIER));
    let other_app = ProfileLock::acquire(paths.data_dir()).unwrap();
    assert!(
        installed(arguments([]))
            .unwrap_err()
            .contains("Window failed")
    );
    assert_eq!(names(paths.data_dir()), ["profile.lock", "vault.sesame"]);
    drop(other_app);
    assert!(
        installed(arguments([]))
            .unwrap_err()
            .contains("Window failed")
    );
    assert!(paths.data_dir().join("logs").exists());
    assert_eq!(copies(&paths), [VAULT]);
    assert_eq!(fs::read(paths.vault_path()).unwrap(), VAULT);
}

#[test]
fn nothing_opens_the_profile_before_its_lock_and_copy() {
    let folder = TempDataDir::new("open-order");
    let paths = profile_at(&folder.0);
    let opening = || Opening {
        paths: paths.clone(),
        create: false,
        theme: None,
        integrations: false,
        unlock_hint: None,
        shell: None,
        #[cfg(feature = "test-bridge")]
        test: None,
    };
    let other_app = ProfileLock::acquire(paths.data_dir()).unwrap();
    let refused = open(opening(), || panic!("the profile is in use"));
    assert_eq!(refused.err().unwrap(), PROFILE_IN_USE);
    assert_eq!(names(paths.data_dir()), ["profile.lock", "vault.sesame"]);
    drop(other_app);

    let mut session = None;
    let (window, _, profile) = open(opening(), || {
        assert!(ProfileLock::acquire(paths.data_dir()).is_err());
        assert_eq!(copies(&paths), [VAULT]);
        assert!(!paths.data_dir().join("logs").exists());
        let (monitor, host) = Monitor::from_host(HostState::Active);
        session = Some(host);
        Ok((monitor, None))
    })
    .unwrap();
    assert!(ProfileLock::acquire(paths.data_dir()).is_err());
    drop((window, session, profile));
    assert!(ProfileLock::acquire(paths.data_dir()).is_ok());
}

#[test]
fn a_computer_without_a_login_session_opens_and_keeps_its_gate_open() {
    let Some(home) = in_own_home() else { return };
    let paths = profile_at(&home.join("fictional"));
    let (window, _, _profile) = open(
        Opening {
            paths,
            create: false,
            theme: None,
            integrations: false,
            unlock_hint: None,
            shell: None,
            #[cfg(feature = "test-bridge")]
            test: None,
        },
        session_monitor,
    )
    .unwrap();
    let monitor = window.session_monitor().unwrap();
    assert!(monitor.gate().generation().is_some());
    assert!(window.runtime.program.screen_lock_is_unwatched());
    let log = diagnostics(&home.join("fictional"));
    assert_eq!(log.matches("\"screen_lock_unwatched\"").count(), 1, "{log}");
    assert!(!log.contains("nonexistent"), "{log}");
}

#[test]
fn a_new_profile_logs_the_unwatched_screen_once_it_exists() {
    let folder = TempDataDir::new("unwatched");
    let paths = AppPaths::from_data_dir(folder.0.clone());
    let core = HostCore::new(paths.clone());
    core.record_unwatched_screen();
    assert!(names(&folder.0).is_empty());
    fs::write(paths.vault_path(), VAULT).unwrap();
    core.record_profile_created();
    let log = diagnostics(&folder.0);
    assert_eq!(log.matches("\"screen_lock_unwatched\"").count(), 1, "{log}");
}

#[test]
fn a_logind_the_bus_can_start_is_started_and_watched() {
    let services = TempDataDir::new("services");
    let started = env::var_os(CHILD)
        .is_none()
        .then(|| TestBus::starting_logind(&services.0));
    let address = started.as_ref().map_or("", |(bus, _)| bus.address());
    if in_own_home_on(address).is_none() {
        let (_bus, logind) = started.unwrap();
        drop(logind.join().unwrap());
        return;
    }
    let (monitor, unwatched) = session_monitor_at(Path::new("/nonexistent")).unwrap();
    assert!(unwatched.is_none());
    assert!(monitor.gate().generation().is_some());
}

#[test]
fn a_second_graphical_login_keeps_the_vault_closed() {
    let bus = env::var_os(CHILD)
        .is_none()
        .then(|| TestBus::with_logind([FakeSession::wayland(), FakeSession::wayland()]));
    let address = bus.as_ref().map_or("", |bus| bus.address());
    let Some(home) = in_own_home_on(address) else {
        return;
    };
    let paths = profile_at(&home.join("fictional"));
    let refused = open(
        Opening {
            paths: paths.clone(),
            create: false,
            theme: None,
            integrations: false,
            unlock_hint: None,
            shell: None,
            #[cfg(feature = "test-bridge")]
            test: None,
        },
        session_monitor,
    );
    let reason = refused.err().unwrap();
    assert!(
        reason.contains("can't tell when this computer locks. ambiguous graphical session"),
        "{reason}"
    );
    assert!(!paths.data_dir().join("logs").exists());
}

#[test]
fn starting_again_raises_the_window_that_cannot_open_the_vault() {
    let shell = DesktopShell::installed(
        env::current_exe().unwrap(),
        false,
        super::last_use::ComputerUse::default(),
    )
    .unwrap();
    let activator = shell.activator();
    drop(shell);
    let mut window = blocked_window(Theme::Light, "Fictional reason.".into(), &activator);
    assert_eq!(window.take_window_command(), None);
    activator.asked_for(ActivationKind::Show);
    window.runtime.advance(std::time::Duration::ZERO);
    assert_eq!(
        window.take_window_command(),
        Some(platform::WindowCommand::ShowAndFocus)
    );
}

#[test]
fn a_second_start_opens_what_it_was_asked_for_in_the_first() {
    use latticeui::css::sheet::Stylesheet;
    use latticeui::layout::FixedAdvance;
    use latticeui::ui::{Context, El, Program, Runtime, el};

    #[derive(Default)]
    struct Heard(Vec<Msg>);
    impl Program for Heard {
        type Msg = Msg;
        fn update(&mut self, message: Msg, _: &mut Context<Msg>) {
            self.0.push(message);
        }
        fn view(&self) -> El<Msg> {
            el("div")
        }
    }

    let Some(_home) = in_own_home() else { return };
    let style = stylist(Stylesheet::parse(""), 390., 800., false);
    let mut first = Runtime::new(Heard::default(), style, FixedAdvance);
    let activator = Activator::default();
    activator.aim_at(first.sender());
    let role = claim(ActivationKind::Show, &activator).unwrap();
    assert!(!matches!(role, SingleInstanceRole::Secondary));
    let elsewhere = Activator::default();
    for asks_for in [ActivationKind::QuickAccess, ActivationKind::Show] {
        let role = claim(asks_for, &elsewhere).unwrap();
        assert!(matches!(role, SingleInstanceRole::Secondary));
        let until = Instant::now() + Duration::from_secs(5);
        while first.program.0.is_empty() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
            first.advance(Duration::ZERO);
        }
        let heard = std::mem::take(&mut first.program.0);
        assert_eq!(heard.len(), 1);
        assert_eq!(
            matches!(heard[0], Msg::OpenQuick),
            asks_for == ActivationKind::QuickAccess
        );
    }
}
