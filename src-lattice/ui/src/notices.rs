use super::*;
use approval::Event;
use backend::{Change, SyncAction, SyncHeadline, SyncTone};
use std::time::{Duration, Instant};

const WARNING: Duration = Duration::from_secs(30);
const TICK: Duration = Duration::from_secs(1);
const ASK_AHEAD: Duration = Duration::from_secs(2);
pub(super) const USE_THAT_COUNTS: &str = if cfg!(windows) {
    "Any use of your computer counts."
} else if cfg!(target_os = "linux") {
    "Activity in Sesame counts. On most desktops, any use of your computer does too."
} else {
    "Only activity in Sesame counts."
};
pub(super) const UNWATCHED_SCREEN: &str = "Sesame can't lock itself when your screen locks or your computer sleeps. Lock it before you step away.";

#[derive(Default)]
pub(super) struct Idle {
    active: Option<Instant>,
    due: Option<Instant>,
    serial: u64,
    warning: Option<u64>,
}

impl Idle {
    pub fn stop(&mut self) {
        *self = Self {
            serial: self.serial.wrapping_add(1),
            ..Self::default()
        };
    }

    pub fn active(&mut self, now: Instant) {
        self.active = Some(now);
        self.warning = None;
    }

    fn used(&mut self, at: Instant, now: Instant) -> bool {
        let at = at.min(now);
        let later = self.active.is_some_and(|active| at > active);
        if later {
            self.active(at);
        }
        later
    }

    fn ends_soon(&self, limit: Duration, now: Instant) -> bool {
        self.active
            .is_some_and(|active| active + limit <= now + WARNING + ASK_AHEAD)
    }

    fn plan(&mut self, limit: Duration, now: Instant) -> Option<(Duration, u64)> {
        let active = *self.active.get_or_insert(now);
        let left = (active + limit).saturating_duration_since(now);
        let wait = [WARNING + ASK_AHEAD, WARNING]
            .into_iter()
            .find(|ahead| left > *ahead)
            .map_or(TICK, |ahead| left - ahead);
        self.warning = (left <= WARNING).then(|| left.as_secs_f32().ceil() as u64);
        let due = now + wait;
        if self
            .due
            .is_some_and(|armed| armed > now && armed <= due + TICK)
        {
            return None;
        }
        self.serial = self.serial.wrapping_add(1);
        self.due = Some(due);
        Some((wait, self.serial))
    }
}

pub(super) fn deliberate(event: &latticeui::platform::Event) -> bool {
    use latticeui::platform::Event::*;
    match event {
        Key(key) => key.pressed && !key.repeat,
        PointerButton { pressed, .. } => *pressed,
        TouchDown { x, y, .. } => x.is_finite() && y.is_finite(),
        Scroll { dx, dy } | Wheel { dx, dy } => {
            dx.is_finite() && dy.is_finite() && (*dx != 0. || *dy != 0.)
        }
        _ => false,
    }
}

impl Desktop {
    pub(super) fn plan_idle_warning(&mut self, now: Instant) -> Option<(Duration, Msg)> {
        self.page?;
        let limit = self.idle_limit();
        self.idle
            .plan(limit, now)
            .map(|(wait, serial)| (wait, Msg::Live(Event::IdleCheck(serial))))
    }

    pub(super) fn idle_limit(&self) -> Duration {
        let minutes = u64::from(self.workflows.security_prefs.auto_lock_minutes).max(1);
        Duration::from_secs(minutes * 60)
    }

    pub(super) fn check_idle(&mut self, serial: u64, cx: &mut Context<Msg>) {
        if serial != self.idle.serial {
            return;
        }
        self.idle.due = None;
        if self.page.is_some()
            && self.idle.ends_soon(self.idle_limit(), Instant::now())
            && let Some(host) = &mut self.shell_host
        {
            host.ask_last_use();
        }
        self.arm_idle_warning(cx);
    }

    pub(super) fn computer_used(&mut self, at: Instant, cx: &mut Context<Msg>) {
        if self.page.is_some() && self.idle.used(at, Instant::now()) {
            cx.used_elsewhere(at);
            self.arm_idle_warning(cx);
        }
    }

    pub(super) fn arm_idle_warning(&mut self, cx: &mut Context<Msg>) {
        if let Some((wait, message)) = self.plan_idle_warning(Instant::now()) {
            let _ = cx.after(wait, message);
        }
    }

