use super::*;
use crate::{
    pages::{form_card, setting},
    settings::switch,
};

pub(super) fn group(title: &str, rows: El<Msg>) -> El<Msg> {
    el("section")
        .class("settings-group")
        .key(title)
        .child(el("h3").text(title))
        .child(rows)
}

pub(super) fn action(id: &str, title: &str, class: &str, msg: IntegrationMsg) -> El<Msg> {
    el("button")
        .id(id)
        .attr("type", "button")
        .class(class)
        .on_click(imsg(msg))
        .text(title)
}

pub(super) fn field(id: &str, label: &str, input: El<Msg>) -> El<Msg> {
    el("div")
        .class("workflow-field")
        .child(el("label").attr("for", id).text(label))
        .child(input.id(id))
}

const EXTENSION_PAGE: &str = "https://usesesame.app/releases#browser";
const BEFORE_JOINING: &str =
    "Opens with your password or kit from then. It can't replace the synced vault.";

fn copy_text(description: &str) -> El<Msg> {
    let text = vault_text(description);
    let (title, detail) = text.split_once(" · ").unwrap_or((&text, ""));
    el("div")
        .class("setting-copy")
        .child(el("strong").text(title))
        .children((!detail.is_empty()).then(|| el("p").text(detail)))
}

pub(super) fn line(text: &str) -> El<Msg> {
    el("article").child(
        el("div")
            .class("setting-copy")
            .child(el("bdi").text(vault_text(text))),
    )
}

pub(super) fn site(origin: &str) -> El<Msg> {
    line(origin.strip_prefix("https://").unwrap_or(origin))
}

fn key_caps(keys: &str) -> El<Msg> {
    el("span")
        .class("key-caps")
        .children(keys.split('+').map(|key| el("kbd").text(key)))
}

