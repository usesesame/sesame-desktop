use std::io::ErrorKind;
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
    fn own_session(&self, owner: &str) -> Result<OwnedObjectPath>;
    fn user_sessions(&self, owner: &str) -> Result<Vec<Session>>;
}

pub(super) fn is_absent(bus: Result<impl Logind>) -> bool {
    let logind = match bus {
        Ok(logind) => logind,
        Err(Error::Connection(error, _)) => return error.kind() == ErrorKind::NotFound,
        Err(_) => return false,
    };
    let owner = match logind.owner() {
        Ok(owner) => owner,
        Err(error) => {
            return is_named(&error, NO_OWNER)
                && logind
                    .activatable_names()
                    .is_ok_and(|names| !names.iter().any(|name| name == LOGIND));
        }
    };
    logind
        .own_session(&owner)
        .is_err_and(|error| is_named(&error, NO_SESSION))
        && logind
            .user_sessions(&owner)
            .is_ok_and(|sessions| !sessions.iter().any(Session::is_local_graphical))
}

fn is_named(error: &Error, expected: &str) -> bool {
    matches!(error, Error::MethodError(name, _, _) if name.as_str() == expected)
}

pub(super) struct SystemLogind(Connection);

impl SystemLogind {
    pub(super) fn connect() -> Result<Self> {
        Self::on(Builder::system()?)
    }

    pub(super) fn on(bus: Builder<'_>) -> Result<Self> {
        bus.method_timeout(TIMEOUT).build().map(Self)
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

impl Logind for SystemLogind {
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