    pub(super) fn vault_status(&self) -> Option<El<Msg>> {
        let headline = self.sync_headline()?;
        let SyncHeadline { label, tone, .. } = &*headline;
        let words = headline.words();
        let action = format!("{label}. Open Sync settings");
        Some(
            el("div")
                .class("vault-status")
                .class_if("trouble", *tone == SyncTone::Trouble)
                .attr("role", "status")
                .attr("aria-live", "polite")
                .child(
                    el("button")
                        .id("sync-status")
                        .attr("type", "button")
                        .attr("aria-label", &action)
                        .attr("title", &action)
                        .on_click(Msg::OpenSync)
                        .child(
                            el("span")
                                .class("nav-icon status-mark")
                                .key(self.integrations.sync.sync_count)
                                .class(match tone {
                                    SyncTone::Fine => "ok",
                                    SyncTone::Busy => "busy",
                                    SyncTone::Trouble => "warn",
                                })
                                .attr("aria-hidden", "true")
                                .child(icon("refresh", 18, 1.7)),
                        )
                        .child(
                            el("span")
                                .class("nav-text")
                                .text("Sync")
                                .child(el("small").text(words)),
                        ),
                ),
        )
    }

    pub(super) fn idle_alert(&self) -> Option<El<Msg>> {
        let seconds = self.idle.warning.filter(|_| self.page.is_some())?;
        Some(
            el("div")
                .class("idle-warning")
                .attr("role", "alert")
                .child(el("span").text(format!("Locking in {seconds}s")))
                .child(
                    el("button")
                        .id("stay-unlocked")
                        .attr("type", "button")
                        .on_click(Msg::Live(Event::StayUnlocked))
                        .text("Stay unlocked"),
                ),
        )
    }

    pub(super) fn older_vault(&self) -> Option<(u64, u64)> {
        self.page?;
        self.store.connected.data.as_ref()?.desktop.rollback
    }

    pub(super) fn older_vault_dialog(&self) -> Option<El<Msg>> {
        let (found, recorded) = self.older_vault()?;
        let state = &self.store.connected;
        Some(
            el("div")
                .class("modal-backdrop native-editor")
                .dialog("older-heading", "older-keep", SEARCH_ID, Msg::Lock)
                .child(
                    el("section")
                        .class("modal login-editor confirm-edit")
                        .child(
                            el("header").class("editor-header").child(
                                el("h2")
                                    .id("older-heading")
                                    .text("This vault is older than last time"),
                            ),
                        )
                        .child(
                            el("div")
                                .class("editor-fields")
                                .child(el("p").text(format!(
                                    "It's at revision {found}. This device last opened revision {recorded}."
                                )))
                                .child(el("p").text(
                                    "Keep it if you restored a backup. If not, lock Sesame and check your backups.",
                                ))
                                .children(state.error.as_ref().map(|error| {
                                    el("p")
                                        .class("form-error")
                                        .attr("role", "alert")
                                        .text(error.to_string())
                                })),
                        )
                        .child(
                            el("footer")
                                .class("login-actions-bar")
                                .child(
                                    el("button")
                                        .id("older-lock")
                                        .attr("type", "button")
                                        .class("secondary-button")
                                        .on_click(Msg::Lock)
                                        .text("Lock"),
                                )
                                .child(state.button(
                                    "older-keep",
                                    if state.writing {
                                        "Saving…"
                                    } else {
                                        "Keep this vault"
                                    },
                                    "primary-button",
                                    ServiceAction::KeepOlderVault,
                                )),
                        ),
                ),
        )
    }

