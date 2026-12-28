use super::*;
use backend::{RecordKind, SecretField};

#[derive(Clone)]
pub enum QuickAction {
    Query(String),
    Move(bool),
    Choose(usize, Option<SecretField>),
    Close,
}
impl std::fmt::Debug for QuickAction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("QuickAction")
    }
}

pub(super) struct PickerState {
    serial: u64,
    query: String,
    selected: usize,
    pub(super) hits: Vec<usize>,
}
impl PickerState {
    fn search(&mut self, rows: &[Rc<Login>]) {
        let query = self.query.trim().to_lowercase();
        self.selected = 0;
        self.hits = rows
            .iter()
            .enumerate()
            .filter(|(_, r)| {
                !r.deleted
                    && (query.is_empty()
                        || r.title_lower.contains(&query)
                        || r.username_lower.contains(&query)
                        || r.site.to_lowercase().contains(&query)
                        || r.tags.iter().any(|tag| tag.to_lowercase().contains(&query)))
            })
            .map(|(i, _)| i)
            .collect();
        self.hits
            .sort_by(|&a, &b| rows[a].title_lower.cmp(&rows[b].title_lower));
        self.hits.truncate(12);
    }
}

impl Desktop {
    pub(super) fn open_quick_row(&mut self, key: usize, cx: &mut Context<Msg>) {
        self.retire_release(cx);
        self.leave_settings();
        self.store.connected.leave();
        self.workflows.leave_page();
        self.page = Some(Page::Vault);
        self.list.clear_filters();
        self.list.query.clear();
        self.search_vault(cx);
        self.refresh_shown();
        self.list.open(key);
        self.sync_totp_timer(cx);
        cx.remember_item("results", key);
        cx.focus("back");
    }
    pub(super) fn open_quick(&mut self, cx: &mut Context<Msg>) {
        self.hide_into_tray = false;
        if self.page.is_none() || !self.can_focus_search() {
            self.window_command = Some(WindowCommand::ShowAndFocus);
        }
        if self.quick.is_some() {
            cx.focus("quick-search");
            return;
        }
        if !self.can_focus_search()
            || self.store.mutation_blocked()
            || self.store.connected.writing
            || self.store.connected.reading.is_some()
        {
            return;
        }
        if !self.store.backed_by_vault() {
            self.window_command = Some(WindowCommand::ShowAndFocus);
            self.focus_all_items(cx);
            return;
        }
        self.retire_release(cx);
        if let Some(host) = self.quick_host.as_ref().and_then(|b| b.upgrade())
            && let Some(data) = self.store.connected.data.as_ref()
            && host.launch_quick(data.stamp, self.dark, data.desktop.row_keys.clone())
        {
            return;
        }
        self.window_command = Some(WindowCommand::ShowAndFocus);
        self.menu_serial = self.menu_serial.wrapping_add(1);
        let mut picker = PickerState {
            serial: self.menu_serial,
            query: String::new(),
            hits: Vec::new(),
            selected: 0,
        };
        picker.search(&self.logins);
        self.quick = Some(picker);
        cx.cancel_press();
        cx.focus("quick-search");
    }

    pub(super) fn quick_action(&mut self, serial: u64, action: QuickAction, cx: &mut Context<Msg>) {
        let Some(picker) = self.quick.as_mut().filter(|q| q.serial == serial) else {
            return;
        };
        cx.cancel_press();
        match action {
            QuickAction::Close => self.quick = None,
            QuickAction::Query(value) => {
                picker.query = value;
                picker.search(&self.logins);
            }
            QuickAction::Move(down) => {
                picker.selected = if down {
                    (picker.selected + 1).min(picker.hits.len().saturating_sub(1))
                } else {
                    picker.selected.saturating_sub(1)
                };
            }
            QuickAction::Choose(key, field) => {
                if !self.approval.focused
                    || self.page.is_none()
                    || self.store.mutation_blocked()
                    || !picker.hits.contains(&key)
                {
                    return;
                }
                let Some(row) = self.logins.get(key).filter(|r| !r.deleted) else {
                    return;
                };
                if let Some(field) = field
                    && (!self.store.allows_secret_release()
                        || row.kind != RecordKind::Login
                        || !match field {
                            SecretField::Username => !row.username.is_empty(),
                            SecretField::Password => row.has_password,
                            _ => false,
                        })
                {
                    return;
                }
                self.quick = None;
                self.open_quick_row(key, cx);
                if let Some(field) = field {
                    self.request_attached_release(key, field, backend::ReleaseKind::Copy, None, cx);
                }
            }
        }
    }

