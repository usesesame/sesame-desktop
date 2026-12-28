use super::*;
use crate::{Msg, approval::Event};
use latticeui::{
    platform::shell::{self, TrayMenuAction, TrayReport},
    ui::Sender,
};
use std::{
    sync::{Arc, Mutex, mpsc},
    time::Instant,
};

enum Register {
    Tray(bool),
    Shortcut(String),
}

const STARTUP_ENTRY: &str = "Sesame";
const WINDOWS_ICON: u16 = 1;
const WINDOWS_TRAY_ID: u32 = 2;

type Target = Arc<Mutex<Option<Sender<Msg>>>>;

#[derive(Clone)]
pub struct Activator(Target);

impl Activator {
    pub fn activate(&self) {
        post(&self.0, Event::Activate)
    }

    pub fn open_quick_access(&self) {
        action(&self.0, TrayMenuAction::QuickAccess)
    }

    pub fn aim_at(&self, sender: Sender<Msg>) {
        if let Ok(mut target) = self.0.lock() {
            *target = Some(sender);
        }
    }
}

pub trait SystemStartup: Send {
    fn enabled(&self, entry: bool) -> bool;
    fn apply(&self, enabled: bool) -> Result<(), String>;
}

pub trait LastUse: Send + 'static {
    fn last_use(&mut self) -> Option<Instant>;
}

pub struct DesktopShell {
    native: NativeShellHost,
    system: Option<Box<dyn SystemStartup>>,
    last_use: mpsc::SyncSender<()>,
    caps: ShellCapabilities,
    minimized: bool,
    installed: bool,
    target: Target,
    requests: mpsc::SyncSender<Register>,
}

fn post(target: &Target, event: Event) {
    if let Ok(guard) = target.lock()
        && let Some(sender) = guard.as_ref()
    {
        let _ = sender.send(Msg::Live(event));
    }
}

fn action(target: &Target, menu: TrayMenuAction) {
    if let Ok(guard) = target.lock()
        && let Some(sender) = guard.as_ref()
    {
        match menu {
            TrayMenuAction::Open | TrayMenuAction::QuickAccess => {
                let _ = sender.send(if menu == TrayMenuAction::QuickAccess {
                    Msg::OpenQuick
                } else {
                    Msg::Live(Event::Activate)
                });
            }
            TrayMenuAction::Lock => {
                let _ = sender.send(Msg::Lock);
            }
            TrayMenuAction::Quit => {
                let _ = sender.send(Msg::Live(Event::Quit));
            }
        }
    }
}

fn register(id: String, tooltip: &'static str, target: Target, receiver: mpsc::Receiver<Register>) {
    let mut tray = None;
    let mut shortcut = None;
    for request in receiver {
        match request {
            Register::Tray(enabled) => {
                if !enabled {
                    tray = None;
                } else if tray.is_none() {
                    let events = target.clone();
                    let config = shell::TrayConfig {
                        app_id: id.clone(),
                        title: tooltip.into(),
                        tooltip: tooltip.into(),
                        pictures: mark::pictures(),
                        windows_icon: Some(WINDOWS_ICON),
                        windows_id: WINDOWS_TRAY_ID,
                    };
                    tray = shell::create_tray(config, move |report| match report {
                        TrayReport::Chosen(menu) => action(&events, menu),
                        TrayReport::Shown(shown) => post(&events, Event::TrayShown(shown)),
                    })
                    .ok();
                }
                post(
                    &target,
                    Event::Tray(tray.is_some(), tray.is_some() == enabled),
                );
            }
            Register::Shortcut(label) => {
                let events = target.clone();
                let result = parse_shortcut(&label).and_then(|keys| {
                    shell::register_global_shortcut(&id, keys, move || {
                        action(&events, TrayMenuAction::QuickAccess)
                    })
                });
                let has_keys = result.as_ref().is_ok_and(|handle| handle.has_keys());
                let ok = result.is_ok();
                if let Ok(handle) = result {
                    shortcut = Some(handle)
                }
                post(&target, Event::Shortcut(ok.then_some(label), has_keys));
            }
        }
    }
    drop((tray, shortcut));
}