fn shortcut_list() -> El<Msg> {
    let bindings = [
        ("Lock the vault", "Ctrl L"),
        ("Search this list", "Ctrl F"),
        ("Search every item", "Ctrl K or /"),
        ("Go to the results", "Ctrl J"),
        ("Add a login", "Ctrl N"),
        ("Edit the item", "Ctrl E"),
        ("Close the item or clear the search", "Esc"),
        ("Copy the password or first hidden field", "Ctrl C"),
        ("Copy the username", "Ctrl Shift C"),
        ("Copy the one-time code", "Ctrl T"),
        ("Open the website", "Ctrl O"),
        ("Use the second action in quick access", "Shift Enter"),
    ];
    el("dl")
        .id("shortcut-list")
        .class("shortcut-list")
        .children(bindings.into_iter().map(|(label, keys)| {
            el("div").child(el("dt").text(label)).child(
                el("dd").children(
                    keys.split_whitespace()
                        .map(|key| el(if key == "or" { "span" } else { "kbd" }).text(key)),
                ),
            )
        }))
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
        backend::Provider::Addy => "Create an API key in addy.io under Settings, then API Keys.",
        backend::Provider::SimpleLogin => "Create an API key in SimpleLogin under API Keys.",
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
                } else if attached && shell.tray_enabled && shell.tray_missing {
                    "This desktop shows no tray, so closing the window quits Sesame."
                } else if attached && shell.tray_enabled {
                    "Closing the window keeps Sesame running."
                } else if attached {
                    "Closing the window quits Sesame."
                } else {
                    "Closing the window still quits the preview."
                },
                shell.tray_enabled,
                IntegrationMsg::ShellToggleTray,
            ),
            (
                "shell-toggle-autostart",
                "Start at sign-in",
                if unavailable {
                    "Unavailable for this vault."
                } else if always_minimized && (!shell.tray_enabled || shell.tray_missing) {
                    "Sesame opens minimized and locked."
                } else if always_minimized {
                    "Sesame opens in the tray, locked."
                } else if self.shell_host.is_some() {
                    ""
                } else {
                    "The preview doesn't change your desktop."
                },
                shell.autostart_enabled,
                IntegrationMsg::ShellToggleAutostart,
            ),
            (
                "shell-toggle-minimized",
                "Start minimized",
                "",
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
        let mut advice = String::from("This desktop sets its own keys.");
        if let Some(program) = self.shell_host.as_ref().and_then(|host| host.command()) {
            advice.push_str(&format!(" Add one that runs {program} --quick-access."));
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
                        .attr("placeholder", "Press the keys")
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
                .children(
                    shell
                        .shortcut_error
                        .map(|message| notice(message, true).key("shortcut-error")),
                )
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
                if let Some(refused) = shell.shortcut_refused {
                    refused
                } else if shell.shortcut_keyless {
                    &advice
                } else if no_shortcut {
                    "Unavailable for this vault."
                } else if self.shell_host.is_some() {
                    ""
                } else {
                    "The preview doesn't register shortcuts."
                },
            )
        };
        if let Some(message) = &shell.notice {
            groups = groups.child(notice(message, false).key("shell-notice"));
        }
        if let Some(message) = shell.shortcut_error.filter(|_| !shell.shortcut_editing) {
            groups = groups.child(notice(message, true).key("shell-error"));
        }
        let listed = self.preferences.shortcuts_open;
        groups
            .child(group("This app", settings).key("this-app"))
            .child(group(
                "Shortcuts",
                el("div")
                    .class("settings-list")
                    .child(
                        el("article")
                            .child(shortcut)
                            .children(
                                (!shell.shortcut_editing
                                    && !shell.shortcut_keyless
                                    && shell.shortcut_refused.is_none())
                                .then(|| key_caps(&shell.quick_access_shortcut)),
                            )
                            .children((!shell.shortcut_editing).then(|| {
                                action(
                                    "shell-edit-shortcut",
                                    "Change",
                                    "secondary-button settings-manage",
                                    IntegrationMsg::ShellEditShortcut(true),
                                )
                                .attr("aria-label", "Change quick access shortcut")
                                .attr_if(
                                    "disabled",
                                    "",
                                    no_shortcut || shell.registration_pending,
                                )
                            })),
                    )
                    .child(
                        el("article")
                            .child(setting("Keyboard shortcuts", ""))
                            .child(
                                el("button")
                                    .id("show-shortcuts")
                                    .attr("type", "button")
                                    .class("secondary-button settings-manage")
                                    .attr("aria-expanded", if listed { "true" } else { "false" })
                                    .attr_if("aria-controls", "shortcut-list", listed)
                                    .on_click(Msg::ToggleShortcuts)
                                    .text(if listed { "Hide" } else { "Show" }),
                            ),
                    )
                    .children(listed.then(|| el("article").child(shortcut_list()))),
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
                    .on_secret_input(|v| imsg(IntegrationMsg::AliasToken(v)))
                    .on_key(shell::on_enter(imsg(IntegrationMsg::AliasSave))),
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
                        "Save",
                        "primary-button",
                        IntegrationMsg::AliasSave,
                    )),
            ),
        )
    }

    fn aliases_list(&self) -> El<Msg> {
        let aliases = &self.integrations.aliases;
        let unavailable = self.store.backed_by_vault();
        let title = "Offer aliases for new logins";
        let hint = if unavailable {
            "Unavailable for this vault."
        } else if aliases.configured {
            &aliases.provider
        } else {
            "Give each site its own email address."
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
                                        .on_input(|v| imsg(IntegrationMsg::AliasDraftLabel(v)))
                                        .on_key(shell::on_enter(imsg(IntegrationMsg::AliasCreate))),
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

    pub(super) fn samples(&self) -> Option<El<Msg>> {
        if self.store.backed_by_vault() {
            return None;
        }
        let terminal = self.integrations.terminal.enabled.then(|| {
            el("article")
                .key("terminal")
                .child(setting("Terminal request", ""))
                .child(action(
                    "terminal-example",
                    "Try",
                    "secondary-button settings-manage",
                    IntegrationMsg::TerminalEnqueue("sesame get studio".into(), "Studio".into()),
                ))
        });
        let sync = &self.integrations.sync;
        let conflict = (sync.enabled && !sync.fork_detected).then(|| {
            el("article")
                .key("conflict")
                .child(setting("Sync conflict", ""))
                .child(action(
                    "sync-check-fork",
                    "Try",
                    "secondary-button settings-manage",
                    IntegrationMsg::SyncCheckFork,
                ))
        });
        let rows: Vec<_> = terminal.into_iter().chain(conflict).collect();
        (!rows.is_empty())
            .then(|| group("Samples", el("div").class("settings-list").children(rows)))
    }

    fn terminal_list(&self) -> El<Msg> {
        let term = &self.integrations.terminal;
        let unavailable = self.store.backed_by_vault();
        if unavailable {
            return el("div").class("settings-list").child(
                el("article").child(setting("Command line tool", "Unavailable for this vault.")),
            );
        }
        let list = el("div")
            .class("settings-list")
            .child(
                el("article")
                    .child(setting(
                        "Allow terminal requests",
                        "Sesame asks you each time.",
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
                    .child(setting("Clear terminal copies after", ""))
                    .child(
                        el("div")
                            .class("clipboard-clear-options")
                            .attr("role", "group")
                            .attr("aria-label", "Clear terminal copies after")
                            .child(selection::marker())
                            .children([15, 30, 60].into_iter().map(|secs| {
                                action(
                                    &format!("terminal-clip-{secs}"),
                                    &format!("{secs} s"),
                                    "",
                                    IntegrationMsg::TerminalClipboardSecs(secs),
                                )
                                .key(secs)
                                .attr(
                                    "aria-pressed",
                                    &(term.clipboard_clear_secs == secs).to_string(),
                                )
                                .class_if("active", term.clipboard_clear_secs == secs)
                            })),
                    ),
            );
        let empty = term.permissions.is_empty();
        list.children((!empty).then(|| {
            el("article").child(setting("Sample approvals", "These never skip a prompt."))
        }))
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
        .children((!empty).then(|| {
            el("article")
                .child(setting("Forget sample approvals", ""))
                .child(action(
                    "terminal-forget-all",
                    "Forget",
                    "secondary-button",
                    IntegrationMsg::TerminalForgetAll,
                ))
        }))
    }

    pub(super) fn connected_sync(&self, data: &backend::Services) -> El<Msg> {
        use ServiceAction::*;
        use backend::SyncAction::*;
        let s = &self.store.connected;
        let serial = s.serial;
        let mut panel = el("div")
            .class("settings-groups")
            .key("sync")
            .children(s.news(self.store.refresh_required));
        let Some(info) = &data.desktop.sync else {
            return panel.child(crate::account::unreadable(
                s,
                "Sesame couldn't read your Sync settings.",
            ));
        };
        if let Some(message) = &info.problem {
            panel = panel.child(el("p").class("workflow-notice danger").text(message));
        }
        if let Some(action) = s.sync_form {
            let (title, detail, submit) = match action {
                RemoveDevice(_) => (
                    "Remove a device",
                    "It loses access to future changes. You save a new recovery kit first.",
                    "Get new kit",
                ),
                RotateKey => (
                    "Change the vault key",
                    "Every device will need the new key. Keep your current recovery kit until this finishes.",
                    "Get new kit",
                ),
                UpgradeKey => (
                    "Update this device",
                    "This updates the key that receives future vault keys.",
                    "Update",
                ),
                TakeKey => (
                    "Get the new vault key",
                    "Save the new recovery kit afterwards.",
                    "Get new key",
                ),
                RecheckHistory => (
                    "Check histories again",
                    "Compare your devices first. This clears the warning here, and Sync stops again if their histories disagree.",
                    "Clear warning",
                ),
                StopJoining => (
                    "Stop joining",
                    "If your other device approved this one, remove it there too.",
                    "Stop joining",
                ),
                TurnOff => (
                    "Turn Sync off on this device",
                    "This removes the Sync keys here. Your vault stays on this device.",
                    "Turn Sync off",
                ),
                ResetRemote if info.older_keys => (
                    "Set Sync up again",
                    "This deletes the server copy and keeps your vault here. If another device already did this, turn Sync off here instead.",
                    "Delete and start again",
                ),
                ResetRemote => (
                    "Delete the synced vault",
                    "This deletes the server copy for every device. Each device keeps its own copy.",
                    "Continue",
                ),
                RestoreCopy(_) => (
                    "Restore a Sync copy",
                    "This replaces the items on this device. Check the revision and item count first.",
                    "Restore copy",
                ),
                Join => (
                    "Join a synced vault",
                    "This backs up the items on this device, then replaces them with the synced vault. Keep this window open and save your new recovery kit.",
                    "Replace and join",
                ),
                AddDevice | AddOlderDevice => (
                    "Add a device",
                    "Type the code on the new device before it expires, then confirm that device here.",
                    "Show code",
                ),
                Create => (
                    "Set up Sync",
                    "Keep a backup too. Only a device that already syncs can add another, so Sync can't help if you lose them all.",
                    "Set up Sync",
                ),
                Leave => (
                    "Leave Sync",
                    "This device stops syncing. Your copy stays here.",
                    "Leave Sync",
                ),
                _ => return panel,
            };
            let mut form = el("article").child(el("p").text(detail));
            match action {
                RemoveDevice(index) => {
                    let Some(device) = info
                        .devices
                        .iter()
                        .find(|d| d.index == index && !d.local && d.approved)
                    else {
                        return panel;
                    };
                    form = form.child(setting(
                        &vault_text(&device.label),
                        &format!("Device {} · {}", index, vault_text(&device.id)),
                    ));
                }
                RestoreCopy(index) => {
                    let Some(copy) = info
                        .copies
                        .as_ref()
                        .and_then(|rows| rows.get(index))
                        .filter(|copy| copy.restorable)
                    else {
                        return panel;
                    };
                    form = form.child(copy_text(&copy.description));
                }
                _ => {}
            }
            if matches!(action, Create | Join) {
                if action == Join && !info.resume_join {
                    form = form.child(
                        field(
                            "sync-code",
                            "Code from your other device",
                            el("input")
                                .attr("type", "password")
                                .secret_value(&s.sync_code)
                                .attr_if("aria-invalid", "true", s.code_error().is_some())
                                .on_secret_input(move |value| {
                                    Msg::Service(serial, SyncCode(value))
                                }),
                        )
                        .children(
                            s.code_error()
                                .map(|error| widgets::trouble_note("sync-code-error", error)),
                        ),
                    );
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
                .child(if matches!(action, Create | AddDevice | AddOlderDevice) {
                    s.proof_submits("sync-proof", "Master password", SubmitSync(action))
                } else {
                    s.proof_field("sync-proof", "Master password")
                })
                .children((action == Create).then(|| {
                    crate::vault_key::checkbox(
                        "sync-kit-saved",
                        "My recovery kit is saved outside Sesame",
                        s.kit_saved,
                        s.msg(KitSaved),
                    )
                }))
                .child(
                    el("div")
                        .class("workflow-actions")
                        .child(s.button("sync-cancel", "Cancel", "text-button", Cancel))
                        .child(
                            s.button("sync-submit", submit, "primary-button", SubmitSync(action))
                                .attr_if(
                                    "disabled",
                                    "",
                                    s.writing || action == Create && !s.kit_saved,
                                ),
                        ),
                );
            return panel.child(group(title, form_card(form)));
        }
        let blocked = info.rollback.is_some();
        let review = el("article").child(setting(
            "No independent security review",
            "Keep backups while you use Sync.",
        ));
        let Some(device) = &info.linked else {
            return panel
                .child(group(
                    "Sync",
                    el("div")
                        .class("settings-list")
                        .child(
                            el("article")
                                .child(setting(
                                    "Link this desktop",
                                    "Link a Sesame account or your own server.",
                                ))
                                .child(
                                    el("button")
                                        .id("sync-open-account")
                                        .attr("type", "button")
                                        .class("primary-button settings-manage")
                                        .on_click(Msg::Workflow(WorkflowMsg::SelectSettingsTab(
                                            workflows::SettingsTab::Account,
                                        )))
                                        .text("Open Account"),
                                ),
                        )
                        .child(review),
                ))
                .child(group(
                    "Recovery",
                    el("div")
                        .class("settings-list")
                        .children(self.sync_copies(info)),
                ));
        };
        let member = info.forget.is_none() && (info.enrolled || info.pairing);
        let take_key = member && info.verified_devices && info.needs_key;
        let mut rows = el("div").class("settings-list");
        if let Some(reason) = info.forget {
            rows = rows.child(
                el("article")
                    .child(setting("Sync is stopped here", reason))
                    .child(
                        el("div")
                            .class("settings-service-actions")
                            .children(info.older_keys.then(|| {
                                s.row_button(
                                    "sync-again",
                                    "Set up again",
                                    "Set up again for Sync",
                                    SyncForm(ResetRemote),
                                )
                            }))
                            .child(s.row_button(
                                "sync-forget",
                                "Turn Sync off here",
                                "Turn Sync off here",
                                SyncForm(TurnOff),
                            )),
                    ),
            );
        }
        if member && info.fork {
            rows = rows.child(
                el("article")
                    .child(setting(
                        "History warning",
                        "Resolve this before you sync again.",
                    ))
                    .child(s.button(
                        "sync-recheck",
                        "Check again",
                        "primary-button settings-manage",
                        SyncForm(RecheckHistory),
                    )),
            );
        }
        if take_key {
            rows = rows.child(
                el("article")
                    .child(setting("New vault key", "Another device changed it."))
                    .child(s.button(
                        "sync-take",
                        "Get new key",
                        if info.fork {
                            "secondary-button settings-manage"
                        } else {
                            "primary-button settings-manage"
                        },
                        SyncForm(TakeKey),
                    )),
            );
        }
        if member {
            let status = if info.pairing {
                "Waiting for approval".to_string()
            } else if info.unsynced {
                format!("Local changes since revision {}", info.revision)
            } else {
                format!("Last synced revision {}", info.revision)
            };
            let calm = !info.unsynced && info.conflict.is_none() && info.revision > 0;
            let class = if info.fork || take_key || calm {
                "secondary-button settings-manage"
            } else {
                "primary-button settings-manage"
            };
            let name = vault_text(device);
            let about = match &info.headline {
                Some(headline) => sync::state(headline, &format!("{name} · {status}"), 0),
                None => setting(&name, &status),
            };
            rows = rows.child(
                el("article")
                    .child(about)
                    .children(info.enrolled.then(|| {
                        if info.conflict.is_some() {
                            s.button("sync-resolve", "Compare copies", class, SubmitSync(Resolve))
                        } else {
                            s.button("sync-run", "Sync now", class, SubmitSync(Run))
                        }
                        .attr_if("disabled", "", blocked)
                    }))
                    .children(info.pairing.then(|| {
                        s.button(
                            "sync-cancel-join",
                            "Stop joining",
                            "text-button",
                            SyncForm(StopJoining),
                        )
                    })),
            );
        }
        let can_create = info.forget.is_none() && !member && !info.holds_records;
        if can_create {
            rows = rows.child(
                el("article")
                    .child(setting("Start a synced vault", ""))
                    .child(s.button(
                        "sync-create",
                        "Set up Sync",
                        "primary-button settings-manage",
                        SyncForm(Create),
                    )),
            );
        }
        if !info.enrolled && info.forget.is_none() {
            rows = rows.child(
                el("article")
                    .child(setting(
                        "Join a synced vault",
                        "You need a code from a device that has it.",
                    ))
                    .child(
                        s.button(
                            "sync-join",
                            if info.resume_join {
                                "Continue joining"
                            } else {
                                "Join vault"
                            },
                            if can_create {
                                "secondary-button settings-manage"
                            } else {
                                "primary-button settings-manage"
                            },
                            SyncForm(Join),
                        )
                        .attr_if("disabled", "", blocked),
                    ),
            );
        }
        rows = rows
            .children((!info.checks.is_empty()).then(|| {
                el("article").child(
                    el("div")
                        .class("setting-copy")
                        .child(el("strong").text("Checks"))
                        .children(
                            info.checks
                                .iter()
                                .enumerate()
                                .map(|(index, line)| el("p").key(index).text(line)),
                        ),
                )
            }))
            .child(review);
        panel = panel.child(group("Sync", rows));
        if member {
            panel = panel.child(self.sync_devices(info));
        }
        let rotate = member
            && info.verified_devices
            && !info.needs_key
            && !info.devices.is_empty()
            && info.devices.iter().all(|d| !d.approved || d.upgraded);
        panel = panel.child(group(
            "Recovery",
            el("div")
                .class("settings-list")
                .children(rotate.then(|| {
                    el("article")
                        .child(setting(
                            "Vault key",
                            "Changing it also replaces your recovery kit.",
                        ))
                        .child(s.row_button(
                            "sync-rotate",
                            "Change",
                            "Change the vault key",
                            SyncForm(RotateKey),
                        ))
                }))
                .children(self.sync_copies(info)),
        ));
        if member && info.enrolled {
            panel = panel.child(group(
                "Stop syncing",
                el("div")
                    .class("settings-list")
                    .child(
                        el("article")
                            .child(setting("Leave Sync", "Sync your changes first."))
                            .child(
                                s.button(
                                    "sync-leave",
                                    "Leave",
                                    "secondary-button settings-manage",
                                    SyncForm(Leave),
                                )
                                .attr("aria-label", "Leave Sync")
                                .attr_if(
                                    "disabled",
                                    "",
                                    info.unsynced || blocked,
                                ),
                            ),
                    )
                    .children((!info.fork).then(|| {
                        el("article")
                            .child(setting(
                                "Delete the synced vault",
                                "This deletes the server copy for every device.",
                            ))
                            .child(
                                s.button(
                                    "sync-delete",
                                    "Delete",
                                    sync::RISKY,
                                    SyncForm(ResetRemote),
                                )
                                .attr("aria-label", "Delete the synced vault")
                                .attr_if("disabled", "", blocked),
                            )
                    })),
            ));
        }
        panel
    }

    fn sync_copies(&self, info: &backend::SyncDetails) -> Vec<El<Msg>> {
        use ServiceAction::*;
        use backend::SyncAction::*;
        let s = &self.store.connected;
        let empty = info.copies.as_ref().is_some_and(|items| items.is_empty());
        let mut rows = vec![
            el("article")
                .child(setting(
                    "Recovery copies",
                    if empty {
                        "None yet."
                    } else {
                        "Saved before you join or resolve a conflict."
                    },
                ))
                .child(
                    s.button(
                        "sync-copies",
                        if info.copies.is_some() {
                            "Refresh"
                        } else {
                            "Show"
                        },
                        "text-button",
                        SubmitSync(ListCopies),
                    )
                    .attr(
                        "aria-label",
                        if info.copies.is_some() {
                            "Refresh recovery copies"
                        } else {
                            "Show recovery copies"
                        },
                    ),
                ),
        ];
        rows.extend(
            info.copies
                .iter()
                .flatten()
                .enumerate()
                .map(|(index, item)| {
                    let row =
                        el("article")
                            .key(index)
                            .child(copy_text(&item.description).children(
                                (!item.restorable).then(|| el("p").text(BEFORE_JOINING)),
                            ));
                    row.children(item.restorable.then(|| {
                        s.button(
                            &format!("sync-copy-{index}"),
                            "Restore",
                            "text-button",
                            SyncForm(RestoreCopy(index)),
                        )
                        .attr_if("disabled", "", info.rollback.is_some())
                    }))
                }),
        );
        rows
    }

    fn sync_devices(&self, info: &backend::SyncDetails) -> El<Msg> {
        use ServiceAction::*;
        use backend::SyncAction::*;
        let s = &self.store.connected;
        let manage =
            info.verified_devices && !info.needs_key && !info.fork && info.rollback.is_none();
        let rows = el("div")
            .class("settings-list")
            .children(info.devices.iter().map(|device| {
                let mut facts = Vec::new();
                if !device.approved {
                    facts.push("Removed".to_string());
                } else if device.local {
                    facts.push("This device".into());
                }
                facts.push(format!("Device {}", device.index));
                if device.approved && !device.upgraded {
                    facts.push("Needs an update".into());
                }
                let row = el("article")
                    .key(device.index)
                    .class_if("needs-care", device.approved && !device.upgraded)
                    .child(setting(&vault_text(&device.label), &facts.join(" · ")));
                if !manage || !device.approved {
                    row
                } else if !device.local {
                    row.child(
                        s.button(
                            &format!("remove-device-{}", device.index),
                            "Remove",
                            sync::RISKY,
                            SyncForm(RemoveDevice(device.index)),
                        )
                        .attr(
                            "aria-label",
                            &format!("Remove {}", vault_text(&device.label)),
                        ),
                    )
                } else if !device.upgraded {
                    row.child(s.button(
                        "upgrade-device",
                        "Update",
                        "secondary-button settings-manage",
                        SyncForm(UpgradeKey),
                    ))
                } else {
                    row
                }
            }))
            .children(info.devices.is_empty().then(|| {
                el("article").child(setting("No devices shown", "Refresh to see your devices."))
            }))
            .children(info.enrolled.then(|| {
                el("article")
                    .child(icon("plus", 20, 1.7))
                    .child(setting("Add a device", ""))
                    .child(
                        s.row_button("sync-add", "Add", "Add a device", SyncForm(AddDevice))
                            .attr_if("disabled", "", info.rollback.is_some()),
                    )
            }));
        el("section")
            .class("settings-group")
            .child(
                el("div")
                    .class("settings-group-head")
                    .child(el("h3").text("Devices"))
                    .child(
                        s.button(
                            "sync-devices",
                            "Refresh",
                            "text-button",
                            SubmitSync(Devices),
                        )
                        .attr("aria-label", "Refresh devices"),
                    ),
            )
            .child(rows)
    }

    pub(super) fn connected_preferences(&self, data: &backend::Services, browser: bool) -> El<Msg> {
        let panel = el("div")
            .class("settings-groups")
            .key(if browser { "browser" } else { "extras" })
            .children(self.store.connected.news(self.store.refresh_required));
        if browser {
            self.connected_browser(data, panel)
        } else {
            panel
                .child(group("Email aliases", self.connected_aliases(data)))
                .child(group("Command line", self.connected_terminals(data)))
        }
    }

    fn connected_browser(&self, data: &backend::Services, panel: El<Msg>) -> El<Msg> {
        let list = || el("div").class("settings-list");
        let pending = match data.pending.as_ref() {
            None => list().child(el("article").child(setting(
                "Browser changes unavailable",
                "Refresh the vault to try again.",
            ))),
            Some(rows) if rows.is_empty() => return self.browser_groups(data, panel, None),
            Some(_) => list().children(self.pending_changes(pending_changes::Place::Settings)),
        };
        self.browser_groups(data, panel, Some(pending))
    }

    fn browser_groups(
        &self,
        data: &backend::Services,
        panel: El<Msg>,
        pending: Option<El<Msg>>,
    ) -> El<Msg> {
        use ServiceAction::*;
        let s = &self.store.connected;
        let serial = s.serial;
        let list = || el("div").class("settings-list");
        let connected = &data.desktop;
        let panel = panel.children(pending.map(|rows| group("Changes to approve", rows)));
        let input = el("input")
            .attr_if("disabled", "", s.writing)
            .attr("value", &s.site)
            .attr("placeholder", "example.com")
            .attr("maxlength", "2048")
            .on_input(move |value| Msg::Service(serial, Site(value)));
        let input = shell::enters(input, (!s.site.trim().is_empty()).then(|| s.msg(Exclude)));
        let sites = list()
            .child(
                el("article").class("workflow-form settings-form").child(
                    el("div")
                        .class("workflow-form-row inline")
                        .child(field("excluded-site", "Website", input))
                        .child(
                            s.button("exclude-site", "Add", "secondary-button", Exclude)
                                .attr_if("disabled", "", s.site.trim().is_empty()),
                        ),
                ),
            )
            .children(data.excluded.iter().enumerate().map(|(i, origin)| {
                site(origin).key(i).child(
                    s.button(
                        &format!("allow-site-{i}"),
                        "Remove",
                        "secondary-button settings-manage",
                        Allow(i),
                    )
                    .attr("aria-label", &format!("Remove {}", vault_text(origin))),
                )
            }));
        if s.forget_browsers {
            let form = el("article")
                .child(el("p").text("Every browser will need to pair again."))
                .child(s.proof_field("forget-browser-proof", "Master password"))
                .child(
                    el("div")
                        .class("workflow-actions")
                        .child(s.button("browser-forget-cancel", "Cancel", "text-button", Cancel))
                        .child(s.button(
                            "browser-forget-confirm",
                            "Disconnect",
                            "secondary-button danger",
                            ConfirmForgetBrowsers,
                        )),
                );
            return panel
                .child(group("Disconnect browsers", form_card(form)))
                .child(group("Never save on these sites", sites));
        }
        let pairing = connected.pairing.is_some();
        let waits = self.integrations.about.browser_waits();
        let stopped = connection::advice(connected.browser_problem.as_ref());
        let (title, detail, link) = if waits {
            (
                "Not connected",
                "Quit and reopen Sesame to connect a browser.",
                None,
            )
        } else if pairing {
            (
                "Waiting for the extension",
                "In its options, choose Pair with desktop. Then confirm here.",
                Some(s.button(
                    "pair-stop",
                    "Stop pairing",
                    "secondary-button settings-manage",
                    StopPairing,
                )),
            )
        } else if connected.browser_ready {
            (
                "Pair a browser",
                "It can then fill logins from this vault.",
                Some(s.button(
                    "pair-start",
                    "Pair",
                    if connected.can_repair() {
                        "secondary-button settings-manage"
                    } else {
                        "primary-button settings-manage"
                    },
                    PairBrowser,
                )),
            )
        } else {
            (
                "Not connected",
                stopped.as_str(),
                Some(s.button(
                    "browser-check",
                    "Check again",
                    "secondary-button settings-manage",
                    Refresh,
                )),
            )
        };
        let extension = list()
            .children(self.browser_repair(connected))
            .children((!connected.browser_paired && !waits).then(|| {
                el("article")
                    .child(setting(
                        "Get the extension",
                        "Add Sesame to your browser first.",
                    ))
                    .child(action(
                        "get-extension",
                        "Open download page",
                        "secondary-button settings-manage",
                        IntegrationMsg::OpenExternalUrl(EXTENSION_PAGE.into()),
                    ))
            }))
            .child(el("article").child(setting(title, detail)).children(link))
            .children(connected.browser_paired.then(|| {
                el("article")
                    .child(setting(
                        "Disconnect every browser",
                        "Each paired browser has to pair again.",
                    ))
                    .child(s.button(
                        "browser-forget",
                        "Disconnect",
                        "secondary-button settings-manage",
                        ForgetBrowsers,
                    ))
            }));
        let browsers = (!connected.registrations.is_empty()).then(|| {
            let rows = connected.registrations.iter().enumerate();
            group(
                "Browsers",
                list()
                    .child(el("article").child(setting(
                        "Browser registration",
                        "This lets a browser find Sesame. Remove it before you move or delete the app.",
                    )))
                    .children(rows.map(|(index, &(family, status))| {
                        use backend::Registration::*;
                        let row = el("article").key(index);
                        let (text, label, class) = match status {
                            Available => (
                                "Not registered",
                                "Register",
                                "secondary-button settings-manage",
                            ),
                            Registered => ("Registered", "Remove", "text-button"),
                            Occupied => {
                                return row.child(setting(
                                    family.name(),
                                    "Unavailable or already registered.",
                                ));
                            }
                        };
                        row.child(setting(family.name(), text)).child(
                            s.button(
                                &format!("register-browser-{index}"),
                                label,
                                class,
                                RegisterBrowser(family, status == Available),
                            )
                            .attr("aria-label", &format!("{label} {}", family.name()))
                            .attr_if("disabled", "", pairing),
                        )
                    })),
            )
        });
        panel
            .child(group("Browser extension", extension))
            .children(browsers)
            .child(group("Never save on these sites", sites))
    }

    fn connected_aliases(&self, data: &backend::Services) -> El<Msg> {
        use ServiceAction::*;
        use backend::Provider::*;
        let s = &self.store.connected;
        let serial = s.serial;
        let name = |p| if p == Addy { "addy.io" } else { "SimpleLogin" };
        let list = el("div").class("settings-list");
        let list = if let Some(provider) = data.provider {
            list.child(
                el("article")
                    .child(setting(
                        name(provider),
                        &format!(
                            "If you remove this, revoke the token at {} too. Older backups and synced devices keep it.",
                            name(provider)
                        ),
                    ))
                    .child(
                        el("div")
                            .class("settings-service-actions")
                            .child(s.row_button(
                                "alias-edit",
                                "Edit",
                                "Edit alias settings",
                                Alias(provider),
                            ))
                            .child(
                                s.button("alias-remove", "Remove", "text-button", RemoveAlias)
                                    .attr("aria-label", "Remove alias settings"),
                            ),
                    ),
            )
        } else {
            list.child(
                el("article")
                    .child(setting(
                        "Forwarding service",
                        "Sesame saves its API token in this vault.",
                    ))
                    .child(el("div").class("settings-service-actions").children(
                        [SimpleLogin, Addy].into_iter().map(|p| {
                            s.button(
                                if p == Addy {
                                    "alias-addy"
                                } else {
                                    "alias-simplelogin"
                                },
                                name(p),
                                "secondary-button settings-manage",
                                Alias(p),
                            )
                            .attr("aria-pressed", &(Some(p) == s.provider).to_string())
                        }),
                    )),
            )
        };
        let Some(provider) = s.provider else {
            return list;
        };
        let saved = data.provider == Some(provider);
        let other = if provider == Addy { SimpleLogin } else { Addy };
        let incomplete = (s.token.is_empty() && !saved)
            || (provider == Addy && s.alias_domain.trim().is_empty());
        let save = || (!incomplete).then(|| s.msg(SaveAlias));
        list.child(
            el("article")
                .class("workflow-form settings-form")
                .child(el("p").text(token_help(provider)))
                .child(field(
                    "alias-token",
                    &format!("{} API token", name(provider)),
                    shell::enters(
                        el("input")
                            .attr("type", "password")
                            .attr("maxlength", "512")
                            .attr(
                                "placeholder",
                                if saved { "Leave blank to keep it" } else { "" },
                            )
                            .attr_if("disabled", "", s.writing)
                            .secret_value(&s.token)
                            .on_secret_input(move |token| Msg::Service(serial, Token(token))),
                        save(),
                    ),
                ))
                .children((provider == Addy).then(|| {
                    field(
                        "alias-domain",
                        "Alias domain",
                        shell::enters(
                            el("input")
                                .attr("value", &s.alias_domain)
                                .attr("maxlength", "253")
                                .attr_if("disabled", "", s.writing)
                                .on_input(move |v| Msg::Service(serial, AliasDomain(v))),
                            save(),
                        ),
                    )
                }))
                .child(
                    el("div")
                        .class("workflow-form-row setting-row")
                        .child(setting(
                            "Name the site",
                            "This sends the login's domain to the provider.",
                        ))
                        .child(
                            switch(
                                "alias-name-site",
                                "Name the site",
                                s.name_site,
                                s.msg(NameSite),
                            )
                            .attr_if("disabled", "", s.writing),
                        ),
                )
                .child(
                    el("div")
                        .class("workflow-actions")
                        .children(data.provider.map(|_| {
                            s.button(
                                "alias-switch",
                                &format!("Use {} instead", name(other)),
                                "text-button form-aside",
                                Alias(other),
                            )
                        }))
                        .child(s.button("alias-cancel", "Cancel", "text-button", Cancel))
                        .child(
                            s.button("alias-save", "Save", "primary-button", SaveAlias)
                                .attr_if("disabled", "", incomplete),
                        ),
                ),
        )
    }

    fn connected_terminals(&self, data: &backend::Services) -> El<Msg> {
        use ServiceAction::Forget;
        let s = &self.store.connected;
        el("div")
            .class("settings-list")
            .child(el("article").child(setting(
                "Command line tool",
                if self.integrations.about.installed() {
                    "Quit and reopen Sesame to use it again."
                } else if data.desktop.cli_ready {
                    "Sesame asks first unless you allow a terminal for five minutes. Hidden fields still need your approval."
                } else {
                    "The terminal listener isn't running."
                },
            )))
            .children(
                (!data.terminals.is_empty() || !data.terminal_requests.is_empty()).then(|| {
                    el("article")
                        .child(setting(
                            "Allowed terminals",
                            if data.terminals.is_empty() {
                                "None right now."
                            } else {
                                "These expire automatically."
                            },
                        ))
                        .child(s.row_button(
                            "terminal-forget",
                            "Forget all",
                            "Forget all allowed terminals",
                            Forget,
                        ))
                }),
            )
            .children(data.terminals.iter().map(|terminal| line(terminal)))
            .children((!data.terminal_requests.is_empty()).then(|| {
                el("article").child(setting(
                    "Answered without asking",
                    "An allowed terminal asked for these.",
                ))
            }))
            .children(data.terminal_requests.iter().map(|request| line(request)))
    }

    pub(crate) fn extras_panel(&self) -> El<Msg> {
        if let Some(data) = &self.store.connected.data {
            return self.connected_preferences(data, false);
        }
        let aliases = &self.integrations.aliases;
        el("div")
            .class("settings-groups")
            .key("extras")
            .children(aliases.error.map(|s| notice(s, true)))
            .child(group("Email aliases", self.aliases_list()))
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
