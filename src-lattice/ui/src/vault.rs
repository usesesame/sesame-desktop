use super::*;
pub(crate) mod board;
pub(crate) mod home;
mod menu;
mod pane;
mod shape;
use crate::backend::RecordKind;
use crate::workflows::WorkflowMsg;
pub(crate) use home::since;
pub use menu::VaultMenu;
use std::collections::HashSet;

pub(super) fn entry_subtitle(login: &Login) -> String {
    vault_text(if !login.username.is_empty() {
        &login.username
    } else if !login.site.is_empty() {
        &login.site
    } else {
        login.kind.label()
    })
}

fn matched(title: &str, query: &str) -> Option<std::ops::Range<usize>> {
    let same = |a: char, b: char| a == b || a.to_lowercase().eq(b.to_lowercase());
    let query = query.trim();
    if query.is_empty() {
        return None;
    }
    title.char_indices().find_map(|(start, _)| {
        let mut rest = title[start..].chars();
        let mut end = start;
        for wanted in query.chars() {
            let next = rest.next().filter(|&next| same(next, wanted))?;
            end += next.len_utf8();
        }
        Some(start..end)
    })
}

fn build_entry_row(
    login: &Login,
    i: usize,
    selected: bool,
    checked: Option<bool>,
    breached: bool,
    query: &str,
) -> El<Msg> {
    let selecting = checked.is_some();
    let activate = if selecting {
        Msg::Bulk(BulkAction::Toggle(i))
    } else {
        Msg::Select(i)
    };
    let keys = move |event: &KeyEvent| {
        if !matches!(
            event.key,
            Key::Up | Key::Down | Key::Left | Key::Right | Key::Home | Key::End
        ) {
            return None;
        }
        if selecting
            && event.modifiers.shift
            && !event.modifiers.ctrl
            && !event.modifiers.alt
            && !event.modifiers.logo
        {
            Some(Msg::Bulk(BulkAction::Extend(i, event.key.clone())))
        } else if plain(event) {
            Some(Msg::Move(Some(i), event.key.clone()))
        } else {
            None
        }
    };
    let title = vault_text(&login.title);
    let subtitle = entry_subtitle(login);
    let label = format!("{title}, {subtitle}");
    let name = match matched(&title, query) {
        Some(hit) => el("bdi")
            .text(&title[..hit.start])
            .child(el("span").class("hit").text(&title[hit.clone()]))
            .text(&title[hit.end..]),
        None => el("bdi").text(title),
    };
    let small = el("small").child(
        el("span")
            .class("entry-subtitle")
            .child(el("bdi").text(subtitle)),
    );
    let mut details = el("span")
        .class("entry-details")
        .class_if("needs-attention", login.needs_work)
        .child(
            el("span")
                .class("entry-title")
                .child(el("strong").child(name))
                .child(small),
        );
    if login.needs_work {
        let reason = findings::issue_label(login.options.as_deref(), breached);
        details = details.child(
            el("span")
                .class("entry-warning")
                .id(&format!("entry-warning-{i}"))
                .attr("role", "img")
                .attr("aria-label", &reason)
                .attr("title", &reason)
                .text("!"),
        );
    }
    let main = el("button")
        .attr("type", "button")
        .key("main")
        .id(&format!("account-{i}"))
        .class("entry-row-main")
        .on_context(move |r| Msg::Context(i, r))
        .attr("aria-label", &label)
        .attr_if(
            "aria-describedby",
            &format!("entry-warning-{i}"),
            login.needs_work,
        )
        .attr_if("aria-current", "true", selected && !selecting)
        .attr_if(
            "aria-pressed",
            if checked == Some(true) {
                "true"
            } else {
                "false"
            },
            selecting,
        )
        .on_click(activate)
        .on_key(keys)
        .child(widgets::entry_avatar(login, false))
        .child(details);
    let favourite = if login.favourite {
        format!("Remove {label} from favourites")
    } else {
        format!("Add {label} to favourites")
    };
    el("div")
        .key(i)
        .class("entry-row")
        .attr("aria-label", &label)
        .attr("tabindex", "-1")
        .on_context(move |r| Msg::Context(i, r))
        .class_if("selected", selected && !selecting)
        .class_if("multi-selected", checked == Some(true))
        .attr("data-animate", "")
        .attr("role", "listitem")
        .child(
            el("input")
                .class("entry-select-box")
                .id(&format!("check-{i}"))
                .checkbox(checked.unwrap_or(false), false)
                .attr_if("disabled", "", !selecting)
                .on_click(Msg::Bulk(BulkAction::Toggle(i)))
                .on_key(keys)
                .attr("aria-label", &format!("Select {label}")),
        )
        .child(main)
        .child(
            el("button")
                .attr("type", "button")
                .key("favourite")
                .class("entry-favourite")
                .on_context(move |r| Msg::Context(i, r))
                .class_if("active", login.favourite)
                .attr("aria-label", &favourite)
                .attr(
                    "title",
                    if login.favourite {
                        "Remove from favourites"
                    } else {
                        "Add to favourites"
                    },
                )
                .attr(
                    "aria-pressed",
                    if login.favourite { "true" } else { "false" },
                )
                .on_click(Msg::ToggleFavourite(i))
                .child(icon(
                    if login.favourite {
                        "star-filled"
                    } else {
                        "star"
                    },
                    16,
                    1.8,
                )),
        )
}

