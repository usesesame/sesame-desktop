use std::env;
#[cfg(any(target_os = "linux", windows))]
use std::io::Write;
use std::path::PathBuf;

#[cfg(target_os = "linux")]
use latticeui::platform::session::HostState;
#[cfg(any(target_os = "linux", windows))]
use latticeui::platform::session::{HostSession, Monitor};
#[cfg(any(target_os = "linux", windows))]
use latticeui::platform::shell::{ActivationKind, ShellError, SingleInstance, SingleInstanceRole};
use latticeui::platform::{self, WindowOptions};
use sesame_lattice::edition;
#[cfg(any(target_os = "linux", windows))]
use sesame_lattice::host::HostCore;
use sesame_lattice::paths::{APP_IDENTIFIER, AppPaths};
#[cfg(any(target_os = "linux", windows))]
use sesame_lattice::profile::OpenProfile;

use sesame_native_ui::remembered::Theme;
#[cfg(any(target_os = "linux", windows))]
use sesame_native_ui::shell_bridge::{Activator, DesktopShell};
use sesame_native_ui::{Application, Desktop, Window, load, stylist};

#[cfg(any(target_os = "linux", windows))]
mod last_use;
#[cfg(all(test, target_os = "linux"))]
mod last_use_tests;
#[cfg(target_os = "linux")]
mod login_session;
#[cfg(all(test, target_os = "linux"))]
mod login_session_tests;
#[cfg(all(test, target_os = "linux"))]
mod own_home_tests;
#[cfg(any(target_os = "linux", windows))]
mod trial;

#[cfg(any(target_os = "linux", windows))]
const NOT_APART: &str = "Choose a folder that is separate from the installed Sesame profile.";
#[cfg(any(target_os = "linux", windows))]
type Profile = OpenProfile;
#[cfg(not(any(target_os = "linux", windows)))]
type Profile = std::convert::Infallible;

const PREVIEW_ID: &str = "app.usesesame.desktop.preview";
const WINDOW_CLASS: &str = "Sesame";
const WIDTH: u32 = 1280;
const HEIGHT: u32 = 820;

struct LaunchConfig {
    data_dir: Option<PathBuf>,
    theme: Option<Theme>,
    demo: bool,
    trial: bool,
    integrations: bool,
    create: bool,
    start_minimized: bool,
}

fn parse_args(mut args: impl Iterator<Item = std::ffi::OsString>) -> Result<LaunchConfig, String> {
    let mut config = LaunchConfig {
        data_dir: None,
        theme: None,
        demo: false,
        trial: false,
        integrations: false,
        create: false,
        start_minimized: false,
    };
    while let Some(arg) = args.next() {
        let Some(text) = arg.to_str() else {
            return Err("Arguments must be valid UTF-8.".into());
        };
        match text {
            "--data-dir" | "--new-profile" => {
                config.create = text == "--new-profile";
                let value = args
                    .next()
                    .ok_or_else(|| "Expected a profile directory.".to_string())?;
                if value.is_empty()
                    || value.as_encoded_bytes().starts_with(b"--")
                    || config.data_dir.is_some()
                {
                    return Err("Supply one profile directory.".into());
                }
                config.data_dir = Some(PathBuf::from(value));
            }
            "--theme" => {
                let value = args
                    .next()
                    .ok_or_else(|| "Expected light, dark, or system after --theme.".to_string())?;
                config.theme = match value.to_str() {
                    Some("light") => Some(Theme::Light),
                    Some("dark") => Some(Theme::Dark),
                    Some("system") => Some(Theme::System),
                    _ => return Err("Theme must be light, dark, or system.".into()),
                };
            }
            "--integrations" => config.integrations = true,
            "--demo" => config.demo = true,
            "--trial" if !config.trial => config.trial = true,
            "--minimized" => config.start_minimized = true,
            _ => return Err("Unknown preview argument.".into()),
        }
    }
    if [config.demo, config.trial, config.data_dir.is_some()]
        .into_iter()
        .filter(|mode| *mode)
        .count()
        != 1
    {
        return Err("Choose --demo, --trial, --new-profile or --data-dir.".into());
    }
    if config.integrations && !config.trial {
        return Err("Use --integrations with --trial.".into());
    }
    Ok(config)
}

