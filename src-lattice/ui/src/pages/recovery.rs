use super::*;
use crate::backend::{HistoryVersion, RecordKind};

fn details(class: &str, title: &str, description: &str) -> El<Msg> {
    el("div")
        .class(class)
        .child(el("strong").child(el("bdi").text(vault_text(title))))
        .child(el("small").child(el("bdi").text(vault_text(description))))
}

fn changes(version: &HistoryVersion, newer: Option<&HistoryVersion>, login: &Login) -> String {
    let fields = [
        (
            "title",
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
    let mut label = match changed.as_slice() {
        [] => return "Saved login".into(),
        [one] => format!("{one} changed"),
        [others @ .., last] => format!("{} and {last} changed", others.join(", ")),
    };
    label[..1].make_ascii_uppercase();
    label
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
            details("history-row-detail", &version.title, &detail).child(
                el("small").text("Restores login details and notes. Your password stays the same."),
            ),
        )
        .child(actions.child(button(&id, "Cancel", toggle)).child(primary(
            &format!("history-restore-{index}"),
            "Restore",
            WorkflowMsg::HistoryRestore(index),
        )))
    } else {
        row.child(details("history-row-detail", summary, &version.timestamp))
            .child(actions.child(symbol(&id, "eye", "Preview version", toggle)))
    }
}

