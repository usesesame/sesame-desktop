use super::*;
use crate::backend::SecretField;
use crate::bulk::Bulk;

impl Desktop {
    pub(super) fn searched(&self) -> bool {
        !self.list.query.trim().is_empty()
    }

    pub(crate) fn top_result(&self) -> Option<usize> {
        self.list.order.keys().first().copied()
    }

    pub(super) fn search_pane(&self) -> El<Msg> {
        let pane = el("div").class("vault-idle");
        if self.store.searching() {
            return pane.key("searching");
        }
        match self.previewed().or_else(|| self.top_result()) {
            Some(key) => pane.key("found").child(self.spotlight(key)),
            None => pane.key("missing").child(self.no_match()),
        }
    }

    pub(crate) fn previewed(&self) -> Option<usize> {
        let previewing =
            self.wide && !self.list.detail && self.bulk.is_none() && !self.list.pinned_list;
        (previewing && self.searched() && !self.store.searching())
            .then(|| {
                let chosen = self.list.selected;
                chosen
                    .filter(|&key| self.result_position(key).is_some())
                    .or_else(|| self.top_result())
            })
            .flatten()
    }

    fn spotlight(&self, key: usize) -> El<Msg> {
        let item = &self.logins[key];
        let login = item.kind == RecordKind::Login;
        let copies = login && self.store.allows_secret_release();
        let copy = |field: SecretField, label: &str| {
            let main = field == SecretField::Password;
            let copied = self.copy.confirms(&match field {
                SecretField::Username => Msg::CopyUsername(key),
                _ => Msg::CopyPassword(key),
            });
            el("button")
                .attr("type", "button")
                .class("copy-button")
                .class_if("main", main)
                .class_if("copied", copied)
                .attr("aria-label", label)
                .attr("title", label)
                .on_click(Msg::Item(ItemMsg::CopyFromHome(key, field)))
                .children(match (copied, main) {
                    (true, _) => Some(icon("check", 15, 2.2)),
                    (false, true) => None,
                    (false, false) => Some(icon("copy", 17, 1.7)),
                })
                .children(
                    (copied || main)
                        .then(|| el("span").text(if copied { "Copied" } else { "Copy" })),
                )
        };
        let row = |label: &str, value: El<Msg>, action: Option<El<Msg>>| {
            el("div")
                .key(label)
                .class("credential-row")
                .child(
                    el("div")
                        .class("credential-label")
                        .child(el("span").text(label)),
                )
                .child(value)
                .children(action)
        };
        let plain = |text: String| el("code").child(el("bdi").text(text));
        let username = (login && !item.username.is_empty()).then(|| {
            row(
                "Username",
                plain(vault_text(&item.username)),
                copies.then(|| copy(SecretField::Username, "Copy username")),
            )
        });
        let password = (login && item.has_password).then(|| {
            row(
                "Password",
                el("code").class("concealed").child(widgets::hidden_value()),
                copies.then(|| copy(SecretField::Password, "Copy password")),
            )
        });
        let visited = login && !item.site.is_empty();
        let website = visited.then(|| {
            let small = |label: &str, glyph: &str, message: Msg| {
                el("button")
                    .attr("type", "button")
                    .class("copy-button")
                    .attr("aria-label", label)
                    .attr("title", label)
                    .on_click(message)
                    .child(icon(glyph, 17, 1.7))
            };
            row(
                "Website",
                plain(vault_text(&item.site)),
                Some(el("div").class("workflow-actions").child(small(
                    "Open site",
                    "external",
                    Msg::Item(ItemMsg::OpenSite(key)),
                ))),
            )
        });
        let rows: Vec<_> = username
            .into_iter()
            .chain(password)
            .chain(website)
            .collect();
        let about = if visited {
            vault_text(&item.site)
        } else {
            item.kind.label().into()
        };
        let fact = |name: &str, value: String| {
            el("div")
                .key(name)
                .class("fact-row")
                .child(el("span").class("fact-name").text(name))
                .child(el("bdi").text(value))
        };
        let folder = item
            .folder
            .as_ref()
            .map(|folder| fact("Folder", vault_text(folder.label())));
        let used = (item.used > 0).then(|| {
            let now = crate::workflows::current_unix_secs();
            fact("Last used", super::home::since(item.used.into(), now))
        });
        let facts: Vec<_> = folder.into_iter().chain(used).collect();
        let side = (!facts.is_empty()).then(|| {
            el("div").class("item-side").child(
                el("section")
                    .class("details-section item-facts")
                    .child(
                        el("div")
                            .class("section-heading")
                            .child(el("h3").text("Details")),
                    )
                    .children(facts),
            )
        });
        widgets::toned(el("section").key(key).class("spotlight"), item)
            .attr("aria-label", "Top result")
            .child(
                el("div").class("item-cover").child(
                    el("div").class("item-cover-inner").child(
                        el("div")
                            .class("login-title-row")
                            .child(widgets::entry_avatar(item, true))
                            .child(
                                el("div")
                                    .child(el("h2").child(el("bdi").text(vault_text(&item.title))))
                                    .child(
                                        el("div").class("login-meta").child(el("bdi").text(about)),
                                    ),
                            )
                            .child(
                                el("div").class("login-title-actions").child(
                                    el("button")
                                        .id("open-top-result")
                                        .attr("type", "button")
                                        .class("more-button labelled")
                                        .on_click(Msg::OpenPass(key))
                                        .child(el("span").text("View item"))
                                        .child(icon("chevron-right", 15, 2.0)),
                                ),
                            ),
                    ),
                ),
            )
            .child(
                el("div")
                    .class("item-body")
                    .children((!rows.is_empty()).then(|| {
                        el("div")
                            .class("item-main")
                            .child(el("div").class("credentials-panel").children(rows))
                    }))
                    .children(side),
            )
    }

