use latticeui::platform::shell::{
    Autostart, AutostartSpec, MINIMIZED_LAUNCH_ARG, ShellCapabilities, UrlPolicy, capabilities,
    open_external_url, parse_shortcut, validate_external_url,
};
use std::path::{Path, PathBuf};

pub const SESAME_APP_ID: &str = "app.usesesame.desktop";

pub trait ShellHost: Send + 'static {
    fn capabilities(&self) -> ShellCapabilities;
    fn bind(&mut self, _: latticeui::ui::Sender<crate::Msg>) {}
    fn startup(&self) -> (bool, bool) {
        (false, false)
    }
    fn set_tray(&mut self, _: bool) -> Result<(), String> {
        Err("The tray is unavailable.".into())
    }
    fn registers_in_background(&self) -> bool {
        false
    }
    fn ask_last_use(&mut self) {}
    fn command(&self) -> Option<String> {
        None
    }
    fn opened_minimized(&self) -> bool {
        false
    }
    fn always_starts_minimized(&self) -> bool {
        false
    }
    fn open_external_url(
        &mut self,
        url: &str,
        still_wanted: Box<dyn Fn() -> bool + Send>,
    ) -> Result<(), String>;
    fn set_autostart(&mut self, enabled: bool, start_minimized: bool) -> Result<(), String>;
    fn apply_quick_access_shortcut(&mut self, canonical: &str) -> Result<(), String>;
}

pub struct BrowserHost;

impl ShellHost for BrowserHost {
    fn capabilities(&self) -> ShellCapabilities {
        ShellCapabilities {
            external_url: capabilities().external_url,
            file_dialogs: false,
            single_instance: false,
            autostart: false,
            system_tray: false,
            global_shortcuts: false,
            minimized_startup: false,
        }
    }

    fn open_external_url(
        &mut self,
        url: &str,
        still_wanted: Box<dyn Fn() -> bool + Send>,
    ) -> Result<(), String> {
        open_external_url(url, UrlPolicy::Web, still_wanted).map_err(|e| e.to_string())
    }

    fn set_autostart(&mut self, _: bool, _: bool) -> Result<(), String> {
        Err("The trial cannot change startup settings.".into())
    }

    fn apply_quick_access_shortcut(&mut self, _: &str) -> Result<(), String> {
        Err("The trial cannot register a global shortcut.".into())
    }
}

pub struct NativeShellHost {
    app_id: String,
    app_name: String,
    executable: PathBuf,
    launch_args: Vec<String>,
}

impl NativeShellHost {
    pub fn new(
        app_id: impl Into<String>,
        app_name: impl Into<String>,
        executable: PathBuf,
    ) -> Self {
        Self {
            app_id: app_id.into(),
            app_name: app_name.into(),
            executable,
            launch_args: Vec::new(),
        }
    }
}

impl ShellHost for NativeShellHost {
    fn capabilities(&self) -> ShellCapabilities {
        capabilities()
    }

    fn command(&self) -> Option<String> {
        if !self.launch_args.is_empty() {
            return None;
        }
        if self.executable == Path::new("/usr/bin/sesame") {
            return Some("sesame".into());
        }
        let path = self.executable.display().to_string();
        let plain = if cfg!(windows) { "/\\:._-" } else { "/._-" };
        Some(
            if path
                .chars()
                .all(|letter| letter.is_alphanumeric() || plain.contains(letter))
            {
                path
            } else if cfg!(windows) {
                format!("\"{path}\"")
            } else {
                format!("'{}'", path.replace('\'', r"'\''"))
            },
        )
    }

    fn open_external_url(
        &mut self,
        url: &str,
        still_wanted: Box<dyn Fn() -> bool + Send>,
    ) -> Result<(), String> {
        let checked = validate_external_url(url, UrlPolicy::Web).map_err(|e| e.to_string())?;
        open_external_url(&checked, UrlPolicy::Web, still_wanted).map_err(|e| e.to_string())
    }

    fn set_autostart(&mut self, enabled: bool, start_minimized: bool) -> Result<(), String> {
        let autostart = Autostart::default_for_platform().map_err(|e| e.to_string())?;
        if enabled {
            let mut args = self.launch_args.clone();
            if start_minimized {
                args.push(MINIMIZED_LAUNCH_ARG.to_owned());
            }
            let spec = AutostartSpec {
                app_id: self.app_id.clone(),
                name: self.app_name.clone(),
                executable: self.executable.clone(),
                args,
            };
            autostart
                .enable(&spec)
                .map(|_| ())
                .map_err(|e| e.to_string())
        } else {
            autostart.disable(&self.app_id).map_err(|e| e.to_string())
        }
    }

    fn apply_quick_access_shortcut(&mut self, canonical: &str) -> Result<(), String> {
        let _ = parse_shortcut(canonical).map_err(|e| e.to_string())?;
        Ok(())
    }
}

#[test]
fn trial_only_supports_web_links() {
    let mut host = BrowserHost;
    assert!(!host.capabilities().autostart);
    assert!(host.set_autostart(true, false).is_err());
    assert!(host.apply_quick_access_shortcut("Ctrl+Alt+S").is_err());
    assert!(
        host.open_external_url("file:///example", Box::new(|| true))
            .is_err()
    );
}

mod desktop;
#[cfg(test)]
mod link_tests;
mod mark;
pub use desktop::{Activator, DesktopShell, LastUse, SystemStartup};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn advice_names_a_program_the_person_can_run() {
        let command = |path: &str| {
            NativeShellHost::new(SESAME_APP_ID, "Sesame", path.into())
                .command()
                .unwrap()
        };
        assert_eq!(command("/usr/bin/sesame"), "sesame");
        let image = "/home/reader/Sesame.AppImage";
        assert_eq!(command(image), image);
        #[cfg(target_os = "linux")]
        for folder in [
            "My apps",
            "My $HOME",
            "Reader's `id`",
            "a\"b\\c;d",
            "~",
            "Žalia",
        ] {
            let path = format!("/home/reader/{folder}/Sesame.AppImage");
            let read = std::process::Command::new("sh")
                .arg("-c")
                .arg(format!("printf '%s|' {}", command(&path)))
                .output()
                .unwrap();
            assert_eq!(String::from_utf8(read.stdout).unwrap(), format!("{path}|"));
        }
    }
}
