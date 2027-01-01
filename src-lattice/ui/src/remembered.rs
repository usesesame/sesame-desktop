use crate::Desktop;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Remembered {
    pub theme: Theme,
    pub sort: usize,
    pub keep_in_tray: bool,
    pub shortcut: String,
    pub list_width: u32,
    pub home: Vec<String>,
}

pub(crate) const LIST_WIDTHS: std::ops::RangeInclusive<u32> = 300..=460;
pub(crate) const LIST_WIDTH: u32 = 340;

pub(crate) struct Memory {
    choice: Remembered,
    save: Box<dyn Fn(&Remembered)>,
}

impl Desktop {
    pub fn remembering(mut self, choice: Remembered, save: impl Fn(&Remembered) + 'static) -> Self {
        self.list.sort = choice.sort.min(crate::SORT_MODES.len() - 1);
        if LIST_WIDTHS.contains(&choice.list_width) {
            self.list_width = choice.list_width;
        }
        self.home.layout = crate::HomeLayout::from_saved(choice.home.iter().map(String::as_str));
        self.memory = Some(Memory {
            choice,
            save: Box::new(save),
        });
        self
    }

    pub(crate) fn remember(&mut self, change: impl FnOnce(&mut Remembered)) {
        let Some(memory) = &mut self.memory else {
            return;
        };
        let mut next = memory.choice.clone();
        change(&mut next);
        if next != memory.choice {
            (memory.save)(&next);
            memory.choice = next;
        }
    }

