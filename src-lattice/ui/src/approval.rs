use super::*;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc::SyncSender,
};
use std::time::{Duration, Instant};

pub trait Bridge: Send + Sync {
    fn check_updates(self: Arc<Self>, _epoch: u64, _token: std::sync::Weak<()>) -> bool {
        false
    }

    fn launch_quick(
        self: Arc<Self>,
        _stamp: backend::Stamp,
        _dark: bool,
        _keys: std::collections::HashMap<Arc<str>, usize>,
    ) -> bool {
        false
    }
    fn bind(&self, sender: latticeui::ui::Sender<Msg>);
    fn focus(&self, focused: bool);
    fn bind_reset(&self, sender: latticeui::ui::ResetSender<Msg>);
}

pub struct Answer {
    pub index: usize,
    pub proof: Secret,
}

pub struct ClipboardJob {
    pub value: Secret,
    pub lifetime: Duration,
    pub expires: Option<Instant>,
    pub active: AtomicBool,
    pub reply: SyncSender<bool>,
}

impl std::fmt::Debug for ClipboardJob {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ClipboardJob")
    }
}
impl std::fmt::Debug for Offer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Offer")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

pub struct Offer {
    pub id: u64,
    pub title: String,
    pub detail: String,
    pub choices: Vec<String>,
    pub proof: bool,
    pub sync: bool,
    pub display: Option<Secret>,
    pub active: AtomicBool,
    pub reply: SyncSender<Option<Answer>>,
}