#[cfg(any(target_os = "linux", windows))]
fn create_profile(path: &std::path::Path) -> Result<(), String> {
    #[cfg_attr(windows, allow(unused_mut))]
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder
        .create(path)
        .map_err(|_| "Choose a new folder name in an existing directory.".into())
}

#[cfg(any(target_os = "linux", windows))]
struct Opening {
    paths: AppPaths,
    create: bool,
    theme: Option<Theme>,
    integrations: bool,
    shell: Option<DesktopShell>,
    #[cfg(feature = "test-bridge")]
    test: Option<crate::test_bridge::Test>,
}

#[cfg(any(target_os = "linux", windows))]
type ScreenLock = (Monitor, Option<HostSession>);

#[cfg(target_os = "linux")]
fn session_monitor() -> Result<ScreenLock, String> {
    session_monitor_at(std::path::Path::new(login_session::SYSTEMD))
}

#[cfg(target_os = "linux")]
fn session_monitor_at(systemd: &std::path::Path) -> Result<ScreenLock, String> {
    let watched = login_session::watch(Monitor::system_or_user_display, |may_start| {
        login_session::search(login_session::SystemLogind::connect(systemd), may_start)
    })
    .map_err(cannot_watch)?;
    Ok(watched.map_or_else(
        || {
            let (monitor, unwatched) = Monitor::from_host(HostState::Active);
            (monitor, Some(unwatched))
        },
        |monitor| (monitor, None),
    ))
}

#[cfg(windows)]
fn session_monitor() -> Result<ScreenLock, String> {
    Monitor::system()
        .map(|monitor| (monitor, None))
        .map_err(cannot_watch)
}

#[cfg(any(target_os = "linux", windows))]
fn cannot_watch(error: impl std::fmt::Display) -> String {
    format!("Sesame can't tell when this computer locks. {error}")
}

#[cfg(any(target_os = "linux", windows))]
fn open(
    opening: Opening,
    monitor: impl FnOnce() -> Result<ScreenLock, String>,
) -> Result<(Window, Theme, OpenProfile), String> {
    let profile = OpenProfile::open(&opening.paths)?;
    let (monitor, unwatched) = monitor()?;
    sesame_lattice::diagnostics::start(&opening.paths);
    let core = HostCore::new(opening.paths);
    let remembered = core.remembered();
    let theme = opening.theme.unwrap_or(remembered.theme);
    let dark = theme == Theme::Dark;
    let keeper = core.clone();
    let mut app = super::connect(dark, core.clone(), monitor, opening.create)
        .remembering(remembered, move |choice| keeper.remember(choice));
    if let Some(session) = unwatched {
        core.record_unwatched_screen();
        let _ = writeln!(std::io::stderr(), "screen_lock_unwatched");
        app = app.without_screen_lock(session);
    }
    if let Some(shell) = opening.shell {
        app = app.with_shell_host(shell);
    }
    let mut window = window_for(app, dark);
    window.bind_broker(core.clone());
    if opening.integrations {
        core.start_integrations(window.runtime.sender())?;
    }
    #[cfg(feature = "test-bridge")]
    if let Some(test) = opening.test {
        test.start(core)?;
    }
    Ok((window, theme, profile))
}

fn show(
    _profile: Option<Profile>,
    mut window: Window,
    theme: Theme,
    app_id: &str,
    minimized: bool,
) -> Result<(), String> {
    window.follow_system = theme == Theme::System;
    window.frame_log = env::var_os("LATTICE_FRAME_LOG").is_some();
    window.runtime.view_mut().accessibility("Sesame", true);
    let options = WindowOptions {
        title: "Sesame".into(),
        app_id: app_id.into(),
        width: WIDTH,
        height: HEIGHT,
        start_minimized: minimized,
        panel: false,
    };
    platform::run(options, &mut window).map_err(|error| format!("Window failed: {error}"))
}

fn window_for(app: Application, dark: bool) -> Window {
    let loaded = load();
    let stylist = stylist(loaded.sheet, WIDTH as f32, HEIGHT as f32, dark);
    app.window(stylist, loaded.text)
}

