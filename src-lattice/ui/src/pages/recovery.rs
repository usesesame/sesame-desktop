use super::*;
use crate::backend::{HistoryVersion, RecordKind};

fn details(class: &str, title: &str, description: &str) -> El<Msg> {
    el("div")
        .class(class)
        .child(el("strong").child(el("bdi").text(vault_text(title))))
        .children(
            (!description.is_empty())
                .then(|| el("small").child(el("bdi").text(vault_text(description)))),
        )
}

fn changes(version: &HistoryVersion, newer: Option<&HistoryVersion>, login: &Login) -> String {
    let fields = [
        (
            "name",
            &version.title,
            newer.map_or(&login.title, |v| &v.title),
        ),
        (
            "username",
            &version.username,
            newer.map_or(&login.username, |v| &v.username),
        ),
        (
            "website",
            &version.site,
            newer.map_or(&login.site, |v| &v.site),
        ),
        (
            "notes",
            &version.notes,
            newer.map_or(&login.notes, |v| &v.notes),
        ),
    ];
    let changed: Vec<_> = fields
        .into_iter()
        .filter_map(|(name, old, new)| (old != new).then_some(name))
        .collect();
    edited(&changed)
}

fn capital(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

fn field_names(changed: &str) -> String {
    changed.to_lowercase().replace("2fa code", "one-time code")
}

fn headline(changed: &[&str]) -> String {
    match changed {
        [] => "Edited".into(),
        [one] => format!("{} changed", capital(one)),
        [first, second] => format!("{} and {second} changed", capital(first)),
        [first, rest @ ..] => format!("{} and {} more changed", capital(first), rest.len()),
    }
}

fn edited(changed: &[&str]) -> String {
    match changed {
        [] => "You edited this item".into(),
        [one] => format!("You changed the {one}"),
        [others @ .., last] => format!("You changed the {} and {last}", others.join(", ")),
    }
}

fn version_row(index: usize, version: &HistoryVersion, preview: bool, summary: &str) -> El<Msg> {
    let id = format!("history-preview-{index}");
    let toggle = WorkflowMsg::HistoryPreview(index);
    let actions = el("div").class("history-row-actions");
    let row = el("li").class("history-row").key(index);
    if preview {
        let detail = [version.username.as_str(), version.site.as_str()]
            .into_iter()
            .filter(|v| !v.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
        row.child(
            details("history-row-detail", &version.title, &detail)
                .child(el("small").text("Your password stays the same.")),
        )
        .child(actions.child(button(&id, "Cancel", toggle)).child(primary(
            &format!("history-restore-{index}"),
            "Restore",
            WorkflowMsg::HistoryRestore(index),
        )))
    } else {
        row.child(details("history-row-detail", summary, &version.timestamp))
            .child(
                actions
                    .child(button(&id, "Restore…", toggle).attr("aria-label", "Restore version")),
            )
    }
}

fn days_left(deleted_at: u64) -> Option<El<Msg>> {
    let passed = crate::workflows::current_unix_secs().saturating_sub(deleted_at);
    let days = (30 * 86_400_u64).saturating_sub(passed).div_ceil(86_400);
    Some(
        el("span")
            .key("left")
            .class("days-left")
            .class_if("soon", days <= 7)
            .text(format!("{} left", quantity(days as usize, "day"))),
    )
}

fn compared(before: &backend::Preview, now: &Login, changed: &[&str]) -> Option<El<Msg>> {
    let account = crate::vault::entry_subtitle(now);
    let known: Vec<_> = changed
        .iter()
        .filter_map(|&name| match name {
            "name" | "title" | "label" => Some(("name", before.title.as_str(), now.title.as_str())),
            "username" if !before.detail.is_empty() => {
                Some(("username", before.detail.as_str(), account.as_str()))
            }
            _ => None,
        })
        .collect();
    (!known.is_empty()).then(|| {
        el("dl")
            .class("compared")
            .children(known.into_iter().flat_map(|(name, old, new)| {
                [("Old", old, "compared-old"), ("New", new, "")].map(|(age, value, class)| {
                    el("div")
                        .key(format!("{age} {name}"))
                        .class("compared-row")
                        .child(el("dt").text(format!("{age} {name}")))
                        .child(el("dd").child(el("bdi").class(class).text(vault_text(value))))
                })
            }))
    })
}

fn current_year() -> String {
    format!(" {}", time::OffsetDateTime::now_utc().year())
}

fn short_when(when: &str) -> String {
    when.replacen(&current_year(), "", 1)
}

fn newest_backup(files: Option<&Vec<backend::LocalBackup>>) -> Option<u64> {
    let newest = files.into_iter().flatten().find(|file| !file.external)?;
    Some(u64::try_from(newest.modified / 1_000_000_000).unwrap_or_default())
}

fn last_backup(newest: Option<u64>) -> String {
    newest.map_or_else(
        || "No backup yet".to_owned(),
        |secs| {
            let ago = crate::vault::since(secs, crate::workflows::current_unix_secs());
            let ago = match ago.as_str() {
                "Now" => "just now".to_owned(),
                ago => ago.to_lowercase(),
            };
            format!("Backed up {ago}")
        },
    )
}

fn on(at: &str) -> String {
    if at.is_empty() {
        String::new()
    } else {
        format!(" on {}", short_when(at))
    }
}

fn health_summary(health: &backend::BackupHealth, current: u64) -> String {
    match (&health.exported, &health.verified) {
        (Some((revision, at)), Some((checked, when))) if revision == checked => {
            let done = if at == when {
                format!("You saved and checked a copy{}.", on(at))
            } else {
                format!("You saved a copy{} and checked it{}.", on(at), on(when))
            };
            if *revision == current {
                done
            } else {
                format!("{done} Save another to include recent changes.")
            }
        }
        (Some((_, at)), _) => format!("You saved a copy{}. Choose that file to check it.", on(at)),
        (None, Some((_, at))) => format!(
            "You checked a copy{}. Save one on another drive too.",
            on(at)
        ),
        (None, None) => AT_RISK.into(),
    }
}

impl Desktop {
    fn stored_versions(&self, view: Page, rows: &[backend::SavedVersion]) -> El<Msg> {
        let state = &self.store.connected;
        let trash = view == Page::Trash;
        let mut panel = page(
            view,
            if rows.is_empty() {
                ""
            } else if trash {
                "Names show when you view an item. Deleted for good after 30 days."
            } else {
                "Previous versions stay here for 30 days."
            },
            (trash && !rows.is_empty() && state.purge.is_none()).then(|| {
                state.button(
                    "empty-trash",
                    "Empty Trash",
                    "secondary-button danger",
                    ServiceAction::Purge(None),
                )
            }),
        )
        .child(state.status(self.store.refresh_required));
        if trash && let Some(index) = state.purge {
            let warning = if index.is_none() {
                format!("Permanently delete all {} items in Trash?", rows.len())
            } else {
                "Permanently delete this item?".into()
            };
            return workspace(
                panel.child(
                    el("div")
                        .class("workflow-confirm")
                        .child(el("strong").text(warning))
                        .child(
                            el("p").text(
                                "You can't undo this. Backups keep their copies, and other synced devices may too.",
                            ),
                        )
                        .child(state.proof_field("purge-proof", "Master password"))
                        .child(
                            el("div")
                                .class("workflow-actions")
                                .child(state.button(
                                    "purge-cancel",
                                    "Cancel",
                                    "text-button",
                                    ServiceAction::Cancel,
                                ))
                                .child(state.button(
                                    "purge-confirm",
                                    "Delete permanently",
                                    "secondary-button danger",
                                    ServiceAction::ConfirmPurge,
                                )),
                        ),
                ),
            );
        }
        if rows.is_empty() {
            panel = panel.child(if trash {
                empty(
                    "trash",
                    "Trash is empty",
                    "Deleted items stay here for 30 days, then Sesame deletes them for good.",
                )
            } else {
                empty(
                    "refresh",
                    "No saved versions yet",
                    "Previous versions stay here for 30 days.",
                )
            });
        } else {
            let several = rows.iter().any(|row| row.item_id != rows[0].item_id);
            let version = |i: usize| {
                let row = &rows[i];
                let selected = state.selection == Some(i);
                let mut actions = el("div").class("history-row-actions");
                let prefix = if trash { "trash" } else { "history" };
                let changed = field_names(&row.changed);
                let changed: Vec<_> = changed
                    .split(", ")
                    .filter(|name| !name.is_empty())
                    .collect();
                let heading = if trash {
                    row.title.clone()
                } else if row.restored {
                    "You restored an older version".to_owned()
                } else {
                    edited(&changed)
                };
                let left = row.deleted_at.and_then(days_left);
                let when = short_when(&row.when);
                let alone = !trash
                    && rows
                        .iter()
                        .filter(|other| other.item_id == row.item_id)
                        .count()
                        == 1;
                let when = if trash {
                    format!("Deleted {}", when.split(',').next().unwrap_or_default())
                } else {
                    when
                };
                let mut copy = details("history-row-detail", &heading, &when);
                if selected {
                    if !(alone && several) {
                        actions = actions.child(state.button(
                            "preview-cancel",
                            "Cancel",
                            "secondary-button",
                            ServiceAction::Cancel,
                        ));
                    }
                    if let Some(preview) = &state.preview {
                        let about = if row.removed && row.in_trash {
                            Some("This item is in Trash. Restore it there first.")
                        } else if row.removed {
                            Some(
                                "This item was merged or deleted, so this version can't be restored.",
                            )
                        } else {
                            (!trash).then_some(
                                "This brings back the whole older version, password included.",
                            )
                        };
                        let now = self
                            .store
                            .connected
                            .data
                            .as_ref()
                            .and_then(|data| data.desktop.row_keys.get(row.item_id.as_str()))
                            .and_then(|&key| self.logins.get(key))
                            .filter(|_| !trash && !row.removed);
                        copy = match now {
                            Some(now) => match compared(preview, now, &changed) {
                                Some(table) => {
                                    el("div").class("history-row-detail").child(table).children(
                                        (!alone).then(|| el("small").child(el("bdi").text(&when))),
                                    )
                                }
                                None if alone => el("div").class("history-row-detail"),
                                None => details("history-row-detail", &heading, &when),
                            },
                            None => details("history-row-detail", &preview.title, &preview.detail),
                        }
                        .children(about.map(|about| el("small").text(about)));
                        if trash {
                            actions = actions.child(state.button(
                                &format!("trash-purge-{i}"),
                                "Delete permanently",
                                "text-button danger",
                                ServiceAction::Purge(Some(i)),
                            ));
                        }
                        if !row.removed {
                            actions = actions.child(state.button(
                                &format!("{prefix}-restore-{i}"),
                                "Restore",
                                if trash {
                                    "primary-button"
                                } else {
                                    "secondary-button"
                                },
                                ServiceAction::Restore(i),
                            ));
                        } else if row.in_trash {
                            actions = actions.child(
                                el("button")
                                    .id("history-open-trash")
                                    .attr("type", "button")
                                    .class("primary-button")
                                    .on_click(Msg::Navigate(Page::Trash))
                                    .text("Open Trash"),
                            );
                        }
                    }
                } else {
                    let looks = trash || row.removed;
                    let word = if looks { "View" } else { "Restore" };
                    actions = actions.child(
                        state
                            .button(
                                &format!("{prefix}-preview-{i}"),
                                &format!("{word}{}", if looks { "" } else { "…" }),
                                "secondary-button",
                                ServiceAction::Preview(i),
                            )
                            .attr("aria-label", &format!("{word} {}", vault_text(&row.title))),
                    );
                }
                el("li")
                    .key(i)
                    .class("history-row")
                    .children(trash.then(|| widgets::kind_avatar(row.kind)))
                    .child(copy)
                    .children(left)
                    .child(actions)
            };
            if trash {
                panel = panel.child(
                    el("ul")
                        .class("history-list stored-versions utility-list")
                        .children((0..rows.len()).map(version)),
                );
            } else {
                let mut groups = Vec::<Vec<usize>>::new();
                let mut slots = std::collections::HashMap::new();
                for (i, row) in rows.iter().enumerate() {
                    let slot = *slots.entry(&row.item_id).or_insert_with(|| {
                        groups.push(Vec::new());
                        groups.len() - 1
                    });
                    groups[slot].push(i);
                }
                let single = groups.len() == 1;
                panel = panel.child(
                    el("ul")
                        .class("history-groups utility-list")
                        .class_if("only", single)
                        .children(groups.into_iter().map(|indices| {
                            let first = indices[0];
                            let row = &rows[first];
                            let open = !state.history_collapsed
                                && state.history_group.map_or(single, |i| i == first);
                            let fields = field_names(&row.changed);
                            let fields: Vec<_> =
                                fields.split(", ").filter(|name| !name.is_empty()).collect();
                            let changed = match indices.len() {
                                1 if row.restored => "Restored".to_owned(),
                                1 if row.removed => "Deleted".to_owned(),
                                1 => headline(&fields),
                                many => format!("{many} versions"),
                            };
                            let when = short_when(&row.when);
                            let day = if open && indices.len() == 1 {
                                when
                            } else {
                                when.split(',').next().unwrap_or_default().to_owned()
                            };
                            let header = el("button")
                                .class("history-group-header")
                                .attr("type", "button")
                                .id(&format!("history-group-{first}"))
                                .attr("aria-expanded", if open { "true" } else { "false" })
                                .attr_if("disabled", "", state.writing)
                                .on_click(state.msg(ServiceAction::HistoryGroup(first, !open)))
                                .child(self.avatar_titled(&row.title, row.kind))
                                .child(details("history-row-detail", &row.title, &changed))
                                .child(el("span").class("history-group-when").text(day))
                                .child(
                                    el("span")
                                        .class("history-group-chevron")
                                        .class_if("expanded", open)
                                        .child(icon("chevron-right", 16, 1.8)),
                                );
                            el("li")
                                .key(first)
                                .class("history-group")
                                .child(header)
                                .children(open.then(|| {
                                    el("ul")
                                        .class("history-list")
                                        .children(indices.into_iter().map(&version))
                                }))
                        })),
                );
            }
        }
        workspace(panel)
    }
    pub(crate) fn history_view(&self) -> El<Msg> {
        if let Some(data) = &self.store.connected.data {
            return self.stored_versions(Page::History, &data.history);
        }
        let state = &self.workflows;
        let mut groups = std::collections::BTreeMap::new();
        let mut count = 0;
        for (index, version) in state.history.iter().enumerate() {
            if self
                .logins
                .get(version.record_index)
                .is_some_and(|item| !item.deleted && item.kind == RecordKind::Login)
            {
                groups
                    .entry(version.record_index)
                    .or_insert_with(Vec::new)
                    .push((index, version));
                count += 1;
            }
        }
        if count == 0 || self.store.backed_by_vault() {
            return workspace(page(Page::History, "", None).child(empty(
                "refresh",
                if self.store.backed_by_vault() {
                    "History unavailable"
                } else {
                    "No saved versions yet"
                },
                if self.store.backed_by_vault() {
                    "The preview can't read this vault's history."
                } else {
                    "Edited logins keep their old version here."
                },
            )));
        }
        let panel =
            page(Page::History, "", None).children(state.history_notice.as_deref().map(notice));
        let list = el("ul")
            .class("history-groups utility-list")
            .children(groups.into_iter().map(|(i, versions)| {
                let open = state.history_group == Some(i);
                let login = &self.logins[i];
                let header = action(
                    &format!("history-group-{i}"),
                    "history-group-header",
                    WorkflowMsg::HistoryGroup(i),
                )
                .attr("aria-expanded", if open { "true" } else { "false" })
                .child(widgets::entry_avatar(login, false))
                .child(details(
                    "history-row-detail",
                    &login.title,
                    &format!("Login · {}", quantity(versions.len(), "saved version")),
                ))
                .child(
                    el("span")
                        .class("history-group-chevron")
                        .class_if("expanded", open)
                        .child(icon("chevron-right", 16, 1.8)),
                );
                el("li")
                    .key(i)
                    .class("history-group")
                    .child(header)
                    .children(open.then(|| {
                        el("ul")
                            .class("history-list")
                            .children(versions.iter().enumerate().map(
                                |(position, &(index, version))| {
                                    let newer = position.checked_sub(1).map(|p| versions[p].1);
                                    version_row(
                                        index,
                                        version,
                                        state.history_preview == Some(index),
                                        &changes(version, newer, login),
                                    )
                                },
                            ))
                    }))
            }));
        workspace(panel.child(list))
    }

    pub(crate) fn trash_view(&self) -> El<Msg> {
        if let Some(data) = &self.store.connected.data {
            return self.stored_versions(Page::Trash, &data.trash);
        }
        let state = &self.workflows;
        let mut items = self
            .logins
            .iter()
            .enumerate()
            .filter(|(_, l)| l.deleted && !l.title.is_empty())
            .peekable();
        if self.store.backed_by_vault() || items.peek().is_none() {
            return workspace(page(Page::Trash, "", None).child(empty(
                "trash",
                if self.store.backed_by_vault() {
                    "Trash unavailable"
                } else {
                    "Trash is empty"
                },
                if self.store.backed_by_vault() {
                    "The preview can't read this vault's Trash."
                } else {
                    "Deleted items appear here."
                },
            )));
        }
        let panel = page(
            Page::Trash,
            "",
            state.trash_confirm_empty.is_none().then(|| {
                button("trash-empty", "Empty Trash", WorkflowMsg::TrashRequestEmpty).class("danger")
            }),
        );
        if state.trash_confirm_empty.is_some() {
            return workspace(
                panel.child(
                    el("div")
                        .class("workflow-confirm")
                        .child(el("strong").text("Permanently delete every item in Trash?"))
                        .child(
                            el("div")
                                .class("workflow-actions")
                                .child(button(
                                    "trash-cancel-empty",
                                    "Cancel",
                                    WorkflowMsg::TrashCancelConfirm,
                                ))
                                .child(
                                    action(
                                        "trash-confirm-empty",
                                        "danger-button",
                                        WorkflowMsg::TrashConfirmEmpty,
                                    )
                                    .text("Empty Trash"),
                                ),
                        ),
                ),
            );
        }
        workspace(
            panel.child(
                el("ul")
                    .class("trash-list utility-list")
                    .children(items.map(|(i, login)| {
                        let preview = state.trash_preview == Some((i, login.rev));
                        let purge = state
                            .trash_confirm_purge
                            .is_some_and(|(index, _)| index == i);
                        let actions = el("div").class("trash-row-actions");
                        let actions = if purge {
                            actions
                                .child(button(
                                    "trash-cancel-purge",
                                    "Cancel",
                                    WorkflowMsg::TrashCancelConfirm,
                                ))
                                .child(
                                    action(
                                        &format!("trash-confirm-purge-{i}"),
                                        "danger-button",
                                        WorkflowMsg::TrashConfirmPurge,
                                    )
                                    .text("Delete forever"),
                                )
                        } else {
                            let actions = if preview {
                                actions
                                    .child(button(
                                        "trash-close",
                                        "Cancel",
                                        WorkflowMsg::TrashPreview(None),
                                    ))
                                    .child(primary(
                                        &format!("trash-restore-{i}"),
                                        "Restore",
                                        WorkflowMsg::TrashRestore(i),
                                    ))
                            } else {
                                actions.child(
                                    button(
                                        &format!("trash-preview-{i}"),
                                        "Restore…",
                                        WorkflowMsg::TrashPreview(Some(i)),
                                    )
                                    .attr("aria-label", &format!("Restore {}", login.title)),
                                )
                            };
                            actions.child(symbol(
                                &format!("trash-purge-{i}"),
                                "trash",
                                "Delete forever",
                                WorkflowMsg::TrashRequestPurge(i),
                            ))
                        };
                        let detail = if purge {
                            "You can't undo this."
                        } else if !login.username.is_empty() {
                            &login.username
                        } else {
                            login.kind.label()
                        };
                        el("li")
                            .class("trash-row")
                            .key(i)
                            .child(widgets::entry_avatar(login, false))
                            .child(details("trash-row-detail", &login.title, detail))
                            .child(actions)
                    })),
            ),
        )
    }

    pub(crate) fn backups_view(&self) -> El<Msg> {
        let state = &self.store.connected;
        if let Some(data) = &state.data {
            return self.local_backups_view(data);
        }
        if self.store.backed_by_vault() {
            return workspace(page(Page::Backups, "", None).child(empty(
                "archive",
                "Backups unavailable",
                "The preview can't back up this vault.",
            )));
        }
        let state = &self.workflows;
        let restoring = state
            .backup_restore_id
            .as_ref()
            .and_then(|id| state.backups.iter().find(|backup| &backup.id == id));
        let made_any = !state.backups.is_empty();
        let panel = page(Page::Backups, "", None)
            .children(restoring.is_none().then(|| {
                backup_stage(
                    if made_any {
                        "Backed up"
                    } else {
                        "No backup yet"
                    },
                    "Demo backups disappear when you close Sesame.",
                    made_any,
                    primary("backup-create", "Back up now", WorkflowMsg::BackupCreate),
                )
            }))
            .children(state.backup_notice.as_deref().map(|text| {
                el("p")
                    .class("workflow-notice")
                    .attr("role", "status")
                    .text(text)
            }));
        if let Some(backup) = restoring {
            let accepted = state.backup_rollback_accepted;
            let older = self.backup_needs_confirmation(backup);
            return workspace(
                panel.child(
                    el("div")
                        .class("workflow-confirm")
                        .child(el("strong").text("Replace your items with this backup?"))
                        .child(el("p").text(made(backup)))
                        .children(older.then(|| {
                            button(
                                "backup-accept-rollback",
                                if accepted {
                                    "Replacement accepted"
                                } else {
                                    "I accept losing newer changes"
                                },
                                WorkflowMsg::BackupAcceptRollback,
                            )
                            .attr("aria-pressed", if accepted { "true" } else { "false" })
                        }))
                        .child(
                            el("div")
                                .class("workflow-actions")
                                .child(button(
                                    "backup-cancel-restore",
                                    "Cancel",
                                    WorkflowMsg::BackupCancelRestore,
                                ))
                                .child(primary(
                                    "backup-confirm-restore",
                                    "Restore",
                                    WorkflowMsg::BackupConfirmRestore,
                                )),
                        ),
                ),
            );
        }
        let rows = state.backups.iter().map(|backup| {
            let id = &backup.id;
            el("article")
                .key(id.as_str())
                .child(setting(&backup.created_at, &made(backup)))
                .child(
                    el("div")
                        .class("backup-actions")
                        .children((!backup.verified).then(|| {
                            let id = format!("backup-verify-{id}");
                            let check = WorkflowMsg::BackupVerify(backup.id.clone());
                            action(&id, "secondary-button", check).text("Check")
                        }))
                        .children(backup.verified.then(|| {
                            action(
                                &format!("backup-restore-{id}"),
                                "secondary-button",
                                WorkflowMsg::BackupRequestRestore(id.clone()),
                            )
                            .text("Restore…")
                        })),
                )
        });
        let file = |id: &str, label: &str| {
            action(id, "secondary-button", WorkflowMsg::BackupFile).text(label)
        };
        workspace(
            panel.child(backup_groups(
                rows.collect(),
                el("article")
                    .child(setting("Save a copy", AT_RISK))
                    .child(file("backup-save-copy", "Save…")),
                file("backup-open", "Choose…"),
            )),
        )
    }
}

const AT_RISK: &str = "Keeps your items if this disk fails.";

fn made(backup: &backend::BackupRecord) -> String {
    format!(
        "{} · {}",
        quantity(backup.item_count, "item"),
        if backup.verified {
            "Opens fine"
        } else {
            "Doesn't open"
        }
    )
}

fn backup_stage(headline: &str, about: &str, recent: bool, action: El<Msg>) -> El<Msg> {
    el("div")
        .key("stage")
        .class("security-stage backup-stage")
        .child(
            el("div")
                .child(el("h3").class("security-verdict").text(headline))
                .children((!about.is_empty()).then(|| el("p").text(about)))
                .child(action),
        )
        .child(opening::dial_lit(
            recent,
            icon(if recent { "check" } else { "archive" }, 40, 1.8),
        ))
}

fn backup_groups(here: Vec<El<Msg>>, save: El<Msg>, open: El<Msg>) -> El<Msg> {
    let group = |title: &str, rows: El<Msg>| {
        el("section")
            .class("settings-group")
            .child(el("h3").text(title))
            .child(rows)
    };
    let list = || el("div").class("settings-list");
    let none = here
        .is_empty()
        .then(|| el("article").child(setting("No backups yet", "")));
    el("div")
        .class("backup-groups")
        .child(group(
            "On this computer",
            list().children(none).children(here),
        ))
        .child(group(
            "Backup files",
            list().child(save.key("save")).child(
                el("article")
                    .key("open")
                    .child(setting(
                        "Restore from a file",
                        "Sesame checks it before anything changes.",
                    ))
                    .child(open),
            ),
        ))
}

impl Desktop {
    fn local_backups_view(&self, data: &backend::Services) -> El<Msg> {
        use ServiceAction::*;
        let s = &self.store.connected;
        let serial = s.serial;
        let newest = newest_backup(data.backups.as_ref());
        let recent = newest.is_some_and(|secs| {
            crate::workflows::current_unix_secs().saturating_sub(secs) < 7 * 86_400
        });
        let held = data
            .backups
            .iter()
            .flatten()
            .filter(|file| !file.external)
            .count();
        let about = match held {
            0 => "A backup keeps your items if this vault is damaged.".to_owned(),
            _ => format!(
                "{} on this computer. Keep one on another drive too.",
                quantity(held, "backup")
            ),
        };
        let mut panel = page(Page::Backups, "", None)
            .child(backup_stage(
                &last_backup(newest),
                &about,
                recent,
                s.button(
                    "backup-create",
                    "Back up now",
                    if s.export.is_some() || s.backup.is_some() {
                        "secondary-button"
                    } else {
                        "primary-button"
                    },
                    Backup,
                ),
            ))
            .child(s.status(self.store.refresh_required));
        if let Some((i, restore)) = s.backup
            && let Some(file) = data.backups.as_ref().and_then(|files| files.get(i))
        {
            let older = restore
                && data
                    .verified
                    .as_ref()
                    .is_some_and(|v| v.revision < data.stamp.revision);
            let mut form = el("section")
                .class("workflow-confirm")
                .child(el("strong").text(if restore {
                    "Replace this vault with the backup?"
                } else {
                    "Check this backup"
                }))
                .child(el("p").text(if restore {
                    file.when.clone()
                } else {
                    format!("{}. Nothing changes until you restore it.", file.when)
                }))
                .child(el("p").class("backup-file").text(vault_text(&file.name)))
                .child(
                    el("label")
                        .class("workflow-field")
                        .child(el("span").text("Backup password or recovery kit"))
                        .child(shell::enters(
                            el("input")
                                .id("backup-secret")
                                .attr("type", "password")
                                .attr_if("disabled", "", s.writing)
                                .secret_value(&s.backup_secret)
                                .on_secret_input(move |v| Msg::Service(serial, BackupSecret(v))),
                            (!restore).then(|| s.msg(ConfirmBackup)),
                        )),
                );
            if restore {
                form=form.child(el("p").text("Sesame saves a safety copy first, then locks. Unlock with the backup's password."))
                    .child(s.proof_field("backup-proof", "Current master password"));
                if older {
                    form = form
                        .child(
                            el("p").class("workflow-notice danger").text(
                                "This copy is older. Restoring it replaces your newer changes.",
                            ),
                        )
                        .child(
                            s.button(
                                "backup-accept-rollback",
                                if s.accept_rollback {
                                    "Replacement accepted"
                                } else {
                                    "I accept losing newer changes"
                                },
                                "secondary-button",
                                AcceptRollback,
                            )
                            .attr(
                                "aria-pressed",
                                if s.accept_rollback { "true" } else { "false" },
                            ),
                        );
                }
            }
            panel = panel.child(
                form.child(
                    el("div")
                        .class("workflow-actions")
                        .child(s.button("backup-cancel", "Cancel", "text-button", Cancel))
                        .child(
                            s.button(
                                "backup-submit",
                                if restore {
                                    "Replace vault"
                                } else {
                                    "Check backup"
                                },
                                "primary-button",
                                ConfirmBackup,
                            )
                            .attr_if(
                                "disabled",
                                "",
                                s.writing || (older && !s.accept_rollback),
                            ),
                        ),
                ),
            );
        }
        let Some(files) = &data.backups else {
            return workspace(panel.child(notice("Sesame couldn't read your backups folder.")));
        };
        let rows = files.iter().enumerate().map(|(i, file)| {
            let verified = data.verified.as_ref().filter(|v| &v.file == file);
            let name = vault_text(&file.name);
            let summary = if let Some(v) = verified {
                format!("Opens fine · {} inside", quantity(v.logins, "login"))
            } else if file.external {
                name.clone()
            } else {
                format!("{} KB", file.bytes.div_ceil(1024))
            };
            el("article")
                .key(i)
                .child(
                    details("setting-copy", &short_when(&file.when), &summary).attr("title", &name),
                )
                .child(
                    el("div")
                        .class("backup-actions")
                        .children((verified.is_none() || !file.external).then(|| {
                            s.button(
                                &format!("backup-verify-{i}"),
                                if verified.is_some() {
                                    "Check again"
                                } else {
                                    "Check…"
                                },
                                if verified.is_some() {
                                    "text-button"
                                } else {
                                    "secondary-button"
                                },
                                ChooseBackup(i, false),
                            )
                        }))
                        .children(verified.is_some().then(|| {
                            s.button(
                                &format!("backup-restore-{i}"),
                                "Restore…",
                                "secondary-button",
                                ChooseBackup(i, true),
                            )
                        })),
                )
        });
        let copy = backend::ExportFormat::Backup;
        let save = if s.export == Some(copy) {
            self.export_form(copy)
        } else {
            let health = data.desktop.backup_health.as_ref().map_or_else(
                || AT_RISK.to_owned(),
                |h| health_summary(h, data.stamp.revision),
            );
            el("article")
                .child(
                    el("div")
                        .class("setting-copy")
                        .child(el("strong").text("Save a copy"))
                        .child(el("p").id("backup-health").text(health)),
                )
                .child(s.button(
                    "backup-save-copy",
                    "Save…",
                    "secondary-button",
                    BeginExport(copy),
                ))
        };
        let open = s
            .button("backup-open", "Choose…", "secondary-button", PickBackup)
            .attr_if("disabled", "", s.writing || s.backup.is_some());
        workspace(panel.child(backup_groups(rows.collect(), save, open)))
    }
}