    pub(super) fn first_steps(&self) -> Option<El<Msg>> {
        let s = &self.store.connected;
        let desktop = &s.data.as_ref()?.desktop;
        let kit_unsaved = desktop.kit_unsaved && desktop.kit_request.is_none();
        let (text, actions) = if kit_unsaved {
            (
                "Did you save your new recovery kit? Your old one no longer works.",
                [
                    el("button")
                        .id("replace-kit")
                        .attr("type", "button")
                        .class("secondary-button")
                        .on_click(Msg::Key(KeyMsg::Replace))
                        .text("Request a new kit"),
                    el("button")
                        .id("kit-kept")
                        .attr("type", "button")
                        .class("text-button")
                        .on_click(Msg::Key(KeyMsg::Kept))
                        .text("I saved it"),
                ],
            )
        } else if self.logins.iter().all(|item| item.deleted) {
            return None;
        } else if desktop.browser_unseen
            && desktop.browser_ready
            && !self.integrations.about.browser_waits()
            && !desktop.browser_paired
            && self
                .logins
                .iter()
                .any(|item| !item.deleted && item.kind == backend::RecordKind::Login)
        {
            (
                "The Sesame extension fills passwords in your browser.",
                [
                    el("button")
                        .id("first-browser")
                        .attr("type", "button")
                        .class("secondary-button")
                        .on_click(Msg::OpenBrowser)
                        .text("Connect a browser"),
                    s.button(
                        "skip-browser",
                        "Not now",
                        "text-button",
                        ServiceAction::SkipBrowser,
                    ),
                ],
            )
        } else if self.store.new_vault && !self.workflows.security_prefs.pin_enabled {
            (
                "Your vault is ready. You can unlock it with a PIN.",
                [
                    el("button")
                        .id("first-pin")
                        .attr("type", "button")
                        .class("secondary-button")
                        .on_click(Msg::OpenSecurity)
                        .text("Set a PIN"),
                    s.button("skip-pin", "Not now", "text-button", ServiceAction::SkipPin),
                ],
            )
        } else if desktop.sync_unseen
            && desktop
                .sync
                .as_ref()
                .is_some_and(|sync| sync.linked.is_none() && !sync.holds_records)
        {
            (
                "Sync is off, so your vault stays on this computer. Sync has not had an independent security review.",
                [
                    s.button(
                        "keep-sync-off",
                        "Keep Sync off",
                        "secondary-button",
                        ServiceAction::KeepSyncOff,
                    ),
                    el("button")
                        .id("first-sync")
                        .attr("type", "button")
                        .class("text-button")
                        .on_click(Msg::OpenSync)
                        .text("Open Sync settings"),
                ],
            )
        } else {
            return None;
        };
        Some(
            el("section")
                .class("pending-changes")
                .attr("aria-label", "Notice")
                .child(
                    el("div")
                        .class("pending-change")
                        .child(el("p").text(text))
                        .child(el("div").class("pending-change-actions").children(actions)),
                )
                .children(self.key_error().filter(|_| kit_unsaved).map(|error| {
                    el("p")
                        .class("form-error")
                        .attr("role", "alert")
                        .text(error.to_string())
                })),
        )
    }

    pub(super) fn open_sync_settings(&mut self, cx: &mut Context<Msg>) {
        self.update(Msg::Navigate(Page::Settings), cx);
        self.handle_workflow(WorkflowMsg::SelectSettingsTab(SettingsTab::Sync), cx);
    }

    pub(super) fn sync_soon(&self) {
        if self.store.connected.data.is_some()
            && let Some(host) = self.quick_host.as_ref().and_then(|host| host.upgrade())
        {
            host.sync_soon();
        }
    }

    pub(super) fn tell_editing(&mut self) {
        let editing = self.editor.active()
            || self.workflows.typed_create.is_some()
            || self.workflows.revealed.dirty;
        if editing != self.told_editing
            && let Some(host) = self.quick_host.as_ref().and_then(|host| host.upgrade())
        {
            host.editing(editing);
            self.told_editing = editing;
        }
    }

    pub(super) fn sync_changed(
        &mut self,
        epoch: u64,
        details: backend::SyncDetails,
        cx: &mut Context<Msg>,
    ) {
        let Some(data) = self
            .store
            .connected
            .data
            .as_mut()
            .filter(|data| data.stamp.epoch == epoch)
        else {
            return;
        };
        let conflict = details.conflict;
        data.desktop.sync = Some(details);
        self.approval.offered_conflict = match conflict {
            Some(revision) if self.approval.offered_conflict != Some(revision) => {
                if !self.offer_conflict(cx) {
                    return;
                }
                Some(revision)
            }
            other => other,
        };
    }

