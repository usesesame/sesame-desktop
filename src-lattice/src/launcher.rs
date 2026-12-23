use std::env;
use std::path::PathBuf;

use latticeui::platform::{self, WindowOptions};
#[cfg(any(target_os = "linux", windows))]
use sesame_lattice::host::HostCore;
use sesame_lattice::paths::AppPaths;
#[cfg(any(target_os = "linux", windows))]
use sesame_lattice::profile::OpenProfile;

use sesame_native_ui::remembered::Theme;
use sesame_native_ui::{Application, Desktop, load, stylist};

#[cfg(any(target_os = "linux", windows))]
mod trial;

const PREVIEW_ID: &str = "app.usesesame.desktop.preview";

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

pub fn run() -> Result<(), String> {
    if env::args_os().len() == 2 && env::args_os().nth(1).is_some_and(|a| a == "--quick-window") {
        return sesame_lattice::quick_window::run();
    }
    let config = parse_args(env::args_os().skip(1))?;
    let loaded = load();
    let mut theme = config.theme.unwrap_or_default();
    let width = 1280u32;
    let height = 820u32;
    let styled = |dark| stylist(loaded.sheet, width as f32, height as f32, dark);

    #[cfg(any(target_os = "linux", windows))]
    let trial;
    #[cfg(any(target_os = "linux", windows))]
    let _profile;
    let mut window = if !config.demo {
        #[cfg(not(any(target_os = "linux", target_os = "windows")))]
        return Err("OS session monitoring requires Windows or Linux.".into());

        #[cfg(any(target_os = "linux", target_os = "windows"))]
        {
            #[cfg(target_os = "linux")]
            let source = platform::session::Monitor::system_or_user_display();
            #[cfg(windows)]
            let source = platform::session::Monitor::system();
            let monitor =
                source.map_err(|error| format!("Session monitoring unavailable: {error}"))?;
            let (paths, create) = if config.trial {
                trial = trial::Trial::open()?;
                (trial.paths.clone(), trial.create)
            } else {
                let paths =
                    AppPaths::from_data_dir(config.data_dir.ok_or("Choose a trial folder.")?);
                if config.create {
                    create_profile(paths.data_dir())?;
                } else if !paths.vault_path().is_file() {
                    return Err("Choose a disposable directory containing vault.sesame.".into());
                }
                (paths, config.create)
            };
            _profile = OpenProfile::open(&paths)?;
            sesame_lattice::diagnostics::start(&paths);
            let core = HostCore::new(paths);
            let remembered = core.remembered();
            theme = config.theme.unwrap_or(remembered.theme);
            let dark = theme == Theme::Dark;
            let keeper = core.clone();
            let mut app = super::connect(dark, core.clone(), monitor, create)
                .remembering(remembered, move |choice| keeper.remember(choice));
            if config.trial {
                app = app.with_shell_host(sesame_native_ui::shell_bridge::TrialShell::new(
                    PREVIEW_ID,
                    config.start_minimized,
                )?);
            }
            let mut window = app.window(styled(dark), loaded.text);
            window.bind_broker(core.clone());
            if config.integrations {
                core.start_integrations(window.runtime.sender())?;
            }
            window
        }
    } else {
        let dark = theme == Theme::Dark;
        Application::new(Desktop::new(dark)).window(styled(dark), loaded.text)
    };

    window.follow_system = theme == Theme::System;
    window.frame_log = env::var_os("LATTICE_FRAME_LOG").is_some();
    window.runtime.view_mut().accessibility("Sesame", true);

    let options = WindowOptions {
        title: "Sesame".into(),
        app_id: PREVIEW_ID.into(),
        width,
        height,
        start_minimized: config.start_minimized,
    };
    platform::run(options, &mut window).map_err(|error| format!("Window failed: {error}"))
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
