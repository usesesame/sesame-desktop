use std::ffi::OsString;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use latticeui::secret::Secret;
use serde::Deserialize;
use serde_json::{Value, json};
use sesame_app::application::file_choices::{FilePurpose, FileSelectionState};
use sesame_app::application::{backups, records, unlock};
use sesame_core::RestoreBackupRequest;
use sesame_lattice::host::{HostCore, LatticeVaultHost, without_a_window};
use sesame_lattice::paths::AppPaths;
use sesame_native_ui::backend::{
    BulkMutation, Change, Draft, Failure, Fields, LoginChanges, Password, RecordVault, ReleaseKind,
    SecretField, SignIn,
};

use crate::sign_in::NativeSignIn;

#[cfg(feature = "trial")]
compile_error!("The test bridge drives the installed app. Build it without the trial.");

const PORT: &str = "SESAME_DESKTOP_E2E_PORT";
const TOKEN: &str = "SESAME_DESKTOP_E2E_TOKEN";
const ROOT: &str = "--sesame-e2e-root=";
const NOT_FOR_USE: &str =
    "This Sesame was built for tests, so it opens only when a test starts it.";
const POLL_DELAY: Duration = Duration::from_millis(25);
const PATIENCE: Duration = Duration::from_secs(10);
const LARGEST_COMMAND: u64 = 1024 * 1024;

type Answer = Result<Value, String>;

#[derive(Debug)]
pub struct Test {
    port: u16,
    token: String,
    root: PathBuf,
}

impl Test {
    pub fn from_environment(arguments: impl Iterator<Item = OsString>) -> Result<Self, String> {
        Self::read(arguments, |name| std::env::var(name).ok())
    }

    fn read(
        arguments: impl Iterator<Item = OsString>,
        variable: impl Fn(&str) -> Option<String>,
    ) -> Result<Self, String> {
        let port = variable(PORT)
            .and_then(|port| port.parse().ok())
            .filter(|port| *port != 0)
            .ok_or(NOT_FOR_USE)?;
        let token = variable(TOKEN)
            .filter(|token| {
                (32..=128).contains(&token.len())
                    && token
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
            })
            .ok_or(NOT_FOR_USE)?;
        let mut roots = arguments.filter_map(|argument| {
            argument
                .to_str()
                .and_then(|text| text.strip_prefix(ROOT))
                .map(PathBuf::from)
        });
        let root = roots
            .next()
            .filter(|root| root.is_absolute() && root.is_dir())
            .ok_or(NOT_FOR_USE)?;
        if roots.next().is_some() {
            return Err(NOT_FOR_USE.into());
        }
        Ok(Self { port, token, root })
    }

    pub fn paths(&self) -> Result<AppPaths, String> {
        let paths = AppPaths::from_data_dir(self.root.clone());
        if !paths.is_apart_from_the_installed_profile() {
            return Err("A test needs a folder apart from the installed Sesame profile.".into());
        }
        Ok(paths)
    }

    pub fn start(self, core: Arc<HostCore>) -> Result<(), String> {
        std::thread::Builder::new()
            .name("test-bridge".into())
            .spawn(move || {
                let mut app = App::new(core);
                if let Err(error) = self.serve(&mut app) {
                    eprintln!("The test bridge closed: {error}");
                }
            })
            .map(|_| ())
            .map_err(|_| "Sesame could not start its test bridge.".into())
    }

    fn serve(&self, app: &mut App) -> std::io::Result<()> {
        loop {
            let Some(command) = self.exchange("GET", "next", "")? else {
                std::thread::sleep(POLL_DELAY);
                continue;
            };
            self.exchange("POST", "result", &app.answer(&command).to_string())?;
        }
    }