impl Desktop {
    fn stored_versions(&self, view: Page, rows: &[backend::SavedVersion]) -> El<Msg> {
        let state = &self.store.connected;
        let trash = view == Page::Trash;
        let label = if trash {
            "deleted item"
        } else {
            "saved version"
        };
        let mut panel = page(
            view,
            "Preview an item before restoring it.",
            Some(
                el("span")
                    .class("view-count")
                    .text(quantity(rows.len(), label)),
            ),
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
                                "You cannot undo this. Copies in existing backups will remain.",
                            ),
                        )
                        .child(state.proof_input("purge-proof", "Master password"))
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
        if trash && !rows.is_empty() {
            panel = panel.child(el("div").class("workflow-actions").child(state.button(
                "empty-trash",
                "Empty Trash",
                "text-button",
                ServiceAction::Purge(None),
            )));
        }
        if rows.is_empty() {
            panel = panel.child(if trash {
                empty("trash", "Trash is empty", "Deleted items appear here.")
            } else {
                empty(
                    "refresh",
                    "No saved versions yet",
                    "Edit an item to save its previous version.",
                )
            });
        } else {
            let version = |i: usize| {
                let row = &rows[i];
                let selected = state.selection == Some(i);
                let mut actions = el("div").class("history-row-actions");
                let prefix = if trash { "trash" } else { "history" };
                let heading = if trash {
                    row.title.as_str()
                } else if row.restored {
                    "Before restore"
                } else {
                    "Before edit"
                };
                let mut copy = details("history-row-detail", heading, &row.when);
                if selected {
                    actions = actions.child(state.button(
                        "preview-cancel",
                        "Cancel",
                        "secondary-button",
                        ServiceAction::Cancel,
                    ));
                    if let Some(preview) = &state.preview {
                        copy = details("history-row-detail", &preview.title, &preview.detail)
                            .child(el("small").text(if trash {
                                "Return this item to the vault."
                            } else {
                                "This replaces the current item, including any saved password."
                            }));
                        if trash {
                            actions = actions.child(state.button(
                                &format!("trash-purge-{i}"),
                                "Delete permanently",
                                "text-button",
                                ServiceAction::Purge(Some(i)),
                            ));
                        }
                        actions = actions.child(state.button(
                            &format!("{prefix}-restore-{i}"),
                            "Restore",
                            "primary-button",
                            ServiceAction::Restore(i),
                        ));
                    }
                } else {
                    if !row.changed.is_empty() {
                        copy = copy.child(el("small").text(vault_text(&row.changed)));
                    }
                    actions = actions.child(
                        el("button")
                            .class("icon-button")
                            .attr("type", "button")
                            .id(&format!("{prefix}-preview-{i}"))
                            .attr_if("disabled", "", state.writing)
                            .attr("aria-label", "Preview item")
                            .on_click(state.msg(ServiceAction::Preview(i)))
                            .child(icon("eye", 17, 1.8)),
                    );
                }
                el("li")
                    .key(i)
                    .class("history-row")
                    .child(copy)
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
                panel = panel.child(el("ul").class("history-groups utility-list").children(
                    groups.into_iter().map(|indices| {
                        let first = indices[0];
                        let row = &rows[first];
                        let open = !state.history_collapsed
                            && state.history_group.map_or(single, |i| i == first);
                        let kind = row.kind.map_or("Item", |k| k.label());
                        let header = el("button")
                            .class("history-group-header")
                            .attr("type", "button")
                            .id(&format!("history-group-{first}"))
                            .attr("aria-expanded", if open { "true" } else { "false" })
                            .attr_if("disabled", "", state.writing)
                            .on_click(state.msg(ServiceAction::HistoryGroup(first, !open)))
                            .child(el("span").class("item-symbol").child(icon(
                                row.kind.map_or("refresh", |k| k.icon()),
                                20,
                                1.8,
                            )))
                            .child(details(
                                "history-row-detail",
                                &row.title,
                                &format!("{kind} · {}", quantity(indices.len(), "saved version")),
                            ))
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
                    }),
                ));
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
                    "This preview cannot read previous versions from this vault."
                } else {
                    "Edit a login to keep its previous details here."
                },
            )));
        }
        let panel = page(
            Page::History,
            "Preview a previous version before restoring it.",
            Some(
                el("span")
                    .class("view-count")
                    .text(quantity(count, "saved version")),
            ),
        )
        .children(state.history_notice.as_deref().map(notice));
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
                .child(
                    el("span")
                        .class("item-symbol")
                        .child(icon(login.kind.icon(), 20, 1.8)),
                )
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
                    "This preview cannot read deleted items from this vault."
                } else {
                    "Deleted items appear here until you restore or permanently delete them."
                },
            )));
        }
        let panel = page(
            Page::Trash,
            "Preview an item before restoring it.",
            state
                .trash_confirm_empty
                .is_none()
                .then(|| button("trash-empty", "Empty trash", WorkflowMsg::TrashRequestEmpty)),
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
                                .child(primary(
                                    "trash-confirm-empty",
                                    "Empty trash",
                                    WorkflowMsg::TrashConfirmEmpty,
                                )),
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
                                .child(primary(
                                    &format!("trash-confirm-purge-{i}"),
                                    "Delete forever",
                                    WorkflowMsg::TrashConfirmPurge,
                                ))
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
                                actions.child(symbol(
                                    &format!("trash-preview-{i}"),
                                    "eye",
                                    "Preview item",
                                    WorkflowMsg::TrashPreview(Some(i)),
                                ))
                            };
                            actions.child(symbol(
                                &format!("trash-purge-{i}"),
                                "trash",
                                "Delete forever",
                                WorkflowMsg::TrashRequestPurge(i),
                            ))
                        };
                        let detail = if purge {
                            "You cannot undo this."
                        } else if preview && !login.username.is_empty() {
                            &login.username
                        } else {
                            login.kind.label()
                        };
                        el("li")
                            .class("trash-row")
                            .key(i)
                            .child(el("span").class("item-symbol").child(icon(
                                login.kind.icon(),
                                20,
                                1.8,
                            )))
                            .child(if preview {
                                details("trash-row-detail", &login.title, detail)
                            } else {
                                el("div")
                                    .class("trash-row-detail")
                                    .child(el("strong").text(format!(
                                        "Deleted {}",
                                        login.kind.label().to_lowercase()
                                    )))
                                    .children(purge.then(|| el("small").text(detail)))
                            })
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
                "This preview cannot save or restore backups for this vault.",
            )));
        }
        let state = &self.workflows;
        let mut panel = page(
            Page::Backups,
            "Snapshots stay in memory while this demo is open.",
            None,
        )
        .children(state.backup_notice.as_deref().map(notice));
        if let Some(id) = &state.backup_restore_id {
            let older = state
                .backups
                .iter()
                .any(|b| &b.id == id && self.backup_needs_confirmation(b));
            panel = panel.child(
                el("div")
                    .class("workflow-confirm")
                    .child(el("strong").text(format!("Replace the current items with {id}?")))
                    .children(older.then(|| {
                        button(
                            "backup-accept-rollback",
                            if state.backup_rollback_accepted {
                                "Older snapshot accepted"
                            } else {
                                "Allow this older snapshot"
                            },
                            WorkflowMsg::BackupAcceptRollback,
                        )
                        .attr(
                            "aria-pressed",
                            if state.backup_rollback_accepted {
                                "true"
                            } else {
                                "false"
                            },
                        )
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
                                "Restore snapshot",
                                WorkflowMsg::BackupConfirmRestore,
                            )),
                    ),
            );
            return workspace(panel);
        }
        let list = el("div")
            .class("backup-list utility-list")
            .child(
                el("article")
                    .child(icon("folder", 21, 1.8))
                    .child(setting(
                        "Save a snapshot",
                        "Keep a copy of your current demo items.",
                    ))
                    .child(primary(
                        "backup-create",
                        "Save snapshot",
                        WorkflowMsg::BackupCreate,
                    )),
            )
            .children(state.backups.iter().map(|b| {
                let id = &b.id;
                let label = format!(
                    "{} · {}",
                    quantity(b.item_count, "item"),
                    if b.verified {
                        "Verified"
                    } else {
                        "Verification failed"
                    }
                );
                el("article")
                    .key(id.as_str())
                    .child(icon(
                        if b.verified { "shield" } else { "shield-alert" },
                        21,
                        1.8,
                    ))
                    .child(setting(id, &label))
                    .child(
                        el("div")
                            .class("workflow-actions")
                            .child(button(
                                &format!("backup-verify-{id}"),
                                "Verify",
                                WorkflowMsg::BackupVerify(id.clone()),
                            ))
                            .child(
                                button(
                                    &format!("backup-restore-{id}"),
                                    "Restore",
                                    WorkflowMsg::BackupRequestRestore(id.clone()),
                                )
                                .attr_if(
                                    "disabled",
                                    "",
                                    !b.verified,
                                ),
                            ),
                    )
            }));
        workspace(panel.child(list))
    }
}

