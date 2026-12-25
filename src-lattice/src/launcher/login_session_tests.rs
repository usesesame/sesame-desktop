use super::login_session::{
    LOGIND, LOGIND_PATH, Logind, Search, Session, SystemLogind, search, systemd_runs_at, watch,
};
use crate::test_profile::TempDataDir;
use std::io::{self, BufRead, BufReader};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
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
    booted: Result<bool, io::ErrorKind>,
    start: Option<zbus::Result<()>>,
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
    fn booted_with_systemd(&self) -> io::Result<bool> {
        self.booted.map_err(Into::into)
    }
    fn start(&self) -> zbus::Result<()> {
        self.start.clone().expect("logind must not be started here")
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

fn is_absent(bus: zbus::Result<impl Logind>) -> bool {
    search(bus, true) == Search::Absent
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
        booted: Ok(true),
        start: None,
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

fn not_up(
    booted: Result<bool, io::ErrorKind>,
    start: Option<zbus::Result<()>>,
) -> zbus::Result<Answers> {
    Ok(Answers {
        booted,
        start,
        ..without_owner(Ok(vec![LOGIND.into()]))
    })
}

#[test]
fn a_systemd_computer_waits_for_logind_without_starting_it() {
    assert_eq!(search(not_up(Ok(true), None), true), Search::Unclear);
}

#[test]
fn an_unreadable_systemd_folder_is_unclear_and_starts_nothing() {
    let unreadable = Err(io::ErrorKind::PermissionDenied);
    assert_eq!(search(not_up(unreadable, None), true), Search::Unclear);

    let folder = TempDataDir::new("systemd");
    let file = folder.0.join("file");
    std::fs::write(&file, b"").unwrap();
    assert!(systemd_runs_at(&folder.0).unwrap());
    assert!(!systemd_runs_at(&folder.0.join("missing")).unwrap());
    assert!(systemd_runs_at(&file.join("system")).is_err());
}

#[test]
fn a_logind_that_could_not_be_started_is_absence() {
    for name in [
        "org.freedesktop.DBus.Error.Spawn.ChildExited",
        "org.freedesktop.DBus.Error.Spawn.ExecFailed",
        "org.freedesktop.DBus.Error.ServiceUnknown",
    ] {
        let found = search(not_up(Ok(false), Some(Err(refused(name)))), true);
        assert_eq!(found, Search::Absent, "{name}");
    }
}

#[test]
fn a_start_that_times_out_or_is_denied_is_unclear() {
    for error in [
        timed_out(),
        refused(NO_REPLY),
        refused(DENIED),
        refused("org.freedesktop.DBus.Error.TimedOut"),
        refused("org.freedesktop.DBus.Error.Spawn.ForkFailed"),
        refused("org.freedesktop.DBus.Error.Spawn.NoMemory"),
    ] {
        let found = search(not_up(Ok(false), Some(Err(error.clone()))), true);
        assert_eq!(found, Search::Unclear, "{error}");
    }
}

#[test]
fn a_second_search_never_starts_logind_again() {
    assert_eq!(
        search(not_up(Ok(false), Some(Ok(()))), true),
        Search::Started
    );
    assert_eq!(search(not_up(Ok(false), None), false), Search::Unclear);
}

fn watched(
    monitors: &[Result<u8, &'static str>],
    searches: &[(bool, Search)],
) -> Result<Option<u8>, &'static str> {
    let mut monitors = monitors.iter();
    let mut searches = searches.iter();
    let outcome = watch(
        || *monitors.next().unwrap(),
        |may_start| {
            let (expected, found) = *searches.next().unwrap();
            assert_eq!(may_start, expected);
            found
        },
    );
    assert!(monitors.next().is_none() && searches.next().is_none());
    outcome
}

#[test]
fn a_started_logind_gets_one_more_try_and_one_more_search() {
    use Search::{Absent, Started, Unclear};
    let (first, again) = (Err("first"), Err("again"));
    assert_eq!(watched(&[Ok(1)], &[]), Ok(Some(1)));
    assert_eq!(watched(&[first], &[(true, Absent)]), Ok(None));
    assert_eq!(watched(&[first], &[(true, Unclear)]), Err("first"));
    assert_eq!(watched(&[first, Ok(2)], &[(true, Started)]), Ok(Some(2)));
    for (found, outcome) in [
        (Absent, Ok(None)),
        (Unclear, Err("again")),
        (Started, Err("again")),
    ] {
        let searches = [(true, Started), (false, found)];
        assert_eq!(watched(&[first, again], &searches), outcome);
    }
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
    let missing = Path::new("/nonexistent");
    let found = |bus: &TestBus, systemd: &Path| {
        let bus = Builder::address(bus.address()).unwrap();
        search(SystemLogind::on(bus, systemd), true)
    };
    let absent = |bus: &TestBus| found(bus, missing) == Search::Absent;
    let without_logind = TestBus::start();
    assert!(absent(&without_logind));
    drop(without_logind);
    let services = TempDataDir::new("services");
    let bus = TestBus::activating(&services.0, "/bin/false");
    assert_eq!(found(&bus, &services.0), Search::Unclear);
    assert_eq!(found(&bus, missing), Search::Absent);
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
    fn active(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn locked_hint(&self) -> bool {
        false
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
    #[zbus(property)]
    fn preparing_for_sleep(&self) -> bool {
        false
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

    fn activating(data_home: &Path, command: &str) -> Self {
        let folder = data_home.join("dbus-1/services");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(
            folder.join("org.freedesktop.login1.service"),
            format!("[D-BUS Service]\nName={LOGIND}\nExec={command}\n"),
        )
        .unwrap();
        Self::start_with_services(data_home)
    }

    pub(super) fn starting_logind(data_home: &Path) -> (Self, JoinHandle<Connection>) {
        let asked = data_home.join("asked");
        let bus = Self::activating(data_home, &format!("/usr/bin/touch {}", asked.display()));
        let address = bus.address.clone();
        let logind = std::thread::spawn(move || {
            let limit = Instant::now() + Duration::from_secs(30);
            while !asked.exists() {
                assert!(Instant::now() < limit, "nothing asked for logind");
                std::thread::sleep(Duration::from_millis(5));
            }
            serve_logind(&address, [FakeSession::wayland()])
        });
        (bus, logind)
    }

    pub(super) fn with_logind<const N: usize>(sessions: [FakeSession; N]) -> Self {
        let mut bus = Self::start();
        bus.logind = Some(serve_logind(bus.address(), sessions));
        bus
    }

    pub(super) fn address(&self) -> &str {
        &self.address
    }
}

fn serve_logind<const N: usize>(address: &str, sessions: [FakeSession; N]) -> Connection {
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
    let mut logind = Builder::address(address)
        .unwrap()
        .serve_at(LOGIND_PATH, Manager(listed))
        .unwrap()
        .serve_at(USER_PATH, User(owned))
        .unwrap();
    for (index, session) in sessions.into_iter().enumerate() {
        logind = logind.serve_at(path(index), session).unwrap();
    }
    logind.name(LOGIND).unwrap().build().unwrap()
}

impl Drop for TestBus {
    fn drop(&mut self) {
        self.logind = None;
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
    }
}