#[derive(Clone, Debug)]
pub enum Event {
    UpdateResult(u64, std::sync::Weak<()>, String),
    QuickOpen(u64, u64, usize),
    QuickStatus(&'static str),
    Icons(u64, backend::SiteIcons),
    ScanProgress(u64, usize, usize),
    ScanFinished(u64, backend::BreachSummary),
    Scheduled(u64),
    PairingExpired(String),
    Tray(bool, bool),
    Shortcut(Option<String>),
    Quit,
    Clipboard(Arc<ClipboardJob>),
    Show(Arc<Offer>),
    Close(u64),
    Choose(u64, usize),
    Proof(u64, Secret),
    Decline(u64),
    Ready(u64),
    Focus(bool),
    Activate,
    Refresh,
}

#[derive(Default)]
pub(super) struct Panel {
    current: Option<Arc<Offer>>,
    sync_generation: u64,
    pub automatic: bool,
    pub clipboard: Option<Arc<ClipboardJob>>,
    proof: Secret,
    pub(super) focused: bool,
    pub(super) pending_icons: Option<(u64, backend::SiteIcons)>,
    ready: Option<Instant>,
}

impl Panel {
    pub fn stop_sync(&mut self) {
        self.sync_generation = self.sync_generation.wrapping_add(1);
        self.pending_icons = None;
        self.automatic = false;
    }
    pub fn toggle_sync(&mut self, cx: &mut Context<Msg>) {
        if self.automatic {
            self.stop_sync();
            return;
        }
        self.sync_generation = self.sync_generation.wrapping_add(1);
        self.automatic = cx
            .after(
                Duration::from_secs(60),
                Msg::Live(Event::Scheduled(self.sync_generation)),
            )
            .is_ok();
    }
    pub fn clipboard_result(&mut self, success: bool) -> bool {
        if let Some(job) = self.clipboard.take() {
            let _ = job.reply.try_send(success);
            return true;
        }
        false
    }
    pub fn visible(&self) -> bool {
        self.current.is_some()
    }
    pub fn dismiss(&mut self) {
        if let Some(offer) = self.current.take() {
            let _ = offer.reply.try_send(None);
        }
        self.ready = None;
        self.proof = Secret::new();
    }
    fn arm(&mut self, cx: &mut Context<Msg>) {
        self.ready = None;
        if let Some(offer) = &self.current
            && self.focused
        {
            let wait = Duration::from_millis(750);
            self.ready = Some(Instant::now() + wait);
            let _ = cx.after(wait, Msg::Live(Event::Ready(offer.id)));
        }
    }
    fn ready(&self) -> bool {
        self.focused && self.ready.is_some_and(|t| Instant::now() >= t)
    }
    pub fn view(&self) -> Option<El<Msg>> {
        let offer = self.current.as_ref()?;
        let id = offer.id;
        let cancel = Msg::Live(Event::Decline(id));
        let mut fields = el("div")
            .class("editor-fields")
            .child(el("p").text(vault_text(&offer.detail)));
        if self.focused
            && let Some(value) = &offer.display
        {
            fields = fields.child(
                el("input")
                    .class("workflow-code")
                    .attr("type", "text")
                    .attr("aria-label", &offer.title)
                    .attr("readonly", "")
                    .secret_value(value),
            );
        }
        if offer.proof {
            fields = fields.child(
                el("label")
                    .class("workflow-field")
                    .child(el("span").text("Master password"))
                    .child(
                        el("input")
                            .id("live-proof")
                            .attr("type", "password")
                            .secret_value(&self.proof)
                            .on_secret_input(move |s| Msg::Live(Event::Proof(id, s))),
                    ),
            );
        }
        let ready = self.ready()
            && (!offer.proof || !self.proof.is_empty())
            && offer.active.load(Ordering::Acquire);
        fields = fields.children(offer.choices.iter().enumerate().map(|(i, name)| {
            el("button")
                .key(i)
                .id(&format!("live-choice-{i}"))
                .attr("type", "button")
                .class(if offer.choices.len() == 1 {
                    "primary-button"
                } else {
                    "secondary-button"
                })
                .attr_if("disabled", "", !ready)
                .on_click(Msg::Live(Event::Choose(id, i)))
                .text(vault_text(name))
        }));
        Some(
            el("div")
                .key(id)
                .class("modal-backdrop native-editor")
                .modal("live-heading", "live-decline", SEARCH_ID, cancel.clone())
                .child(
                    el("section")
                        .class("modal login-editor confirm-edit")
                        .child(
                            el("header")
                                .class("editor-header")
                                .child(el("h2").id("live-heading").text(vault_text(&offer.title))),
                        )
                        .child(fields)
                        .child(
                            el("footer").class("login-actions-bar").child(
                                el("button")
                                    .id("live-decline")
                                    .attr("type", "button")
                                    .class("text-button")
                                    .on_click(cancel)
                                    .text("Decline"),
                            ),
                        ),
                ),
        )
    }
}

impl Desktop {
    pub(super) fn live_event(&mut self, event: Event, cx: &mut Context<Msg>) {
        let input = cx.from_input();
        let same = |id| self.approval.current.as_ref().is_some_and(|o| o.id == id);
        match event {
            Event::UpdateResult(epoch, token, message)
                if !input
                    && self
                        .store
                        .connected
                        .data
                        .as_ref()
                        .is_some_and(|s| s.stamp.epoch == epoch) =>
            {
                let about = &mut self.integrations.about;
                if about
                    .checking
                    .as_ref()
                    .is_some_and(|t| std::sync::Weak::ptr_eq(&Arc::downgrade(t), &token))
                {
                    about.checking = None;
                    about.update_message = Some(message);
                }
            }
            Event::QuickOpen(epoch, revision, key)
                if !input
                    && self.can_focus_search()
                    && !self.store.mutation_blocked()
                    && self
                        .store
                        .connected
                        .data
                        .as_ref()
                        .is_some_and(|s| s.stamp == backend::Stamp { epoch, revision })
                    && self.logins.get(key).is_some_and(|r| !r.deleted) =>
            {
                self.window_command = Some(WindowCommand::ShowAndFocus);
                self.open_quick_row(key, cx);
            }
            Event::QuickStatus(message) if !input && self.page.is_some() => {
                self.store.notice = Some(message);
            }
            Event::PairingExpired(revision) if !input => {
                if let Some(data) = self.store.connected.data.as_mut()
                    && data.desktop.pairing.as_ref() == Some(&revision)
                {
                    data.desktop.pairing = None;
                    self.store.connected.success = None;
                }
            }
            Event::Scheduled(token)
                if !input && self.approval.automatic && token == self.approval.sync_generation =>
            {
                let Some(data) = self.store.connected.data.as_ref() else {
                    self.approval.stop_sync();
                    return;
                };
                let Some(info) = data
                    .desktop
                    .sync
                    .as_ref()
                    .filter(|s| s.enrolled && s.rollback.is_none())
                else {
                    self.approval.stop_sync();
                    return;
                };
                self.approval.automatic = cx
                    .after(Duration::from_secs(60), Msg::Live(Event::Scheduled(token)))
                    .is_ok();
                if !info.can_schedule
                    || self.page != Some(Page::Vault)
                    || !self.can_focus_search()
                    || self.store.mutation_blocked()
                    || self.store.connected.writing
                    || self.store.connected.reading.is_some()
                    || self.approval.clipboard.is_some()
                {
                    return;
                }
                let change = backend::Change::Sync {
                    action: backend::SyncAction::Scheduled,
                    target: None,
                    proof: Secret::new(),
                    code: Secret::new(),
                    label: String::new(),
                    server: String::new(),
                    fingerprint: String::new(),
                };
                let request = worker::Request::Change(data.stamp, change);
                let kind = store::MutationKind::Service(self.store.connected.serial, "");
                let _ = self.store.submit_mutation(request, kind, cx);
            }
            Event::Icons(epoch, icons) if !input => {
                if let Some(data) = self.store.connected.data.as_mut().filter(|d| {
                    d.stamp.epoch == epoch
                        && d.desktop.icons.enabled
                        && d.desktop.icons.generation == icons.generation
                }) {
                    data.desktop.icons = icons;
                    self.apply_icons();
                } else if self.store.connected.writing
                    && self.store.connected.data.as_ref().is_some_and(|d| {
                        d.stamp.epoch == epoch && icons.generation > d.desktop.icons.generation
                    })
                {
                    self.approval.pending_icons = Some((epoch, icons));
                }
            }
            Event::ScanProgress(epoch, checked, total) if !input => {
                if let Some(data) = self
                    .store
                    .connected
                    .data
                    .as_mut()
                    .filter(|d| d.stamp.epoch == epoch && d.desktop.breach.running)
                {
                    data.desktop.breach.message = format!("Checked {checked} of {total} logins.");
                }
            }
            Event::ScanFinished(epoch, report) if !input => {
                if let Some(data) = self
                    .store
                    .connected
                    .data
                    .as_mut()
                    .filter(|d| d.stamp.epoch == epoch)
                {
                    data.desktop.breach = report;
                }
            }
            Event::Ready(id) if !input && same(id) => {}
            Event::Clipboard(job) if !input => {
                if !job.active.load(Ordering::Acquire)
                    || !self.approval.focused
                    || self.approval.visible()
                    || self.approval.clipboard.is_some()
                    || self.page.is_none()
                    || self.is_setup_active()
                    || self.copy.result(false).is_some()
                    || self.workflows.release_armed
                    || !self.store.allows_secret_release()
                    || self.editor.active()
                    || self.workflows.typed_create.is_some()
                    || self.workflows.presence.active()
                    || self.integrations.has_active_approval()
                {
                    let _ = job.reply.try_send(false);
                    return;
                }
                let lifetime = job.expires.map_or(job.lifetime, |expires| {
                    expires
                        .saturating_duration_since(Instant::now())
                        .min(job.lifetime)
                });
                if lifetime < Duration::from_millis(250) {
                    let _ = job.reply.try_send(false);
                    return;
                }
                cx.copy_secret(&job.value, Some(job.lifetime));
                self.workflows.release_armed = true;
                self.approval.clipboard = Some(job);
            }
            Event::Tray(enabled, ok) if !input => {
                if std::mem::take(&mut self.hide_into_tray) && enabled {
                    self.window_command = Some(WindowCommand::Hide);
                }
                let prefs = &mut self.integrations.shell;
                prefs.tray_enabled = enabled;
                prefs.registration_pending = false;
                if ok {
                    self.remember(|choice| choice.keep_in_tray = enabled);
                } else {
                    prefs.shortcut_error = Some("Sesame could not update the tray icon.");
                }
            }
            Event::Shortcut(label) if !input => {
                let prefs = &mut self.integrations.shell;
                let restored = std::mem::take(&mut prefs.restoring_shortcut);
                prefs.registration_pending = false;
                prefs.notice = None;
                if let Some(label) = label {
                    prefs.notice = (!restored).then(|| format!("{label} opens quick access."));
                    prefs.quick_access_shortcut.clone_from(&label);
                    prefs.shortcut_input.clone_from(&label);
                    self.remember(|choice| choice.shortcut = label);
                } else {
                    prefs.shortcut_error = Some("The desktop could not register that shortcut.");
                }
            }
            Event::Quit if !input => {
                self.lock(cx);
                self.window_command = Some(WindowCommand::Close);
            }
            Event::Activate if !input => {
                self.hide_into_tray = false;
                self.window_command = Some(WindowCommand::ShowAndFocus);
            }
            Event::Refresh if !input => self.refresh_vault(cx),
            Event::Focus(active) if !input => {
                self.approval.focused = active;
                if !active {
                    self.quick = None;
                    if self
                        .approval
                        .current
                        .as_ref()
                        .is_some_and(|o| o.display.is_some())
                    {
                        self.approval.dismiss();
                    }
                    self.approval.clipboard_result(false);
                    self.workflows.release_armed = false;
                    self.approval.proof = Secret::new();
                }
                self.approval.arm(cx);
            }
            Event::Show(offer) if !input => {
                if !offer.active.load(Ordering::Acquire)
                    || self.page.is_none()
                    || self.is_setup_active()
                    || self.approval.visible()
                    || self.editor.active()
                    || self.workflows.typed_create.is_some()
                    || self.workflows.presence.active()
                    || (self.store.mutation_blocked() && !offer.sync)
                {
                    let _ = offer.reply.try_send(None);
                    return;
                }
                self.quick = None;
                self.retire_release(cx);
                cx.cancel_press();
                self.window_command = Some(WindowCommand::ShowAndFocus);
                self.approval.current = Some(offer);
                self.approval.arm(cx);
                cx.focus("live-decline");
            }
            Event::Proof(id, value) if same(id) && input => self.approval.proof = value,
            Event::Choose(id, index) if input && same(id) && self.approval.ready() => {
                if let Some(offer) = &self.approval.current
                    && offer.active.load(Ordering::Acquire)
                    && index < offer.choices.len()
                    && (!offer.proof || !self.approval.proof.is_empty())
                {
                    let _ = offer.reply.try_send(Some(Answer {
                        index,
                        proof: std::mem::take(&mut self.approval.proof),
                    }));
                    self.approval.dismiss();
                }
            }
            Event::Close(id) | Event::Decline(id) if same(id) => self.approval.dismiss(),
            _ => {}
        }
    }
}
