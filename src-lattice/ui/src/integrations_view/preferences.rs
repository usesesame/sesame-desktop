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
        ("Switch between light and dark themes", "Ctrl T"),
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

impl Desktop {
    pub(crate) fn desktop_preferences(&self, mut groups: El<Msg>) -> El<Msg> {
        let shell = &self.integrations.shell;
        let unavailable = self.store.backed_by_vault() && self.shell_host.is_none();
        let mut settings = el("div").class("settings-list");
        for (id, title, description, active, message) in [
            (
                "shell-toggle-tray",
                "Keep Sesame in the tray",
                "Closing this window still quits the preview.",
                shell.tray_enabled,
                IntegrationMsg::ShellToggleTray,
            ),
            (
                "shell-toggle-autostart",
                "Start at sign-in",
                if unavailable {
                    "Startup settings are unavailable for this vault."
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
            if id == "shell-toggle-minimized" && !shell.autostart_enabled {
                continue;
            }
            settings = settings.child(
                el("article")
                    .key(id)
                    .child(setting(title, description))
                    .child(switch(id, title, active, imsg(message)).attr_if(
                        "disabled",
                        "",
                        unavailable,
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
                        .on_key(|event| match event.key {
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
                if unavailable {
                    "Quick access is unavailable for this vault."
                } else if self.shell_host.is_some() {
                    "Choose a preferred shortcut for quick access."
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
                            .attr_if("disabled", "", unavailable)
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
        .attr("aria-label", &format!("Command line options, {status}"))
        .attr("aria-expanded", &term.options.to_string())
        .attr_if("disabled", "", unavailable)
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
            return panel.child(group("Browser", sites));
        }
        let name = |p| if p == Addy { "addy.io" } else { "SimpleLogin" };
        let mut aliases = list();
        if let Some(provider) = data.provider {
            aliases = aliases.child(
                el("article")
                    .child(setting(
                        name(provider),
                        "This vault has an API token for this provider.",
                    ))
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
            if let Some(provider) = s.provider {
                aliases = aliases.child(
                    el("article")
                        .class("workflow-form")
                        .child(field(
                            "alias-token",
                            &format!("{} API token", name(provider)),
                            el("input")
                                .attr("type", "password")
                                .attr("maxlength", "512")
                                .attr_if("disabled", "", s.writing)
                                .secret_value(&s.token)
                                .on_secret_input(move |token| Msg::Service(serial, Token(token))),
                        ))
                        .child(
                            el("div")
                                .class("workflow-form-row")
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
                                        s.token.is_empty(),
                                    ),
                                ),
                        ),
                );
            }
        }
        let terminals = list()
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
                            .attr_if("disabled", "", data.terminals.is_empty()),
                    ),
            )
            .children(
                data.terminals
                    .iter()
                    .map(|terminal| el("article").child(el("bdi").text(vault_text(terminal)))),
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
