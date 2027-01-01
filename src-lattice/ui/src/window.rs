use latticeui::platform::{self, App, ClipboardRequest, Event, Reply};
use latticeui::raster::{Canvas, PixelRect};
use latticeui::text::SystemText;
use latticeui::ui::Runtime;

use crate::Desktop;
use latticeui::{layout::TextMeasure, style::cascade::Stylist};

pub struct Application {
    model: Desktop,
    monitor: Option<platform::session::Monitor>,
}

impl Application {
    pub fn new(model: Desktop) -> Self {
        Self {
            model,
            monitor: None,
        }
    }

    pub fn locked_records(
        dark: bool,
        vault: impl crate::backend::RecordVault,
        monitor: platform::session::Monitor,
    ) -> Self {
        Self::new(Desktop::locked_records(dark, vault)).watch_session(monitor)
    }

    pub fn with_sign_in(
        dark: bool,
        vault: impl crate::backend::RecordVault,
        sign_in: impl crate::backend::SignIn,
        notes: Option<Box<dyn crate::backend::SecureNotes>>,
        create: bool,
        monitor: platform::session::Monitor,
    ) -> Self {
        let mut model = Desktop::locked_with_access(dark, vault, Some(Box::new(sign_in)), notes);
        if create {
            model.workflows.setup.stage = crate::workflows::SetupStage::Welcome;
        }
        Self::new(model).watch_session(monitor)
    }

    pub fn watch_session(mut self, monitor: platform::session::Monitor) -> Self {
        self.monitor = Some(monitor);
        self
    }

    pub fn without_screen_lock(mut self, session: platform::session::HostSession) -> Self {
        self.model.unwatched_screen = Some(session);
        self
    }

    pub fn with_shell_host(mut self, host: impl crate::shell_bridge::ShellHost) -> Self {
        self.model = self.model.with_shell_host(host);
        self
    }

    pub fn remembering(
        mut self,
        choice: crate::remembered::Remembered,
        save: impl Fn(&crate::remembered::Remembered) + 'static,
    ) -> Self {
        self.model = self.model.remembering(choice, save);
        self
    }

    pub fn into_runtime<M: TextMeasure>(self, stylist: Stylist, text: M) -> Runtime<Desktop, M> {
        let mut runtime = Runtime::new(self.model, stylist, text);
        if let Some(monitor) = self.monitor {
            runtime.program.store.bind_session(&monitor);
            runtime.watch_session(monitor, || crate::Msg::Lock);
        }
        crate::start(&mut runtime);
        runtime
    }

    pub fn window(mut self, stylist: Stylist, text: SystemText) -> Window {
        self.model.wide = stylist.env.width > 960.;
        self.model.scale = crate::program::interface_scale(stylist.env.width, stylist.env.height);
        self.model.room = stylist.env.width / self.model.scale;
        self.model.compact_settings = stylist.env.width <= 860.;
        let reduce_motion = stylist.env.reduced_motion;
        Window {
            runtime: self.into_runtime(stylist, text),
            reduce_motion,
            broker: None,
            frame_log: false,
            follow_system: false,
        }
    }
}

pub struct Window {
    pub runtime: Runtime<Desktop, SystemText>,
    pub follow_system: bool,
    pub frame_log: bool,
    pub broker: Option<std::sync::Arc<dyn crate::approval::Bridge>>,
    reduce_motion: bool,
}

impl Window {
    pub fn bind_broker(&mut self, broker: std::sync::Arc<dyn crate::approval::Bridge>) {
        self.runtime.program.quick_host = Some(std::sync::Arc::downgrade(&broker));
        self.broker = Some(broker);
        self.bind_senders();
        self.runtime.program.restore_registrations();
    }
    fn rebound(&mut self, reply: Reply) -> Reply {
        if reply.session_reset {
            self.bind_senders();
        }
        reply
    }

    fn bind_senders(&mut self) {
        let sender = self.runtime.sender();
        if let Some(host) = self.runtime.program.shell_host.as_mut() {
            host.bind(sender.clone());
        }
        if let Some(broker) = &self.broker {
            broker.bind(sender);
            broker.bind_reset(self.runtime.reset_sender());
        }
    }
}

impl App for Window {
    fn windows_icon_resource(&self) -> Option<u16> {
        Some(1)
    }

    fn windows_title_bar(&self) -> Option<platform::TitleBar> {
        Some(crate::shell::TITLE_BAR)
    }

    fn excluded_from_capture(&self) -> bool {
        self.broker
            .as_ref()
            .is_some_and(|broker| broker.excluded_from_capture())
    }

    fn title_bar_changed(&mut self, state: platform::TitleBarState) {
        if self.runtime.program.title_bar != state {
            let _ = self.runtime.sender().send(crate::Msg::TitleBar(state));
        }
    }