    fn exchange(&self, method: &str, path: &str, body: &str) -> std::io::Result<Option<String>> {
        let refused = |reason: &str| std::io::Error::other(reason.to_owned());
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, self.port))?;
        stream.set_read_timeout(Some(PATIENCE))?;
        stream.set_write_timeout(Some(PATIENCE))?;
        let request = format!(
            "{method} /{}/{path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
            self.token,
            body.len()
        );
        stream.write_all(request.as_bytes())?;
        let mut answer = String::new();
        stream.take(LARGEST_COMMAND).read_to_string(&mut answer)?;
        let (head, body) = answer
            .split_once("\r\n\r\n")
            .ok_or_else(|| refused("the runner sent no complete answer"))?;
        match head.split(' ').nth(1) {
            Some("200") => Ok(Some(body.to_owned())),
            Some("204") => Ok(None),
            _ => Err(refused("the runner refused a request")),
        }
    }
}

#[derive(Deserialize)]
struct Command {
    id: u64,
    command: String,
    #[serde(default)]
    args: Value,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LoginDraft {
    id: Option<String>,
    title: String,
    url: String,
    username: String,
    password: String,
}

struct App {
    core: Arc<HostCore>,
    vault: LatticeVaultHost,
    sign_in: NativeSignIn,
    choices: FileSelectionState,
}

fn said(failure: Failure) -> String {
    match failure {
        Failure::Said(message) => message.to_string(),
        other => format!("{other:?}"),
    }
}

fn wide_open() -> bool {
    true
}

fn text(arguments: &Value, path: &str) -> Result<String, String> {
    arguments
        .pointer(path)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| format!("The command needs {path}."))
}

fn given<T: serde::de::DeserializeOwned>(arguments: &Value, path: &str) -> Result<T, String> {
    let value = arguments.pointer(path).cloned().unwrap_or_default();
    serde_json::from_value(value).map_err(|error| format!("The command has a bad {path}: {error}"))
}

fn told<T: serde::Serialize>(value: T) -> Answer {
    serde_json::to_value(value).map_err(|error| error.to_string())
}

impl App {
    fn new(core: Arc<HostCore>) -> Self {
        Self {
            vault: LatticeVaultHost::new(core.clone()),
            sign_in: NativeSignIn(core.clone()),
            choices: FileSelectionState::default(),
            core,
        }
    }

    fn answer(&mut self, request: &str) -> Value {
        let command: Command = match serde_json::from_str(request) {
            Ok(command) => command,
            Err(error) => return json!({ "id": 0, "ok": false, "error": error.to_string() }),
        };
        match without_a_window(|| self.run(&command.command, &command.args)) {
            Ok(value) => json!({ "id": command.id, "ok": true, "value": value }),
            Err(error) => json!({ "id": command.id, "ok": false, "error": error }),
        }
    }