impl Desktop {
    fn entry_row(
        login: Rc<Login>,
        i: usize,
        selected: bool,
        checked: Option<bool>,
        breached: bool,
        query: Rc<str>,
    ) -> Child<Msg> {
        let dep = (
            i,
            selected,
            (login.rev, login.icon_generation, login.needs_work),
            checked,
            breached,
            query.clone(),
        );
        memo(i, dep, move || {
            build_entry_row(&login, i, selected, checked, breached, &query)
        })
    }

    pub(super) fn result_position(&self, i: usize) -> Option<usize> {
        self.list.order.position(i)
    }

    pub(super) fn shows_results(&self) -> bool {
        self.page == Some(Page::Vault) && (!self.list.detail || self.wide || self.list.pinned_list)
    }

    pub(super) fn filtered(&self) -> bool {
        self.list.collection != Collection::All
            || self.list.flagged
            || self.list.kind_filter.is_some()
    }

    pub(super) fn recent_item(&self, key: usize) -> Option<&Login> {
        if self.list.detail && self.list.selected == Some(key) {
            return None;
        }
        self.list.opened_at(key)?;
        self.logins
            .get(key)
            .filter(|item| !item.deleted)
            .map(Rc::as_ref)
    }

    fn recent_title(&self, key: usize) -> Option<String> {
        let item = self.recent_item(key)?;
        let mut title = vault_text(&item.title);
        let duplicate = self.list.recent_keys().into_iter().any(|other| {
            other != key
                && self
                    .logins
                    .get(other)
                    .is_some_and(|row| !row.deleted && row.title == item.title)
        });
        if duplicate {
            title.push_str(" · ");
            title.push_str(&entry_subtitle(item));
        }
        Some(title)
    }

    fn pocket(&self) -> Option<El<Msg>> {
        let browsing = !self.wide
            && self.bulk.is_none()
            && self.list.query.is_empty()
            && !self.store.searching()
            && !self.filtered();
        browsing.then(|| {
            let findings = (self.findings() > 0).then(|| {
                el("button")
                    .key("look")
                    .id("open-security")
                    .attr("type", "button")
                    .class("pocket-look")
                    .on_click(Msg::Navigate(Page::Security))
                    .child(icon("shield-alert", 18, 1.7))
                    .child(el("span").text(self.findings_label()))
                    .child(icon("chevron-right", 16, 1.9))
            });
            el("div")
                .key("pocket")
                .class("pocket")
                .children(findings)
                .children(self.pocket_strip())
        })
    }

    fn pocket_strip(&self) -> Option<El<Msg>> {
        let favourites = self.favourites();
        let recent = self
            .list
            .recent_keys()
            .into_iter()
            .filter(|key| !favourites.contains(key))
            .filter_map(|key| Some((key, self.recent_title(key)?, true)));
        let mut items = favourites
            .iter()
            .map(|&key| (key, vault_text(&self.logins[key].title), false))
            .chain(recent)
            .peekable();
        items.peek()?;
        let name = match favourites.is_empty() {
            true => "Recently viewed items",
            false => "Favourites and recent items",
        };
        Some(
            el("nav")
                .key("strip")
                .class("pocket-strip")
                .attr("aria-label", name)
                .children(items.map(|(key, title, recent)| {
                    let item = &self.logins[key];
                    let (id, action) = match recent {
                        true => (format!("recent-{key}"), Msg::Recent(key)),
                        false => (format!("pass-{key}"), Msg::OpenPass(key)),
                    };
                    el("button")
                        .key(key)
                        .id(&id)
                        .attr("type", "button")
                        .attr("title", &title)
                        .attr("aria-label", &format!("{title}, {}", entry_subtitle(item)))
                        .on_context(move |request| Msg::Context(key, request))
                        .on_click(action)
                        .child(widgets::entry_avatar(item, false))
                        .child(el("bdi").text(vault_text(&item.title)))
                        .child(el("small").child(el("bdi").text(entry_subtitle(item))))
                })),
        )
    }

