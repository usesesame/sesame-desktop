use latticeui::platform::shell::{
    Autostart, AutostartSpec, MINIMIZED_LAUNCH_ARG, ShellCapabilities, UrlPolicy, capabilities,
    open_external_url, parse_shortcut, validate_external_url,
};
use std::path::PathBuf;

pub const SESAME_APP_ID: &str = "app.usesesame.desktop";

pub trait ShellHost: Send + 'static {
    fn capabilities(&self) -> ShellCapabilities;
    fn open_external_url(&mut self, url: &str) -> Result<(), String>;
    fn set_autostart(&mut self, enabled: bool, start_minimized: bool) -> Result<(), String>;
    fn apply_quick_access_shortcut(&mut self, canonical: &str) -> Result<(), String>;
}

pub struct NativeShellHost {
    app_id: String,
    app_name: String,
    executable: PathBuf,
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
        }
    }

    pub fn current_process() -> Result<Self, String> {
        let executable = std::env::current_exe()
            .map_err(|err| format!("Could not resolve Sesame executable path: {err}"))?;
        Ok(Self::new(SESAME_APP_ID, "Sesame", executable))
    }
}

impl ShellHost for NativeShellHost {
    fn capabilities(&self) -> ShellCapabilities {
        capabilities()
    }

    fn open_external_url(&mut self, url: &str) -> Result<(), String> {
        let checked = validate_external_url(url, UrlPolicy::Web).map_err(|e| e.to_string())?;
        open_external_url(&checked, UrlPolicy::Web).map_err(|e| e.to_string())
    }

    fn set_autostart(&mut self, enabled: bool, start_minimized: bool) -> Result<(), String> {
        let autostart = Autostart::default_for_platform().map_err(|e| e.to_string())?;
        if enabled {
            let mut args = Vec::new();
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
