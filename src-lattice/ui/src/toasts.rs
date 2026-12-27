use super::*;
use latticeui::ui::TimerId;
use std::time::Duration;

const LEAVING: Duration = Duration::from_millis(240);
const DONE: Duration = Duration::from_millis(1800);
const LONGEST_TITLE: usize = 40;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastMsg {
    Leave(u64),
    Gone(u64),
    Settled(u64),
    Close,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Said {
    about: Option<String>,
    words: String,
    note: Option<String>,
    trouble: bool,
    refresh: bool,
}

impl Said {
    pub(super) fn new(words: impl Into<String>) -> Self {
        let words: String = words.into();
        let single = words.strip_suffix('.').filter(|cut| !asks_for_more(cut));
        Self {
            words: single.unwrap_or(&words).to_owned(),
            ..Default::default()
        }
    }

    pub(super) fn about(title: &str, words: impl Into<String>) -> Self {
        let mut said = Self::new(words);
        let mut short: String = title.trim().chars().take(LONGEST_TITLE).collect();
        if short.is_empty() {
            return said;
        }
        if title.trim().chars().nth(LONGEST_TITLE).is_some() {
            short.push('…');
        }
        let mut letters = said.words.chars();
        if let Some(first) = letters.next() {
            said.words = first.to_lowercase().chain(letters).collect();
        }
        said.about = Some(short);
        said
    }

    pub(super) fn noting(mut self, note: Option<String>) -> Self {
        self.note = note;
        self
    }

    pub(super) fn trouble(words: impl Into<String>) -> Self {
        Self {
            trouble: true,
            ..Self::new(words)
        }
    }

    fn stays(&self) -> Duration {
        let letters = self.words.chars().count() + self.about.as_ref().map_or(0, String::len);
        let read = 2200 + 40 * letters as u64;
        Duration::from_millis(if self.trouble {
            (read * 2).clamp(7000, 14000)
        } else {
            read.clamp(3000, 7000)
        })
    }
}

fn asks_for_more(words: &str) -> bool {
    words.contains(". ")
}

struct Shown {
    said: Said,
    undo: Option<u64>,
    leaving: bool,
}

#[derive(Default)]
pub(super) struct Toasts {
    serial: u64,
    next: Option<Said>,
    promised: Option<Said>,
    problem: Option<Said>,
    shown: Option<Shown>,
    timer: Option<TimerId>,
    offered: u64,
    done: Option<&'static str>,
    done_serial: u64,
}

impl Toasts {
    pub(super) fn tell(&mut self, said: Said) {
        self.next = Some(said);
    }

    pub(super) fn promise(&mut self, said: Said) {
        self.promised = Some(said);
    }

    pub(super) fn resolve(&mut self, kept: bool) {
        if let Some(said) = self.promised.take().filter(|_| kept) {
            self.next = Some(said);
        }
    }

    pub(super) fn finish(&mut self, button: &'static str, cx: &mut Context<Msg>) {
        self.done_serial += 1;
        self.done = cx
            .after(DONE, Msg::Toast(ToastMsg::Settled(self.done_serial)))
            .is_ok()
            .then_some(button);
    }

    pub(super) fn unfinish(&mut self) {
        self.done = None;
    }

    pub(super) fn finished(&self, button: &str) -> bool {
        self.done == Some(button)
    }

    fn stop(&mut self, cx: &mut Context<Msg>) {
        if let Some(timer) = self.timer.take() {
            cx.cancel(timer);
        }
    }

    fn show(&mut self, said: Said, undo: Option<u64>, cx: &mut Context<Msg>) {
        self.stop(cx);
        self.serial += 1;
        if undo.is_none() && !said.refresh {
            self.timer = cx
                .after(said.stays(), Msg::Toast(ToastMsg::Leave(self.serial)))
                .ok();
        }
        self.shown = Some(Shown {
            said,
            undo,
            leaving: false,
        });
    }

    fn leave(&mut self, cx: &mut Context<Msg>) {
        self.stop(cx);
        if let Some(shown) = self.shown.as_mut().filter(|shown| !shown.leaving) {
            shown.leaving = true;
        }
        self.timer = cx
            .after(LEAVING, Msg::Toast(ToastMsg::Gone(self.serial)))
            .ok();
        if self.timer.is_none() {
            self.shown = None;
        }
    }

    pub(super) fn hear(&mut self, message: ToastMsg, cx: &mut Context<Msg>) {
        match message {
            ToastMsg::Leave(serial) if serial == self.serial => self.leave(cx),
            ToastMsg::Gone(serial) if serial == self.serial => {
                self.timer = None;
                self.shown = None;
            }
            ToastMsg::Settled(serial) if serial == self.done_serial => self.done = None,
            ToastMsg::Close => self.leave(cx),
            _ => {}
        }
    }

    fn forget(&mut self, cx: &mut Context<Msg>) {
        self.stop(cx);
        self.next = None;
        self.promised = None;
        self.problem = None;
        self.shown = None;
        self.done = None;
    }

    fn meet(&mut self, problem: Option<Said>, cx: &mut Context<Msg>) {
        if self.problem == problem {
            return;
        }
        if problem.is_some() {
            self.next = problem.clone();
        } else if self.shows_problem() {
            self.leave(cx);
        }
        self.problem = problem;
    }

    fn shows_problem(&self) -> bool {
        self.shown
            .as_ref()
            .is_some_and(|shown| !shown.leaving && self.problem.as_ref() == Some(&shown.said))
    }

    fn settle(&mut self, undo: Option<(u64, usize)>, cx: &mut Context<Msg>) {
        let moved = |count| {
            Said::new(match count {
                1 => "Moved to Trash".to_owned(),
                count => format!("{count} items moved to Trash"),
            })
        };
        let offered = self.shown.as_ref().and_then(|shown| shown.undo);
        let fresh = undo.filter(|(serial, _)| *serial != self.offered);
        if let Some((serial, count)) = fresh {
            self.next = None;
            self.offered = serial;
            self.show(moved(count), Some(serial), cx);
        } else if let Some(said) = self.next.take() {
            self.show(said, None, cx);
        } else if offered.is_some() && undo.is_none() {
            if self.shown.as_ref().is_some_and(|shown| !shown.leaving) {
                self.leave(cx);
            }
        } else if self.shown.is_none()
            && let Some((serial, count)) = undo
        {
            self.show(moved(count), Some(serial), cx);
        }
    }

    #[cfg(test)]
    pub(super) fn text(&self) -> Option<String> {
        self.shown
            .as_ref()
            .filter(|shown| !shown.leaving)
            .map(|shown| match &shown.said.about {
                Some(about) => format!("{about} {}", shown.said.words),
                None => shown.said.words.clone(),
            })
    }
}

impl Desktop {
    pub(super) fn settle_toast(&mut self, cx: &mut Context<Msg>) {
        self.gather_news();
        if self.page.is_none() {
            self.toasts.forget(cx);
            return;
        }
        self.toasts.meet(self.problem(), cx);
        let undo = self.items.undoable();
        self.toasts.settle(undo, cx);
        if self.toasts.problem.is_some() && !self.toasts.shows_problem() {
            self.toasts.problem = None;
            self.forget_problem();
        }
    }

    fn problem(&self) -> Option<Said> {
        let service = &self.store.connected;
        if let Some(words) = &service.error
            && service.code_error().is_none()
        {
            let refresh = self.store.refresh_required || words.contains("Refresh");
            return Some(Said {
                refresh,
                ..Said::trouble(vault_text(words))
            });
        }
        let apps = &self.integrations;
        let flows = &self.workflows;
        let sync = apps.sync.error.filter(|_| !apps.sync.entering_code);
        let access = &flows.security_prefs;
        let data = &flows.data;
        sync.or(apps.browser.error)
            .or(access.error.filter(|_| access.form.is_none()))
            .or(data.delete_error.filter(|_| !data.delete_confirm))
            .or(apps.about.link_error)
            .map(Said::trouble)
    }

    fn forget_problem(&mut self) {
        if self.store.connected.code_error().is_none() {
            self.store.connected.error = None;
        }
        if !self.integrations.sync.entering_code {
            self.integrations.sync.error = None;
        }
        self.integrations.browser.error = None;
        self.integrations.about.link_error = None;
        if self.workflows.security_prefs.form.is_none() {
            self.workflows.security_prefs.error = None;
        }
        if !self.workflows.data.delete_confirm {
            self.workflows.data.delete_error = None;
        }
    }

    fn gather_news(&mut self) {
        let apps = &mut self.integrations;
        let flows = &mut self.workflows;
        let quiet = apps.shell.registration_pending;
        let mut told = None;
        for slot in [
            &mut apps.account.notice,
            &mut apps.sync.notice,
            &mut apps.browser.notice,
            &mut apps.aliases.notice,
            &mut apps.terminal.notice,
            &mut flows.data.notice,
            &mut flows.security_prefs.notice,
        ] {
            told = slot.take().or(told);
        }
        if !quiet {
            told = apps.shell.notice.take().or(told);
        }
        let success = &mut self.store.connected.success;
        if let Some(success) = success.take_if(|words| !asks_for_more(words)) {
            told = Some(success.into_owned());
        }
        if let Some(words) = told {
            self.toasts.tell(Said::new(vault_text(&words)));
        }
    }

    pub(super) fn tell(&mut self, words: impl Into<String>) {
        self.toasts.tell(Said::new(words));
    }

    pub(super) fn tell_item(&mut self, key: usize, words: &str) {
        let title = self.logins.get(key).map_or("", |login| &login.title);
        let said = Said::about(&vault_text(title), words);
        self.toasts.tell(said);
    }

    pub(super) fn tell_copied(&mut self, copied: details::Copied) {
        let note = copied
            .clears
            .map(|seconds| format!("Clears in {seconds} s"));
        let title = copied.item.and_then(|key| self.logins.get(key));
        let title = title
            .map(|login| login.title.as_str())
            .or(copied.named.as_deref());
        let said = match (copied.words, title) {
            (None, _) => Said::trouble("Couldn't copy. Try again"),
            (Some(words), Some(title)) => Said::about(&vault_text(title), words).noting(note),
            (Some(words), None) => Said::new(words).noting(note),
        };
        self.toasts.tell(said);
    }

    pub(super) fn toasts_view(&self) -> El<Msg> {
        let holder = el("div")
            .id("toasts")
            .class("toasts")
            .attr("role", "status")
            .attr("aria-live", "polite");
        let Some(shown) = &self.toasts.shown else {
            return holder;
        };
        let said = &shown.said;
        let mut words = el("p");
        if self.toasts.shows_problem() {
            words = words.id("service-error");
        }
        if let Some(about) = &said.about {
            words = words
                .child(el("bdi").text(about))
                .child(el("span").text(format!(" {}", said.words)));
        } else {
            words = words.text(&said.words);
        }
        holder.child(
            el("div")
                .key(self.toasts.serial.to_string())
                .id("toast")
                .class("toast")
                .class_if("trouble", said.trouble)
                .class_if("leaving", shown.leaving)
                .attr_if("role", "alert", said.trouble)
                .child(icon(
                    if said.trouble { "alert" } else { "check" },
                    18,
                    if said.trouble { 1.8 } else { 2.4 },
                ))
                .child(words)
                .children(said.note.as_ref().map(|note| el("small").text(note)))
                .children((shown.undo.is_some() && !shown.leaving).then(|| {
                    el("button")
                        .id("undo-delete")
                        .attr("type", "button")
                        .on_click(Msg::Item(ItemMsg::Undo))
                        .text("Undo")
                }))
                .children((said.refresh && !shown.leaving).then(|| {
                    self.store.connected.button(
                        "service-refresh",
                        "Refresh",
                        "",
                        ServiceAction::Refresh,
                    )
                }))
                .children((said.trouble && !shown.leaving).then(|| {
                    el("button")
                        .id("close-alert")
                        .attr("type", "button")
                        .class("toast-close")
                        .attr("aria-label", "Close")
                        .attr("title", "Close")
                        .on_click(Msg::Toast(ToastMsg::Close))
                        .child(icon("close", 15, 2.0))
                })),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_leads_the_words_and_a_long_one_is_cut() {
        let said = Said::about("Harbor Bank", "Password copied");
        assert_eq!(said.about.as_deref(), Some("Harbor Bank"));
        assert_eq!(said.words, "password copied");
        let long = Said::about(&"x".repeat(90), "Saved");
        assert_eq!(long.about.unwrap().chars().count(), LONGEST_TITLE + 1);
        assert_eq!(Said::about("  ", "Saved.").words, "Saved");
    }

    #[test]
    fn a_stale_timer_cannot_close_a_newer_alert() {
        let mut toasts = Toasts::default();
        let mut cx = Context::default();
        toasts.tell(Said::new("First"));
        toasts.settle(None, &mut cx);
        let old = toasts.serial;
        toasts.tell(Said::new("Second"));
        toasts.settle(None, &mut cx);
        toasts.hear(ToastMsg::Leave(old), &mut cx);
        toasts.hear(ToastMsg::Gone(old), &mut cx);
        assert_eq!(toasts.text().as_deref(), Some("Second"));
        toasts.hear(ToastMsg::Leave(toasts.serial), &mut cx);
        assert_eq!(toasts.text(), None);
        toasts.hear(ToastMsg::Gone(toasts.serial), &mut cx);
        assert!(toasts.shown.is_none());
    }

    #[test]
    fn undo_comes_back_after_another_alert_and_leaves_with_its_offer() {
        let mut toasts = Toasts::default();
        let mut cx = Context::default();
        toasts.settle(Some((1, 1)), &mut cx);
        assert_eq!(toasts.text().as_deref(), Some("Moved to Trash"));
        toasts.tell(Said::new("Password copied"));
        toasts.settle(Some((1, 1)), &mut cx);
        assert_eq!(toasts.text().as_deref(), Some("Password copied"));
        toasts.hear(ToastMsg::Leave(toasts.serial), &mut cx);
        toasts.settle(Some((1, 1)), &mut cx);
        assert_eq!(toasts.text(), None);
        toasts.hear(ToastMsg::Gone(toasts.serial), &mut cx);
        toasts.settle(Some((1, 1)), &mut cx);
        assert_eq!(toasts.text().as_deref(), Some("Moved to Trash"));
        toasts.settle(None, &mut cx);
        assert_eq!(toasts.text(), None);
    }
}