    fn drags_window(&self, x: f32, y: f32) -> bool {
        crate::shell::drags_window(self.runtime.view(), x, y)
    }

    fn take_window_command(&mut self) -> Option<platform::WindowCommand> {
        self.runtime.program.window_command.take()
    }

    fn system_theme_changed(&mut self, dark: bool) -> Reply {
        let model = &mut self.runtime.program;
        model.system_dark = dark;
        model.follow_system = self.follow_system;
        if !self.follow_system {
            return Reply::default();
        }
        if self.runtime.sender().send(crate::Msg::Theme(dark)).is_err() {
            return Reply::default();
        }
        let reply = self.runtime.pump(std::time::Instant::now());
        let mut reply = self.rebound(reply);
        crate::apply_theme(&mut self.runtime);
        reply.redraw = true;
        reply
    }

    fn event(&mut self, event: &Event) -> Reply {
        if let Some(broker) = &self.broker
            && let Event::Focus(active) = event
        {
            if !*active {
                broker.focus(false);
                self.runtime.program.approval.focused = false;
                self.runtime.program.copy.lose_focus();
            }
            let _ = self
                .runtime
                .sender()
                .send(crate::Msg::Live(crate::approval::Event::Focus(*active)));
            if *active {
                broker.focus(true);
            }
        }
        if matches!(
            event,
            Event::Key(_) | Event::PointerButton { .. } | Event::TouchDown { .. }
        ) {
            self.runtime.program.hide_into_tray = false;
        }
        if matches!(event, Event::CloseRequested) && self.runtime.program.closes_to_tray() {
            let asked = crate::Msg::Live(crate::approval::Event::CloseAsked);
            let _ = self.runtime.sender().send(asked);
            let reply = self.runtime.pump(std::time::Instant::now());
            return self.rebound(reply);
        }
        if let Event::Shell(shell_event) = event {
            let now = std::time::Instant::now();
            match shell_event {
                platform::shell::ShellEvent::TrayLock => {
                    let _ = self.runtime.sender().send(crate::Msg::Lock);
                    let reply = self.runtime.pump(now);
                    let mut reply = self.rebound(reply);
                    reply.redraw = true;
                    return reply;
                }
                platform::shell::ShellEvent::TrayQuit => {
                    let _ = self.runtime.sender().send(crate::Msg::Lock);
                    let mut reply = self.runtime.pump(now);
                    reply.close = true;
                    reply.redraw = true;
                    return reply;
                }
                platform::shell::ShellEvent::QuickAccess => {
                    let mut reply = crate::dispatch(&mut self.runtime, event);
                    if !reply.session_reset && self.runtime.program.page.is_some() {
                        let _ = self.runtime.sender().send(crate::Msg::OpenQuick);
                        let follow = self.runtime.pump(now);
                        reply.redraw |= follow.redraw;
                        reply.close |= follow.close;
                        reply.session_reset |= follow.session_reset;
                    }
                    reply.redraw = true;
                    return self.rebound(reply);
                }
                platform::shell::ShellEvent::Activate => {
                    let reply = self.runtime.pump(now);
                    let mut reply = self.rebound(reply);
                    reply.redraw = true;
                    return reply;
                }
            }
        }
        if self.reduce_motion
            && let Event::Settings(settings) = event
        {
            let reply = crate::dispatch(
                &mut self.runtime,
                &Event::Settings(platform::Settings {
                    reduced_motion: true,
                    ..*settings
                }),
            );
            return self.rebound(reply);
        }
        let reply = crate::dispatch(&mut self.runtime, event);
        let reply = self.rebound(reply);
        self.follow_system = self.runtime.program.follow_system;
        reply
    }

    fn cut_selection(
        &mut self,
        key: &platform::KeyEvent,
        write: &mut dyn FnMut(&latticeui::secret::Secret) -> bool,
    ) -> Reply {
        let reply = self.runtime.cut_selection(key, write);
        self.rebound(reply)
    }

    fn copies_in_background(&mut self, available: bool) {
        if let Some(broker) = &self.broker {
            broker.copies_in_background(available);
        }
    }

    fn clipboard_written(&mut self, success: bool) {
        if success
            && self.runtime.program.copy.releases_secret()
            && let Some(broker) = &self.broker
        {
            broker.clone().secret_copied();
        }
        if let Some(result) = self.runtime.program.copy.written(success) {
            let _ = self.runtime.sender().send(result);
        }
    }

