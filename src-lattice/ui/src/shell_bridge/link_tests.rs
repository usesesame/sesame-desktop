use super::ShellHost;
use crate::backend::{Draft, Failure, Fields, Row, Vault};
use crate::{Application, Desktop, Msg, input, stylist};
use latticeui::css::sheet::Stylesheet;
use latticeui::layout::FixedAdvance;
use latticeui::platform::session::{HostState, Monitor};
use latticeui::platform::shell::{ShellCapabilities, capabilities};
use latticeui::secret::Secret;
use latticeui::ui::Runtime;
use latticeui::view::Action;
use std::sync::mpsc;
use std::time::Duration;

struct OneLogin;

impl Vault for OneLogin {
    fn save(&mut self, _: Draft, _: Option<Secret>, _: &dyn Fn() -> bool) -> Result<Row, Failure> {
        Err(Failure::Conflict)
    }
    fn reopen(&mut self) -> Result<Vec<Row>, Failure> {
        Ok(Vec::new())
    }
    fn search(&mut self, _: &str) -> Result<Vec<usize>, Failure> {
        Ok(vec![0])
    }
    fn lock(&mut self) {}
}

fn vault() -> Desktop {
    let fields = Fields {
        name: "Harbor".into(),
        website: "https://private.example.test/".into(),
        ..Default::default()
    };
    let harbor = Row {
        has_password: false,
        favourite: false,
        revision: 1,
        fields,
    };
    Desktop::with_vault(false, vec![harbor], OneLogin)
}

fn click_open_site(rt: &mut Runtime<Desktop, FixedAdvance>) {
    for id in ["account-0", "open-website"] {
        rt.view_mut().update().unwrap();
        let button = input::node(rt, id).unwrap();
        rt.apply(vec![Action::Click(button)]);
    }
}

struct Browser(mpsc::Sender<Box<dyn Fn() -> bool + Send>>);

impl ShellHost for Browser {
    fn capabilities(&self) -> ShellCapabilities {
        capabilities()
    }
    fn open_external_url(
        &mut self,
        _: &str,
        still_wanted: Box<dyn Fn() -> bool + Send>,
    ) -> Result<(), String> {
        self.0.send(still_wanted).map_err(|e| e.to_string())
    }
    fn set_autostart(&mut self, _: bool, _: bool) -> Result<(), String> {
        Ok(())
    }
    fn apply_quick_access_shortcut(&mut self, _: &str) -> Result<(), String> {
        Ok(())
    }
}

