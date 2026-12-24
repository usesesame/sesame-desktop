use super::*;
use crate::{pages::setting, settings::switch};

fn group(title: &str, rows: El<Msg>) -> El<Msg> {
    el("section")
        .class("settings-group")
        .child(el("h3").text(title))
        .child(rows)
}

fn action(id: &str, title: &str, class: &str, msg: IntegrationMsg) -> El<Msg> {
    el("button")
        .id(id)
        .attr("type", "button")
        .class(class)
        .on_click(imsg(msg))
        .text(title)
}

fn field(id: &str, label: &str, input: El<Msg>) -> El<Msg> {
    el("div")
        .class("workflow-field")
        .child(el("label").attr("for", id).text(label))
        .child(input.id(id))
}

fn shortcut_list() -> El<Msg> {
    let bindings = [
        ("Lock the vault", "Ctrl L"),
        ("Search within the current vault filters", "Ctrl F"),
        ("Search every item", "Ctrl K"),
        ("Search every item when no field is focused", "/"),
        ("Jump to the search results", "Ctrl J"),
        ("Add a login", "Ctrl N"),
        ("Edit the selected item", "Ctrl E"),
        ("Close the detail view or clear the search", "Esc"),
        (
            "Copy the password, or the first hidden field of any other kind of item",
            "Ctrl C",
        ),
        ("Copy the username", "Ctrl Shift C"),
        ("Copy the one-time code", "Ctrl T"),
        ("Open the selected login's site", "Ctrl O"),
        ("Run the second action in quick access", "Shift Enter"),
    ];
    el("article").child(
        el("div")
            .class("setting-copy")
            .child(el("strong").text("Keyboard shortcuts"))
            .child(
                el("dl")
                    .class("shortcut-list")
                    .children(bindings.into_iter().map(|(label, keys)| {
                        el("div").child(el("dt").text(label)).child(
                            el("dd").children(keys.split_whitespace().map(|k| el("kbd").text(k))),
                        )
                    })),
            ),
    )
}

fn notice(text: &str, error: bool) -> El<Msg> {
    el("p")
        .class("workflow-notice")
        .class_if("danger", error)
        .attr("role", if error { "alert" } else { "status" })
        .text(text)
}

fn token_help(provider: backend::Provider) -> &'static str {
    match provider {
        backend::Provider::Addy => {
            "Create an API key in your addy.io account under Settings, then API Keys."
        }
        backend::Provider::SimpleLogin => {
            "Create an API key in your SimpleLogin account under API Keys."
        }
    }
}

fn pressed_shortcut(event: &latticeui::platform::KeyEvent) -> Option<String> {
    let held = event.modifiers;
    if !held.ctrl && !held.alt {
        return None;
    }
    let key = match event.key {
        Key::Char(key) if key.is_ascii_alphanumeric() => key.to_ascii_uppercase().to_string(),
        Key::F10 => "F10".into(),
        _ => return None,
    };
    let names = [
        (held.ctrl, "Ctrl"),
        (held.alt, "Alt"),
        (held.shift, "Shift"),
    ];
    let mut keys: Vec<&str> = names
        .into_iter()
        .filter_map(|(on, name)| on.then_some(name))
        .collect();
    keys.push(&key);
    Some(keys.join("+"))
}

