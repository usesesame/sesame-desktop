use super::*;
use crate::{Msg, approval::Event};
use latticeui::{
    platform::shell::{self, TrayMenuAction},
    ui::Sender,
};
use std::sync::{Arc, Mutex, mpsc};

enum Register {
    Tray(bool),
    Shortcut(String),
}

type Target = Arc<Mutex<Option<Sender<Msg>>>>;

pub struct TrialShell {
    native: NativeShellHost,
    caps: ShellCapabilities,
    minimized: bool,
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

fn register(id: String, target: Target, receiver: mpsc::Receiver<Register>) {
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
                        title: "Sesame trial".into(),
                        tooltip: "Sesame trial".into(),
                    };
                    tray = shell::create_tray(config, move |menu| action(&events, menu)).ok();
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
                let ok = result.is_ok();
                if let Ok(handle) = result {
                    shortcut = Some(handle)
                }
                post(&target, Event::Shortcut(ok.then_some(label)));
            }
        }
    }
    drop((tray, shortcut));
}

impl TrialShell {
    pub fn new(id: &str, minimized: bool) -> Result<Self, String> {
        let mut native = NativeShellHost::new(
            id,
            "Sesame trial",
            std::env::current_exe().map_err(|_| "Sesame could not locate the trial executable.")?,
        );
        native.trial = true;
        let target = Target::default();
        let (requests, receiver) = mpsc::sync_channel(2);
        let events = target.clone();
        let name = id.to_owned();
        std::thread::Builder::new()
            .name("trial-shell".into())
            .spawn(move || register(name, events, receiver))
            .map_err(|_| "Sesame could not start desktop integration.")?;
        Ok(Self {
            native,
            target,
            requests,
            minimized,
            caps: capabilities(),
        })
    }
}

impl ShellHost for TrialShell {
    fn capabilities(&self) -> ShellCapabilities {
        self.caps
    }
    fn bind(&mut self, sender: Sender<Msg>) {
        if let Ok(mut target) = self.target.lock() {
            *target = Some(sender);
        }
    }
    fn startup(&self) -> (bool, bool) {
        let enabled = Autostart::default_for_platform()
            .and_then(|a| a.is_enabled(&self.native.app_id))
            .unwrap_or(false);
        (enabled, enabled && self.minimized)
    }
    fn open_external_url(&mut self, url: &str) -> Result<(), String> {
        self.native.open_external_url(url)
    }
    fn set_autostart(&mut self, enabled: bool, minimized: bool) -> Result<(), String> {
        self.native.set_autostart(enabled, minimized)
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
    fn apply_quick_access_shortcut(&mut self, canonical: &str) -> Result<(), String> {
        if !self.caps.global_shortcuts {
            return Err("Desktop shortcuts are unavailable.".into());
        }
        self.requests
            .try_send(Register::Shortcut(canonical.to_string()))
            .map_err(|_| "The shortcut service is busy.".into())
    }
}