    pub(super) fn quick_view(&self) -> Option<El<Msg>> {
        let picker = self.quick.as_ref()?;
        let serial = picker.serial;
        let cancel = Msg::Quick(serial, QuickAction::Close);
        let selected = picker.hits.get(picker.selected).copied();
        let can_copy = self.store.allows_secret_release()
            && selected.is_some_and(|key| self.logins[key].kind == RecordKind::Login);
        let start = picker.selected.saturating_sub(5);
        let mut results = el("div").class("quick-results");
        if picker.hits.is_empty() {
            results = results.child(el("p").attr("role", "status").text("No matching items."))
        }
        for &key in picker.hits.iter().skip(start).take(6) {
            let item = &self.logins[key];
            let sub = if item.username.is_empty() {
                item.kind.label()
            } else {
                &item.username
            };
            let choose = |field| Msg::Quick(serial, QuickAction::Choose(key, field));
            let chosen = Some(key) == selected;
            let mut row = el("div")
                .key(key)
                .class("quick-row")
                .class_if("active", chosen)
                .child(
                    el("button")
                        .class("quick-open")
                        .attr("type", "button")
                        .on_click(choose(None))
                        .child(widgets::entry_avatar(item, false))
                        .child(
                            el("span")
                                .class("quick-copy")
                                .child(el("strong").text(vault_text(&item.title)))
                                .child(el("small").text(vault_text(sub))),
                        ),
                );
            if item.kind == RecordKind::Login && self.store.allows_secret_release() {
                for (field, available, name, short, glyph) in [
                    (
                        SecretField::Username,
                        !item.username.is_empty(),
                        "Copy username",
                        "Username",
                        "user",
                    ),
                    (
                        SecretField::Password,
                        item.has_password,
                        "Copy password",
                        "Password",
                        "key",
                    ),
                ] {
                    if available {
                        row = row.child(
                            el("button")
                                .key(short)
                                .class(if chosen {
                                    "secondary-button quick-copying"
                                } else {
                                    "icon-button"
                                })
                                .attr("type", "button")
                                .attr("title", name)
                                .attr("aria-label", name)
                                .on_click(choose(Some(field)))
                                .child(icon(if chosen { "copy" } else { glyph }, 16, 1.8))
                                .children(chosen.then(|| el("span").text(short))),
                        );
                    }
                }
            }
            results = results.child(row);
        }
        Some(
            el("div")
                .class("modal-backdrop native-editor")
                .key(serial)
                .dialog("quick-heading", "quick-search", SEARCH_ID, cancel.clone())
                .child(
                    el("section")
                        .class("modal login-editor quick-picker")
                        .child(
                            el("h2")
                                .id("quick-heading")
                                .class("sr-only")
                                .text("Quick access"),
                        )
                        .child(
                            el("div")
                                .class("quick-field")
                                .child(icon("search", 20, 1.9))
                                .child(
                                    el("input")
                                        .id("quick-search")
                                        .attr("value", &picker.query)
                                        .attr("placeholder", "Search your vault")
                                        .attr("aria-label", "Search saved items")
                                        .on_input(move |value| {
                                            Msg::Quick(serial, QuickAction::Query(value))
                                        })
                                        .on_key(move |e| match e.key {
                                            Key::Down | Key::Up if plain(e) => Some(Msg::Quick(
                                                serial,
                                                QuickAction::Move(e.key == Key::Down),
                                            )),
                                            Key::Enter if plain(e) => selected.map(|i| {
                                                Msg::Quick(serial, QuickAction::Choose(i, None))
                                            }),
                                            Key::Char('c' | 'C') if copies(e) => {
                                                let field = if e.modifiers.shift {
                                                    SecretField::Username
                                                } else {
                                                    SecretField::Password
                                                };
                                                selected.map(|i| {
                                                    let choice =
                                                        QuickAction::Choose(i, Some(field));
                                                    Msg::Quick(serial, choice)
                                                })
                                            }
                                            Key::Escape => {
                                                Some(Msg::Quick(serial, QuickAction::Close))
                                            }
                                            _ => None,
                                        }),
                                )
                                .child(
                                    el("button")
                                        .class("quick-close")
                                        .attr("type", "button")
                                        .attr("aria-label", "Close")
                                        .on_click(cancel)
                                        .child(el("kbd").text("Esc")),
                                ),
                        )
                        .child(results)
                        .child(
                            el("footer")
                                .class("quick-keys")
                                .attr("aria-hidden", "true")
                                .children(
                                    [
                                        ("Enter", "Open"),
                                        ("Ctrl C", "Copy password"),
                                        ("Ctrl Shift C", "Copy username"),
                                    ]
                                    .into_iter()
                                    .take(if can_copy { 3 } else { 1 })
                                    .map(|(keys, does)| {
                                        el("span")
                                            .key(does)
                                            .class("quick-key")
                                            .children(
                                                keys.split(' ').map(|key| el("kbd").text(key)),
                                            )
                                            .child(el("span").text(does))
                                    }),
                                ),
                        ),
                ),
        )
    }
}
