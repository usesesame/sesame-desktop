use super::login_session::{LOGIND, LOGIND_PATH, Logind, Session, SystemLogind, is_absent};
use crate::test_profile::TempDataDir;
use std::io::{self, BufRead, BufReader};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use zbus::blocking::{Connection, connection::Builder};
use zbus::zvariant::OwnedObjectPath;
use zbus::{Error, Message};

const SESSION_PATH: &str = "/org/freedesktop/login1/session/c1";
const USER_PATH: &str = "/org/freedesktop/login1/user/ada";
const NO_OWNER: &str = "org.freedesktop.DBus.Error.NameHasNoOwner";
const NO_SESSION: &str = "org.freedesktop.login1.NoSessionForPID";
const DENIED: &str = "org.freedesktop.DBus.Error.AccessDenied";
const NO_REPLY: &str = "org.freedesktop.DBus.Error.NoReply";

#[derive(Clone)]
struct Answers {
    owner: zbus::Result<String>,
    activatable_names: zbus::Result<Vec<String>>,
    own_session: zbus::Result<OwnedObjectPath>,
    user_sessions: zbus::Result<Vec<Session>>,
}

impl Logind for Answers {
    fn owner(&self) -> zbus::Result<String> {
        self.owner.clone()
    }
    fn activatable_names(&self) -> zbus::Result<Vec<String>> {
        self.activatable_names.clone()
    }
    fn own_session(&self, owner: &str) -> zbus::Result<OwnedObjectPath> {
        assert_eq!(owner, ":1.7");
        self.own_session.clone()
    }
    fn user_sessions(&self, owner: &str) -> zbus::Result<Vec<Session>> {
        assert_eq!(owner, ":1.7");
        self.user_sessions.clone()
    }
}

fn refused(name: &str) -> Error {
    let message = Message::method_call("/", "Fictional")
        .unwrap()
        .build(&())
        .unwrap();
    Error::MethodError(name.try_into().unwrap(), None, message)
}

fn timed_out() -> Error {
    io::Error::from(io::ErrorKind::TimedOut).into()
}

fn unreachable(kind: io::ErrorKind) -> zbus::Result<Answers> {
    let address = "unix:path=/nonexistent".parse().unwrap();
    Err(Error::Connection(io::Error::from(kind).into(), address))
}

fn sessions<const N: usize>(found: [(&str, bool); N]) -> Answers {
    Answers {
        owner: Ok(":1.7".into()),
        activatable_names: Ok(vec![LOGIND.into()]),
        own_session: Err(refused(NO_SESSION)),
        user_sessions: Ok(found
            .map(|(kind, remote)| Session {
                remote,
                kind: kind.into(),
            })
            .into()),
    }
}

#[test]
fn no_system_bus_is_absence() {
    assert!(is_absent(unreachable(io::ErrorKind::NotFound)));
}

#[test]
fn a_bus_that_refuses_or_stalls_is_not_absence() {
    for kind in [
        io::ErrorKind::PermissionDenied,
        io::ErrorKind::ConnectionRefused,
        io::ErrorKind::TimedOut,
    ] {
        assert!(!is_absent(unreachable(kind)), "{kind:?}");
    }
    assert!(!is_absent(Err::<Answers, _>(timed_out())));
}

fn without_owner(activatable_names: zbus::Result<Vec<String>>) -> Answers {
    Answers {
        owner: Err(refused(NO_OWNER)),
        activatable_names,
        ..sessions([])
    }
}

#[test]
fn no_logind_owner_and_nothing_to_start_is_absence() {
    let others = vec!["org.freedesktop.login1.Fictional".into()];
    assert!(is_absent(Ok(without_owner(Ok(others)))));
    assert!(is_absent(Ok(without_owner(Ok(vec![])))));
}

#[test]
fn a_logind_that_is_installed_but_not_up_is_not_absence() {
    assert!(!is_absent(Ok(without_owner(Ok(vec![LOGIND.into()])))));
}

#[test]
fn a_failed_or_timed_out_list_of_activatable_names_is_not_absence() {
    for error in [timed_out(), refused(NO_REPLY), refused(DENIED)] {
        assert!(!is_absent(Ok(without_owner(Err(error.clone())))), "{error}");
    }
}

#[test]
fn no_session_at_all_is_absence() {
    assert!(is_absent(Ok(sessions([]))));
}

#[test]
fn only_text_and_remote_sessions_are_absence() {
    assert!(is_absent(Ok(sessions([
        ("tty", false),
        ("unspecified", false),
        ("x11", true),
    ]))));
}

#[test]
fn any_local_graphical_session_is_not_absence() {
    for found in [
        sessions([("wayland", false), ("x11", false)]),
        sessions([("wayland", false), ("wayland", true)]),
        sessions([("mir", false), ("tty", false)]),
    ] {
        assert!(!is_absent(Ok(found)));
    }
}

#[test]
fn a_session_of_its_own_is_not_absence() {
    assert!(!is_absent(Ok(Answers {
        own_session: Ok(SESSION_PATH.try_into().unwrap()),
        ..sessions([])
    })));
}

