use sesame_native_ui::shell_bridge::LastUse;
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct ComputerUse(system::Input);

impl LastUse for ComputerUse {
    fn last_use(&mut self) -> Option<Instant> {
        let asked = Instant::now();
        asked.checked_sub(self.0.idle_for()?)
    }
}

#[cfg(all(test, target_os = "linux"))]
pub(super) use system::{MUTTER, MUTTER_PATH};

#[cfg(all(test, target_os = "linux"))]
impl ComputerUse {
    pub(super) fn on(
        connect: impl Fn() -> zbus::Result<zbus::blocking::connection::Builder<'static>>
        + Send
        + 'static,
        elsewhere: impl FnMut() -> Option<Duration> + Send + 'static,
    ) -> Self {
        Self(system::Input::on(connect, elsewhere))
    }
}

#[cfg(windows)]
mod system {
    use super::Duration;
    use windows_sys::Win32::System::SystemInformation::GetTickCount;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};

    #[derive(Default)]
    pub(super) struct Input;

    impl Input {
        pub(super) fn idle_for(&mut self) -> Option<Duration> {
            let mut last = LASTINPUTINFO {
                cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
                dwTime: 0,
            };
            if unsafe { GetLastInputInfo(&mut last) } == 0 {
                return None;
            }
            Some(super::ticks_between(last.dwTime, unsafe { GetTickCount() }))
        }
    }
}

#[cfg(all(test, windows))]
mod windows_tests {
    use super::{Duration, system::Input};
    use windows_sys::Win32::System::SystemInformation::GetTickCount64;

    #[test]
    fn windows_says_how_long_the_computer_was_idle() {
        let idle = Input.idle_for().expect("Windows answers");
        assert!(idle <= Duration::from_millis(unsafe { GetTickCount64() }));
    }
}

#[cfg(any(windows, test))]
pub(super) fn ticks_between(earlier: u32, now: u32) -> Duration {
    Duration::from_millis(now.wrapping_sub(earlier).into())
}

#[cfg(target_os = "linux")]
mod system {
    use super::Duration;
    use latticeui::platform::LastInput;
    use zbus::blocking::{Connection, connection::Builder};

    pub(crate) const MUTTER: &str = "org.gnome.Mutter.IdleMonitor";
    pub(crate) const MUTTER_PATH: &str = "/org/gnome/Mutter/IdleMonitor/Core";
    const TIMEOUT: Duration = Duration::from_millis(500);

    type Connect = Box<dyn Fn() -> zbus::Result<Builder<'static>> + Send>;
    type Elsewhere = Box<dyn FnMut() -> Option<Duration> + Send>;

    pub(super) struct Input {
        connect: Connect,
        bus: Option<Connection>,
        elsewhere: Elsewhere,
    }

    impl Default for Input {
        fn default() -> Self {
            let mut input = LastInput::watch();
            Self::on(Builder::session, move || input.idle_for())
        }
    }

    impl Input {
        pub(super) fn on(
            connect: impl Fn() -> zbus::Result<Builder<'static>> + Send + 'static,
            elsewhere: impl FnMut() -> Option<Duration> + Send + 'static,
        ) -> Self {
            Self {
                connect: Box::new(connect),
                bus: None,
                elsewhere: Box::new(elsewhere),
            }
        }

        pub(super) fn idle_for(&mut self) -> Option<Duration> {
            self.gnome_idle().or_else(|| (self.elsewhere)())
        }

        fn gnome_idle(&mut self) -> Option<Duration> {
            let bus = match self.bus.take() {
                Some(bus) => bus,
                None => (self.connect)()
                    .and_then(|bus| bus.method_timeout(TIMEOUT).build())
                    .ok()?,
            };
            let idle = mutter_idle(&bus)?;
            self.bus = Some(bus);
            Some(idle)
        }
    }

    fn mutter_idle(bus: &Connection) -> Option<Duration> {
        bus.call_method(Some(MUTTER), MUTTER_PATH, Some(MUTTER), "GetIdletime", &())
            .ok()?
            .body()
            .deserialize::<u64>()
            .ok()
            .map(Duration::from_millis)
    }
}
