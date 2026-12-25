use super::*;
use crate::backend::BrowserChange;

pub(super) const KEPT: &str = "Sesame closed this notice.";
pub(super) const RETURNED: &str = "Old password restored. The new one is in its history.";
pub(super) const TRASHED: &str = "Login moved to Trash. You can restore it for 30 days.";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Place {
    List,
    Item,
    Settings,
}

impl BrowserChange {
    fn changed_since(&self) -> bool {
        !self.new_login && (self.superseded || (!self.can_revert && self.days_left.is_some()))
    }

    pub(super) fn can_undo(&self) -> bool {
        self.new_login || (self.can_revert && !self.superseded)
    }

    fn message(&self) -> String {
        let title = vault_text(&self.title);
        let host = vault_text(&self.host);
        if self.new_login {
            return if self.username.is_empty() {
                format!("Sesame saved a new login for {host}. Keep it if the site accepted it.")
            } else {
                format!(
                    "You signed up on {host} as {}. Keep this login if the site accepted it.",
                    vault_text(&self.username)
                )
            };
        }
        if self.superseded {
            return format!(
                "A newer password was saved for {title}. Open history to see each version."
            );
        }
        if self.changed_since() {
            return format!(
                "{title} changed after Sesame saved this password. Open history to see each version."
            );
        }
        if self.not_filled {
            return format!(
                "The browser could not fill the new password for {title}. Go back to the old password."
            );
        }
        if let Some(days) = self.days_left.filter(|_| self.urgent) {
            let days = if days == 1 {
                "1 day".into()
            } else {
                format!("{days} days")
            };
            return format!(
                "The new password for {title} is still not confirmed. The old one leaves history in {days}."
            );
        }
        if !self.can_revert {
            return format!(
                "The new password for {title} is not confirmed. The old one is no longer in history."
            );
        }
        format!("Sesame saved a new password for {title}. Keep it if the site accepted it.")
    }
}

impl Desktop {
    pub(super) fn pending_changes(&self, place: Place) -> Option<El<Msg>> {
        let s = &self.store.connected;
        let data = s.data.as_ref()?;
        let open = self
            .list
            .selected
            .filter(|_| self.list.detail && self.page == Some(Page::Vault));
        let rows = data
            .pending
            .as_ref()?
            .iter()
            .enumerate()
            .filter_map(|(i, change)| {
                let key = data.desktop.row_keys.get(change.item_id.as_str()).copied();
                let on_item = open.is_some() && key == open;
                match place {
                    Place::List => !on_item,
                    Place::Item => on_item,
                    Place::Settings => true,
                }
                .then(|| {
                    self.pending_change(i, change, key, place)
                        .key(change.id.as_str())
                })
            });
        let rows: Vec<_> = rows.collect();
        if rows.is_empty() {
            return None;
        }
        let error = s
            .error
            .as_ref()
            .filter(|_| place != Place::Settings && self.page == Some(Page::Vault))
            .map(|text| {
                el("p")
                    .class("error-message")
                    .attr("role", "alert")
                    .text(text.as_ref())
            });
        Some(
            el("section")
                .class("pending-changes")
                .attr(
                    "aria-label",
                    if place == Place::Item {
                        "Waiting on this login"
                    } else {
                        "Passwords waiting for you"
                    },
                )
                .children(rows)
                .children(error),
        )
    }

    fn pending_change(
        &self,
        index: usize,
        change: &BrowserChange,
        key: Option<usize>,
        place: Place,
    ) -> El<Msg> {
        use ServiceAction::ResolveBrowser;
        let s = &self.store.connected;
        let keep = |label, class| {
            s.button(
                &format!("browser-keep-{index}"),
                label,
                class,
                ResolveBrowser(index, false),
            )
        };
        let undo = |label, class| {
            s.button(
                &format!("browser-undo-{index}"),
                label,
                class,
                ResolveBrowser(index, true),
            )
        };
        let other = |id: &str, label: &str, msg: Msg| {
            el("button")
                .id(&format!("browser-{id}-{index}"))
                .attr("type", "button")
                .attr_if("disabled", "", s.writing)
                .class("text-button")
                .on_click(msg)
                .text(label)
        };
        let copy = key.filter(|_| place != Place::Settings).map(|key| {
            other(
                "copy",
                "Copy password",
                Msg::Item(ItemMsg::CopyPassword(key)),
            )
        });
        let mut actions = el("div").class("pending-change-actions");
        if change.new_login {
            actions = actions
                .child(keep("Keep login", "secondary-button"))
                .children(
                    key.filter(|_| place != Place::Settings)
                        .map(|key| other("edit", "Edit", Msg::BeginEdit(Some(key)))),
                )
                .children(copy)
                .child(undo("Move to Trash", "text-button"));
        } else if change.changed_since() {
            actions = actions
                .child(
                    other("history", "Open history", Msg::Navigate(Page::History))
                        .class("secondary-button"),
                )
                .child(keep("Dismiss", "text-button"));
        } else if change.not_filled && change.can_undo() {
            actions = actions
                .child(undo("Go back to old password", "secondary-button"))
                .child(keep("Keep new password", "text-button"));
        } else {
            actions = actions
                .child(keep("Keep new password", "secondary-button"))
                .children(
                    change
                        .can_undo()
                        .then(|| undo("Go back to old password", "text-button")),
                )
                .children(copy);
        }
        if place == Place::Settings
            && let Some(key) = key
        {
            actions = actions.child(other("open", "Open login", Msg::OpenLogin(key)));
        }
        el("div")
            .class(if change.urgent || change.not_filled {
                "pending-change attention"
            } else {
                "pending-change"
            })
            .child(el("p").text(change.message()))
            .child(actions)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change() -> BrowserChange {
        BrowserChange {
            id: "change-1".into(),
            title: "Orchard".into(),
            host: "orchard.example".into(),
            new_login: false,
            can_revert: true,
            superseded: false,
            item_id: "item-1".into(),
            username: String::new(),
            not_filled: false,
            days_left: Some(20),
            urgent: false,
        }
    }

    #[test]
    fn a_waiting_password_says_what_happened_to_it() {
        let says = |edit: fn(&mut BrowserChange)| {
            let mut row = change();
            edit(&mut row);
            (row.message(), row.can_undo(), row.changed_since())
        };
        for (edit, part, undo, since) in [
            (
                (|_| {}) as fn(&mut BrowserChange),
                "saved a new password for Orchard",
                true,
                false,
            ),
            (
                |row| {
                    row.new_login = true;
                    row.username = "reader".into();
                },
                "signed up on orchard.example as reader",
                true,
                false,
            ),
            (|row| row.superseded = true, "A newer password", false, true),
            (
                |row| row.can_revert = false,
                "changed after Sesame saved",
                false,
                true,
            ),
            (
                |row| row.not_filled = true,
                "could not fill the new password",
                true,
                false,
            ),
            (
                |row| {
                    row.urgent = true;
                    row.days_left = Some(1);
                },
                "leaves history in 1 day.",
                true,
                false,
            ),
            (
                |row| {
                    row.can_revert = false;
                    row.days_left = None;
                },
                "no longer in history",
                false,
                false,
            ),
        ] {
            let (message, can_undo, changed) = says(edit);
            assert!(message.contains(part), "{message}");
            assert_eq!((can_undo, changed), (undo, since), "{message}");
        }
        let mut row = change();
        row.title = "Orch\u{202e}ard".into();
        assert!(!row.message().contains('\u{202e}'));
    }
}