#[cfg(any(target_os = "linux", windows))]
fn blocked_window(theme: Theme, reason: String, activator: &Activator) -> Window {
    let dark = theme == Theme::Dark;
    let window = window_for(Application::new(Desktop::blocked(dark, reason)), dark);
    activator.aim_at(window.runtime.sender());
    window
}

#[cfg(any(target_os = "linux", windows))]
const TRIAL_ARGUMENTS: [&str; 4] = ["--trial", "--demo", "--data-dir", "--new-profile"];

#[cfg(any(target_os = "linux", windows))]
#[derive(Debug, PartialEq, Eq)]
struct Launch {
    minimized: bool,
    asks_for: ActivationKind,
}

#[cfg(any(target_os = "linux", windows))]
fn launch(args: impl Iterator<Item = std::ffi::OsString>) -> Result<Launch, String> {
    let mut launch = Launch {
        minimized: false,
        asks_for: ActivationKind::Show,
    };
    for arg in args {
        let text = arg.to_string_lossy();
        let name = text.split('=').next().unwrap_or_default();
        if TRIAL_ARGUMENTS.contains(&name) {
            return Err(format!(
                "This is the installed Sesame app, so it can't use {name}. Start the trial instead."
            ));
        }
        match text.as_ref() {
            "--minimized" => launch.minimized = true,
            "--quick-access" => launch.asks_for = ActivationKind::QuickAccess,
            _ => {}
        }
    }
    Ok(launch)
}

#[cfg(not(any(target_os = "linux", windows)))]
fn installed(_: impl Iterator<Item = std::ffi::OsString>) -> Result<(), String> {
    Err("Sesame runs on Windows and Linux.".into())
}

#[cfg(any(target_os = "linux", windows))]
fn claim(
    asks_for: ActivationKind,
    activator: &Activator,
) -> Result<SingleInstanceRole, ShellError> {
    let running = activator.clone();
    SingleInstance::acquire_default(APP_IDENTIFIER, asks_for, move |kind| {
        running.asked_for(kind);
    })
}

