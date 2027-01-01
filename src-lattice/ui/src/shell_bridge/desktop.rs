use super::*;
use crate::{
    Msg,
    approval::{Event, ShortcutAnswer},
};
use latticeui::{
    platform::shell::{self, ActivationKind, ShellError, TrayMenuAction, TrayReport},
    ui::Sender,
};
use std::{
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

enum Register {
    Tray(bool),
    Shortcut(String),
}

const STARTUP_ENTRY: &str = "Sesame";
const DESKTOP_ENTRY: &str = "Sesame";
const WINDOWS_ICON: u16 = 1;
const WINDOWS_TRAY_ID: u32 = 2;

#[derive(Default)]
struct Aim {
    sender: Option<Sender<Msg>>,
    waiting: Option<ActivationKind>,
}

type Target = Arc<Mutex<Aim>>;

#[derive(Clone, Default)]
pub struct Activator(Target);

impl Activator {
    pub fn asked_for(&self, kind: ActivationKind) {
        if let Ok(mut aim) = self.0.lock() {
            if let Some(sender) = &aim.sender {
                let _ = sender.send(wanted(kind));
            } else {
                aim.waiting = Some(kind);
            }
        }
    }

    pub fn aim_at(&self, sender: Sender<Msg>) {
        if let Ok(mut aim) = self.0.lock() {
            if let Some(kind) = aim.waiting.take() {
                let _ = sender.send(wanted(kind));
            }
            aim.sender = Some(sender);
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
    requests: Requests,
}

struct Requests {
    sender: Option<mpsc::SyncSender<Register>>,
    finished: mpsc::Receiver<()>,
}

impl Drop for Requests {
    fn drop(&mut self) {
        self.sender = None;
        let _ = self.finished.recv_timeout(Duration::from_secs(1));
    }
}

fn wanted(kind: ActivationKind) -> Msg {
    match kind {
        ActivationKind::QuickAccess => Msg::OpenQuick,
        ActivationKind::Show => Msg::Live(Event::Activate),
    }
}

fn post(target: &Target, event: Event) {
    if let Ok(aim) = target.lock()
        && let Some(sender) = &aim.sender
    {
        let _ = sender.send(Msg::Live(event));
    }
}

fn action(target: &Target, menu: TrayMenuAction) {
    if let Ok(aim) = target.lock()
        && let Some(sender) = &aim.sender
    {
        let _ = sender.send(match menu {
            TrayMenuAction::Open => wanted(ActivationKind::Show),
            TrayMenuAction::QuickAccess => wanted(ActivationKind::QuickAccess),
            TrayMenuAction::Lock => Msg::Lock,
            TrayMenuAction::Quit => Msg::Live(Event::Quit),
        });
    }
}

fn pressed(target: &Target) {
    post(target, Event::ShortcutPressed);
}

fn reported(target: &Target, report: TrayReport) {
    match report {
        TrayReport::Chosen(menu) => action(target, menu),
        TrayReport::Shown(shown) => post(target, Event::TrayShown(shown)),
    }
}

fn change<H>(
    held: &mut Option<(String, H)>,
    label: String,
    mut register: impl FnMut(&str) -> Result<H, ShellError>,
) -> Result<&H, ShellError> {
    let before = held.take().map(|(label, handle)| {
        drop(handle);
        label
    });
    match register(&label) {
        Ok(handle) => Ok(&held.insert((label, handle)).1),
        Err(error) => {
            *held = before.and_then(|label| {
                let handle = register(&label).ok()?;
                Some((label, handle))
            });
            Err(error)
        }
    }
}

fn answer<H>(
    held: &mut Option<(String, H)>,
    label: String,
    register: impl FnMut(&str) -> Result<H, ShellError>,
    has_keys: impl Fn(&H) -> bool,
) -> ShortcutAnswer {
    let error = match change(held, label.clone(), register) {
        Ok(handle) if has_keys(handle) => return ShortcutAnswer::Ready(label),
        Ok(_) => return ShortcutAnswer::NoKeys(label),
        Err(error) => error,
    };
    let old_keys_work = held.as_ref().is_some_and(|(_, handle)| has_keys(handle));
    match error {
        ShellError::Unavailable(_) if old_keys_work => ShortcutAnswer::Declined,
        ShellError::Unavailable(_) => ShortcutAnswer::NoKeys(label),
        _ => ShortcutAnswer::Taken { old_keys_work },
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
                    tray = shell::create_tray(config, move |report| reported(&events, report)).ok();
                }
                post(
                    &target,
                    Event::Tray(tray.is_some(), tray.is_some() == enabled),
                );
            }
            Register::Shortcut(label) => {
                let register = |label: &str| {
                    let events = target.clone();
                    let shortcut = shell::GlobalShortcut {
                        app_id: &id,
                        desktop_entry: DESKTOP_ENTRY,
                        keys: parse_shortcut(label)?,
                    };
                    shell::register_global_shortcut(shortcut, move || pressed(&events))
                };
                let answer = answer(&mut shortcut, label, register, |held| held.has_keys());
                post(&target, Event::Shortcut(answer));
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
        let (running, finished) = mpsc::channel();
        std::thread::Builder::new()
            .name("desktop-shell".into())
            .spawn(move || {
                register(name, tooltip, events, receiver);
                drop(running);
            })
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
            requests: Requests {
                sender: Some(requests),
                finished,
            },
            minimized,
            installed,
            caps: capabilities(),
        })
    }

    pub fn with_system_startup(mut self, system: impl SystemStartup + 'static) -> Self {
        self.system = Some(Box::new(system));
        self
    }

    fn ask(&self, request: Register) -> Option<()> {
        self.requests.sender.as_ref()?.try_send(request).ok()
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
    fn open_external_url(
        &mut self,
        url: &str,
        still_wanted: Box<dyn Fn() -> bool + Send>,
    ) -> Result<(), String> {
        self.native.open_external_url(url, still_wanted)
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
        self.ask(Register::Tray(enabled))
            .ok_or_else(|| "The system tray is busy.".into())
    }
    fn registers_in_background(&self) -> bool {
        true
    }
    fn command(&self) -> Option<String> {
        self.native.command()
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
        self.ask(Register::Shortcut(canonical.to_string()))
            .ok_or_else(|| "The shortcut service is busy.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use latticeui::{
        css::sheet::Stylesheet,
        layout::FixedAdvance,
        ui::{Context, El, Program, Runtime, el},
    };
    use std::{cell::RefCell, collections::BTreeSet, rc::Rc};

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

    fn heard(send: impl FnOnce(&Activator)) -> Vec<Msg> {
        let style = crate::stylist(Stylesheet::parse(""), 390., 800., false);
        let mut runtime = Runtime::new(Heard::default(), style, FixedAdvance);
        let target = Activator(Target::default());
        target.aim_at(runtime.sender());
        send(&target);
        runtime.advance(Duration::ZERO);
        std::mem::take(&mut runtime.program.0)
    }

    #[test]
    fn starting_sesame_again_opens_what_was_asked_for() {
        let messages = heard(|to| to.asked_for(ActivationKind::QuickAccess));
        assert!(matches!(messages[..], [Msg::OpenQuick]));
        let messages = heard(|to| to.asked_for(ActivationKind::Show));
        assert!(matches!(messages[..], [Msg::Live(Event::Activate)]));
    }

    #[test]
    fn what_was_asked_for_during_the_start_opens_once_the_window_is_there() {
        let style = crate::stylist(Stylesheet::parse(""), 390., 800., false);
        let mut runtime = Runtime::new(Heard::default(), style, FixedAdvance);
        let activator = Activator::default();
        activator.asked_for(ActivationKind::Show);
        activator.asked_for(ActivationKind::QuickAccess);
        for _ in 0..2 {
            activator.aim_at(runtime.sender());
        }
        runtime.advance(Duration::ZERO);
        assert!(matches!(runtime.program.0[..], [Msg::OpenQuick]));
    }

    #[test]
    fn a_pressed_shortcut_is_told_apart_from_the_tray() {
        let messages = heard(|to| pressed(&to.0));
        assert!(matches!(messages[..], [Msg::Live(Event::ShortcutPressed)]));
    }

    #[test]
    fn the_tray_reports_every_choice_and_whether_it_is_shown() {
        for shown in [true, false] {
            let messages = heard(|to| reported(&to.0, TrayReport::Shown(shown)));
            assert!(matches!(messages[..], [Msg::Live(Event::TrayShown(told))] if told == shown));
        }
        let chosen = |menu| heard(|to| reported(&to.0, TrayReport::Chosen(menu)));
        assert!(matches!(
            chosen(TrayMenuAction::Open)[..],
            [Msg::Live(Event::Activate)]
        ));
        assert!(matches!(
            chosen(TrayMenuAction::QuickAccess)[..],
            [Msg::OpenQuick]
        ));
        assert!(matches!(chosen(TrayMenuAction::Lock)[..], [Msg::Lock]));
        assert!(matches!(
            chosen(TrayMenuAction::Quit)[..],
            [Msg::Live(Event::Quit)]
        ));
    }

    type InUse = Rc<RefCell<BTreeSet<String>>>;

    #[derive(Debug)]
    struct Key(String, InUse);

    impl Drop for Key {
        fn drop(&mut self) {
            self.1.borrow_mut().remove(&self.0);
        }
    }

    fn system(in_use: &InUse) -> impl FnMut(&str) -> Result<Key, ShellError> {
        let in_use = in_use.clone();
        move |label| {
            if !in_use.borrow_mut().insert(label.into()) {
                return Err(ShellError::Rejected("taken"));
            }
            Ok(Key(label.into(), in_use.clone()))
        }
    }

    #[test]
    fn the_same_keys_can_be_set_again() {
        let in_use = InUse::default();
        let mut held = None;
        for label in ["Ctrl+Alt+S", "Ctrl+Alt+S", "Ctrl+Alt+K", "Ctrl+Alt+S"] {
            assert!(change(&mut held, label.into(), system(&in_use)).is_ok());
            assert_eq!(*in_use.borrow(), BTreeSet::from([label.to_owned()]));
        }
        drop(held);
        assert!(in_use.borrow().is_empty());
    }

    #[test]
    fn keys_that_are_taken_leave_the_old_ones_working() {
        let in_use = InUse::default();
        let elsewhere = system(&in_use)("Super+S").unwrap();
        let mut held = None;
        assert!(change(&mut held, "Super+S".into(), system(&in_use)).is_err());
        assert!(held.is_none());
        change(&mut held, "Ctrl+Alt+S".into(), system(&in_use)).unwrap();
        let refused = change(&mut held, "Super+S".into(), system(&in_use)).unwrap_err();
        assert!(matches!(refused, ShellError::Rejected(_)));
        assert_eq!(held.as_ref().unwrap().0, "Ctrl+Alt+S");
        assert_eq!(in_use.borrow().len(), 2);
        drop((held, elsewhere));
        assert!(in_use.borrow().is_empty());
    }

    #[test]
    fn the_answer_says_which_keys_work_now() {
        let gives_keys = |label: &str| label != "Ctrl+Alt+N";
        let register = |label: &str| match label {
            "Ctrl+Alt+U" => Err(ShellError::Unavailable("cancelled".into())),
            "Ctrl+Alt+T" => Err(ShellError::Rejected("taken")),
            other => Ok(other.to_owned()),
        };
        let mut held = None;
        let mut set = |label: &str| {
            let answer = answer(&mut held, label.into(), register, |held| gives_keys(held));
            (answer, held.as_ref().map(|(label, _)| label.clone()))
        };
        let old = || Some("Ctrl+Alt+S".to_owned());
        assert!(matches!(
            set("Ctrl+Alt+T"),
            (
                ShortcutAnswer::Taken {
                    old_keys_work: false
                },
                None
            )
        ));
        assert!(
            matches!(set("Ctrl+Alt+U"), (ShortcutAnswer::NoKeys(label), None) if label == "Ctrl+Alt+U")
        );
        assert!(
            matches!(set("Ctrl+Alt+N"), (ShortcutAnswer::NoKeys(label), Some(_)) if label == "Ctrl+Alt+N")
        );
        assert!(matches!(
            set("Ctrl+Alt+U"),
            (ShortcutAnswer::NoKeys(_), Some(_))
        ));
        assert!(
            matches!(set("Ctrl+Alt+S"), (ShortcutAnswer::Ready(label), kept) if label == "Ctrl+Alt+S" && kept == old())
        );
        assert!(matches!(set("Ctrl+Alt+U"), (ShortcutAnswer::Declined, kept) if kept == old()));
        assert!(
            matches!(set("Ctrl+Alt+T"), (ShortcutAnswer::Taken { old_keys_work: true }, kept) if kept == old())
        );
    }

    #[test]
    fn quitting_waits_until_the_keys_are_given_back() {
        let (sender, receiver) = mpsc::sync_channel::<Register>(1);
        let (running, finished) = mpsc::channel();
        let given_back = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let done = given_back.clone();
        std::thread::spawn(move || {
            assert!(receiver.recv().is_err());
            std::thread::sleep(Duration::from_millis(50));
            done.store(true, std::sync::atomic::Ordering::Release);
            drop(running);
        });
        drop(Requests {
            sender: Some(sender),
            finished,
        });
        assert!(given_back.load(std::sync::atomic::Ordering::Acquire));
    }
}