    fn clipboard(&mut self) -> Vec<ClipboardRequest> {
        let mut requests = self.runtime.clipboard();
        let newest = requests
            .iter()
            .rposition(|request| matches!(request, ClipboardRequest::Copy { .. }));
        let mut place = 0..;
        requests
            .retain(|request| place.next() == newest || matches!(request, ClipboardRequest::Paste));
        let copy = &mut self.runtime.program.copy;
        if let Some(job) = copy.job() {
            let [
                ClipboardRequest::Copy {
                    text,
                    sensitive: true,
                    clear_after: Some(time),
                },
            ] = requests.as_mut_slice()
            else {
                copy.cancel();
                return vec![];
            };
            if !job.active.load(std::sync::atomic::Ordering::Acquire)
                || *time != job.lifetime
                || text.expose() != job.value.expose()
            {
                copy.cancel();
                return vec![];
            }
            if let Some(expires) = job.expires {
                *time = (*time).min(expires.saturating_duration_since(std::time::Instant::now()));
                if *time < std::time::Duration::from_millis(250) {
                    copy.cancel();
                    return vec![];
                }
            }
        }
        requests
    }

    fn accessibility(&mut self, title: &str, full: bool) -> latticeui::accesskit::TreeUpdate {
        self.runtime.accessibility(title, full)
    }

    fn text_input(&mut self) -> Option<platform::ime::TextInput> {
        self.runtime.text_input()
    }

    fn session_monitor(&self) -> Option<&platform::session::Monitor> {
        self.runtime.session_monitor()
    }

    fn connect(&mut self, waker: platform::Waker) {
        self.runtime.connect(waker);
        self.system_theme_changed(self.runtime.program.system_dark);
    }

    fn shutdown(&mut self) {
        self.runtime.shutdown()
    }

    fn frame_deadline(&mut self) -> Option<std::time::Instant> {
        self.runtime.frame_deadline()
    }
    fn task_deadline(&self) -> Option<std::time::Instant> {
        self.runtime.task_deadline()
    }

    fn tick(&mut self, now: std::time::Instant) -> Reply {
        let reply = self.runtime.tick(now);
        let mut reply = self.rebound(reply);
        if self.runtime.view().stylist.env.dark != self.runtime.program.dark {
            crate::apply_theme(&mut self.runtime);
            reply.redraw = true;
        }
        reply
    }

    fn wake(&mut self) -> Option<std::time::Instant> {
        self.runtime.wake()
    }

    fn presented(&mut self, backend: platform::FrameBackend) {
        if backend == platform::FrameBackend::Cpu && !self.reduce_motion {
            self.reduce_motion = true;
            self.runtime.view_mut().stylist.env.reduced_motion = true;
        }
        if self.frame_log {
            eprintln!("frame presented {backend:?}");
        }
    }

