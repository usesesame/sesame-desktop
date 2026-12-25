use std::io::{self, ErrorKind};
use std::path::Path;
use std::time::Duration;
use zbus::blocking::{Connection, connection::Builder};
use zbus::zvariant::{OwnedObjectPath, OwnedValue};
use zbus::{Error, Message, Result};

const BUS: &str = "org.freedesktop.DBus";
const BUS_PATH: &str = "/org/freedesktop/DBus";
pub(super) const LOGIND: &str = "org.freedesktop.login1";
pub(super) const LOGIND_PATH: &str = "/org/freedesktop/login1";
const MANAGER: &str = "org.freedesktop.login1.Manager";
const SESSION: &str = "org.freedesktop.login1.Session";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const NO_OWNER: &str = "org.freedesktop.DBus.Error.NameHasNoOwner";
const NO_SESSION: &str = "org.freedesktop.login1.NoSessionForPID";
const SERVICE_UNKNOWN: &str = "org.freedesktop.DBus.Error.ServiceUnknown";
const SPAWN_FAILURE: &str = "org.freedesktop.DBus.Error.Spawn.";
const SPAWN_SHORTAGES: [&str; 2] = [
    "org.freedesktop.DBus.Error.Spawn.ForkFailed",
    "org.freedesktop.DBus.Error.Spawn.NoMemory",
];
pub(super) const SYSTEMD: &str = "/run/systemd/system";
const TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Clone)]
pub(super) struct Session {
    pub(super) remote: bool,
    pub(super) kind: String,
}

impl Session {
    fn is_local_graphical(&self) -> bool {
        !self.remote && !matches!(self.kind.as_str(), "tty" | "unspecified" | "web")
    }
}

pub(super) trait Logind {
    fn owner(&self) -> Result<String>;
    fn activatable_names(&self) -> Result<Vec<String>>;
    fn booted_with_systemd(&self) -> io::Result<bool>;
    fn start(&self) -> Result<()>;
    fn own_session(&self, owner: &str) -> Result<OwnedObjectPath>;
    fn user_sessions(&self, owner: &str) -> Result<Vec<Session>>;
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Search {
    Absent,
    Started,
    Unclear,
}

pub(super) fn watch<M, E>(
    mut monitor: impl FnMut() -> std::result::Result<M, E>,
    mut search: impl FnMut(bool) -> Search,
) -> std::result::Result<Option<M>, E> {
    let refused = match monitor() {
        Ok(monitor) => return Ok(Some(monitor)),
        Err(error) => error,
    };
    let refused = match search(true) {
        Search::Absent => return Ok(None),
        Search::Unclear => return Err(refused),
        Search::Started => match monitor() {
            Ok(monitor) => return Ok(Some(monitor)),
            Err(error) => error,
        },
    };
    match search(false) {
        Search::Absent => Ok(None),
        Search::Started | Search::Unclear => Err(refused),
    }
}

pub(super) fn search(bus: Result<impl Logind>, may_start: bool) -> Search {
    let logind = match bus {
        Ok(logind) => logind,
        Err(Error::Connection(error, _)) if error.kind() == ErrorKind::NotFound => {
            return Search::Absent;
        }
        Err(_) => return Search::Unclear,
    };
    match logind.owner() {
        Ok(owner) if has_no_session(&logind, &owner) => Search::Absent,
        Err(error) if is_named(&error, NO_OWNER) => search_without_owner(&logind, may_start),
        _ => Search::Unclear,
    }
}

fn has_no_session(logind: &impl Logind, owner: &str) -> bool {
    logind
        .own_session(owner)
        .is_err_and(|error| is_named(&error, NO_SESSION))
        && logind
            .user_sessions(owner)
            .is_ok_and(|sessions| !sessions.iter().any(Session::is_local_graphical))
}

fn search_without_owner(logind: &impl Logind, may_start: bool) -> Search {
    match logind.activatable_names() {
        Ok(names) if !names.iter().any(|name| name == LOGIND) => Search::Absent,
        Ok(_) if may_start && matches!(logind.booted_with_systemd(), Ok(false)) => {
            match logind.start() {
                Ok(()) => Search::Started,
                Err(error) if could_not_start(&error) => Search::Absent,
                Err(_) => Search::Unclear,
            }
        }
        _ => Search::Unclear,
    }
}

fn could_not_start(error: &Error) -> bool {
    matches!(error, Error::MethodError(name, _, _)
        if name.as_str() == SERVICE_UNKNOWN
            || name.starts_with(SPAWN_FAILURE) && !SPAWN_SHORTAGES.contains(&name.as_str()))
}

pub(super) fn systemd_runs_at(path: &Path) -> io::Result<bool> {
    match path.symlink_metadata() {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

fn is_named(error: &Error, expected: &str) -> bool {
    matches!(error, Error::MethodError(name, _, _) if name.as_str() == expected)
}

pub(super) struct SystemLogind<'a>(Connection, &'a Path);

impl<'a> SystemLogind<'a> {
    pub(super) fn connect(systemd: &'a Path) -> Result<Self> {
        Self::on(Builder::system()?, systemd)
    }

    pub(super) fn on(bus: Builder<'_>, systemd: &'a Path) -> Result<Self> {
        let bus = bus.method_timeout(TIMEOUT).build()?;
        Ok(Self(bus, systemd))
    }

    fn manager<B: serde::Serialize + zbus::zvariant::DynamicType>(
        &self,
        owner: &str,
        method: &str,
        body: &B,
    ) -> Result<Message> {
        self.0
            .call_method(Some(owner), LOGIND_PATH, Some(MANAGER), method, body)
    }

    fn property(&self, owner: &str, session: &OwnedObjectPath, key: &str) -> Result<OwnedValue> {
        self.0
            .call_method(
                Some(owner),
                session,
                Some(PROPERTIES),
                "Get",
                &(SESSION, key),
            )?
            .body()
            .deserialize()
    }
}

impl Logind for SystemLogind<'_> {
    fn owner(&self) -> Result<String> {
        self.0
            .call_method(Some(BUS), BUS_PATH, Some(BUS), "GetNameOwner", &(LOGIND,))?
            .body()
            .deserialize()
    }

    fn activatable_names(&self) -> Result<Vec<String>> {
        self.0
            .call_method(Some(BUS), BUS_PATH, Some(BUS), "ListActivatableNames", &())?
            .body()
            .deserialize()
    }

    fn booted_with_systemd(&self) -> io::Result<bool> {
        systemd_runs_at(self.1)
    }

    fn start(&self) -> Result<()> {
        self.0
            .call_method(
                Some(BUS),
                BUS_PATH,
                Some(BUS),
                "StartServiceByName",
                &(LOGIND, 0_u32),
            )?
            .body()
            .deserialize::<u32>()
            .map(drop)
    }

    fn own_session(&self, owner: &str) -> Result<OwnedObjectPath> {
        self.manager(owner, "GetSessionByPID", &(std::process::id(),))?
            .body()
            .deserialize()
    }

    fn user_sessions(&self, owner: &str) -> Result<Vec<Session>> {
        let user = unsafe { libc::getuid() };
        self.manager(owner, "ListSessions", &())?
            .body()
            .deserialize::<Vec<(String, u32, String, String, OwnedObjectPath)>>()?
            .into_iter()
            .filter(|session| session.1 == user)
            .map(|session| {
                Ok(Session {
                    remote: self.property(owner, &session.4, "Remote")?.try_into()?,
                    kind: self.property(owner, &session.4, "Type")?.try_into()?,
                })
            })
            .collect()
    }
}
