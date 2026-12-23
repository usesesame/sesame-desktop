use crate::{edition, host::HostCore};
use latticeui::ui::Sender;
use sesame_app::application::{
    cli_broker::*,
    cli_requests::{self, CliContext, CliHost},
};
use sesame_app::cli_protocol::CliReply;
use sesame_app::release::ReleasePresence;
use sesame_native_ui::{
    Msg,
    approval::{Answer, Bridge, ClipboardJob, Event, Offer},
};
use sesame_platform::browser_host::registration;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicU64, Ordering},
    mpsc,
};
use std::time::{Duration, Instant};

#[derive(Default)]
pub(crate) struct DesktopBridge {
    sender: Mutex<Option<Sender<Msg>>>,
    serial: AtomicU64,
    pub(crate) generation: AtomicU64,
    pub(crate) quick_active: AtomicBool,
    pub(crate) update_active: AtomicBool,
    focus: AtomicBool,
    pub cli_ready: AtomicBool,
    pub browser_stopped: AtomicBool,
}

const PROMPT_TIMEOUT: Duration = Duration::from_secs(60);
const SHOWN_CODE_TIMEOUT: Duration = Duration::from_secs(10 * 60);

impl Bridge for HostCore {
    fn check_updates(self: Arc<Self>, epoch: u64, token: std::sync::Weak<()>) -> bool {
        crate::updater_bridge::start(self, epoch, token)
    }
    fn launch_quick(
        self: Arc<Self>,
        stamp: sesame_native_ui::backend::Stamp,
        dark: bool,
        keys: std::collections::HashMap<Arc<str>, usize>,
    ) -> bool {
        crate::quick_window::launch(self, stamp, dark, keys)
    }
    fn bind(&self, sender: Sender<Msg>) {
        if let Ok(mut slot) = self.bridge.sender.lock() {
            *slot = Some(sender);
        }
    }
    fn bind_reset(&self, sender: latticeui::ui::ResetSender<Msg>) {
        self.bind_reset_sender(sender);
    }
    fn focus(&self, active: bool) {
        self.bridge.focus.store(active, Ordering::Release);
        self.cli.window_focus_changed(active);
        self.approvals.window_focus_changed(active);
        if active {
            self.protect_windows();
        }
    }
}