    pub(crate) fn restore_registrations(&mut self) {
        let Some(memory) = &self.memory else { return };
        let Some(host) = self
            .shell_host
            .as_mut()
            .filter(|host| host.registers_in_background())
        else {
            return;
        };
        let shell = &mut self.integrations.shell;
        if memory.choice.keep_in_tray && host.set_tray(true).is_ok() {
            shell.registration_pending = true;
            self.hide_into_tray = host.opened_minimized();
        }
        let saved = &memory.choice.shortcut;
        shell.quick_access_shortcut.clone_from(saved);
        shell.shortcut_input.clone_from(saved);
        if !host.capabilities().global_shortcuts {
            shell.shortcut_keyless = true;
            return;
        }
        let registering = crate::integrations::validate_quick_access_shortcut(saved)
            .is_ok_and(|shortcut| host.apply_quick_access_shortcut(&shortcut).is_ok());
        shell.restoring_shortcut = registering;
        if !registering {
            shell.shortcut_refused =
                Some("Sesame can't use your saved keys. Choose another shortcut.");
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::approval::{Event, ShortcutAnswer};
    use crate::shell_bridge::ShellHost;
    use crate::{IntegrationMsg, Msg, input};
    use latticeui::platform::WindowCommand;
    use latticeui::platform::shell::{ShellCapabilities, capabilities};
    use latticeui::ui::{Context, Program};
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    struct Calls(Mutex<Vec<String>>);
    struct Host(Arc<Calls>, bool);

    impl ShellHost for Host {
        fn capabilities(&self) -> ShellCapabilities {
            ShellCapabilities {
                system_tray: true,
                global_shortcuts: self.1,
                ..capabilities()
            }
        }
        fn registers_in_background(&self) -> bool {
            true
        }
        fn opened_minimized(&self) -> bool {
            true
        }
        fn set_tray(&mut self, on: bool) -> Result<(), String> {
            self.0.0.lock().unwrap().push(format!("tray {on}"));
            Ok(())
        }
        fn open_external_url(
            &mut self,
            _: &str,
            _: Box<dyn Fn() -> bool + Send>,
        ) -> Result<(), String> {
            Ok(())
        }
        fn set_autostart(&mut self, _: bool, _: bool) -> Result<(), String> {
            Ok(())
        }
        fn apply_quick_access_shortcut(&mut self, keys: &str) -> Result<(), String> {
            self.0.0.lock().unwrap().push(keys.into());
            Ok(())
        }
    }

    type Saves = Arc<Mutex<Vec<Remembered>>>;

    fn chosen(shortcut: &str) -> Remembered {
        Remembered {
            theme: Theme::Dark,
            sort: 3,
            keep_in_tray: true,
            shortcut: shortcut.into(),
            list_width: 412,
            home: vec!["-recent".into()],
        }
    }

    fn desktop(choice: Remembered) -> (Desktop, Arc<Calls>, Saves) {
        desktop_with(choice, true)
    }

    fn desktop_with(choice: Remembered, shortcuts: bool) -> (Desktop, Arc<Calls>, Saves) {
        let calls = Arc::new(Calls::default());
        let saves = Saves::default();
        let record = saves.clone();
        let desktop = Desktop::overview(true, true, 4)
            .with_shell_host(Host(calls.clone(), shortcuts))
            .remembering(choice, move |next| {
                record.lock().unwrap().push(next.clone());
            });
        (desktop, calls, saves)
    }

    #[test]
    fn saved_choices_return_without_being_saved_again() {
        let (mut desktop, calls, saves) = desktop(chosen("Ctrl+Shift+K"));
        desktop.restore_registrations();
        assert_eq!(*calls.0.lock().unwrap(), ["tray true", "Ctrl+Shift+K"]);
        assert_eq!(desktop.list.sort, 3);
        let mut cx = Context::default();
        desktop.update(Msg::Live(Event::Tray(true, true)), &mut cx);
        desktop.update(
            Msg::Live(Event::Shortcut(ShortcutAnswer::Ready(
                "Ctrl+Shift+K".into(),
            ))),
            &mut cx,
        );
        let shell = &desktop.integrations.shell;
        assert!(shell.tray_enabled && shell.notice.is_none() && !shell.registration_pending);
        assert_eq!(shell.quick_access_shortcut, "Ctrl+Shift+K");
        assert!(saves.lock().unwrap().is_empty());
    }

    #[test]
    fn a_desktop_without_a_shortcut_service_gets_advice_instead_of_an_error() {
        let (mut desktop, calls, saves) = desktop_with(chosen("Ctrl+Shift+K"), false);
        desktop.restore_registrations();
        assert_eq!(*calls.0.lock().unwrap(), ["tray true"]);
        let shell = &desktop.integrations.shell;
        assert!(shell.shortcut_keyless && shell.shortcut_error.is_none());
        assert_eq!(shell.quick_access_shortcut, "Ctrl+Shift+K");
        assert!(saves.lock().unwrap().is_empty());
    }

    #[test]
    fn a_failed_registration_keeps_the_saved_choice() {
        let (mut desktop, _, saves) = desktop(chosen("Ctrl+Shift+K"));
        desktop.restore_registrations();
        let mut cx = Context::default();
        desktop.update(Msg::Live(Event::Tray(false, false)), &mut cx);
        desktop.update(
            Msg::Live(Event::Shortcut(ShortcutAnswer::Taken {
                old_keys_work: true,
            })),
            &mut cx,
        );
        assert!(!desktop.integrations.shell.tray_enabled);
        assert!(desktop.integrations.shell.shortcut_error.is_some());
        assert!(saves.lock().unwrap().is_empty());
    }

    #[test]
    fn a_minimized_start_hides_only_once_the_tray_icon_exists() {
        for (tray, expected) in [(true, Some(WindowCommand::Hide)), (false, None)] {
            let (mut desktop, _, _) = desktop(chosen("Ctrl+Shift+K"));
            desktop.restore_registrations();
            assert!(desktop.window_command.is_none());
            let mut cx = Context::default();
            desktop.update(Msg::Live(Event::Tray(tray, tray)), &mut cx);
            assert_eq!(desktop.window_command.take(), expected);
            desktop.update(Msg::Live(Event::Tray(true, true)), &mut cx);
            assert_eq!(desktop.window_command.take(), None);
        }
        let (mut desktop, _, _) = desktop(chosen("Ctrl+Shift+K"));
        desktop.restore_registrations();
        let mut cx = Context::default();
        desktop.update(Msg::Live(Event::Activate), &mut cx);
        desktop.update(Msg::Live(Event::Tray(true, true)), &mut cx);
        assert_eq!(desktop.window_command, Some(WindowCommand::ShowAndFocus));
    }

    fn window(desktop: Desktop) -> crate::window::Window {
        let sheet = latticeui::css::sheet::Stylesheet::parse("");
        let style = crate::stylist(sheet, 1100., 800., false);
        crate::Application::new(desktop).window(style, latticeui::text::SystemText::new())
    }

    #[test]
    fn a_minimized_start_waits_for_a_bar_that_opens_later() {
        let waiting = || {
            let (mut desktop, _, _) = desktop(chosen("Ctrl+Shift+K"));
            desktop.restore_registrations();
            let mut cx = Context::default();
            desktop.update(Msg::Live(Event::TrayShown(false)), &mut cx);
            desktop.update(Msg::Live(Event::Tray(true, true)), &mut cx);
            assert!(desktop.window_command.is_none());
            desktop
        };
        let mut cx = Context::default();
        let mut asleep = waiting();
        asleep.update(Msg::Live(Event::TrayShown(true)), &mut cx);
        assert_eq!(asleep.window_command.take(), Some(WindowCommand::Hide));
        asleep.update(Msg::Live(Event::TrayShown(false)), &mut cx);
        asleep.update(Msg::Live(Event::TrayShown(true)), &mut cx);
        assert_eq!(asleep.window_command, None);

        let mut picking = waiting();
        picking.update(Msg::OpenQuick, &mut cx);
        picking.window_command = None;
        picking.update(Msg::Live(Event::TrayShown(true)), &mut cx);
        assert_eq!(picking.window_command, None);

        let mut used = window(waiting());
        latticeui::platform::App::event(
            &mut used,
            &latticeui::platform::Event::PointerButton {
                button: latticeui::platform::Button::Left,
                pressed: true,
            },
        );
        let desktop = &mut used.runtime.program;
        desktop.update(Msg::Live(Event::TrayShown(true)), &mut cx);
        assert_eq!(desktop.window_command, None);
    }

    #[test]
    fn closing_quits_while_no_tray_would_bring_the_window_back() {
        let (mut desktop, _, _) = desktop(chosen("Ctrl+Shift+K"));
        let mut cx = Context::default();
        desktop.update(Msg::Live(Event::Tray(true, true)), &mut cx);
        for (shown, command) in [
            (false, WindowCommand::Close),
            (true, WindowCommand::Hide),
            (false, WindowCommand::Close),
        ] {
            desktop.update(Msg::Live(Event::TrayShown(shown)), &mut cx);
            desktop.command_window(WindowCommand::Close, &mut cx);
            assert_eq!(desktop.window_command.take(), Some(command));
        }
    }

    #[test]
    fn quit_ends_sesame_where_closing_only_hides_it() {
        use latticeui::platform::{self, App};
        let (mut desktop, _, _) = desktop(chosen("Ctrl+Shift+K"));
        desktop.integrations.shell.tray_enabled = true;
        let mut window = window(desktop);
        assert!(!window.event(&platform::Event::CloseRequested).close);
        assert_eq!(window.take_window_command(), Some(WindowCommand::Hide));
        let quit = Msg::Live(Event::Quit);
        window.runtime.sender().send(quit).unwrap();
        assert!(window.tick(std::time::Instant::now()).close);
        assert_eq!(window.take_window_command(), None);
        assert!(window.runtime.program.page.is_none());
    }

    #[test]
    fn a_close_from_the_desktop_follows_the_tray_choice() {
        use latticeui::platform::{self, App};
        let window = |tray| {
            let (mut desktop, _, _) = desktop(chosen("Ctrl+Shift+K"));
            desktop.integrations.shell.tray_enabled = tray;
            window(desktop)
        };
        let close = |window: &mut crate::window::Window| {
            let reply = window.event(&platform::Event::CloseRequested);
            (reply.close, window.take_window_command())
        };
        let hides = (false, Some(WindowCommand::Hide));
        assert_eq!(close(&mut window(true)), hides);
        assert_eq!(close(&mut window(false)), (true, None));

        let mut writing = window(true);
        writing.runtime.program.begin_edit(None);
        assert_eq!(close(&mut writing), hides);
        assert!(writing.runtime.program.editing());

        let mut locked = window(true);
        locked.runtime.sender().send(Msg::Lock).unwrap();
        assert!(locked.tick(std::time::Instant::now()).session_reset);
        assert_eq!(close(&mut locked), hides);
    }

    #[test]
    fn an_unusable_shortcut_is_reported_and_kept() {
        let (mut desktop, calls, saves) = desktop(chosen("Ctrl+Shift+Space"));
        desktop.restore_registrations();
        assert_eq!(*calls.0.lock().unwrap(), ["tray true"]);
        let shell = &desktop.integrations.shell;
        assert_eq!(shell.quick_access_shortcut, "Ctrl+Shift+Space");
        assert!(shell.shortcut_refused.is_some());
        assert!(saves.lock().unwrap().is_empty());
    }

    #[test]
    fn only_changes_made_by_a_person_are_saved() {
        let (desktop, _, saves) = desktop(chosen("Ctrl+Alt+S"));
        let mut rt = crate::workflows::tests::make_runtime(desktop);
        rt.sender().send(Msg::Theme(false)).unwrap();
        rt.advance(std::time::Duration::ZERO);
        assert!(!rt.program.dark);
        assert!(saves.lock().unwrap().is_empty());

        rt.sender()
            .send(Msg::Navigate(crate::Page::Settings))
            .unwrap();
        rt.advance(std::time::Duration::ZERO);
        crate::workflows::tests::click(&mut rt, "theme-light");
        crate::workflows::tests::click(&mut rt, "theme-system");
        assert!(input::node(&rt, "theme-system").is_some());
        let mut cx = Context::default();
        rt.program.update(Msg::Sort(1), &mut cx);
        rt.program
            .handle_integration(IntegrationMsg::ShellToggleTray, &mut cx);
        rt.program
            .update(Msg::Live(Event::Tray(false, true)), &mut cx);
        let saves = saves.lock().unwrap();
        assert_eq!(
            saves.iter().map(|next| next.theme).collect::<Vec<_>>(),
            [Theme::Light, Theme::System, Theme::System, Theme::System]
        );
        assert_eq!(
            saves.last(),
            Some(&Remembered {
                theme: Theme::System,
                sort: 1,
                keep_in_tray: false,
                shortcut: "Ctrl+Alt+S".into(),
                list_width: 412,
                home: vec!["-recent".into()],
            })
        );
    }
}
