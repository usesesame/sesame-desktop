use crate::{edition, host::HostCore};
use latticeui::ui::Sender;
use sesame_app::application::{
    cli_broker::CLEAR_AFTER_CHOICES,
    cli_requests::{self, CliContext},
};
use sesame_app::release::ReleasePresence;
use sesame_native_ui::{
    Msg,
    approval::{
        Answer, AvailableUpdate, Bridge, Choice, ClipboardJob, Display, Entry, Event, Offer, Reply,
    },
};
use sesame_platform::browser_host::registration;
use std::sync::{
    Arc, Mutex, OnceLock,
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
    pub(crate) quick_closed: AtomicBool,
    pub(crate) update_active: AtomicBool,
    pub(crate) installed_update: OnceLock<AvailableUpdate>,
    pub(crate) focus: AtomicBool,
    pub(crate) copies_in_background: AtomicBool,
    pub cli_ready: AtomicBool,
    pub browser_stopped: AtomicBool,
}

const PROMPT_TIMEOUT: Duration = Duration::from_secs(60);
const SYNC_TIMEOUT: Duration = Duration::from_secs(10 * 60);

#[derive(Default)]
pub(crate) struct Request<'a> {
    pub title: &'a str,
    pub detail: String,
    pub origin: String,
    pub caution: String,
    pub decline: Option<&'static str>,
    pub choices: Vec<Choice>,
    pub entry: Option<Entry>,
    pub extra: Option<&'static str>,
    pub ends: Option<Instant>,
    pub proof: bool,
    pub sync: bool,
    pub display: Option<Display>,
    pub remember: Option<&'static str>,
}

fn answered(reply: Reply) -> Option<Answer> {
    match reply {
        Reply::Answer(answer) => Some(answer),
        Reply::Declined | Reply::Unavailable => None,
    }
}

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
        self.bridge.tell_installed();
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
            self.background.focused();
        }
    }
    fn copies_in_background(&self, available: bool) {
        self.bridge
            .copies_in_background
            .store(available, Ordering::Release);
    }
    fn excluded_from_capture(&self) -> bool {
        self.screen_capture() == Some(false)
    }
    fn sync_soon(&self) {
        self.background.soon(true);
    }
    fn editing(&self, editing: bool) {
        self.background.editing(editing);
    }
}

impl DesktopBridge {
    pub fn revoke(&self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
    }
    pub(crate) fn tell_installed(&self) {
        if let Some(update) = self.installed_update.get() {
            self.send(Event::UpdateReady(update.clone()));
        }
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
    pub(crate) fn raise(&self, live: &dyn Fn() -> bool) -> bool {
        if !self.focus.load(Ordering::Acquire) && !self.send(Event::Activate) {
            return false;
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        while live() && Instant::now() < deadline {
            if self.focus.load(Ordering::Acquire) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        false
    }
    pub fn copy(&self, value: &str, ms: u64) -> Result<u64, String> {
        if !CLEAR_AFTER_CHOICES.iter().any(|s| ms == s * 1000) {
            return Err("Sesame could not copy the field.".into());
        }
        self.copy_until(value, ms, None, false)
    }
    pub(crate) fn copy_until(
        &self,
        value: &str,
        ms: u64,
        expires: Option<Instant>,
        in_background: bool,
    ) -> Result<u64, String> {
        let error = "Sesame could not copy the field.";
        let generation = self.generation.load(Ordering::Acquire);
        let deadline = Instant::now() + Duration::from_secs(2);
        let current = || {
            (in_background || self.focus.load(Ordering::Acquire))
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
            from_quick_access: in_background,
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
        } else if self.generation.load(Ordering::Acquire) != generation {
            Err("Unlock your vault first.".into())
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
    pub(crate) fn answer(&self, request: Request<'_>, wanted: &dyn Fn() -> bool) -> Option<Answer> {
        answered(self.show(request, wanted))
    }

    pub fn sync_prompt(
        &self,
        title: &str,
        detail: &str,
        action: &str,
        display: Option<Display>,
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
        display: Option<Display>,
        wanted: &dyn Fn() -> bool,
    ) -> Option<Answer> {
        answered(self.show(
            Request {
                title,
                detail,
                choices: choices.into_iter().map(Choice::from).collect(),
                proof,
                sync,
                display,
                ..Default::default()
            },
            wanted,
        ))
    }

    pub(crate) fn show(&self, request: Request<'_>, wanted: &dyn Fn() -> bool) -> Reply {
        let Request {
            title,
            detail,
            origin,
            caution,
            decline,
            choices,
            entry,
            extra,
            ends,
            proof,
            sync,
            display,
            remember,
        } = request;
        let generation = self.generation.load(Ordering::Acquire);
        let id = self.serial.fetch_add(1, Ordering::Relaxed);
        let (reply, rx) = mpsc::sync_channel(1);
        let offer = Arc::new(Offer {
            id,
            title: title.into(),
            detail,
            choices,
            entry,
            extra,
            ends,
            proof,
            sync,
            decline: decline.unwrap_or(if sync { "Not now" } else { "Decline" }),
            origin,
            caution,
            display,
            remember,
            active: AtomicBool::new(true),
            reply,
        });
        if !wanted() || !self.send(Event::Show(offer.clone())) {
            return Reply::Unavailable;
        }
        let deadline = offer.ends.unwrap_or_else(|| {
            Instant::now()
                + if offer.sync {
                    SYNC_TIMEOUT
                } else {
                    PROMPT_TIMEOUT
                }
        });
        let valid = || {
            self.generation.load(Ordering::Acquire) == generation
                && Instant::now() < deadline
                && wanted()
        };
        let mut answer = Reply::Unavailable;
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
        match answer {
            Reply::Answer(answer)
                if !valid()
                    || !self.focus.load(Ordering::Acquire)
                    || answer.index >= offer.choices.len() =>
            {
                Reply::Unavailable
            }
            answer => answer,
        }
    }
    pub fn browser_ready(&self) -> bool {
        crate::browser_pipe::listening() && !self.browser_stopped.load(Ordering::Acquire)
    }
}

#[cfg(any(target_os = "linux", windows))]
impl HostCore {
    pub fn start_integrations(self: &Arc<Self>, sender: Sender<Msg>) -> Result<(), String> {
        self.bind(sender);
        crate::syncing::background::start(self)?;
        crate::updater_bridge::watch(self);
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
                            let host = crate::terminal::Terminal {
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