impl DesktopBridge {
    pub fn revoke(&self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
    }
    pub fn bound(&self) -> bool {
        self.sender.lock().is_ok_and(|sender| sender.is_some())
    }
    pub fn send(&self, event: Event) -> bool {
        self.sender
            .lock()
            .ok()
            .and_then(|s| s.as_ref().map(|tx| tx.send(Msg::Live(event)).is_ok()))
            .unwrap_or(false)
    }
    pub fn copy(&self, value: &str, ms: u64) -> Result<u64, String> {
        if !CLEAR_AFTER_CHOICES.iter().any(|s| ms == s * 1000) {
            return Err("Sesame could not copy the field.".into());
        }
        self.copy_until(value, ms, None)
    }
    pub(crate) fn copy_until(
        &self,
        value: &str,
        ms: u64,
        expires: Option<Instant>,
    ) -> Result<u64, String> {
        let error = "Sesame could not copy the field.";
        let generation = self.generation.load(Ordering::Acquire);
        let deadline = Instant::now() + Duration::from_secs(2);
        let current = || {
            self.focus.load(Ordering::Acquire)
                && self.generation.load(Ordering::Acquire) == generation
                && Instant::now() < deadline
        };
        if !current() || !matches!(ms, 10000 | 15000 | 30000 | 60000) {
            return Err(error.into());
        }
        let (reply, rx) = mpsc::sync_channel(1);
        let job = Arc::new(ClipboardJob {
            value: value.into(),
            lifetime: Duration::from_millis(ms),
            expires,
            active: AtomicBool::new(true),
            reply,
        });
        if !self.send(Event::Clipboard(job.clone())) {
            return Err(error.into());
        }
        let mut copied = false;
        while current() {
            match rx.recv_timeout(Duration::from_millis(50)) {
                Ok(ok) => {
                    copied = ok;
                    break;
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        }
        job.active.store(false, Ordering::Release);
        if copied && current() {
            Ok(ms)
        } else {
            Err(error.into())
        }
    }
    pub fn ask(
        &self,
        title: &str,
        detail: String,
        choices: Vec<String>,
        proof: bool,
        wanted: &dyn Fn() -> bool,
    ) -> Option<Answer> {
        self.prompt(title, detail, choices, proof, false, None, wanted)
    }
    pub fn sync_prompt(
        &self,
        title: &str,
        detail: &str,
        action: &str,
        display: Option<latticeui::secret::Secret>,
        wanted: &dyn Fn() -> bool,
    ) -> bool {
        self.prompt(
            title,
            detail.to_owned(),
            vec![action.into()],
            false,
            true,
            display,
            wanted,
        )
        .is_some()
    }
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn prompt(
        &self,
        title: &str,
        detail: String,
        choices: Vec<String>,
        proof: bool,
        sync: bool,
        display: Option<latticeui::secret::Secret>,
        wanted: &dyn Fn() -> bool,
    ) -> Option<Answer> {
        let generation = self.generation.load(Ordering::Acquire);
        let id = self.serial.fetch_add(1, Ordering::Relaxed);
        let (reply, rx) = mpsc::sync_channel(1);
        let offer = Arc::new(Offer {
            id,
            title: title.into(),
            detail,
            choices,
            proof,
            sync,
            display,
            active: AtomicBool::new(true),
            reply,
        });
        if !wanted() || !self.send(Event::Show(offer.clone())) {
            return None;
        }
        let deadline = Instant::now()
            + if offer.display.is_some() {
                SHOWN_CODE_TIMEOUT
            } else {
                PROMPT_TIMEOUT
            };
        let valid = || {
            self.generation.load(Ordering::Acquire) == generation
                && Instant::now() < deadline
                && wanted()
        };
        let mut answer = None;
        while valid() {
            match rx.recv_timeout(Duration::from_millis(75)) {
                Ok(result) => {
                    answer = result;
                    break;
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        }
        offer.active.store(false, Ordering::Release);
        self.send(Event::Close(id));
        answer.filter(|a| {
            valid() && self.focus.load(Ordering::Acquire) && a.index < offer.choices.len()
        })
    }
    pub fn browser_ready(&self) -> bool {
        crate::browser_pipe::listening() && !self.browser_stopped.load(Ordering::Acquire)
    }
}

#[cfg(any(target_os = "linux", windows))]
impl HostCore {
    pub fn start_integrations(self: &Arc<Self>, sender: Sender<Msg>) -> Result<(), String> {
        self.bind(sender);
        let executable =
            std::env::current_exe().map_err(|_| "Sesame could not locate its executable.")?;
        let helper = edition::browser_helper(&executable);
        if edition::INSTALLED {
            let code = match registration::install() {
                Ok(()) => "registration_ok",
                Err(error) => error.diagnostic_code(),
            };
            if self.paths().vault_path().is_file() {
                self.record_event("browser_host", code);
            }
        } else if helper.is_file() {
            crate::browser_host::stage_manifests(self.paths().data_dir(), &helper)?;
        }
        let executable = edition::terminal_client(executable);
        let core = self.clone();
        std::thread::Builder::new()
            .name("terminal-listener".into())
            .spawn(move || {
                let served = crate::browser_pipe::serve_terminal(
                    &executable,
                    || {
                        core.bridge.cli_ready.store(true, Ordering::Release);
                        if core.paths().vault_path().is_file() {
                            core.record_event("terminal", "pipe_server_started");
                        }
                    },
                    {
                        let server = core.clone();
                        move |payload, connection| {
                            #[cfg(target_os = "linux")]
                            let origin = crate::terminal_origin::origin_of(
                                connection.peer().pid(),
                                connection.peer().start_time(),
                            );
                            #[cfg(windows)]
                            let origin = crate::terminal_origin::origin_of(connection.peer().pid());
                            let presence = ReleasePresence::default();
                            presence.set_strict_secret_presence(true);
                            let host = Terminal {
                                core: &server,
                                connection,
                                presence: &presence,
                            };
                            let context = CliContext::new(
                                &server.state,
                                &presence,
                                server.as_ref(),
                                &server.cli,
                                &server.terminal,
                                &host,
                            );
                            cli_requests::serve_cli_request(&context, &payload, &origin);
                            presence.revoke();
                        }
                    },
                );
                if served.is_err() && core.paths().vault_path().is_file() {
                    core.record_event("terminal", "pipe_server_failed");
                }
                core.bridge.cli_ready.store(false, Ordering::Release);
            })
            .map_err(|_| "Sesame could not start the terminal listener.")?;
        if helper.is_file() {
            let core = self.clone();
            std::thread::Builder::new()
                .name("browser-listener".into())
                .spawn(move || {
                    let server = core.clone();
                    let _ = crate::browser_pipe::serve_forever(&helper, move |payload, peer| {
                        server.browser_request(payload, peer)
                    });
                    core.bridge.browser_stopped.store(true, Ordering::Release);
                    core.approvals.cancel_pending();
                })
                .map_err(|_| "Sesame could not start the browser listener.")?;
        }
        Ok(())
    }
}

#[cfg(any(target_os = "linux", windows))]
struct Terminal<'a> {
    core: &'a HostCore,
    connection: &'a crate::browser_pipe::TerminalConnection,
    presence: &'a ReleasePresence,
}

#[cfg(any(target_os = "linux", windows))]
impl CliHost for Terminal<'_> {
    fn peer_connected(&self) -> bool {
        self.connection.is_connected()
    }
    fn send(&self, reply: &CliReply) -> bool {
        reply
            .to_bytes()
            .is_ok_and(|bytes| self.connection.send(&bytes).is_ok())
    }
    fn unlock_requested(&self, _: &CliUnlockRequestEvent) {
        self.core.bridge.send(Event::Activate);
    }
    fn unlock_ended(&self, _: &'static str) {}
    fn approval_cancelled(&self, _: &str, _: &'static str) {}
    fn allowances_changed(&self) {
        self.core.bridge.send(Event::Refresh);
    }
    fn approval_requested(&self, event: &CliApprovalRequestEvent) {
        answer_terminal_request(self.core, self.presence, &|| self.peer_connected(), event);
    }
}

#[cfg(any(target_os = "linux", windows))]
pub(crate) fn answer_terminal_request(
    core: &HostCore,
    presence: &ReleasePresence,
    connected: &dyn Fn() -> bool,
    event: &CliApprovalRequestEvent,
) {
    let epoch = core.state.session_epoch();
    let id = &event.approval_id;
    let wanted = || connected() && core.state.session_epoch() == epoch && core.cli.is_open(id);
    let terminal = event.terminal.as_deref().unwrap_or("Unknown terminal");
    let target = if event.remote {
        "Remote terminal"
    } else {
        "Terminal"
    };
    let action = match event.command {
        CliCommandKind::List => "List vault items",
        CliCommandKind::Get if event.copy => "Copy a field to the clipboard",
        CliCommandKind::Get => "Print a field in the terminal",
        CliCommandKind::Totp if event.copy => "Copy a one-time code",
        CliCommandKind::Totp => "Print a one-time code in the terminal",
    };
    let mut options: Vec<_> = event
        .candidates
        .iter()
        .map(|v| {
            let label = format!(
                "{} · {}",
                v.title,
                v.field_name.as_deref().unwrap_or(&v.kind)
            );
            (label, Some(v.id.clone()))
        })
        .collect();
    if event.command == CliCommandKind::List {
        options.push(("Allow once".into(), None));
    }
    let remember = event.can_allow_terminal && !event.allowed && options.len() == 1;
    if remember {
        let item = options[0].1.clone();
        options.push(("Allow this terminal for five minutes".into(), item));
    }
    let needs_presence =
        event.needs_presence || event.candidates.iter().any(|item| item.field_hidden);
    let unavailable = event.missing_field || event.not_found.is_some();
    let detail = format!(
        "{target} · {terminal}. {}",
        if unavailable {
            "No matching item or field."
        } else {
            event.field.as_deref().unwrap_or(if remember {
                "Choose whether to allow one request or this terminal for five minutes."
            } else {
                "This permission applies to one request."
            })
        }
    );
    let answer = core.bridge.ask(
        action,
        detail,
        if unavailable {
            vec!["Dismiss".into()]
        } else {
            options.iter().map(|o| o.0.clone()).collect()
        },
        needs_presence && !unavailable,
        &wanted,
    );
    if !wanted() {
        return;
    }
    let selected = answer
        .as_ref()
        .and_then(|response| options.get(response.index));
    let proven = !needs_presence
        || answer.as_ref().is_some_and(|a| {
            !a.proof.is_empty()
                && wanted()
                && presence
                    .grant_with_password_in(&core.state, a.proof.expose())
                    .is_ok()
        });
    let allow = selected.is_some() && proven && wanted() && !unavailable;
    let decision = CliDecisionInput {
        approval_id: id.clone(),
        decision: if unavailable {
            CliDecisionKind::Dismiss
        } else if allow {
            CliDecisionKind::Allow
        } else {
            CliDecisionKind::Deny
        },
        item_id: selected.and_then(|v| v.1.clone()),
        allow_terminal: Some(
            allow && remember && answer.as_ref().is_some_and(|answer| answer.index == 1),
        ),
        clear_after_seconds: None,
    };
    let result = cli_requests::resolve_connected_request(
        &core.cli,
        core,
        decision,
        &|| core.terminal.revision(),
        &|| wanted() && presence.require(epoch).is_ok(),
        &|| connected() && core.state.session_epoch() == epoch,
    );
    let settled = matches!(
        result,
        Ok(sesame_app::application::browser_fill::ApprovalAnswer::Sent
            | sesame_app::application::browser_fill::ApprovalAnswer::Declined)
    );
    if !settled && wanted() {
        let refusal = CliDecisionInput {
            approval_id: id.clone(),
            decision: CliDecisionKind::Deny,
            item_id: None,
            allow_terminal: None,
            clear_after_seconds: None,
        };
        let _ = core.cli.decide(refusal, core.terminal.revision(), false);
    }
}
