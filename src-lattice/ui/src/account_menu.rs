use super::*;

#[derive(Clone, Copy)]
pub(super) struct AccountMenu {
    pub index: usize,
    pub request: ContextRequest,
    pub folders: bool,
    pub serial: u64,
}

#[derive(Clone, Copy, Debug)]
pub enum Command {
    Open,
    Favourite,
    Folders(bool),
    Move(Option<usize>),
}

impl Desktop {
    pub(super) fn destinations(&self) -> Vec<&'static str> {
        let mut names = self.folders.to_vec();
        for name in self
            .logins
            .iter()
            .filter(|l| !l.deleted)
            .filter_map(|l| l.folder.as_ref().and_then(Destination::named))
        {
            if !names.contains(&name) {
                names.push(name);
            }
        }
        names
    }

    pub(super) fn account_actions(&self, m: AccountMenu) -> El<Msg> {
        let login = &self.logins[m.index];
        let title = vault_text(&login.title);
        let command = move |c| Msg::Account(m.serial, c);
        let button = |id: &str, role: &str, action| {
            el("button")
                .key(id)
                .id(id)
                .attr("role", role)
                .attr("tabindex", "-1")
                .on_click(command(action))
        };
        let mut site = el("small").child(el("bdi").text(vault_text(&login.site)));
        if let Some(name) = login.folder.as_ref().map(Destination::label) {
            site = site
                .child(el("span").attr("aria-hidden", "true").text("·"))
                .child(el("bdi").text(vault_text(name)));
        }
        let mut menu = el("div")
            .key(format!("context-{}", m.serial))
            .id("account-actions")
            .class("entry-context-menu choice-menu")
            .attr("role", "menu")
            .attr("aria-label", &format!("Actions for {title}"))
            .overlay(Anchor::Context(m.request), Msg::Dismiss)
            .on_key(move |e| match e.key {
                Key::Escape | Key::Left if m.folders => Some(command(Command::Folders(false))),
                Key::Escape => Some(Msg::Dismiss),
                _ => None,
            })
            .child(
                el("div")
                    .class("context-menu-heading")
                    .child(
                        el("span")
                            .class("entry-avatar")
                            .attr("aria-hidden", "true")
                            .text(vault_text(&login.initials)),
                    )
                    .child(
                        el("div")
                            .child(el("strong").child(el("bdi").text(title)))
                            .child(site),
                    ),
            );
        if !m.folders {
            let favourite = if login.favourite {
                "Remove from favourites"
            } else {
                "Add to favourites"
            };
            menu = menu
                .child(
                    button("account-open", "menuitem", Command::Open)
                        .child(icon("id-card", 17, 1.8))
                        .child(el("span").text("Open details")),
                )
                .child(
                    button("account-star", "menuitemcheckbox", Command::Favourite)
                        .class("context-favourite")
                        .attr("aria-label", favourite)
                        .attr("title", favourite)
                        .attr("aria-checked", &login.favourite.to_string())
                        .child(icon(
                            if login.favourite {
                                "star-filled"
                            } else {
                                "star"
                            },
                            20,
                            1.8,
                        )),
                );
        }
        let mut trigger = button("account-move", "menuitem", Command::Folders(!m.folders))
            .class("folder-trigger")
            .attr(
                "aria-label",
                if m.folders {
                    "Back to actions"
                } else {
                    "Move to folder"
                },
            )
            .attr("aria-expanded", &m.folders.to_string())
            .attr_if("aria-controls", "entry-folder-submenu", m.folders)
            .attr_if("aria-haspopup", "menu", !m.folders)
            .on_key(move |e| {
                (!m.folders && e.key == Key::Right).then(|| command(Command::Folders(true)))
            })
            .child(icon(
                if m.folders { "chevron-left" } else { "folder" },
                17,
                1.8,
            ))
            .child(el("span").text("Move to folder"));
        if !m.folders {
            trigger = trigger.child(icon("chevron-right", 15, 1.8));
        }
        menu = menu.child(trigger);
        if m.folders {
            let destinations = self.editor_destinations();
            let choices = destinations
                .iter()
                .enumerate()
                .map(|(idx, dest)| (Some(idx), Some(dest)))
                .chain([(None, None)])
                .enumerate()
                .map(|(i, (idx, dest))| {
                    let checked = login.folder.as_ref() == dest;
                    let label = dest.map_or("Unfiled", Destination::label).to_owned();
                    let item = button(
                        &format!("destination-{i}"),
                        "menuitemradio",
                        Command::Move(idx),
                    )
                    .attr("aria-checked", &checked.to_string())
                    .child(el("bdi").text(vault_text(&label)));
                    if checked {
                        item.child(icon("check", 16, 1.8))
                    } else {
                        item
                    }
                });
            menu = menu.child(
                el("div")
                    .id("entry-folder-submenu")
                    .class("folder-menu-items")
                    .attr("role", "menu")
                    .attr("aria-label", "Folders")
                    .children(choices),
            );
        }
        menu
    }

    pub(super) fn run_command(
        &mut self,
        mut menu: AccountMenu,
        command: Command,
        cx: &mut Context<Msg>,
    ) {
        let i = menu.index;
        match command {
            Command::Folders(open) if menu.folders != open => {
                menu.folders = open;
                self.menu_serial += 1;
                menu.serial = self.menu_serial;
                self.account_menu = Some(menu);
                cx.focus(if open {
                    "destination-0"
                } else {
                    "account-move"
                });
            }
            Command::Open if !menu.folders => {
                self.update(Msg::Select(i), cx);
                cx.focus("back");
            }
            Command::Favourite if !menu.folders => self.update(Msg::ToggleFavourite(i), cx),
            Command::Move(slot) if menu.folders => {
                let destinations = self.editor_destinations();
                let folder = match slot {
                    Some(idx) => {
                        let Some(dest) = destinations.get(idx).cloned() else {
                            self.account_menu = Some(menu);
                            return;
                        };
                        Some(dest)
                    }
                    None => None,
                };
                if self.store.backed_by_vault() {
                    let _ = self.store.submit_bulk(
                        backend::BulkRequest::MoveFolder {
                            keys: vec![i],
                            folder,
                        },
                        cx,
                    );
                } else {
                    let login = Rc::make_mut(&mut Rc::make_mut(&mut self.logins)[i]);
                    login.folder = folder;
                    login.rev += 1;
                    self.refresh_shown();
                    if self.result_position(i).is_none() {
                        if self.list.selected == Some(i) {
                            self.list.selected = None;
                        }
                        cx.focus(SEARCH_ID);
                    }
                }
            }
            _ => self.account_menu = Some(menu),
        }
    }
}