impl Desktop {
    pub(crate) fn desktop_preferences(&self, mut groups: El<Msg>) -> El<Msg> {
        let shell = &self.integrations.shell;
        let caps = self
            .shell_host
            .as_ref()
            .filter(|h| h.registers_in_background())
            .map(|h| h.capabilities());
        let attached = self.store.backed_by_vault();
        let always_minimized = self
            .shell_host
            .as_ref()
            .is_some_and(|host| host.always_starts_minimized());
        let unavailable = attached && caps.is_none_or(|c| !c.autostart);
        let no_shortcut = attached && caps.is_none_or(|c| !c.global_shortcuts);
        let no_tray = attached && caps.is_none_or(|c| !c.system_tray);
        let mut settings = el("div").class("settings-list");
        for (id, title, description, active, message) in [
            (
                "shell-toggle-tray",
                "Keep Sesame in the tray",
                if no_tray {
                    "The system tray is unavailable."
                } else if attached {
                    "Closing the window keeps Sesame running. Turn off to quit on close."
                } else {
                    "Closing this window still quits the preview."
                },
                shell.tray_enabled,
                IntegrationMsg::ShellToggleTray,
            ),
            (
                "shell-toggle-autostart",
                "Start at sign-in",
                if unavailable {
                    "Startup settings are unavailable for this vault."
                } else if always_minimized && !shell.tray_enabled {
                    "Opens minimized when you sign in. The vault stays locked until you unlock it."
                } else if always_minimized {
                    "Opens in the tray when you sign in. The vault stays locked until you unlock it."
                } else if self.shell_host.is_some() {
                    "Open Sesame when you sign in to your desktop."
                } else {
                    "You can try the startup options here without changing your desktop."
                },
                shell.autostart_enabled,
                IntegrationMsg::ShellToggleAutostart,
            ),
            (
                "shell-toggle-minimized",
                "Start minimized",
                if self.shell_host.is_some() {
                    "Keep the window hidden when Sesame starts."
                } else {
                    "Preview a minimized start."
                },
                shell.start_minimized,
                IntegrationMsg::ShellToggleMinimized,
            ),
        ] {
            if id == "shell-toggle-minimized" && (always_minimized || !shell.autostart_enabled) {
                continue;
            }
            settings = settings.child(
                el("article")
                    .key(id)
                    .child(setting(title, description))
                    .child(switch(id, title, active, imsg(message)).attr_if(
                        "disabled",
                        "",
                        if id == "shell-toggle-tray" {
                            no_tray || shell.registration_pending
                        } else {
                            unavailable
                        },
                    )),
            );
        }
        let shortcut = if shell.shortcut_editing {
            el("div")
                .class("workflow-form")
                .child(field(
                    "shell-shortcut-input",
                    "Quick access shortcut",
                    el("input")
                        .attr("type", "text")
                        .attr("value", &shell.shortcut_input)
                        .attr("placeholder", "Press the keys you want")
                        .on_key(|event| match event.key {
                            _ if event.pressed
                                && !event.repeat
                                && pressed_shortcut(event).is_some() =>
                            {
                                pressed_shortcut(event)
                                    .map(|keys| imsg(IntegrationMsg::ShellShortcutInput(keys)))
                            }
                            Key::Enter => Some(imsg(IntegrationMsg::ShellApplyShortcut)),
                            Key::Escape => Some(imsg(IntegrationMsg::ShellEditShortcut(false))),
                            _ => None,
                        })
                        .on_input(|v| imsg(IntegrationMsg::ShellShortcutInput(v))),
                ))
                .child(
                    el("div")
                        .class("workflow-actions")
                        .child(action(
                            "shell-cancel-shortcut",
                            "Cancel",
                            "text-button",
                            IntegrationMsg::ShellEditShortcut(false),
                        ))
                        .child(action(
                            "shell-apply-shortcut",
                            "Save shortcut",
                            "primary-button",
                            IntegrationMsg::ShellApplyShortcut,
                        )),
                )
        } else {
            setting(
                "Quick access shortcut",
                if no_shortcut {
                    "Quick access is unavailable for this vault."
                } else if self.shell_host.is_some() {
                    "Opens quick access from anywhere, even while Sesame is in the tray."
                } else {
                    "Try a shortcut without registering it on your desktop."
                },
            )
        };
        if let Some(message) = &shell.notice {
            groups = groups.child(notice(message, false));
        }
        if let Some(message) = shell.shortcut_error {
            groups = groups.child(notice(message, true));
        }
        groups.child(group("This app", settings)).child(group(
            "Shortcuts",
            el("div")
                .class("settings-list")
                .child(
                    el("article")
                        .child(shortcut)
                        .children((!shell.shortcut_editing).then(|| {
                            action(
                                "shell-edit-shortcut",
                                &shell.quick_access_shortcut.replace('+', " + "),
                                "text-button",
                                IntegrationMsg::ShellEditShortcut(true),
                            )
                            .attr("title", "Change quick access shortcut")
                            .attr_if(
                                "disabled",
                                "",
                                no_shortcut || shell.registration_pending,
                            )
                        })),
                )
                .child(shortcut_list()),
        ))
    }

    fn alias_setup(&self) -> El<Msg> {
        let aliases = &self.integrations.aliases;
        let fields = el("div")
            .class("workflow-form-row")
            .children((!aliases.configured).then(|| {
                field(
                    "alias-provider",
                    "Provider",
                    el("input")
                        .attr("type", "text")
                        .attr("value", &aliases.provider)
                        .on_input(|v| imsg(IntegrationMsg::AliasProvider(v))),
                )
            }))
            .children((!aliases.configured).then(|| {
                field(
                    "alias-endpoint",
                    "Endpoint URL",
                    el("input")
                        .attr("type", "text")
                        .attr("value", &aliases.endpoint)
                        .on_input(|v| imsg(IntegrationMsg::AliasEndpoint(v))),
                )
            }))
            .child(field(
                "alias-token",
                "API token",
                el("input")
                    .attr("type", "password")
                    .secret_value(&aliases.token_input)
                    .on_secret_input(|v| imsg(IntegrationMsg::AliasToken(v))),
            ));
        el("article").child(
            el("div").class("workflow-form").child(fields).child(
                el("div")
                    .class("workflow-actions")
                    .child(action(
                        "alias-cancel",
                        "Cancel",
                        "text-button",
                        IntegrationMsg::AliasSetup(false),
                    ))
                    .child(action(
                        "alias-save",
                        "Save alias settings",
                        "primary-button",
                        IntegrationMsg::AliasSave,
                    )),
            ),
        )
    }