    fn draw(&mut self, canvas: &mut Canvas) -> Vec<PixelRect> {
        let started = std::time::Instant::now();
        crate::marks::settle(&mut self.runtime);
        let areas = self.runtime.draw(canvas);
        let spent = started.elapsed().as_secs_f64() * 1000.0;
        if self.frame_log {
            let pixels: usize = areas.iter().map(|a| a.width * a.height).sum();
            let wall = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0.0, |d| d.as_secs_f64());
            let view = self.runtime.view();
            eprintln!(
                "frame clock {:.4} wall {wall:.4} draw_ms {spent:.3} areas {} pixels {pixels} caret {:.3}",
                view.clock(),
                areas.len(),
                view.caret_alpha()
            );
        }
        areas
    }

    fn prepare(
        &mut self,
        surface: latticeui::raster::SurfaceInfo,
    ) -> Option<latticeui::view::PreparedFrame<'_>> {
        crate::marks::settle(&mut self.runtime);
        self.runtime.prepare(surface)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use latticeui::css::sheet::Stylesheet;
    use latticeui::layout::FixedAdvance;

    fn preview(model: Desktop) -> Runtime<Desktop, FixedAdvance> {
        let style = crate::stylist(Stylesheet::parse(""), 390., 800., false);
        Application::new(model).into_runtime(style, FixedAdvance)
    }

    #[cfg(not(target_os = "macos"))]
    fn drawn(model: Desktop) -> Runtime<Desktop, FixedAdvance> {
        let style = crate::stylist(crate::load().sheet, 1120., 760., false);
        let mut runtime = Application::new(model).into_runtime(style, FixedAdvance);
        runtime.view_mut().update().unwrap();
        runtime
    }

    #[cfg(not(target_os = "macos"))]
    fn middle(runtime: &Runtime<Desktop, FixedAdvance>, node: usize) -> (f32, f32) {
        let bounds = runtime.view().visible_bounds(node).unwrap();
        (bounds.x + bounds.width / 2., bounds.y + bounds.height / 2.)
    }

    #[cfg(not(target_os = "macos"))]
    fn control(runtime: &Runtime<Desktop, FixedAdvance>, name: &str) -> usize {
        let doc = &runtime.view().doc;
        doc.descendants(doc.root())
            .into_iter()
            .find(|&node| {
                doc.element(node).is_some_and(|el| {
                    el.has_class("window-control") && el.get_attr("aria-label") == Some(name)
                })
            })
            .unwrap()
    }

    #[test]
    fn only_windows_provides_its_own_controls_on_native_desktops() {
        let runtime = preview(Desktop::new(false));
        let doc = &runtime.view().doc;
        let count = doc
            .descendants(doc.root())
            .into_iter()
            .filter(|&n| {
                doc.element(n)
                    .is_some_and(|e| e.has_class("window-control"))
            })
            .count();
        assert_eq!(count, if cfg!(target_os = "macos") { 0 } else { 3 });
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn native_title_bar_tracks_restore_and_ignores_queued_window_actions() {
        use crate::Msg;
        use platform::{TitleBarState, WindowCommand};
        let mut runtime = preview(Desktop::new(false));
        control(&runtime, "Maximize");
        let sender = runtime.sender();
        sender
            .send(Msg::TitleBar(TitleBarState {
                buttons: Default::default(),
                maximized: true,
                hovered: Some(WindowCommand::ToggleMaximize),
            }))
            .unwrap();
        sender.send(Msg::Window(WindowCommand::Close)).unwrap();
        let reply = runtime.tick(std::time::Instant::now());
        assert!(!reply.close);
        assert!(runtime.program.window_command.is_none());
        let restore = control(&runtime, "Restore");
        assert!(
            runtime
                .view()
                .doc
                .element(restore)
                .unwrap()
                .has_class("native-hover")
        );
        sender
            .send(Msg::TitleBar(TitleBarState::default()))
            .unwrap();
        runtime.tick(std::time::Instant::now());
        let maximize = control(&runtime, "Maximize");
        assert!(
            !runtime
                .view()
                .doc
                .element(maximize)
                .unwrap()
                .has_class("native-hover")
        );
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn the_window_buttons_follow_the_order_and_side_the_desktop_asks_for() {
        use platform::{TitleBarState, WindowButtons, WindowCommand::*};
        let mut runtime = drawn(Desktop::new(false));
        let mut show = |buttons| {
            let state = TitleBarState {
                buttons,
                ..TitleBarState::default()
            };
            runtime.sender().send(crate::Msg::TitleBar(state)).unwrap();
            runtime.tick(std::time::Instant::now());
            runtime.view_mut().update().unwrap();
            let view = runtime.view();
            let mut shown: Vec<_> = view
                .doc
                .descendants(view.doc.root())
                .into_iter()
                .filter_map(|node| {
                    let element = view.doc.element(node)?;
                    let name = if element.has_class("window-control") {
                        element.get_attr("aria-label")?
                    } else if element.has_class("chrome-brand") {
                        "the name"
                    } else {
                        return None;
                    };
                    Some((view.visible_bounds(node)?.x as i32, name.to_string()))
                })
                .collect();
            shown.sort();
            shown.into_iter().map(|(_, name)| name).collect::<Vec<_>>()
        };
        let left = WindowButtons::new([Close, Minimize, ToggleMaximize], []);
        let expected = ["Close Sesame", "Minimize", "Maximize", "the name"];
        assert_eq!(show(left), expected);
        let split = WindowButtons::new([ToggleMaximize], [Close]);
        assert_eq!(show(split), ["Maximize", "the name", "Close Sesame"]);
        assert_eq!(show(WindowButtons::new([], [])), ["the name"]);
        let usual = ["the name", "Minimize", "Maximize", "Close Sesame"];
        assert_eq!(show(WindowButtons::default()), usual);
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn a_held_window_button_never_presses_the_one_that_takes_its_place() {
        use platform::{Button, TitleBarState, WindowButtons, WindowCommand::*};
        let mut runtime = drawn(Desktop::new(false));
        let show = |runtime: &mut Runtime<Desktop, FixedAdvance>, left: &[_]| {
            let state = TitleBarState {
                buttons: WindowButtons::new(left.iter().copied(), []),
                ..TitleBarState::default()
            };
            runtime.sender().send(crate::Msg::TitleBar(state)).unwrap();
            runtime.tick(std::time::Instant::now());
            runtime.view_mut().update().unwrap();
        };
        show(&mut runtime, &[Close, Minimize, ToggleMaximize]);
        let (x, y) = middle(&runtime, control(&runtime, "Minimize"));
        let button = |pressed| Event::PointerButton {
            button: Button::Left,
            pressed,
        };
        runtime.event(&Event::PointerMoved { x, y });
        runtime.event(&button(true));
        show(&mut runtime, &[Close, ToggleMaximize]);
        assert_eq!(middle(&runtime, control(&runtime, "Maximize")), (x, y));
        runtime.event(&button(false));
        assert_eq!(runtime.program.window_command.take(), None);
        runtime.event(&button(true));
        runtime.event(&button(false));
        let pressed = runtime.program.window_command.take();
        assert_eq!(pressed, Some(ToggleMaximize));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_empty_part_of_the_title_bar_moves_the_window() {
        let locked = drawn(Desktop::new(false));
        let open = drawn(Desktop::overview(false, true, 100));
        let mut desktop = Desktop::overview(false, true, 100);
        desktop.begin_edit(None);
        let dialog = drawn(desktop);
        for (name, runtime) in [("locked", &locked), ("open", &open), ("dialog", &dialog)] {
            let drags = |(x, y)| crate::shell::drags_window(runtime.view(), x, y);
            assert!(drags((300., 18.)), "{name}: the empty bar");
            assert!(drags((60., 18.)), "{name}: the name");
            assert!(!drags((300., 60.)), "{name}: below the bar");
            assert!(!drags((-1., 18.)), "{name}: outside the window");
        }
        for (name, runtime) in [("locked", &locked), ("open", &open)] {
            for label in ["Minimize", "Maximize", "Close Sesame"] {
                let (x, y) = middle(runtime, control(runtime, label));
                assert!(
                    !crate::shell::drags_window(runtime.view(), x, y),
                    "{name}: {label}"
                );
            }
        }
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn window_buttons_work_while_locked_and_respect_modals() {
        use latticeui::view::Action;
        use platform::WindowCommand::*;
        let mut runtime = preview(Desktop::new(false));
        assert!(runtime.program.page.is_none());
        for (label, action) in [
            ("Minimize", Minimize),
            ("Maximize", ToggleMaximize),
            ("Close Sesame", Close),
        ] {
            let node = control(&runtime, label);
            runtime.apply(vec![Action::Click(node)]);
            assert_eq!(runtime.program.window_command.take(), Some(action));
        }
        let mut desktop = Desktop::overview(false, true, 100);
        desktop.begin_edit(None);
        let mut runtime = preview(desktop);
        let node = control(&runtime, "Close Sesame");
        runtime.apply(vec![Action::Click(node)]);
        assert!(runtime.program.window_command.is_none());
        assert!(!runtime.event(&Event::CloseRequested).close);
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn a_pressed_window_button_leaves_the_keys_to_the_page() {
        use platform::{Button, Key, KeyEvent, WindowCommand::*};
        let press = |runtime: &mut Runtime<Desktop, FixedAdvance>, label| {
            let (x, y) = middle(runtime, control(runtime, label));
            runtime.event(&Event::PointerMoved { x, y });
            for pressed in [true, false] {
                let button = Button::Left;
                runtime.event(&Event::PointerButton { button, pressed });
            }
            let command = runtime.program.window_command.take();
            for pressed in [true, false] {
                runtime.event(&Event::Key(KeyEvent {
                    key: Key::Space,
                    pressed,
                    repeat: false,
                    text: pressed.then(|| " ".into()),
                    modifiers: Default::default(),
                }));
            }
            (command, runtime.program.window_command.take())
        };
        let mut locked = drawn(Desktop::new(false));
        let field = crate::input::node(&locked, crate::PASSWORD_ID).unwrap();
        for (label, action) in [
            ("Minimize", Minimize),
            ("Maximize", ToggleMaximize),
            ("Close Sesame", Close),
        ] {
            assert_eq!(press(&mut locked, label), (Some(action), None), "{label}");
            assert_eq!(locked.view().focused(), Some(field), "{label}");
        }
        let mut open = drawn(Desktop::overview(false, true, 10));
        for (label, action) in [("Minimize", Minimize), ("Close Sesame", Close)] {
            assert_eq!(press(&mut open, label), (Some(action), None), "{label}");
            assert_eq!(open.view().focused(), None, "{label}");
        }
    }

    #[test]
    fn the_window_keeps_still_once_the_processor_has_to_draw_it() {
        use platform::FrameBackend::{Cpu, Vulkan};
        for (frames, moving) in [
            (vec![Vulkan], true),
            (vec![Cpu], false),
            (vec![Vulkan, Cpu], false),
            (vec![Cpu, Vulkan], false),
        ] {
            let sheet = Stylesheet::parse(&crate::assets::styles());
            let style = crate::stylist(sheet, 1100., 800., false);
            let mut window = Application::new(Desktop::new(false)).window(style, SystemText::new());
            window.runtime.view_mut().update().unwrap();
            let wants_frames = |window: &Window| {
                let view = window.runtime.view();
                view.wake_time().is_some_and(|at| at < view.clock() + 0.03)
            };
            assert!(wants_frames(&window));
            for frame in frames {
                window.presented(frame);
            }
            let step = |window: &mut Window| {
                for _ in 0..3 {
                    window.runtime.advance(std::time::Duration::from_millis(20));
                    window.runtime.view_mut().update().unwrap();
                }
                wants_frames(window)
            };
            assert_eq!(step(&mut window), moving);
            window.runtime.program.page = Some(crate::Page::Vault);
            window
                .runtime
                .sender()
                .send(crate::Msg::Theme(true))
                .unwrap();
            assert_eq!(step(&mut window), moving);
            let settings = Event::Settings(platform::Settings::default());
            window.event(&settings);
            assert_eq!(window.runtime.view().stylist.env.reduced_motion, !moving);
        }
    }

    #[test]
    fn native_theme_updates_the_editor_and_respects_a_pinned_theme() {
        let mut desktop = Desktop::overview(false, true, 100);
        desktop.begin_edit(None);
        let style = crate::stylist(Stylesheet::parse(""), 1100., 800., false);
        let mut window = Application::new(desktop).window(style, SystemText::new());
        window.follow_system = true;
        assert!(window.system_theme_changed(true).redraw);
        assert!(window.runtime.program.dark && window.runtime.program.editing());
        assert!(window.runtime.view().stylist.env.dark);
        window.follow_system = false;
        assert!(!window.system_theme_changed(false).redraw);
        assert!(window.runtime.program.dark);
    }

    #[test]
    fn lock_and_retirement_wipe_entered_passwords_and_reset_findings() {
        use crate::backend::{Fields, Row};
        use latticeui::secret::Secret;
        use latticeui::ui::Program;

        let mut desktop = Desktop::overview(false, true, 10);
        desktop
            .passwords
            .insert(0, Secret::from("fictional-edited-secret"));
        assert!(!desktop.passwords.is_empty());

        let style = crate::stylist(Stylesheet::parse(""), 1100., 800., false);
        let mut rt = Application::new(desktop).into_runtime(style, FixedAdvance);
        rt.sender().send(crate::Msg::Lock).unwrap();
        rt.tick(std::time::Instant::now());
        assert!(rt.program.passwords.is_empty());

        rt.program
            .passwords
            .insert(0, Secret::from("fictional-retired-secret"));
        rt.program.findings_count = 999;
        let _ = rt.program.checkup();
        rt.program.document_retired();
        assert!(rt.program.passwords.is_empty());

        struct MemoryVault;
        impl crate::backend::Vault for MemoryVault {
            fn save(
                &mut self,
                _: crate::backend::Draft,
                _: Option<Secret>,
                _: &dyn Fn() -> bool,
            ) -> Result<Row, crate::backend::Failure> {
                Err(crate::backend::Failure::Conflict)
            }
            fn reopen(&mut self) -> Result<Vec<Row>, crate::backend::Failure> {
                Ok(vec![Row {
                    has_password: false,
                    favourite: false,
                    revision: 1,
                    fields: Fields {
                        name: "Weak entry".into(),
                        ..Default::default()
                    },
                }])
            }
            fn search(&mut self, _: &str) -> Result<Vec<usize>, crate::backend::Failure> {
                Ok(Vec::new())
            }
            fn lock(&mut self) {}
        }

        let mut vaulted = Desktop::with_vault(false, Vec::new(), MemoryVault);
        vaulted.findings_count = 5;
        let _ = vaulted.checkup();
        vaulted.document_retired();
        assert_eq!(vaulted.findings_count, 0);
    }

    #[test]
    fn the_window_stays_out_of_screenshots_when_its_host_says_so() {
        use latticeui::ui::{ResetSender, Sender};

        struct Host(bool);
        impl crate::approval::Bridge for Host {
            fn bind(&self, _: Sender<crate::Msg>) {}
            fn focus(&self, _: bool) {}
            fn bind_reset(&self, _: ResetSender<crate::Msg>) {}
            fn excluded_from_capture(&self) -> bool {
                self.0
            }
        }

        let style = crate::stylist(Stylesheet::parse(""), 1100., 800., false);
        let mut window =
            Application::new(Desktop::overview(false, true, 10)).window(style, SystemText::new());
        assert!(!window.excluded_from_capture());
        for hides in [true, false] {
            window.bind_broker(std::sync::Arc::new(Host(hides)));
            assert_eq!(window.excluded_from_capture(), hides);
        }
    }

    #[test]
    fn every_reset_connects_a_new_lock_channel() {
        use latticeui::ui::{ResetSender, Sender};
        use platform::shell::ShellEvent;
        use std::sync::{Arc, Mutex};

        #[derive(Default)]
        struct Locks(Mutex<Option<ResetSender<crate::Msg>>>);
        impl crate::approval::Bridge for Locks {
            fn bind(&self, _: Sender<crate::Msg>) {}
            fn focus(&self, _: bool) {}
            fn bind_reset(&self, sender: ResetSender<crate::Msg>) {
                *self.0.lock().unwrap() = Some(sender);
            }
        }

        let cut = platform::KeyEvent {
            key: platform::Key::Char('x'),
            pressed: true,
            repeat: false,
            text: None,
            modifiers: platform::Modifiers {
                ctrl: true,
                ..Default::default()
            },
        };
        let settings = || Event::Settings(platform::Settings::default());
        type Route<'a> = (&'a str, Box<dyn Fn(&mut Window) -> Reply + 'a>);
        let routes: [Route; 7] = [
            ("tick", Box::new(|w| w.tick(std::time::Instant::now()))),
            ("focus", Box::new(|w| w.event(&Event::Focus(true)))),
            (
                "quick access",
                Box::new(|w| w.event(&Event::Shell(ShellEvent::QuickAccess))),
            ),
            (
                "activate",
                Box::new(|w| w.event(&Event::Shell(ShellEvent::Activate))),
            ),
            ("cut", Box::new(|w| w.cut_selection(&cut, &mut |_| false))),
            ("settings", Box::new(|w| w.event(&settings()))),
            (
                "settings with reduced motion",
                Box::new(|w| {
                    w.reduce_motion = true;
                    let reply = w.event(&settings());
                    w.reduce_motion = false;
                    reply
                }),
            ),
        ];
        let style = crate::stylist(Stylesheet::parse(""), 1100., 800., false);
        let mut window =
            Application::new(Desktop::overview(false, true, 10)).window(style, SystemText::new());
        let locks = Arc::new(Locks::default());
        window.bind_broker(locks.clone());
        let lock = || {
            let sender = locks.0.lock().unwrap().take();
            sender.is_some_and(|sender| sender.send(crate::Msg::Lock).is_ok())
        };
        for (route, reset) in &routes {
            assert!(lock(), "no live lock channel before {route}");
            assert!(reset(&mut window).session_reset, "{route}");
        }
        assert!(locks.0.lock().unwrap().is_some());
        for route in ["theme", "tray lock"] {
            window.runtime.sender().send(crate::Msg::Lock).unwrap();
            locks.0.lock().unwrap().take();
            let reply = if route == "theme" {
                window.follow_system = true;
                window.system_theme_changed(true)
            } else {
                window.event(&Event::Shell(ShellEvent::TrayLock))
            };
            assert!(reply.session_reset, "{route}");
            assert!(locks.0.lock().unwrap().is_some(), "{route}");
        }
        assert!(lock());
    }

    #[test]
    fn a_copy_requested_the_moment_the_window_is_focused_is_delivered() {
        use crate::approval::{Bridge, ClipboardJob, Event as Live};
        use std::sync::{Arc, Mutex, atomic::AtomicBool, mpsc};

        struct Waiting {
            sender: Mutex<Option<latticeui::ui::Sender<crate::Msg>>>,
            job: Arc<ClipboardJob>,
        }
        impl Bridge for Waiting {
            fn bind(&self, sender: latticeui::ui::Sender<crate::Msg>) {
                *self.sender.lock().unwrap() = Some(sender);
            }
            fn bind_reset(&self, _: latticeui::ui::ResetSender<crate::Msg>) {}
            fn focus(&self, _: bool) {
                let sender = self.sender.lock().unwrap();
                let copy = crate::Msg::Live(Live::Clipboard(self.job.clone()));
                sender.as_ref().unwrap().send(copy).unwrap();
            }
        }

        let style = crate::stylist(Stylesheet::parse(""), 1100., 800., false);
        let mut window =
            Application::new(Desktop::overview(false, true, 10)).window(style, SystemText::new());
        let (reply, answer) = mpsc::sync_channel(4);
        window.bind_broker(Arc::new(Waiting {
            sender: Mutex::new(None),
            job: Arc::new(ClipboardJob {
                value: "fictional-value".into(),
                lifetime: std::time::Duration::from_secs(30),
                expires: None,
                from_quick_access: false,
                active: AtomicBool::new(true),
                reply,
            }),
        }));
        window.event(&Event::Focus(true));
        window.runtime.advance(std::time::Duration::ZERO);
        assert_eq!(window.clipboard().len(), 1);
        window.clipboard_written(true);
        assert_eq!(answer.try_recv(), Ok(true));
        window.event(&Event::Focus(false));
        window.runtime.advance(std::time::Duration::ZERO);
        assert_eq!(answer.try_recv(), Ok(false));
    }

    #[test]
    fn only_a_choice_in_quick_access_copies_behind_another_window() {
        use crate::approval::{ClipboardJob, Event as Live};
        use std::sync::{Arc, atomic::AtomicBool, mpsc};

        let style = crate::stylist(Stylesheet::parse(""), 1100., 800., false);
        let mut window =
            Application::new(Desktop::overview(false, true, 10)).window(style, SystemText::new());
        let mut copy = |from_quick_access, then: &[Live]| {
            let (reply, answer) = mpsc::sync_channel(4);
            let job = ClipboardJob {
                value: "fictional-value".into(),
                lifetime: std::time::Duration::from_secs(30),
                expires: None,
                from_quick_access,
                active: AtomicBool::new(true),
                reply,
            };
            let sender = window.runtime.sender();
            let job = Live::Clipboard(Arc::new(job));
            for event in [Live::Focus(false), job].iter().chain(then) {
                sender.send(crate::Msg::Live(event.clone())).unwrap();
            }
            window.runtime.advance(std::time::Duration::ZERO);
            let copied = window.clipboard().len();
            if copied > 0 {
                window.clipboard_written(true);
            }
            (copied, answer.try_recv())
        };
        assert_eq!(copy(false, &[]), (0, Ok(false)));
        assert_eq!(copy(true, &[]), (1, Ok(true)));
        assert_eq!(copy(true, &[Live::Focus(false)]), (1, Ok(true)));
        assert_eq!(copy(true, &[Live::Focus(true)]), (1, Ok(true)));
    }

    #[test]
    fn window_tick_applies_queued_theme_updates_beyond_batch_size() {
        let desktop = Desktop::overview(false, true, 10);
        let style = crate::stylist(Stylesheet::parse(""), 1100., 800., false);
        let mut window = Application::new(desktop).window(style, SystemText::new());
        let sender = window.runtime.sender();
        for _ in 0..40 {
            sender
                .send(crate::Msg::TitleBar(platform::TitleBarState::default()))
                .unwrap();
        }
        sender.send(crate::Msg::Theme(true)).unwrap();
        let now = std::time::Instant::now();
        let _ = window.tick(now);
        let reply = window.tick(now);
        assert!(reply.redraw);
        assert!(window.runtime.program.dark);
        assert!(window.runtime.view().stylist.env.dark);
        let root = window.runtime.view().doc.root();
        assert_eq!(
            window
                .runtime
                .view()
                .doc
                .element(root)
                .and_then(|e| e.get_attr("data-theme")),
            Some("dark")
        );
    }

    #[test]
    fn snapshot_refresh_recomputes_findings_count() {
        use crate::backend::{Fields, Record, Snapshot};
        use latticeui::secret::Secret;

        struct StaticVault;
        impl crate::backend::RecordVault for StaticVault {
            fn unlock(
                &mut self,
                _: Secret,
                _: &dyn Fn() -> bool,
            ) -> Result<Snapshot, crate::backend::Failure> {
                Err(crate::backend::Failure::Denied)
            }
            fn refresh(&mut self) -> Result<Snapshot, crate::backend::Failure> {
                use crate::backend::Row;
                Ok(Snapshot {
                    folders: Vec::new(),
                    records: vec![
                        Record {
                            id: "r1".into(),
                            row: Row {
                                revision: 1,
                                has_password: false,
                                favourite: false,
                                fields: Fields {
                                    name: "Alpha".into(),
                                    ..Default::default()
                                },
                            },
                        },
                        Record {
                            id: "r2".into(),
                            row: Row {
                                revision: 1,
                                has_password: true,
                                favourite: false,
                                fields: Fields {
                                    name: "Beta".into(),
                                    ..Default::default()
                                },
                            },
                        },
                    ],
                })
            }
            fn save(
                &mut self,
                _: crate::backend::Draft<String, String>,
                _: Option<Secret>,
                _: &dyn Fn() -> bool,
            ) -> Result<Record, crate::backend::Failure> {
                Err(crate::backend::Failure::Conflict)
            }
            fn search(&mut self, _: &str) -> Result<Vec<String>, crate::backend::Failure> {
                Ok(Vec::new())
            }
            fn lock(&mut self) {}
        }

        let initial = Snapshot {
            folders: Vec::new(),
            records: Vec::new(),
        };
        let model = Desktop::with_records(false, initial, StaticVault).unwrap();
        let style = crate::stylist(Stylesheet::parse(""), 1100., 800., false);
        let mut rt = Application::new(model).into_runtime(style, FixedAdvance);
        rt.program.findings_count = 7;
        rt.sender().send(crate::Msg::Refresh).unwrap();
        for _ in 0..50 {
            rt.tick(std::time::Instant::now());
            if rt.program.entry_count() == 2 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(rt.program.entry_count(), 2);
        assert_eq!(rt.program.findings_count, 0);
    }
}