    pub(super) fn no_match(&self) -> El<Msg> {
        let filtered = self.filtered();
        let query = self.list.query.trim();
        let asked = !query.is_empty();
        let shown: String = query.chars().take(40).collect();
        let addable = asked && self.store.can_create(RecordKind::Login) && self.bulk.is_none();
        el("div")
            .key("empty")
            .class("empty-vault state-panel")
            .child(icon("search", 28, 1.7))
            .child(el("h3").child(el("bdi").text(if asked {
                format!("Nothing matches \u{201c}{}\u{201d}", vault_text(&shown))
            } else {
                "Nothing here yet".to_owned()
            })))
            .child(
                el("div")
                    .class("no-match-actions")
                    .children(addable.then(|| {
                        el("button")
                            .id("add-searched")
                            .attr("type", "button")
                            .class("primary-button")
                            .on_click(Msg::AddSearched)
                            .child(icon("plus", 16, 2.0))
                            .child(el("span").text("Add login"))
                    }))
                    .child(
                        el("button")
                            .id("reset-results")
                            .attr("type", "button")
                            .class("secondary-button")
                            .on_click(if filtered {
                                Msg::ClearFilters
                            } else {
                                Msg::ClearSearch
                            })
                            .text(if !filtered {
                                "Clear search"
                            } else if asked {
                                "Search all items"
                            } else {
                                "Show all items"
                            }),
                    ),
            )
    }

    pub(super) fn chosen_items(&self, bulk: &Bulk) -> El<Msg> {
        let keys = bulk.selection.keys();
        let total = keys.len();
        let ordered: Vec<usize> = self
            .list
            .order
            .keys()
            .iter()
            .chain(keys.iter())
            .copied()
            .filter(|key| keys.contains(key))
            .fold(Vec::new(), |mut seen, key| {
                if !seen.contains(&key) {
                    seen.push(key);
                }
                seen
            });
        let rows = ordered.iter().map(|&key| {
            let item = &self.logins[key];
            let title = vault_text(&item.title);
            el("li")
                .key(key)
                .class("chosen-row")
                .child(widgets::entry_avatar(item, false))
                .child(
                    el("span")
                        .class("home-row-text")
                        .child(el("strong").child(el("bdi").text(&title)))
                        .child(el("small").child(el("bdi").text(entry_subtitle(item)))),
                )
                .child(
                    el("button")
                        .attr("type", "button")
                        .class("icon-button")
                        .attr("aria-label", &format!("Leave out {title}"))
                        .attr("title", "Leave out")
                        .on_click(Msg::Bulk(BulkAction::Toggle(key)))
                        .child(icon("close", 16, 1.9)),
                )
        });
        el("div")
            .key("chosen")
            .class("vault-idle selection-pane")
            .child(
                el("section")
                    .class("selection-summary")
                    .child(
                        el("div")
                            .class("selection-head")
                            .child(el("h2").text(match total {
                                0 => "Select items".to_owned(),
                                _ => format!("{total} selected"),
                            }))
                            .child(self.bulk_bar(bulk)),
                    )
                    .child(if total == 0 {
                        crate::pages::empty(
                            "select",
                            "Nothing selected",
                            "Choose items from the list.",
                        )
                        .key("none")
                    } else {
                        el("ul")
                            .key("some")
                            .class("settings-list chosen-list")
                            .children(rows)
                    }),
            )
    }
}