    fn aliases_list(&self) -> El<Msg> {
        let aliases = &self.integrations.aliases;
        let unavailable = self.store.backed_by_vault();
        let title = "Create aliases from the login editor";
        let hint = if unavailable {
            "Email aliases are unavailable for this vault."
        } else if aliases.configured {
            &aliases.provider
        } else {
            "Preview forwarding addresses with a fictional API token for addy.io or SimpleLogin."
        };
        let toggle = if aliases.configured {
            switch(
                "alias-remove",
                title,
                true,
                imsg(IntegrationMsg::AliasRemove),
            )
        } else {
            switch(
                "alias-toggle",
                title,
                aliases.editing,
                imsg(IntegrationMsg::AliasSetup(!aliases.editing)),
            )
        };
        let mut list = el("div").class("settings-list").child(
            el("article")
                .child(setting(title, hint))
                .children((aliases.configured && !aliases.editing).then(|| {
                    action(
                        "alias-replace",
                        "Replace token",
                        "text-button",
                        IntegrationMsg::AliasSetup(true),
                    )
                }))
                .child(toggle.attr_if("disabled", "", unavailable)),
        );
        if aliases.editing {
            list = list.child(self.alias_setup());
        } else if aliases.configured {
            list = list
                .child(
                    el("article").child(
                        el("div").class("workflow-form").child(
                            el("div")
                                .class("workflow-form-row")
                                .child(field(
                                    "alias-draft-label",
                                    "New alias label",
                                    el("input")
                                        .attr("type", "text")
                                        .attr("value", &aliases.draft_label)
                                        .on_input(|v| imsg(IntegrationMsg::AliasDraftLabel(v))),
                                ))
                                .child(action(
                                    "alias-create",
                                    "Create alias",
                                    "secondary-button",
                                    IntegrationMsg::AliasCreate,
                                )),
                        ),
                    ),
                )
                .children(
                    aliases
                        .created_aliases
                        .iter()
                        .map(|addr| el("article").child(el("p").text(addr))),
                );
        }
        list
    }

    fn terminal_list(&self) -> El<Msg> {
        let term = &self.integrations.terminal;
        let unavailable = self.store.backed_by_vault();
        let status = if unavailable {
            "Unavailable"
        } else if term.enabled {
            "Preview"
        } else {
            "Off"
        };
        let description = if unavailable {
            "Terminal requests are unavailable for this vault."
        } else {
            "Preview how Sesame asks for permission when a terminal requests a login or a one-time code."
        };
        let options = action(
            "terminal-toggle",
            status,
            "status-pill neutral terminal-options",
            IntegrationMsg::TerminalOptions,
        )
        .attr_if("disabled", "", unavailable)
        .attr("aria-label", &format!("Command line options, {status}"))
        .attr("aria-expanded", &term.options.to_string())
        .child(icon("chevron-down", 14, 1.8));
        let mut list = el("div").class("settings-list").child(
            el("article")
                .child(setting("Command line tool", description))
                .child(options),
        );
        if unavailable {
            return list;
        }
        if term.options {
            list = list
                .child(
                    el("article")
                        .child(setting(
                            "Allow terminal requests",
                            "Ask before sharing a field with a terminal.",
                        ))
                        .child(switch(
                            "terminal-enabled",
                            "Allow terminal requests",
                            term.enabled,
                            imsg(IntegrationMsg::TerminalToggle),
                        )),
                )
                .child(
                    el("article")
                        .child(setting(
                            "Clear clipboard",
                            "Choose how long copied fields stay on the clipboard.",
                        ))
                        .child(el("div").class("workflow-actions").children(
                            [15, 30, 60].into_iter().map(|secs| {
                                action(
                                    &format!("terminal-clip-{secs}"),
                                    &format!("{secs} s"),
                                    "workflow-tab",
                                    IntegrationMsg::TerminalClipboardSecs(secs),
                                )
                                .attr(
                                    "aria-pressed",
                                    &(term.clipboard_clear_secs == secs).to_string(),
                                )
                                .class_if("active", term.clipboard_clear_secs == secs)
                            }),
                        )),
                );
            if term.enabled {
                list = list.child(
                    el("article")
                        .child(setting(
                            "Sample request",
                            "Try approving or declining a request for a fictional login.",
                        ))
                        .child(action(
                            "terminal-example",
                            "Try request",
                            "secondary-button",
                            IntegrationMsg::TerminalEnqueue(
                                "sesame get studio".into(),
                                "Studio".into(),
                            ),
                        )),
                );
            }
        }
        let empty = term.permissions.is_empty();
        list.child(el("article").child(setting(
            "Sample approvals",
            if !term.enabled {
                "Terminal requests are off."
            } else if empty {
                "No sample requests have been approved."
            } else {
                "These sample approvals never skip a prompt."
            },
        )))
        .children(term.permissions.iter().map(|perm| {
            el("article")
                .key(perm.id.clone())
                .child(setting(&perm.label, &perm.scope))
                .child(action(
                    &format!("terminal-revoke-{}", perm.id),
                    "Remove",
                    "text-button",
                    IntegrationMsg::TerminalRevokePermission(perm.id.clone()),
                ))
        }))
        .child(el("article").child(setting(
            "Answered without asking",
            "None since Sesame was unlocked.",
        )))
        .child(
            el("article")
                .child(setting(
                    "Forget sample approvals",
                    "Remove all approvals from this list.",
                ))
                .child(
                    action(
                        "terminal-forget-all",
                        "Forget",
                        "secondary-button",
                        IntegrationMsg::TerminalForgetAll,
                    )
                    .attr_if("disabled", "", empty),
                ),
        )
    }