impl Desktop {
    fn local_backups_view(&self, data: &backend::Services) -> El<Msg> {
        use ServiceAction::*;
        let s = &self.store.connected;
        let serial = s.serial;
        let mut panel = page(
            Page::Backups,
            "Save an encrypted copy in the backups folder beside your vault.",
            Some(s.button("backup-create", "Create backup", "primary-button", Backup)),
        )
        .child(s.status(self.store.refresh_required));
        if let Some((exported, verified)) = data.desktop.backup_health {
            let summary = match (exported, verified) {
                (Some(rev), Some(checked)) if rev == checked && rev == data.stamp.revision => {
                    format!("You exported and verified the current revision, {rev}.")
                }
                (Some(rev), Some(checked)) if rev == checked => format!(
                    "You verified revision {rev}. Export a new copy to include recent changes."
                ),
                (Some(rev), _) => {
                    format!("You exported revision {rev}. Choose that file to verify it.")
                }
                _ => "Save a copy on another device with Export in Settings.".to_owned(),
            };
            panel = panel.child(el("p").class("workflow-notice").text(summary));
        }
        if s.backup.is_none() {
            panel = panel.child(s.button(
                "backup-open",
                "Choose a backup file",
                "secondary-button",
                PickBackup,
            ));
        }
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
                    "Verify this backup"
                }))
                .child(el("p").text(format!("{} · {} KB", file.when, file.bytes.div_ceil(1024))))
                .child(
                    el("label")
                        .class("workflow-field")
                        .child(el("span").text("Backup password or recovery kit"))
                        .child(
                            el("input")
                                .id("backup-secret")
                                .attr("type", "password")
                                .attr_if("disabled", "", s.writing)
                                .secret_value(&s.backup_secret)
                                .on_secret_input(move |v| Msg::Service(serial, BackupSecret(v))),
                        ),
                );
            if restore {
                form=form.child(el("p").text("Sesame will save a safety copy, replace the current vault and lock it. Unlock with the password for the backup."))
                    .child(el("label").class("workflow-field").child(el("span").text("Current master password")).child(s.proof_input("backup-proof","Current master password")));
                if older {
                    form = form
                        .child(el("p").class("workflow-notice danger").text(
                            "This copy is older. Restoring it will replace your newer changes.",
                        ))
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
                        .child(
                            s.button(
                                "backup-submit",
                                if restore {
                                    "Replace vault"
                                } else {
                                    "Verify backup"
                                },
                                "primary-button",
                                ConfirmBackup,
                            )
                            .attr_if(
                                "disabled",
                                "",
                                s.writing || (older && !s.accept_rollback),
                            ),
                        )
                        .child(s.button("backup-cancel", "Cancel", "text-button", Cancel)),
                ),
            );
        }
        let Some(files) = &data.backups else {
            return workspace(panel.child(notice("Sesame couldn't read your backups folder.")));
        };
        if files.is_empty() {
            return workspace(panel.child(empty(
                "archive",
                "No backups yet",
                "Create a backup to save a copy of this vault.",
            )));
        }
        workspace(
            panel.child(
                el("div")
                    .class("settings-list")
                    .children(files.iter().enumerate().map(|(i, file)| {
                        let verified = data.verified.as_ref().filter(|v| &v.file == file);
                        let summary = if let Some(v) = verified {
                            format!(
                                "Verified · {} · Revision {}",
                                quantity(v.logins, "login"),
                                v.revision
                            )
                        } else {
                            format!(
                                "{} KB · {}",
                                file.bytes.div_ceil(1024),
                                vault_text(&file.name)
                            )
                        };
                        el("article")
                            .key(i)
                            .child(details("setting-copy", &file.when, &summary))
                            .children((!file.external || verified.is_none()).then(|| {
                                s.button(
                                    &format!("backup-verify-{i}"),
                                    "Verify",
                                    "text-button",
                                    ChooseBackup(i, false),
                                )
                            }))
                            .children(verified.map(|_| {
                                s.button(
                                    &format!("backup-restore-{i}"),
                                    "Restore…",
                                    "secondary-button",
                                    ChooseBackup(i, true),
                                )
                            }))
                    })),
            ),
        )
    }
}