    fn run(&mut self, command: &str, arguments: &Value) -> Answer {
        let secret = |path: &str| text(arguments, path).map(Secret::from);
        let core = self.core.clone();
        let state = &core.state;
        match command {
            "get_vault_status" => told(unlock::get_vault_status_in_state(state, core.as_ref())?),
            "get_vault_snapshot" => told(records::vault_snapshot_in_state(state)?),
            "create_vault" => self.create(secret("/request/masterPassword")?),
            "unlock_vault" => {
                self.sign_in
                    .open(secret("/request/masterPassword")?, &wide_open)
                    .map_err(said)?;
                told(records::vault_snapshot_in_state(state)?)
            }
            "unlock_recovery_vault" => {
                self.vault
                    .unlock_recovery(secret("/request/recoveryKit")?, &wide_open)
                    .map_err(said)?;
                told(records::vault_snapshot_in_state(state)?)
            }
            "lock_vault" => {
                self.vault.lock();
                Ok(Value::Null)
            }
            "grant_presence" => {
                core.accept_proof(Some(secret("/secret")?)).map_err(said)?;
                Ok(Value::Null)
            }
            "save_login" => self.save(given(arguments, "/input")?),
            "get_login_card" => told(records::login_card_in_state(
                state,
                &text(arguments, "/id")?,
            )?),
            "reveal_login_secret" => self.reveal(&text(arguments, "/id")?),
            "delete_login" => {
                let ids = vec![text(arguments, "/id")?];
                self.vault
                    .bulk_mutate(BulkMutation::Delete { ids }, &wide_open)
                    .map_err(said)?;
                Ok(Value::Null)
            }
            "create_backup" => told(backups::create_backup_in_state(state)?),
            "verify_backup" => {
                let source = text(arguments, "/request/source")?;
                let token = self.choices.issue(FilePurpose::BackupRead, source.into())?;
                told(backups::verify_backup_in_state(
                    state,
                    core.as_ref(),
                    &self.choices,
                    RestoreBackupRequest {
                        token: Some(token),
                        source: None,
                        secret: text(arguments, "/request/secret")?,
                        confirm_older: false,
                    },
                )?)
            }
            "wdio_issue_file_choice" => {
                let path = text(arguments, "/path")?;
                let token = self.choices.issue(FilePurpose::BackupRead, path.into())?;
                Ok(json!({ "token": token }))
            }
            "restore_backup" => told(backups::restore_backup_in_state(
                state,
                &core.presence,
                core.as_ref(),
                &self.choices,
                given(arguments, "/request")?,
            )?),
            "delete_local_vault" => {
                backups::delete_local_vault_in_state(
                    state,
                    core.as_ref(),
                    text(arguments, "/masterPassword")?,
                )?;
                Ok(Value::Null)
            }
            "manage_browser_pairing" => self.open_pairing(&text(arguments, "/action")?),
            "get_pending_browser_fill" => told(core.approvals.pending_fill_request()),
            "get_pending_browser_save" => told(core.approvals.pending_save_request()),
            "get_pending_browser_create" => told(core.approvals.pending_create_request()),
            "get_pending_browser_unlock" => told(core.approvals.pending_unlock_hostname()),
            other => Err(format!("The test bridge knows no command named {other}.")),
        }
    }

    fn create(&mut self, password: Secret) -> Answer {
        let kit = self.sign_in.create(password, &wide_open).map_err(said)?;
        self.sign_in
            .confirm(kit.clone(), &wide_open)
            .map_err(said)?;
        Ok(json!({ "recoveryKit": kit.expose() }))
    }

    fn open_pairing(&mut self, action: &str) -> Answer {
        if action != "start" {
            return Err("The test bridge only opens pairing.".into());
        }
        let stamp = self
            .vault
            .services()
            .map_err(said)?
            .ok_or("The app has no browser settings.")?
            .stamp;
        self.vault
            .change(stamp, Change::StartPairing, &wide_open)
            .map_err(said)?;
        Ok(Value::Null)
    }

    fn save(&mut self, login: LoginDraft) -> Answer {
        let revision = records::vault_snapshot_in_state(&self.core.state)?.revision;
        let password = Secret::from(login.password);
        let editing = login.id.is_some();
        let record = self
            .vault
            .save(
                Draft {
                    target: login.id.map(|id| (id, revision)),
                    fields: Fields {
                        name: login.title,
                        website: login.url,
                        username: login.username,
                        ..Default::default()
                    },
                    password: if editing {
                        Password::Replace(password)
                    } else {
                        Password::Create(password)
                    },
                    changes: LoginChanges::default(),
                },
                None,
                &wide_open,
            )
            .map_err(said)?;
        Ok(json!({ "id": record.id }))
    }

    fn reveal(&mut self, id: &str) -> Answer {
        let revision = records::vault_snapshot_in_state(&self.core.state)?.revision;
        let password = self
            .vault
            .release_secret(
                id,
                revision,
                SecretField::Password,
                ReleaseKind::Reveal,
                None,
                &wide_open,
            )
            .map_err(said)?;
        Ok(Value::String(password.expose().to_owned()))
    }
}

#[cfg(test)]
mod tests;
