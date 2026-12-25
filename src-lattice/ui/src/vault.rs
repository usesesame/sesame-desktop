use super::*;
mod menu;
use crate::backend::RecordKind;
use crate::workflows::WorkflowMsg;
pub use menu::VaultMenu;

fn entry_subtitle(login: &Login) -> String {
    vault_text(if !login.username.is_empty() {
        &login.username
    } else if !login.site.is_empty() {
        &login.site
    } else {
        login.kind.label()
    })
}

fn build_entry_row(login: &Login, i: usize, selected: bool, checked: Option<bool>) -> El<Msg> {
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
    let mut small = el("small").child(
        el("span")
            .class("entry-subtitle")
            .child(el("bdi").text(subtitle)),
    );
    if let Some(folder) = login.folder.as_ref().map(Destination::label) {
        small = small.child(
            el("span")
                .class("entry-folder")
                .child(el("bdi").text(vault_text(folder))),
        );
    }
    let mut details = el("span")
        .class("entry-details")
        .class_if("needs-attention", login.needs_work)
        .child(
            el("span")
                .class("entry-title")
                .child(el("strong").child(el("bdi").text(title)))
                .child(small),
        );
    if login.needs_work {
        details = details.child(
            el("span")
                .class("entry-warning")
                .id(&format!("entry-warning-{i}"))
                .attr("role", "img")
                .attr("aria-label", "Needs attention")
                .child(
                    el("span")
                        .class("entry-warning-label")
                        .attr("aria-hidden", "true")
                        .text("Needs attention"),
                ),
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
                    20,
                    1.8,
                )),
        )
}

impl Desktop {
    fn entry_row(login: Rc<Login>, i: usize, selected: bool, checked: Option<bool>) -> Child<Msg> {
        let dep = (i, selected, (login.rev, login.icon_generation), checked);
        memo(i, dep, move || {
            build_entry_row(&login, i, selected, checked)
        })
    }

    pub(super) fn columns(&self) -> usize {
        if self.list.grid_preferred && self.wide && !self.list.detail {
            2
        } else {
            1
        }
    }

    pub(super) fn result_position(&self, i: usize) -> Option<usize> {
        self.list.order.position(i)
    }

    pub(super) fn shows_results(&self) -> bool {
        self.page == Some(Page::Vault) && (!self.list.detail || self.wide || self.list.pinned_list)
    }

    fn filtered(&self) -> bool {
        self.list.collection != Collection::All
            || self.list.flagged
            || self.list.kind_filter.is_some()
    }

    pub(super) fn recent_item(&self, key: usize) -> Option<&Login> {
        if self.list.selected == Some(key) || !self.list.recent.contains(&key) {
            return None;
        }
        self.logins
            .get(key)
            .filter(|item| !item.deleted)
            .map(Rc::as_ref)
    }