impl DesktopShell {
    pub fn trial(id: &str, minimized: bool, computer: impl LastUse) -> Result<Self, String> {
        let executable =
            std::env::current_exe().map_err(|_| "Sesame could not locate the trial executable.")?;
        let mut native = NativeShellHost::new(id, "Sesame trial", executable);
        native.launch_args = vec!["--trial".into()];
        Self::start(id, "Sesame trial", native, minimized, false, computer)
    }

    pub fn installed(
        executable: PathBuf,
        minimized: bool,
        computer: impl LastUse,
    ) -> Result<Self, String> {
        let native = NativeShellHost::new(STARTUP_ENTRY, "Sesame", executable);
        Self::start(SESAME_APP_ID, "Sesame", native, minimized, true, computer)
    }

    fn start(
        id: &str,
        tooltip: &'static str,
        native: NativeShellHost,
        minimized: bool,
        installed: bool,
        mut computer: impl LastUse,
    ) -> Result<Self, String> {
        let target = Target::default();
        let (requests, receiver) = mpsc::sync_channel(2);
        let events = target.clone();
        let name = id.to_owned();
        std::thread::Builder::new()
            .name("desktop-shell".into())
            .spawn(move || register(name, tooltip, events, receiver))
            .map_err(|_| "Sesame could not start desktop integration.")?;
        let (last_use, asked) = mpsc::sync_channel(1);
        let answers = target.clone();
        std::thread::Builder::new()
            .name("last-use".into())
            .spawn(move || {
                for () in asked {
                    if let Some(at) = computer.last_use() {
                        post(&answers, Event::LastUse(at));
                    }
                }
            })
            .map_err(|_| "Sesame could not start desktop integration.")?;
        Ok(Self {
            native,
            system: None,
            last_use,
            target,
            requests,
            minimized,
            installed,
            caps: capabilities(),
        })
    }

    pub fn with_system_startup(mut self, system: impl SystemStartup + 'static) -> Self {
        self.system = Some(Box::new(system));
        self
    }

    pub fn activator(&self) -> Activator {
        Activator(self.target.clone())
    }
}

impl ShellHost for DesktopShell {
    fn capabilities(&self) -> ShellCapabilities {
        self.caps
    }
    fn bind(&mut self, sender: Sender<Msg>) {
        self.activator().aim_at(sender);
    }
    fn startup(&self) -> (bool, bool) {
        let enabled = Autostart::default_for_platform()
            .and_then(|a| a.is_enabled(&self.native.app_id))
            .unwrap_or(false);
        let enabled = self
            .system
            .as_ref()
            .map_or(enabled, |system| system.enabled(enabled));
        (enabled, self.installed || enabled && self.minimized)
    }
    fn open_external_url(&mut self, url: &str) -> Result<(), String> {
        self.native.open_external_url(url)
    }
    fn set_autostart(&mut self, enabled: bool, minimized: bool) -> Result<(), String> {
        self.native.set_autostart(enabled, minimized)?;
        self.system
            .as_ref()
            .map_or(Ok(()), |system| system.apply(enabled))
    }
    fn set_tray(&mut self, enabled: bool) -> Result<(), String> {
        if !self.caps.system_tray {
            return Err("This desktop has no system tray.".into());
        }
        self.requests
            .try_send(Register::Tray(enabled))
            .map_err(|_| "The system tray is busy.".into())
    }
    fn registers_in_background(&self) -> bool {
        true
    }
    fn ask_last_use(&mut self) {
        let _ = self.last_use.try_send(());
    }
    fn opened_minimized(&self) -> bool {
        self.minimized
    }
    fn always_starts_minimized(&self) -> bool {
        self.installed
    }
    fn apply_quick_access_shortcut(&mut self, canonical: &str) -> Result<(), String> {
        if !self.caps.global_shortcuts {
            return Err("Desktop shortcuts are unavailable.".into());
        }
        self.requests
            .try_send(Register::Shortcut(canonical.to_string()))
            .map_err(|_| "The shortcut service is busy.".into())
    }
}