    fn can_import(&self) -> bool {
        self.store.backed_by_vault()
    }

    fn empty_vault(&self) -> bool {
        self.shown_count() == 0
            && !self.list.pinned_list
            && !self.list.detail
            && self.bulk.is_none()
            && !self.store.searching()
            && self.list.query.is_empty()
            && !self.filtered()
            && self.logins.iter().all(|l| l.deleted)
    }

    pub(super) fn vault_focus_target(&self) -> &'static str {
        if !self.empty_vault() {
            SEARCH_ID
        } else if self.can_import() {
            "empty-import"
        } else {
            "add-item"
        }
    }

    fn list_resizer(&self) -> El<Msg> {
        use crate::remembered::{LIST_WIDTH, LIST_WIDTHS};
        let width = self.list_width;
        el("div")
            .id("list-resizer")
            .class("panel-resizer")
            .class_if("dragging", self.list_drag.active())
            .attr("role", "separator")
            .attr("tabindex", "0")
            .attr("aria-orientation", "vertical")
            .attr("aria-label", "Resize the item list")
            .attr("title", "Drag or use the arrow keys to resize the list")
            .attr("aria-valuemin", &LIST_WIDTHS.start().to_string())
            .attr("aria-valuemax", &LIST_WIDTHS.end().to_string())
            .attr("aria-valuenow", &width.to_string())
            .on_input(move |value| Msg::ListWidth(value.parse().unwrap_or(width)))
            .on_key(move |key| {
                if !key.pressed {
                    return None;
                }
                let step = if key.modifiers.shift { 64 } else { 16 };
                Some(Msg::ListWidth(match key.key {
                    Key::Left => width.saturating_sub(step),
                    Key::Right => width + step,
                    Key::Home => *LIST_WIDTHS.start(),
                    Key::End => *LIST_WIDTHS.end(),
                    Key::Enter => LIST_WIDTH,
                    _ => return None,
                }))
            })
    }

    fn results(&self) -> El<Msg> {
        if self.list.order.keys().is_empty() {
            let elsewhere = self.wide && !self.list.detail && !self.list.pinned_list;
            if self.store.searching() || elsewhere && self.searched() {
                return el("div")
                    .class("empty-vault")
                    .child(if self.store.searching() {
                        widgets::skeleton(7)
                    } else {
                        el("p").class("sr-only").text("No results")
                    });
            }
            return self.no_match();
        }
        let indices = self.list.order.clone();
        let selection = self.bulk.as_ref().map(|bulk| bulk.selection.clone());
        let marks = selection.clone();
        let logins = self.logins.clone();
        let open = self.list.selected.filter(|_| self.list.detail);
        let selected = self.previewed().or(open);
        let height = if self.list.pinned_list {
            RowHeight::Fixed(58. * self.scale)
        } else {
            RowHeight::Uniform(56. * self.scale)
        };
        let query: Rc<str> = self.list.query.as_str().into();
        let asked = query.clone();
        let row_indices = indices.clone();
        let data = logins.clone();
        let breached: Rc<HashSet<usize>> = Rc::new(self.breached_logins().into_iter().collect());
        let told = breached.clone();
        let dependency = move |row: usize| {
            row_indices.keys().get(row).map(|&i| {
                (
                    i,
                    (data[i].rev, data[i].icon_generation, data[i].needs_work),
                    selected == Some(i),
                    marks.as_ref().map(|s| s.keys().contains(&i)),
                    told.contains(&i),
                    asked.clone(),
                )
            })
        };
        let build_row = move |row: usize| {
            let i = indices.keys()[row];
            Self::entry_row(
                logins[i].clone(),
                i,
                selected == Some(i),
                selection.as_ref().map(|s| s.keys().contains(&i)),
                breached.contains(&i),
                query.clone(),
            )
        };
        let mut list = virtual_list(self.shown_count(), height, build_row)
            .collection(&self.list.order, 1)
            .class_if("selecting", self.bulk.is_some())
            .key(format!("list-{}-{}", self.list.turn, self.list.sort))
            .id("results")
            .class("entry-list")
            .attr("role", "list")
            .attr(
                "aria-label",
                if self.bulk.is_some() {
                    "Select items"
                } else {
                    "Saved items"
                },
            );
        if !self.list.pinned_list {
            list = list.memoize_rows(dependency);
        }
        list
    }

    pub(super) fn vault(&self) -> El<Msg> {
        let count = self.shown_count();
        let workspace = el("section")
            .class("workspace vault-workspace")
            .attr("aria-labelledby", "workspace-heading")
            .child(
                el("h1")
                    .id("workspace-heading")
                    .class("sr-only")
                    .text("Your vault"),
            )
            .child(
                el("p")
                    .class("sr-only")
                    .attr("role", "status")
                    .text("Current section: Your vault"),
            );
        let notice = self.store.notice.map(|s| {
            el("p")
                .class("editor-notice")
                .attr("role", "status")
                .text(s)
        });
        if self.empty_vault() {
            let can_import = self.can_import();
            let heading = if can_import {
                "Bring in your passwords"
            } else {
                "Add your first item"
            };
            let action = if self.store.login_only() {
                el("button")
                    .id("add-login")
                    .class("secondary-button")
                    .on_click(Msg::BeginEdit(None))
                    .child(icon("plus", 15, 2.2))
                    .text("Add login")
            } else {
                self.choices(VaultMenu::Add)
            };
            return workspace
                .child(
                    el("div")
                        .class("vault-notices bare")
                        .children(notice)
                        .children(self.first_steps()),
                )
                .child(
                    el("div").class("vault-idle").child(
                        el("section")
                            .class("empty-workspace state-panel")
                            .child(brand_mark("empty-brand"))
                            .child(el("h2").text(heading))
                            .children(can_import.then(|| {
                                el("button")
                                    .id("empty-import")
                                    .attr("type", "button")
                                    .class("primary-button")
                                    .on_click(Msg::OpenImport)
                                    .text("Import from another app")
                            }))
                            .child(action),
                    ),
                );
        }
        let first = self.top_result();
        let searching = self.store.searching();
        let editing_bulk = self
            .bulk
            .as_ref()
            .is_some_and(|b| !matches!(b.editor, bulk::Editor::Actions));
        let selecting = self.bulk.is_some();
        let has_query = !self.list.query.is_empty();
        let search = el("div")
            .class("search-box")
            .child(icon("search", 16, 2.0))
            .child(
                el("input")
                    .id(SEARCH_ID)
                    .attr("value", &self.list.query)
                    .attr("placeholder", "Search")
                    .attr("aria-label", "Search saved items")
                    .attr("aria-keyshortcuts", "Control+K Meta+K Control+F Meta+F /")
                    .on_key(move |e| match e.key {
                        Key::Escape if editing_bulk || (selecting && !has_query) => {
                            Some(Msg::Bulk(BulkAction::Back))
                        }
                        Key::Escape => Some(Msg::ClearSearch),
                        Key::Down if plain(e) => Some(Msg::Move(None, Key::Home)),
                        Key::Enter if plain(e) && searching => Some(Msg::OpenFirst),
                        Key::Enter if plain(e) => first.map(Msg::Select),
                        _ => None,
                    })
                    .on_click(Msg::FocusSearch)
                    .on_input(Msg::Search),
            )
            .child(if self.list.query.is_empty() {
                el("kbd").attr("aria-hidden", "true").text("/")
            } else {
                el("button")
                    .attr("aria-label", "Clear search")
                    .on_click(Msg::ClearSearch)
                    .text("×")
            });
        let selecting_label = if selecting { "Done" } else { "Select items" };
        let select = || {
            el("button")
                .id("select")
                .attr("type", "button")
                .attr("aria-label", selecting_label)
                .attr("title", selecting_label)
                .attr("aria-pressed", &selecting.to_string())
                .on_click(Msg::Bulk(BulkAction::Mode))
                .child(if selecting {
                    el("span").text("Done")
                } else {
                    icon("select", 18, 1.7)
                })
        };
        let heading = el("header")
            .class("list-heading")
            .child(
                el("h2")
                    .class("collection-title")
                    .child(self.choices(VaultMenu::Filter)),
            )
            .child(if selecting && self.wide {
                select().class("secondary-button select-done")
            } else {
                self.choices(VaultMenu::Add)
            });
        let folder_bar = (!self.list.pinned_list
            && self.bulk.is_none()
            && self.store.allows_folders()
            && self.workflows.folder_panel_open)
            .then(|| {
                if let Collection::Stored(folder) = &self.list.collection
                    && self.workflows.folder_removing.as_ref() == Some(&folder.id)
                {
                    let count = self
                        .logins
                        .iter()
                        .filter(|row| {
                            !row.deleted
                                && matches!(&row.folder, Some(Destination::Stored(saved)) if saved.id == folder.id)
                        })
                        .count();
                    return el("div")
                        .class("vault-folder-bar")
                        .attr("role", "group")
                        .attr("aria-label", "Delete folder")
                        .child(el("p").text(match count {
                            0 => "Delete this empty folder?".to_owned(),
                            1 => "Delete this folder? Its item moves to Unfiled.".to_owned(),
                            count => format!("Delete this folder? Its {count} items move to Unfiled."),
                        }))
                        .child(
                            el("button")
                                .id("keep-folder")
                                .attr("type", "button")
                                .class("secondary-button")
                                .on_click(Msg::Workflow(WorkflowMsg::KeepFolder))
                                .text("Cancel"),
                        )
                        .child(
                            el("button")
                                .id("confirm-delete-folder")
                                .attr("type", "button")
                                .class("danger-button")
                                .on_click(Msg::Workflow(WorkflowMsg::DeleteFolder(
                                    folder.id.clone(),
                                )))
                                .text("Delete folder"),
                        );
                }
                let mut bar = el("div")
                    .class("vault-folder-bar")
                    .child(shell::enters(
                        el("input")
                            .id("folder-name-input")
                            .attr("type", "text")
                            .attr("placeholder", "Folder name")
                            .attr("aria-label", "Folder name")
                            .attr("value", &self.workflows.folder_input)
                            .on_input(|v| Msg::Workflow(WorkflowMsg::FolderInput(v))),
                        (!matches!(self.list.collection, Collection::Stored(_)))
                            .then_some(Msg::Workflow(WorkflowMsg::CreateFolder)),
                    ))
                    .child(
                        el("button")
                            .id("create-folder")
                            .attr("type", "button")
                            .class("secondary-button")
                            .on_click(Msg::Workflow(WorkflowMsg::CreateFolder))
                            .text("Add folder"),
                    );
                if let Collection::Stored(folder) = &self.list.collection {
                    bar = bar
                        .child(
                            el("button")
                                .id("rename-folder")
                                .attr("type", "button")
                                .class("secondary-button")
                                .on_click(Msg::Workflow(WorkflowMsg::RenameFolder(
                                    folder.id.clone(),
                                    self.workflows.folder_input.clone(),
                                )))
                                .text("Rename"),
                        )
                        .child(
                            el("button")
                                .id("delete-folder")
                                .attr("type", "button")
                                .class("text-button")
                                .on_click(Msg::Workflow(WorkflowMsg::DeleteFolder(
                                    folder.id.clone(),
                                )))
                                .text("Delete folder"),
                        );
                }
                bar.child(
                    el("button")
                        .id("close-folder-form")
                        .class("text-button")
                        .on_click(Msg::Workflow(WorkflowMsg::ToggleFolderPanel))
                        .text("Close"),
                )
            });
        let mut panel = el("section")
            .class("entry-list-panel")
            .attr("aria-label", "Saved items")
            .child(heading)
            .child(search)
            .children(folder_bar)
            .children(
                self.workflows
                    .folder_notice
                    .as_deref()
                    .filter(|_| self.workflows.folder_panel_open)
                    .map(|notice| {
                        el("p")
                            .id("folder-feedback")
                            .attr("role", "status")
                            .text(notice)
                    }),
            );
        let narrowed = self.list.collection != Collection::All || self.list.flagged;
        if self.filtered() && (!self.wide || narrowed && self.list.kind_filter.is_some()) {
            let mut active_filters = el("div")
                .class("active-filters")
                .attr("role", "group")
                .attr("aria-label", "Active filters");
            if narrowed {
                let label = if self.list.flagged {
                    "Needs a look"
                } else {
                    self.list.collection.label()
                };
                active_filters = active_filters.child(
                    el("button")
                        .class("active-filter")
                        .attr("aria-label", &format!("Remove {label} filter"))
                        .id("clear-collection-filter")
                        .on_click(Msg::Collection(Collection::All))
                        .child(el("bdi").text(label))
                        .child(el("span").attr("aria-hidden", "true").text(" ×")),
                );
            }
            if let Some(kind) = self.list.kind_filter {
                let label = kind.label();
                active_filters = active_filters.child(
                    el("button")
                        .id("clear-kind-filter")
                        .class("active-filter")
                        .attr("aria-label", &format!("Remove {label} type filter"))
                        .on_click(Msg::KindFilter(None))
                        .child(el("bdi").text(label))
                        .child(el("span").attr("aria-hidden", "true").text(" ×")),
                );
            }
            panel = panel.child(active_filters);
        }
        let panel = panel.children(self.pocket());
        let total =
            el("p")
                .class("item-count")
                .attr("role", "status")
                .text(if self.store.searching() {
                    "Searching…".into()
                } else if count == 0 {
                    String::new()
                } else if count == 1 {
                    "1 item".into()
                } else {
                    format!("{count} items")
                });
        let panel = panel.children((count > 0 || selecting || self.store.searching()).then(|| {
            el("div")
                .class("list-tools")
                .child(match self.bulk.as_ref().filter(|_| self.wide) {
                    Some(bulk) => self.bulk_all(bulk),
                    None => total,
                })
                .children((!(selecting && self.wide)).then(|| {
                    select()
                        .class("select-logins-button")
                        .class_if("active", selecting)
                }))
                .child(self.choices(VaultMenu::Sort))
        }));
        let mut layout = el("div")
            .class(if self.list.detail {
                "vault-layout pane-detail"
            } else {
                "vault-layout pane-list"
            })
            .children(self.shows_results().then(|| {
                panel
                    .children(
                        self.bulk
                            .as_ref()
                            .filter(|_| !self.wide)
                            .map(|b| self.bulk_bar(b)),
                    )
                    .child(self.results())
            }));
        if self.wide {
            layout = layout.style(&format!(
                "grid-template-columns:{}rem auto minmax(0,1fr)",
                f64::from(self.list_width) / 16.
            ));
        }
        if self.list.detail || self.wide {
            layout = layout.child(self.list_resizer()).child(
                el("section")
                    .class("login-card-area")
                    .attr("aria-label", "Item details")
                    .children(if self.list.detail {
                        self.login_card()
                    } else {
                        vec![self.vault_idle()]
                    }),
            );
        }
        workspace
            .child(
                el("div")
                    .class("vault-notices")
                    .children(notice)
                    .children(self.first_steps())
                    .children(self.pending_changes(pending_changes::Place::List)),
            )
            .child(layout.key("layout"))
    }

    pub(super) fn collections(&self) -> Vec<Collection> {
        let mut options = vec![Collection::All, Collection::Favourites];
        if self.list.collection == Collection::Recent
            || self
                .logins
                .iter()
                .any(|login| !login.deleted && login.used > 0)
        {
            options.push(Collection::Recent);
        }
        if let Some(folders) = &self.store.folders {
            options.extend(folders.iter().cloned().map(Collection::Stored));
        } else {
            options.extend(self.destinations().into_iter().map(Collection::Folder));
        }
        let has_folders = options
            .iter()
            .any(|place| matches!(place, Collection::Stored(_) | Collection::Folder(_)));
        let loose = |login: &Rc<Login>| !login.deleted && login.folder.is_none();
        if self.list.collection == Collection::Unfiled
            || has_folders && self.logins.iter().any(loose)
        {
            options.push(Collection::Unfiled);
        }
        options.extend(self.held_tags().into_iter().map(Collection::Tag));
        options
    }

    fn held_tags(&self) -> Vec<String> {
        let mut tags: Vec<String> = Vec::new();
        let chosen = match &self.list.collection {
            Collection::Tag(tag) => Some(tag),
            _ => None,
        };
        let held = self
            .logins
            .iter()
            .filter(|login| !login.deleted)
            .flat_map(|login| &login.tags);
        for tag in chosen.into_iter().chain(held) {
            if !tags.iter().any(|known| collection::same_tag(known, tag)) {
                tags.push(tag.clone());
            }
        }
        tags.sort_by_key(|tag| tag.to_lowercase());
        tags
    }
}