    pub(super) fn connected_sync(&self, data: &backend::Services) -> El<Msg> {
        use ServiceAction::*;
        use backend::SyncAction::*;
        let s = &self.store.connected;
        let serial = s.serial;
        let mut panel = el("div")
            .class("settings-groups")
            .child(s.status(self.store.refresh_required));
        let Some(info) = &data.desktop.sync else {
            return panel
                .child(el("p").text("Sesame could not read this profile's Sync settings."))
                .child(s.button("sync-refresh", "Refresh", "secondary-button", Refresh));
        };
        if let Some(message) = &info.problem {
            panel = panel.child(el("p").class("workflow-notice danger").text(message));
        }
        if let Some(action) = s.sync_form {
            let (title, detail, submit) = match action {
                RemoveDevice(_) => (
                    "Remove a device",
                    "The device will lose access to future changes. Keep the replacement recovery kit safe before Sesame removes the device.",
                    "Prepare replacement kit",
                ),
                RotateKey => (
                    "Change the vault key",
                    "Every device will need the new vault key. Keep your current recovery kit until the change finishes.",
                    "Prepare replacement kit",
                ),
                UpgradeKey => (
                    "Upgrade this device",
                    "Update the device key used to receive future vault keys.",
                    "Upgrade device key",
                ),
                TakeKey => (
                    "Get the new vault key",
                    "Save the new recovery kit after this device receives its key.",
                    "Get new key",
                ),
                RecheckHistory => (
                    "Check histories again",
                    "This clears the saved warning on this device. Compare your devices before continuing. Sesame will stop again if their histories disagree.",
                    "Clear warning",
                ),
                StopJoining => (
                    "Stop joining",
                    "Sesame will forget the pending join here. If your other device approved this one, remove it there too.",
                    "Stop joining",
                ),
                TurnOff => (
                    "Turn Sync off on this device",
                    "Sesame forgets its Sync keys here and keeps your local vault.",
                    "Turn Sync off",
                ),
                ResetRemote if info.older_keys => (
                    "Set Sync up again",
                    "This deletes the synced copy on the server and keeps your local vault. If another device already did this, turn Sync off here instead.",
                    "Delete and start again",
                ),
                ResetRemote => (
                    "Delete the synced vault",
                    "This deletes the server copy for every device. Local copies stay on their devices.",
                    "Continue",
                ),
                RestoreCopy(_) => (
                    "Restore a Sync copy",
                    "This replaces the local items. Check the revision and item count before continuing.",
                    "Restore copy",
                ),
                Join => (
                    "Join a synced vault",
                    "This replaces the items on this device with the synced vault. Sesame backs up the current items first. Keep this window open and save your new recovery kit.",
                    "Replace local items and join",
                ),
                AddDevice | AddOlderDevice => (
                    "Add a device",
                    "Enter your master password to show a short lived code. Type it on the device you want to add, then confirm the device here.",
                    "Show code",
                ),
                Create => (
                    "Set up Sync",
                    "This creates a synced vault for this device. Use Sync now to transfer changes.",
                    "Set up Sync",
                ),
                Leave => (
                    "Leave Sync",
                    "This device will leave the synced vault. Your local copy stays here.",
                    "Leave Sync",
                ),
                _ => return panel,
            };
            let mut form = el("div")
                .class("workflow-form")
                .child(el("p").class("workflow-meta").text(detail));
            match action {
                RemoveDevice(index) => {
                    let Some(device) = info
                        .devices
                        .iter()
                        .find(|d| d.index == index && !d.local && d.approved)
                    else {
                        return panel;
                    };
                    form = form
                        .child(el("strong").text(vault_text(&device.label)))
                        .child(el("p").class("workflow-meta").text(format!(
                            "Device {} · {}",
                            index,
                            vault_text(&device.id)
                        )));
                }
                RestoreCopy(index) => {
                    let Some(copy) = info.copies.as_ref().and_then(|rows| rows.get(index)) else {
                        return panel;
                    };
                    form = form.child(el("strong").text(vault_text(&copy.description)));
                }
                _ => {}
            }
            if matches!(action, Create | Join) {
                if action == Join && !info.resume_join {
                    form = form.child(field(
                        "sync-code",
                        "Code from your other device",
                        el("input")
                            .attr("type", "password")
                            .secret_value(&s.sync_code)
                            .on_secret_input(move |value| Msg::Service(serial, SyncCode(value))),
                    ));
                }
                form = form.child(field(
                    "sync-label",
                    "Device name",
                    el("input")
                        .attr("value", &s.sync_label)
                        .on_input(move |v| Msg::Service(serial, SyncLabel(v))),
                ));
            }
            if s.older_refused {
                let allowed = action == AddOlderDevice;
                form = form.child(
                    el("div")
                        .class("workflow-form-row setting-row")
                        .child(setting(
                            "Allow the older key exchange",
                            "Only for a device that can't be updated.",
                        ))
                        .child(switch(
                            "sync-allow-older",
                            "Allow the older key exchange",
                            allowed,
                            s.msg(AllowOlder(!allowed)),
                        )),
                );
            }
            form = form
                .child(s.proof_input("sync-proof", "Master password"))
                .child(
                    el("div")
                        .class("workflow-actions")
                        .child(s.button("sync-cancel", "Cancel", "text-button", Cancel))
                        .child(s.button(
                            "sync-submit",
                            submit,
                            "primary-button",
                            SubmitSync(action),
                        )),
                );
            return panel.child(group(title, form));
        }
        {
            let mut copies = el("div").class("settings-list").child(
                el("article")
                    .child(setting(
                        "Recovery copies",
                        "Open local copies saved before a join or conflict resolution.",
                    ))
                    .child(s.button(
                        "sync-copies",
                        "Show copies",
                        "text-button",
                        SubmitSync(ListCopies),
                    )),
            );
            if let Some(items) = &info.copies {
                if items.is_empty() {
                    copies = copies.child(
                        el("article").child(el("p").text("No recovery copies are available.")),
                    );
                }
                copies = copies.children(items.iter().enumerate().map(|(index, item)| {
                    el("article")
                        .child(el("span").text(vault_text(&item.description)))
                        .child(
                            s.button(
                                &format!("sync-copy-{index}"),
                                "Restore",
                                "secondary-button",
                                SyncForm(RestoreCopy(index)),
                            )
                            .attr_if(
                                "disabled",
                                "",
                                info.rollback.is_some(),
                            ),
                        )
                }));
            }
            if info.copies.is_some() || info.linked.is_none() {
                panel = panel.child(group("Recovery", copies));
            }
        }
        let Some(device) = &info.linked else {
            return panel.child(group(
                "Sync",
                el("div").class("settings-list").child(
                    el("article")
                        .child(setting(
                            "Link this desktop",
                            "Connect a Sesame account or your own server to use Sync.",
                        ))
                        .child(
                            el("button")
                                .id("sync-open-account")
                                .attr("type", "button")
                                .class("primary-button")
                                .on_click(Msg::Workflow(WorkflowMsg::SelectSettingsTab(
                                    workflows::SettingsTab::Account,
                                )))
                                .text("Open Account"),
                        ),
                ),
            ));
        };
        let mut rows = el("div").class("settings-list");
        if let Some(reason) = info.forget {
            rows = rows.child(
                el("article")
                    .child(setting("Sync is stopped here", reason))
                    .child(
                        el("div")
                            .class("workflow-actions")
                            .children(info.older_keys.then(|| {
                                s.button(
                                    "sync-again",
                                    "Set Sync up again",
                                    "secondary-button",
                                    SyncForm(ResetRemote),
                                )
                            }))
                            .child(s.button(
                                "sync-forget",
                                "Turn Sync off here",
                                "secondary-button",
                                SyncForm(TurnOff),
                            )),
                    ),
            );
        } else if info.enrolled || info.pairing {
            let status = if info.pairing {
                "Waiting for approval".to_string()
            } else if info.unsynced {
                format!("Local changes since revision {}", info.revision)
            } else {
                format!("Last synced revision {}", info.revision)
            };
            rows = rows
                .child(
                    el("article")
                        .child(setting(&vault_text(device), &status))
                        .children(info.enrolled.then(|| {
                            if info.conflict.is_some() {
                                s.button(
                                    "sync-resolve",
                                    "Compare copies",
                                    "primary-button",
                                    SubmitSync(Resolve),
                                )
                            } else {
                                s.button("sync-run", "Sync now", "primary-button", SubmitSync(Run))
                            }
                            .attr_if(
                                "disabled",
                                "",
                                info.rollback.is_some(),
                            )
                        })),
                )
                .child(
                    el("article")
                        .child(setting(
                            "Devices",
                            "Check which devices can access this vault.",
                        ))
                        .child(s.button(
                            "sync-devices",
                            "Refresh devices",
                            "secondary-button",
                            SubmitSync(Devices),
                        )),
                )
                .children(info.enrolled.then(|| {
                    el("article")
                        .child(setting(
                            "Add a device",
                            "Pair another device with this vault.",
                        ))
                        .child(
                            s.button(
                                "sync-add",
                                "Add a device",
                                "secondary-button",
                                SyncForm(AddDevice),
                            )
                            .attr_if(
                                "disabled",
                                "",
                                info.rollback.is_some(),
                            ),
                        )
                }))
                .children(info.devices.iter().map(|device| {
                    let key = if device.upgraded {
                        "newer key"
                    } else {
                        "older key"
                    };
                    let status = if !device.approved {
                        "Removed"
                    } else if device.local {
                        "This device"
                    } else {
                        "Approved"
                    };
                    let mut row = el("article").key(device.index).child(setting(
                        &vault_text(&device.label),
                        &format!("{status}, {key} · Device {}", device.index),
                    ));
                    if device.approved
                        && info.verified_devices
                        && !info.needs_key
                        && !info.fork
                        && info.rollback.is_none()
                    {
                        if !device.local {
                            row = row.child(s.button(
                                &format!("remove-device-{}", device.index),
                                "Remove",
                                "text-button",
                                SyncForm(RemoveDevice(device.index)),
                            ));
                        } else if !device.upgraded {
                            row = row.child(s.button(
                                "upgrade-device",
                                "Upgrade key",
                                "secondary-button",
                                SyncForm(UpgradeKey),
                            ));
                        }
                    }
                    row
                }))
                .children(info.pairing.then(|| {
                    el("article")
                        .child(setting(
                            "Pending device",
                            "Clear the local pairing if you no longer want to join.",
                        ))
                        .child(s.button(
                            "sync-cancel-join",
                            "Stop joining",
                            "text-button",
                            SyncForm(StopJoining),
                        ))
                }))
                .children(info.fork.then(|| {
                    el("article")
                        .child(setting(
                            "History warning",
                            "Resolve the discrepancy before you resume Sync.",
                        ))
                        .child(s.button(
                            "sync-recheck",
                            "Check again",
                            "secondary-button",
                            SyncForm(RecheckHistory),
                        ))
                }))
                .children((info.verified_devices && info.needs_key).then(|| {
                    el("article")
                        .child(setting(
                            "New vault key",
                            "Another device changed the vault key.",
                        ))
                        .child(s.button(
                            "sync-take",
                            "Get new key",
                            "secondary-button",
                            SyncForm(TakeKey),
                        ))
                }))
                .children(
                    (info.verified_devices
                        && !info.needs_key
                        && !info.devices.is_empty()
                        && info.devices.iter().all(|d| !d.approved || d.upgraded))
                    .then(|| {
                        el("article")
                            .child(setting(
                                "Vault key",
                                "Replace the vault key and recovery kit for this vault.",
                            ))
                            .child(s.button(
                                "sync-rotate",
                                "Change key",
                                "secondary-button",
                                SyncForm(RotateKey),
                            ))
                    }),
                )
                .children((info.enrolled && !info.fork).then(|| {
                    el("article")
                        .child(setting(
                            "Delete the synced vault",
                            "Remove the server copy for every device.",
                        ))
                        .child(
                            s.button(
                                "sync-delete",
                                "Delete synced vault",
                                "text-button",
                                SyncForm(ResetRemote),
                            )
                            .attr_if(
                                "disabled",
                                "",
                                info.rollback.is_some(),
                            ),
                        )
                }))
                .children(info.enrolled.then(|| {
                    el("article")
                        .child(setting(
                            "Leave Sync",
                            "Sync any local changes before leaving.",
                        ))
                        .child(
                            s.button("sync-leave", "Leave Sync", "text-button", SyncForm(Leave))
                                .attr_if("disabled", "", info.unsynced || info.rollback.is_some()),
                        )
                }));
        } else if !info.holds_records {
            rows = rows.child(
                el("article")
                    .child(setting(
                        "Set up Sync",
                        "Create a synced copy of this vault.",
                    ))
                    .child(s.button(
                        "sync-create",
                        "Set up Sync",
                        "primary-button",
                        SyncForm(Create),
                    )),
            );
        }
        if !info.enrolled && info.forget.is_none() {
            rows = rows.child(
                el("article")
                    .child(setting(
                        "Join a synced vault",
                        "Use a code from a device that already has this vault.",
                    ))
                    .child(
                        s.button(
                            "sync-join",
                            if info.resume_join {
                                "Continue joining"
                            } else {
                                "Join vault"
                            },
                            "secondary-button",
                            SyncForm(Join),
                        )
                        .attr_if("disabled", "", info.rollback.is_some()),
                    ),
            );
        }
        if info.copies.is_none() {
            rows = rows.child(
                el("article")
                    .child(setting(
                        "Recovery copies",
                        "See local copies saved during Sync.",
                    ))
                    .child(s.button(
                        "sync-copies",
                        "Show copies",
                        "text-button",
                        SubmitSync(ListCopies),
                    )),
            );
        }
        rows = rows
            .children(
                info.checks
                    .iter()
                    .enumerate()
                    .map(|(index, line)| el("article").key(index).child(el("p").text(line))),
            )
            .child(el("article").child(setting(
                "Not independently reviewed",
                "Sync has not had an independent security review. Keep backups while you use it.",
            )));
        panel.child(group("Sync", rows))
    }