#[test]
fn a_link_is_wanted_only_until_sesame_or_the_screen_locks() {
    for screen_locks in [false, true] {
        let (browser, opened) = mpsc::channel();
        let (monitor, mut host) = Monitor::from_host(HostState::Active);
        let mut rt = Application::new(vault())
            .with_shell_host(Browser(browser))
            .watch_session(monitor)
            .into_runtime(
                stylist(Stylesheet::parse(""), 1100., 800., false),
                FixedAdvance,
            );
        click_open_site(&mut rt);
        let still_wanted = opened.try_recv().unwrap();
        assert!(still_wanted());
        if screen_locks {
            host.notify(HostState::Blocked);
        } else {
            rt.sender().send(Msg::Lock).unwrap();
            rt.advance(Duration::ZERO);
        }
        assert!(!still_wanted());
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use crate::integrations::IntegrationMsg;
    use crate::shell_bridge::{DesktopShell, LastUse};
    use latticeui::ui::Context;
    use std::collections::HashMap;
    use std::fs;
    use std::os::unix::{fs::PermissionsExt, net::UnixStream};
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command};
    use std::thread;
    use std::time::Instant;
    use zbus::blocking::{MessageIterator, connection::Builder};
    use zbus::message::Type;
    use zbus::zvariant::OwnedValue;

    const FOLDER: &str = "SESAME_TEST_FOLDER";
    const DAEMON: &str = "SESAME_TEST_BUS";
    const TEST: &str = "a_link_still_connecting_when_sesame_locks_reaches_no_browser";

    struct Never;

    impl LastUse for Never {
        fn last_use(&mut self) -> Option<Instant> {
            None
        }
    }

    struct Bus {
        daemon: Child,
        folder: PathBuf,
    }

    impl Bus {
        fn start() -> Self {
            let folder = std::env::temp_dir().join(format!("sesame-links-{}", std::process::id()));
            fs::create_dir_all(&folder).unwrap();
            let daemon = Command::new("dbus-daemon")
                .args(["--session", "--nofork", "--address"])
                .arg(address(&folder))
                .spawn()
                .expect("dbus-daemon must be installed to run this test");
            let bus = Self { daemon, folder };
            wait_until("starting the bus", || {
                UnixStream::connect(bus.folder.join("bus")).is_ok()
            });
            bus
        }
    }

    impl Drop for Bus {
        fn drop(&mut self) {
            let _ = self.daemon.kill();
            let _ = self.daemon.wait();
            let _ = fs::remove_dir_all(&self.folder);
        }
    }

    fn signal_bus(name: &str) {
        let command = format!("kill -{name} {}", std::env::var(DAEMON).unwrap());
        let sent = Command::new("sh").args(["-c", &command]).status();
        assert!(sent.unwrap().success());
    }

    fn address(folder: &Path) -> String {
        format!("unix:path={}", folder.join("bus").display())
    }

    fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
        let start = Instant::now();
        while !done() {
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "{what} took too long"
            );
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn connections(folder: &Path) -> usize {
        let bus = format!(" {}", folder.join("bus").display());
        let sockets = fs::read_to_string("/proc/net/unix").unwrap();
        sockets.lines().filter(|line| line.ends_with(&bus)).count()
    }

    fn a_link_is_opening() -> bool {
        fs::read_dir("/proc/self/task")
            .unwrap()
            .flatten()
            .filter_map(|task| fs::read_to_string(task.path().join("comm")).ok())
            .any(|name| name.starts_with("lattice-open-"))
    }

    fn click_lock_and_click_again(folder: &Path) {
        let host = DesktopShell::installed(PathBuf::new(), false, Never).unwrap();
        let mut rt = Application::new(vault())
            .with_shell_host(host)
            .into_runtime(
                stylist(Stylesheet::parse(""), 1100., 800., false),
                FixedAdvance,
            );
        signal_bus("STOP");
        let before = connections(folder);
        click_open_site(&mut rt);
        wait_until("connecting", || connections(folder) > before);
        assert!(a_link_is_opening());
        rt.sender().send(Msg::Lock).unwrap();
        rt.advance(Duration::ZERO);
        signal_bus("CONT");
        wait_until("dropping the link", || !a_link_is_opening());
        let allowed = IntegrationMsg::OpenExternalUrl("https://example.test/".into());
        rt.program
            .handle_integration(allowed, &mut Context::default());
        wait_until("the browser", || folder.join("browser-links").exists());
        wait_until("opening the link", || !a_link_is_opening());
    }

    #[test]
    fn a_link_still_connecting_when_sesame_locks_reaches_no_browser() {
        if let Some(folder) = std::env::var_os(FOLDER) {
            return click_lock_and_click_again(Path::new(&folder));
        }
        let bus = Bus::start();
        let portal = Builder::address(address(&bus.folder).as_str())
            .and_then(|builder| builder.build())
            .unwrap();
        portal
            .request_name("org.freedesktop.portal.Desktop")
            .unwrap();
        let (asked, portal_links) = mpsc::channel();
        let messages = MessageIterator::from(&portal);
        let refusing = portal.clone();
        thread::spawn(move || {
            for message in messages.flatten() {
                let header = message.header();
                if header.message_type() != Type::MethodCall {
                    continue;
                }
                if header.member().is_some_and(|member| member == "OpenURI") {
                    let body = message.body();
                    let (_, link, _): (&str, &str, HashMap<String, OwnedValue>) =
                        body.deserialize().unwrap();
                    asked.send(link.to_owned()).unwrap();
                }
                let refusal = "org.freedesktop.portal.Error.Failed";
                refusing.reply_error(&header, refusal, &()).unwrap();
            }
        });
        let browser = bus.folder.join("browser");
        let browser_links = bus.folder.join("browser-links");
        let script = format!("#!/bin/sh\necho \"$1\" >> '{}'\n", browser_links.display());
        fs::write(&browser, script).unwrap();
        fs::set_permissions(&browser, fs::Permissions::from_mode(0o700)).unwrap();

        let mut app = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                &format!("shell_bridge::link_tests::linux::{TEST}"),
            ])
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap())
            .env("BROWSER", &browser)
            .env("DBUS_SESSION_BUS_ADDRESS", address(&bus.folder))
            .env(FOLDER, &bus.folder)
            .env(DAEMON, bus.daemon.id().to_string())
            .spawn()
            .unwrap();
        let mut ended = None;
        wait_until("the app", || {
            ended = app.try_wait().unwrap();
            ended.is_some()
        });
        assert!(ended.unwrap().success());
        assert_eq!(
            portal_links.try_iter().collect::<Vec<_>>(),
            ["https://example.test/"]
        );
        assert_eq!(
            fs::read_to_string(browser_links).unwrap(),
            "https://example.test/\n"
        );
    }
}