    fn offer_conflict(&mut self, cx: &mut Context<Msg>) -> bool {
        let Some(stamp) = self.store.connected.data.as_ref().map(|data| data.stamp) else {
            return false;
        };
        if !self.can_focus_search()
            || self.store.mutation_blocked()
            || self.store.connected.writing
            || self.store.connected.reading.is_some()
            || self.store.connected.sync_form.is_some()
            || self.approval.clipboard.is_some()
        {
            return false;
        }
        let change = Change::Sync {
            action: SyncAction::Resolve,
            target: None,
            proof: Secret::new(),
            code: Secret::new(),
            label: String::new(),
            server: String::new(),
            fingerprint: String::new(),
        };
        let kind = store::MutationKind::Service(self.store.connected.serial, connected::RESOLVED);
        self.store
            .submit_mutation(worker::Request::Change(stamp, change), kind, cx)
            .is_ok()
    }

    pub(super) fn update_notice(&self, id: &str) -> Option<El<Msg>> {
        let label = self.integrations.about.available.as_ref()?.title();
        Some(
            el("button")
                .id(id)
                .attr("type", "button")
                .class("text-button update-notice")
                .attr("title", &label)
                .on_click(Msg::OpenAbout)
                .child(icon("refresh", 14, 1.8))
                .child(el("span").class("nav-text").text(label)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMIT: Duration = Duration::from_secs(300);

    fn after(start: Instant, seconds: u64) -> Instant {
        start + Duration::from_secs(seconds)
    }

    #[test]
    fn the_countdown_covers_the_last_half_minute() {
        let start = Instant::now();
        let mut idle = Idle::default();
        idle.active(start);
        let (wait, early) = idle.plan(LIMIT, start).unwrap();
        assert_eq!((wait, idle.warning), (LIMIT - WARNING - ASK_AHEAD, None));
        assert!(idle.plan(LIMIT, after(start, 100)).is_none());
        idle.due = None;
        let (wait, first) = idle.plan(LIMIT, after(start, 268)).unwrap();
        assert!(first != early);
        assert_eq!((wait, idle.warning), (ASK_AHEAD, None));
        idle.due = None;
        let (wait, second) = idle.plan(LIMIT, after(start, 270)).unwrap();
        assert!(second != first);
        assert_eq!((wait, idle.warning), (TICK, Some(30)));
        idle.due = None;
        idle.plan(LIMIT, after(start, 288)).unwrap();
        assert_eq!(idle.warning, Some(12));
    }

    #[test]
    fn activity_clears_the_countdown_and_a_shorter_limit_moves_it_up() {
        let start = Instant::now();
        let mut idle = Idle::default();
        idle.active(start);
        idle.plan(LIMIT, after(start, 280)).unwrap();
        assert_eq!(idle.warning, Some(20));
        idle.active(after(start, 281));
        assert_eq!(idle.warning, None);
        idle.due = None;
        idle.plan(LIMIT, after(start, 281)).unwrap();
        assert_eq!(idle.warning, None);
        let (wait, _) = idle
            .plan(Duration::from_secs(60), after(start, 282))
            .unwrap();
        assert_eq!(wait, Duration::from_secs(27));
    }

    #[test]
    fn only_later_use_that_already_happened_moves_the_countdown() {
        let start = Instant::now();
        let mut idle = Idle::default();
        assert!(!idle.used(start, start));
        assert_eq!(idle.active, None);
        idle.active(start);
        idle.plan(LIMIT, after(start, 280)).unwrap();
        assert!(!idle.used(start, after(start, 280)));
        assert_eq!(idle.warning, Some(20));
        assert!(idle.used(after(start, 279), after(start, 280)));
        assert_eq!((idle.active, idle.warning), (Some(after(start, 279)), None));
        assert!(idle.used(after(start, 9_000), after(start, 281)));
        assert_eq!(idle.active, Some(after(start, 281)));
    }

    #[test]
    fn the_computer_is_asked_shortly_before_the_warning() {
        let start = Instant::now();
        let mut idle = Idle::default();
        assert!(!idle.ends_soon(LIMIT, after(start, 299)));
        idle.active(start);
        assert!(!idle.ends_soon(LIMIT, after(start, 267)));
        assert!(idle.ends_soon(LIMIT, after(start, 268)));
        assert!(idle.ends_soon(LIMIT, after(start, 400)));
    }

    #[test]
    fn a_locked_vault_never_counts_down() {
        let mut desktop = Desktop::new(false);
        desktop.page = None;
        assert!(desktop.plan_idle_warning(Instant::now()).is_none());
        assert!(desktop.idle_alert().is_none());
    }
}