    pub(super) fn connected_preferences(&self, data: &backend::Services, browser: bool) -> El<Msg> {
        use ServiceAction::*;
        use backend::Provider::*;
        let s = &self.store.connected;
        let serial = s.serial;
        let panel = el("div")
            .class("settings-groups")
            .child(s.status(self.store.refresh_required));
        let list = || el("div").class("settings-list");
        if browser {
            let connected = &data.desktop;
            let controls = if s.forget_browsers {
                el("div").class("workflow-form").child(el("p").text("Disconnect every paired browser from this vault? Each one will need to pair again."))
                .child(s.proof_input("forget-browser-proof","Master password"))
                .child(el("div").class("workflow-actions")
                    .child(s.button("browser-forget-cancel","Cancel","text-button",Cancel))
                    .child(s.button("browser-forget-confirm","Disconnect all","secondary-button",ConfirmForgetBrowsers)))
            } else {
                let link = if connected.pairing.is_some() {
                    s.button("pair-stop", "Stop pairing", "secondary-button", StopPairing)
                } else if connected.browser_ready {
                    s.button("pair-start", "Pair browser", "primary-button", PairBrowser)
                } else {
                    s.button("browser-check", "Refresh", "secondary-button", Refresh)
                };
                el("div").class("settings-list").child(el("article").child(setting("Browser extension",if connected.pairing.is_some(){"Start pairing in the extension and confirm the matching request here."}else if connected.browser_ready{"Pair the extension before filling from this vault."}else{"The browser helper is not running. Quit Sesame and open it again."})).child(link))
                    .children(connected.registrations.iter().enumerate().map(|(index,&(family,status))|{
                        use backend::Registration::*;
                        let text=match status{
                            Available=>"Let this browser find Sesame. You still pair it before it can fill.",
                            Registered=>"This browser can find Sesame. Remove the registration before you move or delete Sesame.",
                            Occupied=>"A registration already exists or this browser is unavailable. Sesame left it unchanged.",
                        };
                        el("article").child(setting(family.name(),text)).children((status!=Occupied).then(||s.button(&format!("register-browser-{index}"),if status==Registered{"Remove registration"}else{"Register helper"},"secondary-button",RegisterBrowser(family,status==Available)).attr_if("disabled","",connected.pairing.is_some())))
                    }))
                    .child(el("article").child(setting("Paired browsers","Remove browser access to this vault.")).child(s.button("browser-forget","Disconnect all","text-button",ForgetBrowsers)))
            };
            let panel = panel.child(group("Browser pairing", controls));
            let input = el("input")
                .attr_if("disabled", "", s.writing)
                .attr("value", &s.site)
                .attr("placeholder", "https://example.com")
                .attr("maxlength", "2048")
                .on_input(move |value| Msg::Service(serial, Site(value)));
            let sites = list()
                .child(el("article").child(setting(
                    "Never save on these sites",
                    "Sesame skips save prompts on the websites you add here.",
                )))
                .child(
                    el("article")
                        .class("workflow-form")
                        .child(field("excluded-site", "Website", input))
                        .child(
                            s.button("exclude-site", "Add website", "secondary-button", Exclude)
                                .attr_if("disabled", "", s.site.trim().is_empty()),
                        ),
                )
                .children(data.excluded.iter().enumerate().map(|(i, site)| {
                    el("article")
                        .key(i)
                        .child(el("bdi").text(vault_text(site)))
                        .child(s.button(
                            &format!("allow-site-{i}"),
                            "Remove",
                            "text-button",
                            Allow(i),
                        ))
                }));
            let pending = match data.pending.as_ref() {
                None => list().child(el("article").child(setting(
                    "Browser changes unavailable",
                    "Refresh the vault to try again.",
                ))),
                Some(rows) if rows.is_empty() => list().child(el("article").child(setting(
                    "No changes to review",
                    "Saved browser changes appear here until you decide what to keep.",
                ))),
                Some(_) => list().children(self.pending_changes(pending_changes::Place::Settings)),
            };
            return panel
                .child(group("Browser changes", pending))
                .child(group("Browser", sites));
        }
        let name = |p| if p == Addy { "addy.io" } else { "SimpleLogin" };
        let mut aliases = list();
        if let Some(provider) = data.provider {
            aliases = aliases.child(
                el("article")
                    .child(setting(
                        name(provider),
                        &format!(
                            "Your API token stays in your vault. Older backups and synced devices keep it, so revoke it at {} if you turn this off.",
                            name(provider)
                        ),
                    ))
                    .child(s.button("alias-edit", "Edit", "text-button", Alias(provider)))
                    .child(s.button(
                        "alias-remove",
                        "Remove settings",
                        "secondary-button",
                        RemoveAlias,
                    )),
            );
        } else {
            aliases = aliases.child(
                el("article")
                    .child(setting(
                        "Forwarding service",
                        "Choose a provider to save its API token in this vault.",
                    ))
                    .children([SimpleLogin, Addy].into_iter().map(|p| {
                        s.button(
                            if p == Addy {
                                "alias-addy"
                            } else {
                                "alias-simplelogin"
                            },
                            name(p),
                            "secondary-button",
                            Alias(p),
                        )
                        .attr(
                            "aria-pressed",
                            if Some(p) == s.provider {
                                "true"
                            } else {
                                "false"
                            },
                        )
                    })),
            );
        }
        if let Some(provider) = s.provider {
            let saved = data.provider == Some(provider);
            let other = if provider == Addy { SimpleLogin } else { Addy };
            aliases = aliases.child(
                    el("article")
                        .class("workflow-form")
                        .children(data.provider.map(|_| {
                            el("div")
                                .class("workflow-form-row")
                                .child(setting(name(provider), token_help(provider)))
                                .child(s.button(
                                    "alias-switch",
                                    &format!("Use {} instead", name(other)),
                                    "text-button",
                                    Alias(other),
                                ))
                        }))
                        .children(data.provider.is_none().then(|| {
                            el("p").class("workflow-meta").text(token_help(provider))
                        }))
                        .child(field(
                            "alias-token",
                            &if saved{"Leave blank to keep your saved API token".to_string()}else{format!("{} API token", name(provider))},
                            el("input")
                                .attr("type", "password")
                                .attr("maxlength", "512")
                                .attr_if("disabled", "", s.writing)
                                .secret_value(&s.token)
                                .on_secret_input(move |token| Msg::Service(serial, Token(token))),
                        ))
                        .children((provider==Addy).then(||field("alias-domain","Alias domain",el("input").attr("value",&s.alias_domain).attr("maxlength","253")
                            .attr_if("disabled","",s.writing).on_input(move|v|Msg::Service(serial,AliasDomain(v))))))
                        .child(el("div").class("workflow-form-row setting-row").child(setting("Name the site","Include the login's domain in the description sent to the alias provider."))
                            .child(s.button("alias-name-site",if s.name_site{"On"}else{"Off"},"secondary-button",NameSite)
                            .attr("aria-pressed",if s.name_site{"true"}else{"false"})))
                        .child(
                            el("div")
                                .class("workflow-actions")
                                .child(s.button("alias-cancel", "Cancel", "text-button", Cancel))
                                .child(
                                    s.button(
                                        "alias-save",
                                        "Save settings",
                                        "primary-button",
                                        SaveAlias,
                                    )
                                    .attr_if(
                                        "disabled",
                                        "",
                                        (s.token.is_empty() && !saved) || (provider==Addy && s.alias_domain.trim().is_empty()),
                                    ),
                                ),
                        ),
                );
        }
        let terminals = list()
            .child(el("article").child(setting(
                "Command line tool",
                if data.desktop.cli_ready {
                    "Sesame asks before answering unless you allow a terminal for five minutes. Hidden fields still need your approval."
                } else {
                    "The terminal listener is not running for this profile."
                },
            )))
            .child(
                el("article")
                    .child(setting(
                        "Allowed terminals",
                        if data.terminals.is_empty() {
                            "No terminal has permission to use this vault."
                        } else {
                            "These permissions expire automatically."
                        },
                    ))
                    .child(
                        s.button("terminal-forget", "Forget all", "secondary-button", Forget)
                            .attr_if(
                                "disabled",
                                "",
                                data.terminals.is_empty() && data.terminal_requests.is_empty(),
                            ),
                    ),
            )
            .children(
                data.terminals
                    .iter()
                    .map(|terminal| el("article").child(el("bdi").text(vault_text(terminal)))),
            )
            .child(el("article").child(setting(
                "Answered without asking",
                if data.terminal_requests.is_empty() {
                    "None since Sesame was unlocked."
                } else {
                    "These requests used a terminal permission."
                },
            )))
            .children(
                data.terminal_requests
                    .iter()
                    .map(|request| el("article").child(el("bdi").text(vault_text(request)))),
            );
        panel
            .child(group("Email aliases", aliases))
            .child(group("Command line", terminals))
    }

