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
    fn excluded_from_capture(&self) -> bool {
        false
    }
    fn sync_soon(&self) {}
    fn editing(&self, _editing: bool) {}
    fn bind(&self, sender: latticeui::ui::Sender<Msg>);
    fn focus(&self, focused: bool);
    fn copies_in_background(&self, _available: bool) {}
    fn bind_reset(&self, sender: latticeui::ui::ResetSender<Msg>);
}

pub struct Answer {
    pub index: usize,
    pub proof: Secret,
    pub remember: bool,
    pub text: String,
    pub extra: bool,
}

pub enum Reply {
    Answer(Answer),
    Declined,
    Unavailable,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Choice {
    pub kind: backend::RecordKind,
    pub label: String,
    pub detail: String,
    pub note: String,
    pub action: &'static str,
}

impl From<String> for Choice {
    fn from(label: String) -> Self {
        Self {
            label,
            ..Self::default()
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    pub label: &'static str,
    pub hint: &'static str,
    pub value: String,
    pub suggestions: Vec<String>,
}

pub struct ClipboardJob {
    pub value: Secret,
    pub lifetime: Duration,
    pub expires: Option<Instant>,
    pub from_quick_access: bool,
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

pub enum Display {
    Code(Secret),
    Kit(Secret),
}

pub struct Offer {
    pub id: u64,
    pub title: String,
    pub detail: String,
    pub origin: String,
    pub caution: String,
    pub choices: Vec<Choice>,
    pub entry: Option<Entry>,
    pub extra: Option<&'static str>,
    pub ends: Option<Instant>,
    pub proof: bool,
    pub sync: bool,
    pub decline: &'static str,
    pub display: Option<Display>,
    pub remember: Option<&'static str>,
    pub active: AtomicBool,
    pub reply: SyncSender<Reply>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AvailableUpdate {
    pub version: String,
    pub state: UpdateState,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateState {
    ByHand,
    Installable,
    Installed { browser_waits: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateStep {
    Downloading(u8),
    Installing,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateProgress {
    pub version: String,
    pub step: UpdateStep,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShortcutAnswer {
    Ready(String),
    NoKeys(String),
    Taken { old_keys_work: bool },
    Declined,
}

#[derive(Clone, Debug)]
pub enum Event {
    UpdateResult(std::sync::Weak<()>, String),
    UpdateProgress(std::sync::Weak<()>, UpdateProgress),
    UpdateConfirmed(String),
    QuickOpen(u64, u64, usize),
    QuickStatus(&'static str),
    Icons(u64, backend::SiteIcons),
    ScanProgress(u64, usize, usize),
    ScanFinished(u64, backend::BreachSummary),
    LoginChecked(u64, String, Option<u32>),
    Account(u64, Box<backend::AccountView>),
    ActivityChanged,
    Sync(u64, Box<backend::SyncDetails>),
    UpdateReady(AvailableUpdate),
    IdleCheck(u64),
    LastUse(std::time::Instant),
    StayUnlocked,
    PairingExpired(String),
    Tray(bool, bool),
    TrayShown(bool),
    Shortcut(ShortcutAnswer),
    ShortcutPressed,
    Quit,
    Clipboard(Arc<ClipboardJob>),
    Show(Arc<Offer>),
    Close(u64),
    Choose(u64, usize),
    Proof(u64, Secret),
    Remember(u64),
    Type(u64, String),
    Extra(u64),
    Tick(u64),
    Waiting(Option<String>),
    Decline(u64),
    Ready(u64),
    Focus(bool),
    Activate,
    CloseAsked,
    StepBack,
    Refresh,
}

#[derive(Default)]
pub(super) struct Panel {
    current: Option<Arc<Offer>>,
    pub(super) offered_conflict: Option<i64>,
    pub clipboard: Option<Arc<ClipboardJob>>,
    proof: Secret,
    remember: bool,
    text: String,
    held: Vec<Arc<Offer>>,
    pub(super) focused: bool,
    pub(super) pending_icons: Option<(u64, backend::SiteIcons)>,
    ready: Option<Instant>,
}

impl Panel {
    pub(super) fn shown_secret(&self) -> Option<u64> {
        let offer = self.current.as_ref()?;
        offer.display.is_some().then_some(offer.id)
    }
    pub fn stop_sync(&mut self) {
        self.pending_icons = None;
        self.offered_conflict = None;
    }
    fn copies_for_quick_access(&self) -> bool {
        self.clipboard
            .as_ref()
            .is_some_and(|job| job.from_quick_access)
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
    pub fn close(&mut self) {
        self.dismiss(Reply::Unavailable);
        self.refuse_held();
    }
    fn refuse_held(&mut self) {
        for offer in self.held.drain(..) {
            let _ = offer.reply.try_send(Reply::Unavailable);
        }
    }
    fn dismiss(&mut self, reply: Reply) {
        if let Some(offer) = self.current.take() {
            let _ = offer.reply.try_send(reply);
        }
        self.ready = None;
        self.proof = Secret::new();
        self.remember = false;
        self.text.clear();
    }
    fn can_answer(&self) -> bool {
        self.current.as_ref().is_some_and(|offer| {
            self.ready()
                && offer.active.load(Ordering::Acquire)
                && offer.ends.is_none_or(|ends| Instant::now() < ends)
        })
    }
    fn send_answer(&mut self, index: usize, extra: bool) {
        let Some(offer) = &self.current else {
            return;
        };
        let answer = Answer {
            index,
            extra,
            proof: std::mem::take(&mut self.proof),
            remember: self.remember && offer.remember.is_some(),
            text: std::mem::take(&mut self.text),
        };
        self.dismiss(Reply::Answer(answer));
    }
    fn waiting_text(&self, offer: &Offer) -> Option<String> {
        let left = offer.ends?.saturating_duration_since(Instant::now());
        Some(if left.is_zero() {
            "Request expired".into()
        } else if !self.focused {
            "Click this window to approve".into()
        } else if self.ready() {
            format!("Expires in {}s", left.as_secs_f32().ceil() as u32)
        } else {
            "Ready in a moment".into()
        })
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
        let origin = (!offer.origin.is_empty()).then(|| {
            asking(
                "Requesting page",
                "globe",
                el("code")
                    .id("live-origin")
                    .child(el("bdi").text(vault_text(&offer.origin))),
            )
        });
        let mut fields = el("div").class("editor-fields").children(
            offer
                .detail
                .lines()
                .enumerate()
                .map(|(index, line)| el("p").key(index).text(vault_text(line))),
        );
        if !offer.caution.is_empty() {
            fields = fields.child(
                el("div")
                    .id("live-caution")
                    .class("approval-record")
                    .attr("role", "alert")
                    .children(offer.caution.lines().enumerate().map(|(index, line)| {
                        el("p")
                            .key(index)
                            .class("approval-caution")
                            .text(vault_text(line))
                    })),
            );
        }
        if let Some(Display::Code(value) | Display::Kit(value)) = &offer.display {
            fields = fields.child(
                el("input")
                    .id("live-code")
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
        if let Some(label) = offer.remember {
            fields = fields.child(
                el("label")
                    .class("recovery-confirm")
                    .child(
                        el("input")
                            .id("live-remember")
                            .attr("type", "checkbox")
                            .checkbox(self.remember, false)
                            .on_click(Msg::Live(Event::Remember(id))),
                    )
                    .child(el("span").text(label)),
            );
        }
        if let Some(entry) = &offer.entry {
            fields = fields
                .child(
                    el("label")
                        .class("workflow-field")
                        .child(el("span").text(entry.label))
                        .child(
                            el("input")
                                .id("live-text")
                                .attr("type", "text")
                                .attr("placeholder", entry.hint)
                                .attr("value", &self.text)
                                .on_input(move |text| Msg::Live(Event::Type(id, text))),
                        ),
                )
                .child(el("div").class("approval-suggestions").children(
                    entry.suggestions.iter().enumerate().map(|(index, name)| {
                        let chosen = *name == self.text;
                        el("button")
                            .key(index)
                            .id(&format!("live-suggestion-{index}"))
                            .attr("type", "button")
                            .class(if chosen {
                                "secondary-button active"
                            } else {
                                "secondary-button"
                            })
                            .attr("aria-pressed", if chosen { "true" } else { "false" })
                            .on_click(Msg::Live(Event::Type(id, name.clone())))
                            .child(el("bdi").text(vault_text(name)))
                    }),
                ));
        }
        let ready = self.can_answer() && (!offer.proof || !self.proof.is_empty());
        let answer = |i: usize, choice: &Choice, class: &str| {
            let button = el("button")
                .key(i)
                .id(&format!("live-choice-{i}"))
                .attr("type", "button")
                .class(class)
                .attr_if("disabled", "", !ready)
                .on_click(Msg::Live(Event::Choose(id, i)));
            if choice.action.is_empty() {
                return button.text(vault_text(&choice.label));
            }
            button
                .attr(
                    "aria-label",
                    &format!("{} {}", choice.action, vault_text(&choice.label)),
                )
                .text(choice.action)
        };
        let only = match offer.choices.as_slice() {
            [choice] => Some(answer(0, choice, "primary-button")),
            _ => None,
        };
        fields = fields.children(offer.choices.iter().enumerate().filter_map(|(i, choice)| {
            let button = only
                .is_none()
                .then(|| answer(i, choice, "secondary-button"));
            if choice.action.is_empty() {
                return button;
            }
            Some(approval_row(choice).key(i).children(button))
        }));
        let backdrop = el("div").key(id).class("modal-backdrop native-editor");
        let (heading, first) = ("live-heading", "live-decline");
        let backdrop = match offer.display {
            Some(Display::Kit(_)) => backdrop.modal(heading, first, SEARCH_ID, cancel.clone()),
            _ => backdrop.dialog(heading, first, SEARCH_ID, cancel.clone()),
        };
        Some(
            backdrop.child(
                el("section")
                    .class("modal login-editor confirm-edit approval-modal")
                    .child(
                        el("header")
                            .class("editor-header")
                            .child(el("h2").id("live-heading").text(vault_text(&offer.title)))
                            .children(origin),
                    )
                    .child(fields)
                    .child(
                        el("footer")
                            .class("login-actions-bar")
                            .children(self.waiting_text(offer).map(|text| {
                                el("span")
                                    .id("live-expiry")
                                    .class("approval-expiry")
                                    .text(text)
                            }))
                            .children(offer.extra.map(|label| {
                                el("button")
                                    .id("live-extra")
                                    .attr("type", "button")
                                    .class("text-button")
                                    .attr_if("disabled", "", !self.can_answer())
                                    .on_click(Msg::Live(Event::Extra(id)))
                                    .text(label)
                            }))
                            .child(
                                el("button")
                                    .id("live-decline")
                                    .attr("type", "button")
                                    .class("secondary-button")
                                    .on_click(cancel)
                                    .text(offer.decline),
                            )
                            .children(only),
                    ),
            ),
        )
    }
}

pub(super) fn asking(label: &str, glyph: &str, value: El<Msg>) -> El<Msg> {
    el("p")
        .class("approval-origin")
        .child(icon(glyph, 16, 1.8))
        .child(el("span").class("sr-only").text(format!("{label}: ")))
        .child(value)
}

pub(super) fn approval_row(choice: &Choice) -> El<Msg> {
    let mut text = el("span")
        .class("approval-choice-text")
        .child(el("strong").child(el("bdi").text(vault_text(&choice.label))));
    for (index, line) in choice.detail.lines().chain(choice.note.lines()).enumerate() {
        text = text.child(
            el("small")
                .key(index)
                .child(el("bdi").text(vault_text(line))),
        );
    }
    el("div")
        .class("approval-choice")
        .child(widgets::title_avatar(&choice.label, Some(choice.kind)))
        .child(text)
}

const WAITING: &str = "A request is waiting. Finish or close this to see it.";
const MOST_HELD: usize = 4;
const MOST_TYPED: usize = 2048;

impl Desktop {
    fn can_show(&self, offer: &Offer) -> bool {
        !self.approval.visible()
            && !self.key_dialog_open()
            && self.older_vault().is_none()
            && !self.editor.active()
            && self.workflows.typed_create.is_none()
            && !self.workflows.presence.active()
            && !self.workflows.revealed.dirty
            && self.items.deleting.is_none()
            && self.items.naming.is_none()
            && (offer.sync || !self.store.mutation_blocked())
    }

    fn opening(&self) -> bool {
        self.page.is_none() && self.store.unlocking()
    }

    fn show_offer(&mut self, offer: Arc<Offer>, cx: &mut Context<Msg>) {
        self.quick = None;
        self.retire_release(cx);
        cx.cancel_press();
        self.window_command = Some(WindowCommand::ShowAndFocus);
        if offer.ends.is_some() {
            let _ = cx.after(Duration::from_secs(1), Msg::Live(Event::Tick(offer.id)));
        }
        self.approval.text = offer
            .entry
            .as_ref()
            .map(|entry| entry.value.clone())
            .unwrap_or_default();
        self.approval.current = Some(offer);
        self.approval.arm(cx);
        cx.focus("live-decline");
    }

    pub(super) fn show_held(&mut self, cx: &mut Context<Msg>) {
        if self.approval.held.is_empty() {
            return;
        }
        self.approval
            .held
            .retain(|offer| offer.active.load(Ordering::Acquire));
        if self.page.is_none() && !self.opening() {
            self.approval.refuse_held();
        }
        if self.page.is_some()
            && self
                .approval
                .held
                .first()
                .is_some_and(|offer| self.can_show(offer))
        {
            let offer = self.approval.held.remove(0);
            self.show_offer(offer, cx);
        }
        if self.approval.held.is_empty() && self.store.notice == Some(WAITING) {
            self.store.notice = None;
        }
    }

    pub(super) fn live_event(&mut self, event: Event, cx: &mut Context<Msg>) {
        let input = cx.from_input();
        let same = |id| self.approval.current.as_ref().is_some_and(|o| o.id == id);
        match event {
            Event::UpdateResult(token, message)
                if !input && self.integrations.about.waits_for(&token) =>
            {
                let about = &mut self.integrations.about;
                about.checking = None;
                about.progress = None;
                about.update_message = Some(message);
            }
            Event::UpdateProgress(token, progress)
                if !input && self.integrations.about.waits_for(&token) =>
            {
                self.integrations.about.progress = Some(progress);
            }
            Event::UpdateConfirmed(date) if !input => {
                self.integrations.about.confirmed = Some(date);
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
            Event::Sync(epoch, details) if !input => self.sync_changed(epoch, *details, cx),
            Event::UpdateReady(update) if !input && !self.integrations.about.installed() => {
                self.integrations.about.available = Some(update);
            }
            Event::IdleCheck(serial) if !input => self.check_idle(serial, cx),
            Event::LastUse(at) if !input => self.computer_used(at, cx),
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
                self.hold_home();
                if let Some(data) = self
                    .store
                    .connected
                    .data
                    .as_mut()
                    .filter(|d| d.stamp.epoch == epoch)
                {
                    data.desktop.breach = report;
                    self.recompute_findings();
                    self.refresh_shown();
                }
            }
            Event::LoginChecked(epoch, id, found) if !input => {
                self.login_checked(epoch, &id, found)
            }
            Event::Account(epoch, view) if !input => self.account_checked(epoch, *view),
            Event::ActivityChanged if !input => self.activity_changed(cx),
            Event::Ready(id) if !input && same(id) => {}
            Event::Clipboard(job) if !input => {
                if !job.active.load(Ordering::Acquire)
                    || !(self.approval.focused || job.from_quick_access)
                    || self.approval.visible()
                    || self.key_dialog_open()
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
                self.hide_into_tray &= enabled;
                let prefs = &mut self.integrations.shell;
                prefs.tray_enabled = enabled;
                prefs.registration_pending = false;
                if ok {
                    self.remember(|choice| choice.keep_in_tray = enabled);
                } else {
                    prefs.shortcut_error = Some("Sesame couldn't update the tray icon.");
                }
                self.settle_into_tray();
            }
            Event::TrayShown(shown) if !input => {
                self.integrations.shell.tray_missing = !shown;
                self.settle_into_tray();
            }
            Event::Shortcut(answer) if !input => {
                let prefs = &mut self.integrations.shell;
                let restored = std::mem::take(&mut prefs.restoring_shortcut);
                prefs.registration_pending = false;
                prefs.notice = None;
                let (label, has_keys) = match answer {
                    ShortcutAnswer::Ready(label) => (label, true),
                    ShortcutAnswer::NoKeys(label) => (label, false),
                    ShortcutAnswer::Taken { old_keys_work } => {
                        let taken =
                            "Something else already uses those keys. Choose another shortcut.";
                        if old_keys_work {
                            prefs.shortcut_error = Some(taken);
                        } else {
                            prefs.shortcut_keyless = false;
                            prefs.shortcut_refused = Some(taken);
                        }
                        return;
                    }
                    ShortcutAnswer::Declined => {
                        prefs.shortcut_error =
                            Some("Your desktop didn't accept those keys. The old ones still work.");
                        return;
                    }
                };
                prefs.shortcut_error = None;
                prefs.shortcut_refused = None;
                prefs.shortcut_keyless = !has_keys;
                prefs.notice =
                    (!restored && has_keys).then(|| format!("{label} opens quick access."));
                prefs.quick_access_shortcut.clone_from(&label);
                prefs.shortcut_input.clone_from(&label);
                self.remember(|choice| choice.shortcut = label);
            }
            Event::ShortcutPressed if !input => {
                let shell = &mut self.integrations.shell;
                if self.approval.focused && shell.shortcut_editing {
                    shell
                        .shortcut_input
                        .clone_from(&shell.quick_access_shortcut);
                    shell.shortcut_error = None;
                } else {
                    self.open_quick(cx);
                }
            }
            Event::Quit if !input => {
                self.lock(cx);
                cx.close();
            }
            Event::Activate if !input => {
                self.hide_into_tray = false;
                self.window_command = Some(WindowCommand::ShowAndFocus);
            }
            Event::CloseAsked if !input => self.command_window(WindowCommand::Close, cx),
            Event::StepBack if !input => {
                self.window_command = Some(if self.closes_to_tray() {
                    WindowCommand::Hide
                } else {
                    WindowCommand::Minimize
                });
            }
            Event::Refresh if !input => self.refresh_vault(cx),
            Event::Focus(active) if !input => {
                self.approval.focused = active;
                if !active {
                    self.quick = None;
                    self.unlock.peek = false;
                    self.workflows.tools.peek = false;
                    self.store.connected.proof_shown = false;
                    if !self.approval.copies_for_quick_access() {
                        self.approval.clipboard_result(false);
                        self.workflows.release_armed = false;
                    }
                    self.approval.proof = Secret::new();
                }
                self.approval.arm(cx);
            }
            Event::Show(offer) if !input => {
                let opening = self.opening();
                let clear = !opening && self.can_show(&offer);
                if !offer.active.load(Ordering::Acquire)
                    || (self.page.is_none() && !opening)
                    || self.is_setup_active()
                    || (!clear && (offer.sync || self.approval.held.len() >= MOST_HELD))
                {
                    let _ = offer.reply.try_send(Reply::Unavailable);
                } else if clear {
                    self.show_offer(offer, cx);
                } else {
                    self.window_command = Some(WindowCommand::ShowAndFocus);
                    if !opening {
                        self.store.notice = Some(WAITING);
                    }
                    self.approval.held.push(offer);
                }
            }
            Event::Type(id, text) if same(id) && input => {
                self.approval.text = text.chars().take(MOST_TYPED).collect();
            }
            Event::Tick(id) if same(id) && !input => {
                let _ = cx.after(Duration::from_secs(1), Msg::Live(Event::Tick(id)));
            }
            Event::Extra(id)
                if input
                    && same(id)
                    && self.approval.can_answer()
                    && self
                        .approval
                        .current
                        .as_ref()
                        .is_some_and(|offer| offer.extra.is_some()) =>
            {
                self.approval.send_answer(0, true);
            }
            Event::Proof(id, value) if same(id) && input => self.approval.proof = value,
            Event::Remember(id) if same(id) && input => {
                self.approval.remember = !self.approval.remember;
            }
            Event::Waiting(reason) if !input => self.unlock.waiting = reason,
            Event::Choose(id, index) if input && same(id) && self.approval.can_answer() => {
                if self.approval.current.as_ref().is_some_and(|offer| {
                    index < offer.choices.len() && (!offer.proof || !self.approval.proof.is_empty())
                }) {
                    self.approval.send_answer(index, false);
                }
            }
            Event::Close(id) if same(id) => self.approval.dismiss(Reply::Unavailable),
            Event::Decline(id) if same(id) => self.approval.dismiss(Reply::Declined),
            _ => {}
        }
    }
}