    fn recent_strip(&self) -> Option<El<Msg>> {
        let mut items = self
            .list
            .recent
            .iter()
            .filter_map(|&key| {
                let item = self.recent_item(key)?;
                let mut title = vault_text(&item.title);
                let duplicate = self.list.recent.iter().any(|&other| {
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
                Some(
                    el("button")
                        .key(key)
                        .id(&format!("recent-{key}"))
                        .class("recent-chip")
                        .attr("title", &title)
                        .attr("aria-label", &title)
                        .on_click(Msg::Recent(key))
                        .child(el("bdi").text(title)),
                )
            })
            .peekable();
        items.peek()?;
        Some(
            el("nav")
                .class("recent-strip")
                .attr("aria-label", "Recently viewed items")
                .child(el("span").class("recent-strip-label").text("Recent"))
                .children(items),
        )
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
        } else if self.store.login_only() {
            "add-login"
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
            if self.store.searching() {
                return el("div").class("empty-vault");
            }
            let filtered = self.filtered();
            return el("div")
                .key("empty")
                .class("empty-vault state-panel")
                .child(icon("search", 24, 1.8))
                .child(el("h3").text("No matching items"))
                .child(
                    el("button")
                        .id("reset-results")
                        .class("secondary-button")
                        .on_click(if filtered {
                            Msg::ClearFilters
                        } else {
                            Msg::ClearSearch
                        })
                        .text(if !filtered {
                            "Clear query"
                        } else if self.list.query.is_empty() {
                            "Show all items"
                        } else {
                            "Search all items"
                        }),
                );
        }
        let columns = self.columns();
        let indices = self.list.order.clone();
        let selection = self.bulk.as_ref().map(|bulk| bulk.selection.clone());
        let marks = selection.clone();
        let logins = self.logins.clone();
        let selected = self.list.selected;
        let grid = columns == 2;
        let height = if self.list.pinned_list {
            RowHeight::Fixed(58.)
        } else {
            RowHeight::Uniform(if grid { 72. } else { 56. })
        };
        let row_indices = indices.clone();
        let data = logins.clone();
        let dependency = move |row: usize| {
            let item = |pos: usize| {
                row_indices.keys().get(pos).map(|&i| {
                    (
                        i,
                        (data[i].rev, data[i].icon_generation),
                        selected == Some(i),
                        marks.as_ref().map(|s| s.keys().contains(&i)),
                    )
                })
            };
            (item(row * columns), grid.then(|| item(row * columns + 1)))
        };
        let build_row = move |row: usize| {
            let indices = indices.keys();
            let first = row * columns;
            let item = |&i: &usize| {
                Self::entry_row(
                    logins[i].clone(),
                    i,
                    selected == Some(i),
                    selection.as_ref().map(|s| s.keys().contains(&i)),
                )
            };
            if !grid {
                return item(&indices[first]);
            }
            el("div").attr("role", "presentation")
                .style("display:grid;grid-template-columns:repeat(2,minmax(0,1fr));column-gap:var(--space-3)")
                .children(indices[first..].iter().take(columns).map(item)).into()
        };
        let mut list = virtual_list(self.shown_count().div_ceil(columns), height, build_row)
            .collection(&self.list.order, columns)
            .class_if("selecting", self.bulk.is_some())
            .key("list")
            .id("results")
            .class("entry-list")
            .class_if("grid", grid)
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
        if grid {
            list = list.style("grid-template-columns:minmax(0,1fr)");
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
            let (heading, action) = if self.store.login_only() {
                (
                    "Add your first login",
                    el("button")
                        .id("add-login")
                        .class("primary-button")
                        .on_click(Msg::BeginEdit(None))
                        .child(icon("plus", 15, 2.2))
                        .text("Add login"),
                )
            } else {
                ("Add your first item", self.choices(VaultMenu::Add))
            };
            return workspace
                .children(notice)
                .children(self.first_steps())
                .child(
                    el("section")
                        .class("empty-workspace state-panel")
                        .child(brand_mark("empty-brand size-md"))
                        .child(el("h2").text(heading))
                        .child(action)
                        .children(self.store.connected.data.as_ref().map(|_| {
                            el("button")
                                .id("empty-import")
                                .attr("type", "button")
                                .class("text-button")
                                .on_click(Msg::OpenImport)
                                .text("Import from another app")
                        })),
                );
        }
        let first = self.list.order.keys().first().copied();
        let editing_bulk = self
            .bulk
            .as_ref()
            .is_some_and(|b| !matches!(b.editor, bulk::Editor::Actions));
        let selecting = self.bulk.is_some();
        let has_query = !self.list.query.is_empty();
        let search = el("div")
            .class("search-box")
            .child(icon("search", 18, 1.8))
            .child(
                el("input")
                    .id(SEARCH_ID)
                    .attr("value", &self.list.query)
                    .attr(
                        "placeholder",
                        if self.wide {
                            "Search name, username or site"
                        } else {
                            "Search vault"
                        },
                    )
                    .attr("aria-label", "Search saved items")
                    .attr("aria-keyshortcuts", "Control+K Meta+K Control+F Meta+F /")
                    .on_key(move |e| match e.key {
                        Key::Escape if editing_bulk || (selecting && !has_query) => {
                            Some(Msg::Bulk(BulkAction::Back))
                        }
                        Key::Escape => Some(Msg::ClearSearch),
                        Key::Down if plain(e) => Some(Msg::Move(None, Key::Home)),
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
        let mut search = Some(search);
        let header = el("header")
            .class("vault-view-header")
            .child(el("h2").text("Vault"))
            .children(
                (!self.store.backed_by_vault() || self.findings() > 0).then(|| {
                    let label = self.findings_label();
                    el("button")
                        .class("security-summary-button")
                        .attr("aria-label", &label)
                        .attr("title", &label)
                        .on_click(if self.store.backed_by_vault() {
                            Msg::ShowFlagged
                        } else {
                            Msg::Navigate(Page::Security)
                        })
                        .child(icon("shield-alert", 15, 1.8))
                        .child(el("span").text(label))
                }),
            )
            .children(if self.list.pinned_list {
                None
            } else {
                search.take()
            })
            .child(self.choices(VaultMenu::Add));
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
                    .child(
                        el("input")
                            .id("folder-name-input")
                            .attr("type", "text")
                            .attr("placeholder", "Folder name")
                            .attr("aria-label", "Folder name")
                            .attr("value", &self.workflows.folder_input)
                            .on_input(|v| Msg::Workflow(WorkflowMsg::FolderInput(v))),
                    )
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
        let mut panel =
            el("section")
                .class("entry-list-panel")
                .attr("aria-label", "Saved items")
                .child(
                    el("div").class("panel-heading").child(
                        el("div")
                            .child(el("h2").child(el("bdi").text(self.list.collection.label())))
                            .child(el("p").attr("role", "status").text(
                                if self.store.searching() {
                                    "Searching…".into()
                                } else if count == 1 {
                                    "1 item".into()
                                } else {
                                    format!("{count} items")
                                },
                            )),
                    ),
                )
                .children(search)
                .child(self.list_tools())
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
        if self.filtered() {
            let mut active_filters = el("div")
                .class("active-filters")
                .attr("role", "group")
                .attr("aria-label", "Active filters");
            if self.list.collection != Collection::All || self.list.flagged {
                let label = if self.list.flagged {
                    "Needs attention"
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
        let mut layout = el("div")
            .class(if self.list.detail {
                "vault-layout pane-detail"
            } else {
                "vault-layout pane-list"
            })
            .children(self.shows_results().then(|| {
                panel
                    .children(self.bulk.as_ref().map(|b| self.bulk_bar(b)))
                    .child(self.results())
            }));
        if self.list.detail {
            if self.wide {
                layout = layout.style(&format!(
                    "grid-template-columns:{}px auto minmax(0,1fr)",
                    self.list_width
                ));
            }
            layout = layout.child(self.list_resizer()).child(
                el("section")
                    .class("login-card-area")
                    .child(
                        el("button")
                            .id("back")
                            .class("vault-back-button")
                            .on_click(Msg::Back)
                            .child(icon("chevron-left", 15, 1.8))
                            .text(" Back to items"),
                    )
                    .children(self.recent_strip())
                    .children(self.login_card()),
            );
        }
        let copied = self.copy.status().filter(|_| !self.list.detail);
        workspace
            .child(header)
            .children(notice)
            .children(copied)
            .children(self.first_steps())
            .children(self.pending_changes(pending_changes::Place::List))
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
        if matches!(self.list.collection, Collection::Tag(_)) {
            options.push(self.list.collection.clone());
        }
        if let Some(folders) = &self.store.folders {
            options.extend(folders.iter().cloned().map(Collection::Stored));
        } else {
            options.extend(self.folders.map(Collection::Folder));
        }
        options
    }

    fn list_tools(&self) -> El<Msg> {
        let mut tools = el("div").class("vault-list-tools");
        if self.wide && !self.list.detail {
            tools = tools.child(
                el("div")
                    .class("vault-segments collections")
                    .attr("role", "group")
                    .attr("aria-label", "Collections")
                    .child(selection::segment(self.segment_positions[0].clone()))
                    .children(self.collections().into_iter().take(4).map(|c| {
                        el("button")
                            .attr("aria-pressed", &(c == self.list.collection).to_string())
                            .on_click(Msg::Collection(c.clone()))
                            .child(el("bdi").text(c.label()))
                    })),
            );
        }
        tools = tools
            .child(self.choices(VaultMenu::Filter))
            .child(self.choices(VaultMenu::Sort))
            .child(
                el("button")
                    .class("select-logins-button")
                    .id("select")
                    .class_if("active", self.bulk.is_some())
                    .attr("aria-pressed", &self.bulk.is_some().to_string())
                    .on_click(Msg::Bulk(BulkAction::Mode))
                    .text(if self.bulk.is_some() {
                        "Done"
                    } else {
                        "Select"
                    }),
            );
        if self.wide && !self.list.detail {
            tools = tools.child(
                el("div")
                    .class("vault-segments")
                    .attr("role", "group")
                    .attr("aria-label", "Item layout")
                    .child(selection::segment(self.segment_positions[1].clone()))
                    .children(
                        [(true, "Grid view", "grid"), (false, "List view", "list")]
                            .into_iter()
                            .map(|(grid, label, name)| {
                                el("button")
                                    .attr("aria-label", label)
                                    .attr("title", label)
                                    .attr(
                                        "aria-pressed",
                                        &(grid == self.list.grid_preferred).to_string(),
                                    )
                                    .on_click(Msg::Grid(grid))
                                    .child(icon(name, 18, 1.8))
                            }),
                    ),
            );
        }
        tools
    }
}