    pub(crate) fn extras_panel(&self) -> El<Msg> {
        if let Some(data) = &self.store.connected.data {
            return self.connected_preferences(data, false);
        }
        let aliases = &self.integrations.aliases;
        el("div")
            .class("settings-groups")
            .key("extras")
            .children(aliases.notice.as_ref().map(|s| notice(s, false)))
            .children(aliases.error.map(|s| notice(s, true)))
            .child(group("Email aliases", self.aliases_list()))
            .children(
                self.integrations
                    .terminal
                    .notice
                    .as_ref()
                    .map(|s| notice(s, false)),
            )
            .child(group("Command line", self.terminal_list()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use latticeui::platform::{KeyEvent, Modifiers};

    #[test]
    fn only_a_held_modifier_records_a_shortcut() {
        let press = |key, ctrl, alt, shift| {
            pressed_shortcut(&KeyEvent {
                key,
                pressed: true,
                repeat: false,
                text: None,
                modifiers: Modifiers {
                    ctrl,
                    alt,
                    shift,
                    ..Default::default()
                },
            })
        };
        assert_eq!(
            press(Key::Char('k'), true, false, true).as_deref(),
            Some("Ctrl+Shift+K")
        );
        assert_eq!(
            press(Key::F10, false, true, false).as_deref(),
            Some("Alt+F10")
        );
        for (key, shift) in [(Key::Char('k'), false), (Key::Char('k'), true)] {
            assert!(press(key, false, false, shift).is_none());
        }
        for key in [Key::Enter, Key::Escape, Key::Char('+')] {
            assert!(press(key, true, false, false).is_none());
        }
        let recorded = press(Key::Char('7'), true, true, false).unwrap();
        assert_eq!(
            crate::integrations::validate_quick_access_shortcut(&recorded).as_deref(),
            Ok("Ctrl+Alt+7")
        );
    }
}
