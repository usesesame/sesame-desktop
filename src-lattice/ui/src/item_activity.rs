use super::*;
use crate::item_actions::ItemMsg;
use crate::worker::{Outcome, Request, ResultData};
use std::sync::Arc;

pub(super) struct ItemLog {
    id: String,
    stamp: backend::Stamp,
    stale: bool,
    page: Option<Arc<backend::ActivityPage>>,
}

impl Desktop {
    pub(super) fn watch_item_log(&mut self, cx: &mut Context<Msg>) {
        let shown = (self.page == Some(Page::Vault) && self.list.detail && self.bulk.is_none())
            .then_some(self.list.selected)
            .flatten()
            .filter(|&key| self.logins.get(key).is_some_and(|item| !item.deleted));
        let Some(stamp) = self.store.connected.data.as_ref().map(|data| data.stamp) else {
            self.store.item_log = None;
            return;
        };
        let Some(id) = shown.and_then(|key| self.record_id(key)) else {
            self.store.item_log = None;
            return;
        };
        let same = self.store.item_log.as_ref().filter(|log| log.id == id);
        if same.is_some_and(|log| log.stamp == stamp && !log.stale)
            || self.store.peeking.is_some()
            || self.store.copy_on_its_way()
            || self.workflows.release_armed
        {
            return;
        }
        let page = same.and_then(|log| log.page.clone());
        if let Ok(ticket) = self
            .store
            .submit(Request::ItemActivity(stamp, id.clone()), cx)
        {
            self.store.peeking = Some(ticket);
            self.store.item_log = Some(ItemLog {
                id,
                stamp,
                stale: false,
                page,
            });
        }
    }

    pub(super) fn show_item_log(&mut self, result: Outcome) {
        let Some(log) = self.store.item_log.as_mut() else {
            return;
        };
        match result {
            Ok(ResultData::Activity(page)) if page.query.item.as_ref() == Some(&log.id) => {
                log.page = Some(page);
            }
            Ok(_) => {}
            Err(_) => log.page = None,
        }
    }

    pub(super) fn activity_changed(&mut self, cx: &mut Context<Msg>) {
        if let Some(log) = self.store.item_log.as_mut() {
            log.stale = true;
        }
        let s = &self.store.connected;
        let newest = s
            .activity
            .as_ref()
            .filter(|page| page.query.offset == 0)
            .map(|page| page.query.refused);
        if let Some(refused) = newest
            && self.page == Some(Page::Activity)
            && !s.clear_activity
            && s.retention.is_none()
            && !s.writing
            && !self.store.mutation_blocked()
        {
            self.service_action(s.serial, ServiceAction::Activity(0, refused), cx);
        }
    }

    pub(super) fn activity_rows<'a>(
        &self,
        rows: impl IntoIterator<Item = &'a backend::ActivityRow>,
        in_item: bool,
    ) -> El<Msg> {
        el("ul")
            .class("activity-rows")
            .children(rows.into_iter().map(|row| {
                let sentence = el("span").class("activity-sentence").text(&row.before);
                let sentence = match &row.after {
                    Some(after) => sentence
                        .child(el("bdi").text(vault_text(&row.title)))
                        .text(after),
                    None => sentence,
                };
                let detail = match (in_item, row.note.is_empty()) {
                    (true, true) => format!("{}, {}", short_date(&row.date), row.time),
                    (true, false) => {
                        format!("{}, {} · {}", short_date(&row.date), row.time, row.note)
                    }
                    (false, _) => row.note.clone(),
                };
                let key = (!in_item)
                    .then(|| {
                        let rows = &self.store.connected.data.as_ref()?.desktop.row_keys;
                        rows.get(row.item.as_deref()?).copied()
                    })
                    .flatten();
                let body = match key {
                    Some(key) => el("button")
                        .attr("type", "button")
                        .on_click(Msg::OpenLogin(key)),
                    None => el("div"),
                }
                .class("activity-row-body")
                .child(sentence)
                .children((!detail.is_empty()).then(|| el("small").text(detail)));
                el("li")
                    .key(row.seq)
                    .class("activity-row")
                    .class_if("refused", row.refused)
                    .children((!in_item).then(|| {
                        match key {
                            Some(key) => widgets::entry_avatar(&self.logins[key], false),
                            None if row.after.is_some() && !row.title.is_empty() => {
                                widgets::title_avatar(&row.title, None)
                            }
                            None => el("span")
                                .class("entry-avatar activity-mark")
                                .child(icon("vault", 18, 1.7)),
                        }
                    }))
                    .child(body)
                    .children((!in_item).then(|| el("time").text(&row.time)))
            }))
    }

    pub(super) fn item_activity(&self, key: usize) -> Option<El<Msg>> {
        let log = self.store.item_log.as_ref()?;
        if self.record_id(key).as_ref() != Some(&log.id) {
            return None;
        }
        let page = log.page.as_ref()?;
        let heading = el("div")
            .class("section-heading")
            .child(el("h3").text("Recent activity"))
            .children((page.total as usize > page.rows.len()).then(|| {
                el("button")
                    .id("item-activity-all")
                    .attr("type", "button")
                    .class("text-button")
                    .on_click(Msg::Item(ItemMsg::ShowActivity(key)))
                    .text("Show all")
            }));
        Some(
            el("section")
                .key("item-activity")
                .id("item-activity")
                .class("details-section item-activity")
                .child(heading)
                .child(if page.rows.is_empty() {
                    el("p").class("item-notes").text("No activity yet.")
                } else {
                    self.activity_rows(&page.rows, true)
                }),
        )
    }

    pub(super) fn show_item_activity(&mut self, key: usize, cx: &mut Context<Msg>) {
        let Some(id) = self.record_id(key) else {
            return;
        };
        self.retire_release(cx);
        cx.forget_item();
        self.store.connected.leave();
        self.workflows.leave_page();
        self.page = Some(Page::Activity);
        self.store.activity_item = Some(id);
        self.sync_totp_timer(cx);
        self.load_activity(cx);
    }
}

fn short_date(date: &str) -> String {
    let mut words: Vec<_> = date.split(' ').collect();
    if let Some(month) = words.get_mut(1) {
        *month = month.get(..3).unwrap_or(month);
    }
    words.join(" ")
}