#[test]
fn a_timeout_or_a_denied_lookup_is_not_absence() {
    for error in [timed_out(), refused(NO_REPLY), refused(DENIED)] {
        for failing in [
            Answers {
                owner: Err(error.clone()),
                ..sessions([])
            },
            Answers {
                own_session: Err(error.clone()),
                ..sessions([])
            },
            Answers {
                user_sessions: Err(error.clone()),
                ..sessions([])
            },
        ] {
            assert!(!is_absent(Ok(failing)), "{error}");
        }
    }
}

#[test]
fn the_probe_reads_a_real_bus() {
    let absent =
        |bus: &TestBus| is_absent(SystemLogind::on(Builder::address(bus.address()).unwrap()));
    let without_logind = TestBus::start();
    assert!(absent(&without_logind));
    drop(without_logind);
    let services = TempDataDir::new("services");
    let folder = services.0.join("dbus-1/services");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join("org.freedesktop.login1.service"),
        format!("[D-BUS Service]\nName={LOGIND}\nExec=/bin/false\n"),
    )
    .unwrap();
    assert!(!absent(&TestBus::start_with_services(&services.0)));
    assert!(absent(&TestBus::with_logind([])));
    assert!(absent(&TestBus::with_logind([FakeSession("tty", false)])));
    assert!(absent(&TestBus::with_logind([FakeSession("x11", true)])));
    assert!(!absent(&TestBus::with_logind([FakeSession::wayland()])));
}

#[derive(Clone, Copy)]
pub(super) struct FakeSession(&'static str, bool);

impl FakeSession {
    pub(super) fn wayland() -> Self {
        Self("wayland", false)
    }
}

#[zbus::interface(name = "org.freedesktop.login1.Session")]
impl FakeSession {
    #[zbus(property, name = "Type")]
    fn kind(&self) -> &str {
        self.0
    }
    #[zbus(property)]
    fn remote(&self) -> bool {
        self.1
    }
    #[zbus(property)]
    fn class(&self) -> &str {
        "user"
    }
}

#[derive(zbus::DBusError, Debug)]
#[zbus(prefix = "org.freedesktop.login1")]
enum Refusal {
    #[zbus(error)]
    ZBus(Error),
    #[zbus(name = "NoSessionForPID")]
    NoSession(String),
}

type Listed = (String, u32, String, String, OwnedObjectPath);

struct Manager(Vec<Listed>);

#[zbus::interface(name = "org.freedesktop.login1.Manager")]
impl Manager {
    #[zbus(name = "GetSessionByPID")]
    fn own_session(&self, _pid: u32) -> Result<OwnedObjectPath, Refusal> {
        Err(Refusal::NoSession("fictional".into()))
    }
    #[zbus(name = "GetUserByPID")]
    fn own_user(&self, _pid: u32) -> OwnedObjectPath {
        USER_PATH.try_into().unwrap()
    }
    fn list_sessions(&self) -> Vec<Listed> {
        self.0.clone()
    }
}

struct User(Vec<(String, OwnedObjectPath)>);

#[zbus::interface(name = "org.freedesktop.login1.User")]
impl User {
    #[zbus(property)]
    fn display(&self) -> (String, OwnedObjectPath) {
        self.0
            .first()
            .cloned()
            .unwrap_or_else(|| (String::new(), "/".try_into().unwrap()))
    }
    #[zbus(property)]
    fn sessions(&self) -> Vec<(String, OwnedObjectPath)> {
        self.0.clone()
    }
}

pub(super) struct TestBus {
    daemon: Child,
    address: String,
    logind: Option<Connection>,
}

impl TestBus {
    fn start() -> Self {
        Self::start_with_services(Path::new("/nonexistent"))
    }

    fn start_with_services(data_home: &Path) -> Self {
        let mut daemon = Command::new("dbus-daemon")
            .env("XDG_DATA_HOME", data_home)
            .args(["--session", "--nofork", "--print-address=1"])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut address = String::new();
        BufReader::new(daemon.stdout.take().unwrap())
            .read_line(&mut address)
            .unwrap();
        Self {
            daemon,
            address: address.trim().to_owned(),
            logind: None,
        }
    }

    pub(super) fn with_logind<const N: usize>(sessions: [FakeSession; N]) -> Self {
        let mut bus = Self::start();
        let user = unsafe { libc::getuid() };
        let path = |index: usize| {
            OwnedObjectPath::try_from(format!("{LOGIND_PATH}/session/c{index}")).unwrap()
        };
        let owned = (0..N)
            .map(|index| (format!("c{index}"), path(index)))
            .collect();
        let listed = (0..N)
            .map(|index| {
                let name = format!("c{index}");
                (name, user, "ada".into(), "seat0".into(), path(index))
            })
            .collect();
        let mut logind = Builder::address(bus.address())
            .unwrap()
            .serve_at(LOGIND_PATH, Manager(listed))
            .unwrap()
            .serve_at(USER_PATH, User(owned))
            .unwrap();
        for (index, session) in sessions.into_iter().enumerate() {
            logind = logind.serve_at(path(index), session).unwrap();
        }
        let logind = logind.name(LOGIND).unwrap().build().unwrap();
        bus.logind = Some(logind);
        bus
    }

    pub(super) fn address(&self) -> &str {
        &self.address
    }
}

impl Drop for TestBus {
    fn drop(&mut self) {
        self.logind = None;
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
    }
}