#[cfg(any(target_os = "linux", windows))]
fn installed(args: impl Iterator<Item = std::ffi::OsString>) -> Result<(), String> {
    #[cfg(feature = "test-bridge")]
    let test = crate::test_bridge::Test::from_environment(env::args_os().skip(1))?;
    let Launch {
        minimized,
        asks_for,
    } = launch(args)?;
    let shell = DesktopShell::installed(
        edition::startup_executable()?,
        minimized,
        last_use::ComputerUse::default(),
    )?;
    #[cfg(windows)]
    let shell = shell.with_system_startup(sesame_lattice::startup::WindowsStartup::default());
    let activator = shell.activator();
    let instance = claim(asks_for, &activator);
    if matches!(instance, Ok(SingleInstanceRole::Secondary)) {
        return Ok(());
    }
    #[cfg(feature = "test-bridge")]
    let paths = test.paths();
    #[cfg(not(feature = "test-bridge"))]
    let paths = AppPaths::installed();
    let opened = paths.and_then(|paths| {
        sesame_core::platform::create_private_dir(paths.data_dir())
            .map_err(|_| "Sesame couldn't open its data folder. Check its permissions.")?;
        open(
            Opening {
                create: !paths.vault_path().try_exists().unwrap_or(true),
                paths,
                theme: None,
                integrations: true,
                shell: Some(shell),
                #[cfg(feature = "test-bridge")]
                test: Some(test),
            },
            session_monitor,
        )
    });
    match opened {
        Ok((window, theme, profile)) => show(Some(profile), window, theme, WINDOW_CLASS, minimized),
        Err(reason) => show(
            None,
            blocked_window(Theme::System, reason, &activator),
            Theme::System,
            WINDOW_CLASS,
            false,
        ),
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
fn preview(config: LaunchConfig) -> Result<(), String> {
    if !config.demo {
        return Err("OS session monitoring requires Windows or Linux.".into());
    }
    preview_demo(config)
}

fn preview_demo(config: LaunchConfig) -> Result<(), String> {
    let theme = config.theme.unwrap_or_default();
    let dark = theme == Theme::Dark;
    let desktop = Desktop::new(dark).with_site_images(preview_images());
    let window = window_for(Application::new(desktop), dark);
    show(None, window, theme, PREVIEW_ID, config.start_minimized)
}

fn preview_images() -> sesame_native_ui::SiteImages {
    let folder = env::current_exe()
        .ok()
        .and_then(|program| Some(program.parent()?.join("demo-icons")));
    let Some(files) = folder.and_then(|folder| folder.read_dir().ok()) else {
        return Default::default();
    };
    files
        .flatten()
        .take(64)
        .filter_map(|file| {
            let path = file.path();
            let host = path.file_name()?.to_str()?.strip_suffix(".txt")?;
            if file.metadata().ok()?.len() > 32 * 1024 {
                return None;
            }
            let lines = std::fs::read_to_string(&path).ok()?;
            Some((host.to_owned(), sesame_native_ui::drawn_icon(&lines)?))
        })
        .collect()
}

#[cfg(any(target_os = "linux", windows))]
fn preview(config: LaunchConfig) -> Result<(), String> {
    if config.demo {
        return preview_demo(config);
    }
    let trial = config.trial.then(trial::Trial::open).transpose()?;
    let (paths, create) = if let Some(trial) = &trial {
        if !trial.paths.is_apart_from_the_installed_profile() {
            return Err(NOT_APART.into());
        }
        (trial.paths.clone(), trial.create)
    } else {
        let paths = AppPaths::from_data_dir(config.data_dir.ok_or("Choose a trial folder.")?);
        if !paths.is_apart_from_the_installed_profile() {
            return Err(NOT_APART.into());
        }
        if config.create {
            create_profile(paths.data_dir())?;
        } else if !paths.vault_path().is_file() {
            return Err("Choose a disposable directory containing vault.sesame.".into());
        }
        (paths, config.create)
    };
    let shell = config
        .trial
        .then(|| {
            DesktopShell::trial(
                PREVIEW_ID,
                config.start_minimized,
                last_use::ComputerUse::default(),
            )
        })
        .transpose()?;
    let (window, theme, profile) = open(
        Opening {
            paths,
            create,
            theme: config.theme,
            integrations: config.integrations,
            shell,
            #[cfg(feature = "test-bridge")]
            test: None,
        },
        session_monitor,
    )?;
    show(
        Some(profile),
        window,
        theme,
        PREVIEW_ID,
        config.start_minimized,
    )
}

pub fn run() -> Result<(), String> {
    if env::args_os().len() == 2 && env::args_os().nth(1).is_some_and(|a| a == "--quick-window") {
        return sesame_lattice::quick_window::run();
    }
    if edition::INSTALLED {
        installed(env::args_os().skip(1))
    } else {
        preview(parse_args(env::args_os().skip(1))?)
    }
}

#[test]
fn preview_requires_an_unambiguous_profile() {
    assert_ne!(PREVIEW_ID, sesame_lattice::paths::APP_IDENTIFIER);
    let parse = |args: &[&str]| parse_args(args.iter().map(std::ffi::OsString::from));
    assert!(parse(&["--demo"]).is_ok());
    assert!(parse(&["--trial"]).is_ok());
    assert!(parse(&["--new-profile", "fictional"]).is_ok());
    assert!(parse(&["--data-dir", "fictional"]).is_ok());
    for args in [
        &[][..],
        &["--trial", "--trial"],
        &["--trial", "--demo"],
        &["--trial", "--data-dir", "fictional"],
        &["--new-profile", "fictional", "--trial"],
        &["--data-dir"],
        &["--new-profile"],
        &["--new-profile", "one", "--data-dir", "two"],
        &["--demo", "--new-profile", "one"],
        &["--data-dir", ""],
        &["--data-dir", "--demo"],
        &["--demo", "--data-dir", "fictional"],
        &["--data-dir", "fictional", "--data-dir", "second"],
    ] {
        assert!(parse(args).is_err(), "{args:?}");
    }
}

#[cfg(any(target_os = "linux", windows))]
#[allow(clippy::unwrap_used)]
#[test]
fn profile_creation_exclusively_reserves_a_new_directory() {
    let root = std::env::temp_dir().join(sesame_app::vault::random_id());
    assert!(create_profile(&root.join("missing")).is_err());
    create_profile(&root).unwrap();
    assert!(create_profile(&root).is_err());
    std::fs::remove_dir(root).unwrap();
}
