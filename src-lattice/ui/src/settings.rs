use super::*;
use crate::workflows::{AccessForm, Exported, SettingsTab, WorkflowMsg};

#[derive(Default)]
pub(super) struct Panels {
    pub(super) diagnostics_open: bool,
    pub(super) shortcuts_open: bool,
}

pub(super) fn switch(id: &str, title: &str, enabled: bool, message: Msg) -> El<Msg> {
    el("button")
        .id(id)
        .attr("type", "button")
        .class("switch")
        .class_if("active", enabled)
        .attr("role", "switch")
        .attr("aria-label", title)
        .attr("aria-checked", &enabled.to_string())
        .on_click(message)
        .child(widgets::knob())
}

fn secret_field(
    id: &'static str,
    label: &'static str,
    value: &Secret,
    busy: bool,
    update: fn(Secret) -> WorkflowMsg,
    submit: Option<WorkflowMsg>,
) -> El<Msg> {
    el("div")
        .class("workflow-field")
        .child(el("label").attr("for", id).text(label))
        .child(shell::enters(
            el("input")
                .id(id)
                .attr("type", "password")
                .attr_if("disabled", "", busy)
                .secret_value(value)
                .on_secret_input(move |v| Msg::Workflow(update(v))),
            submit.map(Msg::Workflow),
        ))
}

impl Desktop {
    fn diagnostics(&self) -> Option<El<Msg>> {
        if self.store.backed_by_vault() {
            use ServiceAction::*;
            let s = &self.store.connected;
            let section = el("section")
                .class("settings-group")
                .child(el("h3").text("Troubleshooting"));
            let data = s.data.as_ref()?;
            if let Some(report) = &s.report {
                return Some(
                    section.child(
                        el("div")
                            .class("settings-list")
                            .child(self.report_panel(report)),
                    ),
                );
            }
            let count = data
                .desktop
                .diagnostics
                .filter(|&n| n > 0 || s.clearing_diagnostics);
            if count.is_none() && data.desktop.diagnostics.is_some() {
                return None;
            }
            let row = if s.clearing_diagnostics {
                el("article")
                    .class("workflow-form")
                    .child(crate::pages::setting(
                        "Clear the diagnostic log?",
                        "This keeps your vault activity.",
                    ))
                    .child(
                        el("div")
                            .class("workflow-actions form-end")
                            .child(s.button("cancel-diagnostics", "Cancel", "text-button", Cancel))
                            .child(s.button(
                                "diagnostics-confirm",
                                "Clear log",
                                "secondary-button",
                                ConfirmDiagnostics,
                            )),
                    )
            } else {
                let stored = match count {
                    Some(1) => "One event on this device.".to_owned(),
                    Some(n) => {
                        format!("{n} events on this device.")
                    }
                    None => "Sesame couldn't read the log.".to_owned(),
                };
                let mut actions = el("div").class("workflow-actions").child(s.button(
                    "diagnostics-clear",
                    "Clear log",
                    "text-button",
                    ClearDiagnostics,
                ));
                if count.is_some() {
                    actions = actions.child(s.button(
                        "diagnostics-export",
                        "View report",
                        "secondary-button",
                        OpenReport,
                    ));
                }
                el("article")
                    .class("data-row")
                    .child(crate::pages::setting("Diagnostic log", &stored))
                    .child(actions)
            };
            let row = el("div").class("settings-list").child(row);
            return Some(section.child(row));
        }

        let open = self.preferences.diagnostics_open;
        let mut detail = el("div").class("diagnostics-detail").child(
            el("button")
                .id("recent-diagnostics")
                .attr("type", "button")
                .class("expander")
                .attr("aria-expanded", &open.to_string())
                .on_click(Msg::ToggleDiagnostics)
                .child(icon("chevron-right", 14, 1.8))
                .child(el("span").text("Recent activity")),
        );
        if self.workflows.data.diagnostics_count > 0 {
            let breakdown = |title: &str, rows: &[(&str, &str)]| {
                el("div")
                    .class("diagnostics-breakdown")
                    .child(el("strong").text(title))
                    .child(el("ul").children(rows.iter().map(|(name, count)| {
                        el("li")
                            .key(*name)
                            .child(el("span").text(*name))
                            .child(el("small").text(*count))
                    })))
            };
            detail = detail.child(widgets::reveal(
                open,
                el("div")
                    .class("diagnostics-columns")
                    .child(breakdown(
                        "By area",
                        &[("unlock", "4 events"), ("sync", "3 events · 1 flagged")],
                    ))
                    .child(breakdown(
                        "Codes",
                        &[("vault.opened", "4 times"), ("sync.retry", "1 time")],
                    )),
            ));
        }
        Some(
            el("section")
                .class("settings-group")
                .attr("aria-labelledby", "settings-group-data-diagnostics")
                .child(
                    el("h3")
                        .id("settings-group-data-diagnostics")
                        .text("Troubleshooting"),
                )
                .child(
                    el("div")
                        .class("settings-list")
                        .child(
                            el("article")
                                .key("log")
                                .class("settings-row-expandable")
                                .child(
                                    el("div")
                                        .class("setting-copy")
                                        .child(el("strong").text("Diagnostic log"))
                                        .child(el("p").text(format!(
                                            "{} on this device, with no names or passwords.",
                                            crate::pages::quantity(
                                                self.workflows.data.diagnostics_count,
                                                "event"
                                            )
                                        ))),
                                )
                                .child(
                                    el("div")
                                        .class("diagnostic-actions")
                                        .child(self.export_toggle(
                                            "diagnostics-export",
                                            "Diagnostic log",
                                            Exported::Diagnostics,
                                            WorkflowMsg::ExportDiagnostics,
                                        ))
                                        .child(
                                            el("button")
                                                .id("diagnostics-clear")
                                                .attr("type", "button")
                                                .class("text-button")
                                                .on_click(Msg::Workflow(
                                                    WorkflowMsg::ClearDiagnostics,
                                                ))
                                                .text("Clear"),
                                        ),
                                )
                                .child(detail),
                        )
                        .children(self.exported_text(Exported::Diagnostics)),
                ),
        )
    }

    fn website_icon_settings(&self) -> El<Msg> {
        let connected = &self.store.connected;
        let Some(data) = connected.data.as_ref() else {
            return el("article").child(pages::setting(
                "Website icons",
                "Unavailable for this vault.",
            ));
        };
        let icons = &data.desktop.icons;
        let status = if icons.loading {
            "Loading icons…".to_owned()
        } else {
            match icons.count {
                0 => String::new(),
                count => format!(
                    "{count} {} saved, {:.1} KB.",
                    if count == 1 { "icon" } else { "icons" },
                    icons.bytes as f64 / 1024.
                ),
            }
        };
        let description = format!("Sesame asks each saved site for its icon. {status}");
        let mut row = el("article")
            .class("settings-row-expandable")
            .child(pages::setting("Website icons", description.trim_end()));
        if connected.confirm_icons {
            row = row.child(
                el("div")
                    .class("workflow-form")
                    .child(connected.proof_submits(
                        "icons-proof",
                        "Master password",
                        ServiceAction::WebsiteIcons(Some(true)),
                    ))
                    .child(
                        el("div")
                            .class("workflow-actions")
                            .child(connected.button(
                                "icons-cancel",
                                "Cancel",
                                "text-button",
                                ServiceAction::Cancel,
                            ))
                            .child(connected.button(
                                "icons-enable",
                                "Turn on icons",
                                "primary-button",
                                ServiceAction::WebsiteIcons(Some(true)),
                            )),
                    ),
            );
        } else {
            row = row.child(
                el("div")
                    .class("website-icon-actions")
                    .children((icons.bytes > 0 || icons.loading).then(|| {
                        connected
                            .button(
                                "clear-icon-cache",
                                "Clear",
                                "text-button",
                                ServiceAction::WebsiteIcons(None),
                            )
                            .attr("aria-label", "Clear saved icons")
                    }))
                    .child(switch(
                        "toggle-website-icons",
                        "Website icons",
                        icons.enabled,
                        connected.msg(ServiceAction::WebsiteIcons(Some(!icons.enabled))),
                    )),
            );
        }
        if connected.writing || connected.success.is_some() || self.store.refresh_required {
            row = row.child(connected.status(self.store.refresh_required));
        }
        row
    }

    fn general_panel(&self) -> El<Msg> {
        let prefs = &self.workflows.security_prefs;
        let themes = el("div")
            .class("theme-toggle")
            .attr("role", "group")
            .attr("aria-label", "Theme")
            .child(marker())
            .children(
                [
                    (
                        "theme-light",
                        "Light",
                        "sun",
                        Msg::Theme(false),
                        !self.follow_system && !self.dark,
                    ),
                    (
                        "theme-system",
                        "System",
                        "monitor",
                        Msg::FollowSystem,
                        self.follow_system,
                    ),
                    (
                        "theme-dark",
                        "Dark",
                        "moon",
                        Msg::Theme(true),
                        !self.follow_system && self.dark,
                    ),
                ]
                .into_iter()
                .map(|(id, label, glyph, message, active)| {
                    el("button")
                        .id(id)
                        .attr("type", "button")
                        .class_if("active", active)
                        .attr("aria-pressed", &active.to_string())
                        .attr("aria-label", label)
                        .on_click(message)
                        .child(icon(glyph, 18, 1.8))
                        .child(el("span").text(label))
                }),
            );
        let appearance = el("div")
            .class("settings-list")
            .child(
                el("article")
                    .child(
                        el("div")
                            .class("setting-copy")
                            .child(el("strong").text("Theme")),
                    )
                    .child(themes),
            )
            .child(if self.store.backed_by_vault() {
                self.website_icon_settings()
            } else {
                let count = prefs.icon_cache_count;
                let description = match count {
                    0 => "No sample icons.".into(),
                    1 => "One sample icon.".into(),
                    _ => format!("{count} sample icons."),
                };
                el("article")
                    .child(pages::setting("Website icons", &description))
                    .child(
                        el("div")
                            .class("website-icon-actions")
                            .children((count > 0).then(|| {
                                el("button")
                                    .id("clear-icon-cache")
                                    .attr("type", "button")
                                    .class("text-button")
                                    .attr("aria-label", "Clear saved icons")
                                    .on_click(Msg::Workflow(WorkflowMsg::ClearWebsiteIconCache))
                                    .text("Clear")
                            }))
                            .child(switch(
                                "toggle-website-icons",
                                "Website icons",
                                prefs.website_icons,
                                Msg::Workflow(WorkflowMsg::ToggleWebsiteIcons),
                            )),
                    )
            });
        self.desktop_preferences(
            el("div").class("settings-groups").key("general").child(
                el("section")
                    .class("settings-group")
                    .child(el("h3").text("Appearance"))
                    .child(appearance),
            ),
        )
    }

    fn security_panel(&self) -> El<Msg> {
        let prefs = &self.workflows.security_prefs;
        let mut group = el("div").class("settings-groups").key("security");
        let connected = &self.store.connected;
        if let Some(enabled) = connected
            .data
            .as_ref()
            .and_then(|s| s.desktop.hello_enabled)
        {
            let label = if enabled {
                "Turn off Windows Hello"
            } else {
                "Turn on Windows Hello"
            };
            let body = if connected.hello_form.is_some() {
                pages::form_card(
                    el("article")
                        .child(connected.proof_submits(
                            "hello-password",
                            "Master password",
                            ServiceAction::SaveHello,
                        ))
                        .child(
                            el("div")
                                .class("workflow-actions")
                                .child(connected.button(
                                    "cancel-hello",
                                    "Cancel",
                                    "text-button",
                                    ServiceAction::Cancel,
                                ))
                                .child(connected.button(
                                    "save-hello",
                                    label,
                                    "primary-button",
                                    ServiceAction::SaveHello,
                                )),
                        ),
                )
            } else {
                el("div").class("settings-list").child(
                    el("article")
                        .child(crate::pages::setting("Unlock with Windows Hello", ""))
                        .child(switch(
                            "toggle-hello",
                            "Unlock with Windows Hello",
                            enabled,
                            connected.msg(ServiceAction::ConfigureHello(!enabled)),
                        )),
                )
            };
            group = group.child(
                el("section")
                    .class("settings-group")
                    .child(el("h3").text("Windows Hello"))
                    .child(body),
            );
        }
        group = group
            .child(
                el("section")
                    .class("settings-group")
                    .child(el("h3").text("Locking and privacy"))
                    .children(
                        self.store
                            .connected
                            .data
                            .as_ref()
                            .map(|_| self.store.connected.status(self.store.refresh_required)),
                    )
                    .child(
                        el("div")
                            .class("settings-list")
                            .child(
                                el("article")
                                    .child(
                                        el("div")
                                            .class("setting-copy")
                                            .child(el("strong").text("Lock automatically"))
                                            .child(el("p").text(notices::USE_THAT_COUNTS))
                                            .children(self.screen_lock_is_unwatched().then(|| {
                                                el("p")
                                                    .id("screen-lock-warning")
                                                    .text(notices::UNWATCHED_SCREEN)
                                            })),
                                    )
                                    .child(
                                        el("div")
                                            .class("auto-lock-options")
                                            .child(marker())
                                            .children([1u32, 5, 15, 30].into_iter().map(|m| {
                                                el("button")
                                                    .key(m)
                                                    .id(&format!("autolock-{m}"))
                                                    .attr("type", "button")
                                                    .attr(
                                                        "aria-pressed",
                                                        &(prefs.auto_lock_minutes == m).to_string(),
                                                    )
                                                    .class_if(
                                                        "active",
                                                        prefs.auto_lock_minutes == m,
                                                    )
                                                    .on_click(Msg::Workflow(
                                                        WorkflowMsg::SetAutoLockMinutes(m),
                                                    ))
                                                    .text(format!("{m} min"))
                                            })),
                                    ),
                            )
                            .child(
                                el("article")
                                    .child(crate::pages::setting("Clear copied secrets", ""))
                                    .child(
                                        el("div")
                                            .class("clipboard-clear-options")
                                            .child(marker())
                                            .children([10u32, 30, 60].into_iter().map(|s| {
                                                el("button")
                                                    .key(s)
                                                    .id(&format!("clipboard-{s}"))
                                                    .attr("type", "button")
                                                    .attr(
                                                        "aria-pressed",
                                                        &(prefs.clipboard_seconds == s).to_string(),
                                                    )
                                                    .class_if(
                                                        "active",
                                                        prefs.clipboard_seconds == s,
                                                    )
                                                    .on_click(Msg::Workflow(
                                                        WorkflowMsg::SetClipboardSeconds(s),
                                                    ))
                                                    .text(format!("{s} s"))
                                            })),
                                    ),
                            )
                            .children(
                                connected
                                    .data
                                    .iter()
                                    .flat_map(|data| self.password_switches(&data.desktop)),
                            )
                            .children((!self.store.backed_by_vault()).then(|| {
                                el("article")
                                    .child(crate::pages::setting(
                                        "Ask before showing passwords",
                                        "",
                                    ))
                                    .child(switch(
                                        "toggle-strict-presence",
                                        "Presence confirmation",
                                        prefs.strict_presence,
                                        Msg::Workflow(WorkflowMsg::ToggleStrictPresence),
                                    ))
                            }))
                            .children((!self.store.backed_by_vault()).then(|| {
                                el("article")
                                    .child(
                                        el("div")
                                            .class("setting-copy")
                                            .child(el("strong").text("Allow screenshots"))
                                            .child(
                                                el("p").text(
                                                    "The preview can't block screen capture.",
                                                ),
                                            ),
                                    )
                                    .child(switch(
                                        "toggle-screen-capture",
                                        "Allow screen capture",
                                        prefs.screen_capture_allowed,
                                        Msg::Workflow(WorkflowMsg::ToggleScreenCapture),
                                    ))
                            })),
                    ),
            )
            .children(self.store.has_sign_in().then(|| self.device_pin_form()))
            .children(
                connected
                    .data
                    .as_ref()
                    .map(|data| self.vault_key_section(&data.desktop)),
            )
            .children((!self.store.backed_by_vault()).then(|| self.sample_access()));
        group
    }

    fn sample_access(&self) -> El<Msg> {
        let prefs = &self.workflows.security_prefs;
        let action = |id: &str, class: &str, label: &str, msg: WorkflowMsg| {
            el("button")
                .id(id)
                .attr("type", "button")
                .class(class)
                .on_click(Msg::Workflow(msg))
                .text(label)
        };
        let manage =
            |id: &str, label: &str, msg| action(id, "secondary-button settings-manage", label, msg);
        let field = |id, label, value, update, submit| {
            secret_field(id, label, value, false, update, Some(submit))
        };
        let editing = |form| prefs.form == Some(form);
        let trouble = || {
            prefs
                .error
                .map(|error| widgets::trouble_note("access-error", error))
        };
        let list = el("div")
            .class("settings-list")
            .child(
                el("article")
                    .key("password")
                    .child(crate::pages::setting("Master password", ""))
                    .children((!editing(AccessForm::Password)).then(|| {
                        manage(
                            "open-change-password",
                            "Change",
                            WorkflowMsg::AccessForm(Some(AccessForm::Password)),
                        )
                    })),
            )
            .children(editing(AccessForm::Password).then(|| {
                el("article")
                    .key("password-form")
                    .class("workflow-form")
                    .child(field(
                        "change-pass-current",
                        "Current password or recovery kit",
                        &prefs.change_current,
                        WorkflowMsg::ChangePassCurrent,
                        WorkflowMsg::SubmitChangePassword,
                    ))
                    .child(
                        el("div")
                            .class("workflow-form-row")
                            .child(field(
                                "change-pass-next",
                                "New password",
                                &prefs.change_next,
                                WorkflowMsg::ChangePassNext,
                                WorkflowMsg::SubmitChangePassword,
                            ))
                            .child(field(
                                "change-pass-confirm",
                                "Confirm new password",
                                &prefs.change_confirm,
                                WorkflowMsg::ChangePassConfirm,
                                WorkflowMsg::SubmitChangePassword,
                            )),
                    )
                    .children(trouble())
                    .child(
                        el("div")
                            .class("workflow-actions")
                            .child(action(
                                "cancel-change-password",
                                "text-button",
                                "Cancel",
                                WorkflowMsg::AccessForm(None),
                            ))
                            .child(action(
                                "submit-change-password",
                                "primary-button",
                                "Change password",
                                WorkflowMsg::SubmitChangePassword,
                            )),
                    )
            }))
            .child(
                el("article")
                    .key("pin")
                    .child(crate::pages::setting(
                        "Unlock PIN",
                        if prefs.pin_enabled { "On" } else { "Off" },
                    ))
                    .children((!editing(AccessForm::Pin)).then(|| {
                        el("div")
                            .class("workflow-actions")
                            .children(prefs.pin_enabled.then(|| {
                                action(
                                    "settings-remove-pin",
                                    "text-button",
                                    "Remove PIN",
                                    WorkflowMsg::RemovePin,
                                )
                            }))
                            .child(manage(
                                "open-pin",
                                if prefs.pin_enabled {
                                    "Change PIN"
                                } else {
                                    "Set PIN"
                                },
                                WorkflowMsg::AccessForm(Some(AccessForm::Pin)),
                            ))
                    })),
            )
            .children(editing(AccessForm::Pin).then(|| {
                el("article")
                    .key("pin-form")
                    .class("workflow-form")
                    .child(field(
                        "settings-pin-input",
                        "New PIN, 4 to 12 digits",
                        &prefs.pin_draft,
                        WorkflowMsg::PinDraft,
                        WorkflowMsg::EnablePin,
                    ))
                    .children(trouble())
                    .child(
                        el("div")
                            .class("workflow-actions")
                            .child(action(
                                "cancel-pin",
                                "text-button",
                                "Cancel",
                                WorkflowMsg::AccessForm(None),
                            ))
                            .child(action(
                                "settings-enable-pin",
                                "primary-button",
                                "Save PIN",
                                WorkflowMsg::EnablePin,
                            )),
                    )
            }))
            .child(
                el("article")
                    .key("kit")
                    .child(crate::pages::setting(
                        "Recovery kit",
                        "Opens your vault if you forget your password.",
                    ))
                    .child(
                        el("div")
                            .class("workflow-actions")
                            .child(action(
                                "settings-replace-recovery",
                                "secondary-button settings-manage",
                                "Replace",
                                WorkflowMsg::ReplaceRecoveryKit,
                            ))
                            .child(manage(
                                "settings-export-recovery",
                                "Save a copy",
                                WorkflowMsg::ExportRecoveryKit,
                            )),
                    ),
            );
        el("section")
            .class("settings-group")
            .child(el("h3").text("Password and recovery"))
            .child(list)
    }

    fn device_pin_form(&self) -> El<Msg> {
        let prefs = &self.workflows.security_prefs;
        let fields = &prefs.device;
        let busy = self.store.pin_busy();
        let field = |id, label, value, update| {
            let submit = (!prefs.pin_enabled).then_some(WorkflowMsg::SaveDevicePin);
            secret_field(id, label, value, busy, update, submit)
        };
        let editing = prefs.form == Some(AccessForm::Pin);
        let password = field(
            "device-password",
            "Master password",
            &fields.password,
            WorkflowMsg::DevicePassword,
        );
        let row = el("div").class("workflow-form-row");
        let row = if prefs.pin_enabled {
            row.child(field(
                "device-recovery",
                "Recovery kit",
                &fields.recovery,
                WorkflowMsg::DeviceRecovery,
            ))
        } else {
            row.child(field(
                "device-pin",
                "New PIN",
                &fields.pin,
                WorkflowMsg::DevicePin,
            ))
            .child(field(
                "device-confirm",
                "Confirm PIN",
                &fields.confirm,
                WorkflowMsg::DeviceConfirmation,
            ))
        };
        let help = match (prefs.pin_enabled, prefs.windows_hello_available) {
            (true, true) => {
                "This also deletes the backups in this vault folder and turns off Windows Hello. With Sync on, it removes only the PIN."
            }
            (true, false) => {
                "This also deletes the backups in this vault folder. With Sync on, it removes only the PIN."
            }
            (false, _) => "Use 6 to 12 digits. Avoid sequences and repeats.",
        };
        let save = if busy {
            "Saving…"
        } else if prefs.pin_enabled {
            "Remove PIN"
        } else {
            "Set PIN"
        };
        let button = |id: &str, class: &str, label: &str, msg: WorkflowMsg| {
            el("button")
                .id(id)
                .attr("type", "button")
                .class(class)
                .attr_if("disabled", "", busy)
                .on_click(Msg::Workflow(msg))
                .text(label)
        };
        let list = el("div")
            .class("settings-list")
            .child(
                el("article")
                    .key("pin")
                    .child(crate::pages::setting(
                        "Unlock PIN",
                        if prefs.pin_enabled { "On" } else { "Off" },
                    ))
                    .children((!editing).then(|| {
                        button(
                            "open-pin",
                            "secondary-button settings-manage",
                            save,
                            WorkflowMsg::AccessForm(Some(AccessForm::Pin)),
                        )
                    })),
            )
            .children(fields.notice.map(|notice| {
                el("article").key("notice").child(
                    el("p")
                        .id("device-notice")
                        .attr("role", "status")
                        .class("workflow-notice")
                        .text(notice),
                )
            }))
            .children(fields.error.as_ref().map(|err| {
                el("article").key("error").child(
                    el("p")
                        .id("device-error")
                        .attr("role", "alert")
                        .class("workflow-notice danger")
                        .text(err.to_string()),
                )
            }))
            .children(editing.then(|| {
                el("article")
                    .key("pin-form")
                    .class("workflow-form")
                    .child(el("p").text(help))
                    .child(password)
                    .child(row)
                    .child(
                        el("div")
                            .class("workflow-actions")
                            .child(button(
                                "cancel-pin",
                                "text-button",
                                "Cancel",
                                WorkflowMsg::AccessForm(None),
                            ))
                            .child(button(
                                "save-device-pin",
                                if prefs.pin_enabled {
                                    "danger-button"
                                } else {
                                    "primary-button"
                                },
                                save,
                                WorkflowMsg::SaveDevicePin,
                            )),
                    )
            }));
        el("section")
            .class("settings-group")
            .key("device-pin-section")
            .child(el("h3").text("Unlocking"))
            .child(list)
    }

    pub(super) fn export_form(&self, format: backend::ExportFormat) -> El<Msg> {
        use ServiceAction::{Cancel, ConfirmExport};
        use backend::ExportFormat::*;
        let s = &self.store.connected;
        let has_passkeys = self.logins.iter().any(|login| {
            login
                .options
                .as_ref()
                .is_some_and(|o| !o.passkeys.is_empty())
        });
        let (title, warning) = match format {
            Backup => (
                if self.page == Some(Page::Backups) {
                    "Save a copy"
                } else {
                    "Save an encrypted backup"
                },
                "It opens with your master password or recovery kit.",
            ),
            Csv if has_passkeys => (
                "Export to CSV",
                "Anyone with this file can read your passwords. It holds only logins, without their passkeys, and identities go in a second file. Don't open it in a spreadsheet, which can run a saved value as a formula.",
            ),
            Csv => (
                "Export to CSV",
                "Anyone with this file can read your passwords. It holds only logins, and identities go in a second file. Don't open it in a spreadsheet, which can run a saved value as a formula.",
            ),
            Json => (
                "Export to JSON",
                "Anyone with this file can read every item, including attachments, passkeys and Trash. It leaves out previous versions.",
            ),
        };
        el("article")
            .class("workflow-form")
            .children(if format == Backup {
                vec![crate::pages::setting(title, warning)]
            } else {
                vec![
                    el("strong").text(title),
                    el("p").class("workflow-notice danger").text(warning),
                ]
            })
            .child(s.proof_submits("export-proof", "Master password", ConfirmExport))
            .child(
                el("div")
                    .class("workflow-actions form-end")
                    .child(s.button("export-cancel", "Cancel", "text-button", Cancel))
                    .child(s.button("export-save", "Save…", "primary-button", ConfirmExport)),
            )
    }

    fn export_panel(&self) -> El<Msg> {
        use ServiceAction::BeginExport;
        use backend::ExportFormat::*;
        let s = &self.store.connected;
        let group = |title: &str| {
            el("section")
                .key(title)
                .class("settings-group")
                .child(el("h3").text(title))
        };
        let list = || el("div").class("settings-list");
        const OUT: &str = "Take your data out";
        if let Some(format) = s.export {
            return group(OUT).child(list().child(self.export_form(format)));
        }
        let row = |format: backend::ExportFormat, title: &str, detail: &str| {
            el("article")
                .key(title)
                .class("data-row")
                .child(crate::pages::setting(title, detail))
                .child(
                    s.button(
                        &format!("export-file-{}", format as usize),
                        "Export",
                        "secondary-button",
                        BeginExport(format),
                    )
                    .attr("aria-label", &format!("Export: {title}")),
                )
        };
        el("div")
            .class("settings-groups")
            .child(group(OUT).child(list().child(row(
                Backup,
                "Encrypted backup",
                "Your whole vault in one locked file.",
            ))))
            .child(
                group("Readable files")
                    .child(
                        el("p")
                            .class("settings-warning")
                            .text("Anyone who gets one of these can read what's inside."),
                    )
                    .child(list().child(row(Json, "Everything (JSON)", "")).child(row(
                        Csv,
                        "Logins and identities (CSV)",
                        "Saved as two files.",
                    ))),
            )
    }

    fn import_picker(&self) -> El<Msg> {
        let s = &self.store.connected;
        let chosen = self.workflows.import_source;
        let picker = self.workflows.import_picker.view_with(
            chosen.as_ref(),
            |e| Msg::Workflow(WorkflowMsg::PickImport(e)),
            |option, _| option.child(el("span").class("menu-check").child(icon("check", 16, 1.8))),
        );
        let source = chosen
            .and_then(|i| backend::IMPORT_SOURCES.get(i))
            .map(|(id, _)| *id);
        let detail = match source {
            Some("bitwarden-csv") => {
                "Bitwarden CSV brings only logins. Bitwarden JSON also brings notes, cards, identities and SSH keys."
            }
            Some("keepass-csv") => {
                "KeePass CSV leaves out attachments and passkeys. Choose KeePassXC to bring them."
            }
            _ => "",
        };
        let choose_file = chosen.map(|format| {
            s.button(
                "import-choose",
                "Choose file",
                "primary-button",
                ServiceAction::ChooseImport(format),
            )
        });
        let (choose_here, choose_below) = if source == Some(backend::KEEPASS_DATABASE) {
            (None, choose_file)
        } else {
            (choose_file, None)
        };
        let password = chosen.zip(choose_below).map(|(format, choose_file)| {
            el("article")
                .class("workflow-form")
                .child(s.proof_submits(
                    "import-database-password",
                    "Database password",
                    ServiceAction::ChooseImport(format),
                ))
                .child(
                    el("div")
                        .class("workflow-actions form-end")
                        .child(choose_file),
                )
        });
        el("div")
            .class("settings-list")
            .child(
                el("article")
                    .class("data-row import-row")
                    .child(crate::pages::setting("Import from another app", detail))
                    .child(
                        el("div")
                            .class("import-choice")
                            .child(
                                el("div")
                                    .class("sort-control")
                                    .child(
                                        picker
                                            .trigger
                                            .class("sort-select-trigger")
                                            .children(chosen.is_none().then(|| {
                                                el("span")
                                                    .class("picker-placeholder")
                                                    .text("Choose an app")
                                            }))
                                            .child(chevron_down()),
                                    )
                                    .children(
                                        picker.popup.map(|p| p.class("choice-menu select-menu")),
                                    ),
                            )
                            .children(choose_here),
                    ),
            )
            .children(password)
    }

    fn import_panel(&self) -> El<Msg> {
        use ServiceAction::*;
        let s = &self.store.connected;
        let mut group = el("section")
            .class("settings-group")
            .child(el("h3").text("Bring your data in"));
        if let Some(plan) = &s.import_plan {
            let count = plan.total;
            let holds_saved = plan.already_saved + plan.documents_already_saved > 0;
            let may_skip = holds_saved && !s.include_duplicates;
            let line = |label: &'static str, n: usize| {
                el("article")
                    .key(label)
                    .class("count-row")
                    .child(el("span").text(label))
                    .child(el("strong").text(n.to_string()))
            };
            if plan.codes || plan.left_out > 0 {
                let noun = if plan.codes { "code" } else { "item" };
                let rows = plan.groups.iter().flat_map(|group| {
                    std::iter::once(line(group.label, group.count)).chain(
                        group
                            .reasons
                            .iter()
                            .map(|&(label, n)| line(label, n).class("count-row import-reason")),
                    )
                });
                group = group.child(
                    el("div")
                        .id("import-accounting")
                        .class("settings-list")
                        .child(
                            el("article")
                                .child(el("strong").text(format!("What happens to each {noun}"))),
                        )
                        .children(rows)
                        .child(line("In this file", plan.supplied)),
                );
            }
            let mut list = el("div")
                .class("settings-list")
                .child(el("article").child(crate::pages::setting(
                    plan.source,
                    vault_text(&plan.file).as_ref(),
                )))
                .children(
                    plan.counts
                        .iter()
                        .filter(|(_, count)| *count > 0)
                        .map(|&(label, n)| line(label, n)),
                );
            if holds_saved {
                list = list.child(
                    el("article")
                        .class("data-row")
                        .child(crate::pages::setting(
                            "Already in your vault",
                            if plan.already_saved == 0 {
                                if s.include_duplicates {
                                    "Sesame adds these documents again, even exact copies."
                                } else {
                                    "Sesame skips documents that are exact copies."
                                }
                            } else if s.include_duplicates {
                                "Sesame adds these logins again, even exact copies."
                            } else if plan.from_keepass {
                                "Sesame skips exact copies and adds the rest as separate logins, also when only the folder is different or a tag is new."
                            } else {
                                "Sesame skips exact copies and adds the rest as separate logins."
                            },
                        ))
                        .child(s.button(
                            "include-matches",
                            if s.include_duplicates {
                                "Skip exact copies"
                            } else {
                                "Add anyway"
                            },
                            "secondary-button",
                            ToggleDuplicates,
                        )),
                );
            }
            let confirm = el("article")
                .class("workflow-form")
                .children(plan.notes.iter().map(|note| el("p").key(note.clone()).text(note)))
                .child(el("p").text(if plan.encrypted {
                    "This never overwrites your logins."
                } else {
                    "This never overwrites your logins. The file isn't encrypted, so delete it after you check the import."
                }))
                .child(if count == 0 {
                    s.proof_field("import-proof", "Master password")
                } else {
                    s.proof_submits("import-proof", "Master password", ConfirmImport)
                })
                .child(
                    el("div")
                        .class("workflow-actions form-end")
                        .child(s.button("import-cancel", "Cancel", "text-button", Cancel))
                        .child(
                            s.button(
                                "import-commit",
                                &format!(
                                    "Import {}{count} {}",
                                    if may_skip { "up to " } else { "" },
                                    if count == 1 { "item" } else { "items" }
                                ),
                                "primary-button",
                                ConfirmImport,
                            )
                            .attr_if("disabled", "", count == 0),
                        ),
                );
            group = group.child(list.child(confirm));
        } else {
            group = group.child(self.import_picker());
        }
        group
    }

    fn export_toggle(
        &self,
        id: &str,
        title: &str,
        which: Exported,
        export: WorkflowMsg,
    ) -> El<Msg> {
        let data = &self.workflows.data;
        let shown = data.shows(which) && data.exported(which).is_some();
        let (label, msg) = if shown {
            ("Hide", WorkflowMsg::CloseExport(which))
        } else {
            ("Export", export)
        };
        el("button")
            .id(id)
            .attr("type", "button")
            .class("secondary-button settings-manage export-toggle")
            .attr("aria-expanded", &shown.to_string())
            .attr("aria-label", &format!("{label}: {title}"))
            .on_click(Msg::Workflow(msg))
            .text(label)
    }

    fn exported_text(&self, which: Exported) -> Option<El<Msg>> {
        let text = self.workflows.data.exported(which)?;
        let (id, name) = match which {
            Exported::Diagnostics => ("diagnostics-output", "Exported diagnostics"),
            _ => ("data-export-output", "Exported items"),
        };
        let copy = Msg::Workflow(WorkflowMsg::CopyExport(which));
        let copied = self.copy.confirms(&copy);
        let count = self.workflows.data.exported_count;
        let made = match which {
            Exported::Diagnostics => {
                crate::pages::quantity(self.workflows.data.diagnostics_count, "event")
            }
            _ => crate::pages::quantity(count, "item"),
        };
        Some(
            widgets::reveal(
                self.workflows.data.shows(which),
                el("div")
                    .class("exported")
                    .child(
                        el("div")
                            .class("exported-head")
                            .child(
                                el("strong")
                                    .attr("role", "status")
                                    .text(format!("{made} exported")),
                            )
                            .child(
                                el("button")
                                    .id(&format!("copy-{id}"))
                                    .attr("type", "button")
                                    .class("copy-button copy-all")
                                    .class_if("copied", copied)
                                    .on_click(copy)
                                    .child(if copied {
                                        icon("check", 15, 2.2)
                                    } else {
                                        icon("copy", 16, 1.7)
                                    })
                                    .child(el("span").text(if copied {
                                        "Copied"
                                    } else {
                                        "Copy all"
                                    })),
                            ),
                    )
                    .child(
                        el("div").class("report-box").child(
                            el("pre")
                                .id(id)
                                .class("report-text")
                                .attr("tabindex", "0")
                                .attr("aria-label", name)
                                .text(text),
                        ),
                    ),
            )
            .key(format!("exported-{which:?}")),
        )
    }

    fn data_panel(&self) -> El<Msg> {
        let data = &self.workflows.data;
        let group = el("div").class("settings-groups").key("data");
        let mut import_section = el("div")
            .class("workflow-form")
            .child(
                el("div")
                    .class("workflow-field")
                    .child(
                        el("label")
                            .attr("for", "import-csv-input")
                            .text("Paste CSV or JSON"),
                    )
                    .child(
                        el("textarea")
                            .id("import-csv-input")
                            .attr("value", &data.import_input)
                            .on_input(|v| Msg::Workflow(WorkflowMsg::ImportInput(v))),
                    ),
            )
            .child(
                el("div")
                    .class("workflow-actions")
                    .children(data.import_preview.is_some().then(|| {
                        el("button")
                            .attr("type", "button")
                            .class("text-button")
                            .on_click(Msg::Workflow(WorkflowMsg::CancelImport))
                            .text("Cancel")
                    }))
                    .child(
                        el("button")
                            .id("import-preview")
                            .attr("type", "button")
                            .class("secondary-button")
                            .attr_if("disabled", "", data.import_input.trim().is_empty())
                            .on_click(Msg::Workflow(WorkflowMsg::PreviewImport))
                            .text("Preview import"),
                    )
                    .children(data.import_preview.as_ref().map(|rows| {
                        el("button")
                            .id("import-commit")
                            .attr("type", "button")
                            .class("primary-button")
                            .on_click(Msg::Workflow(WorkflowMsg::CommitImport))
                            .text(format!("Import {} items", rows.len()))
                    })),
            );
        if let Some(err) = data.import_error {
            import_section = import_section.child(
                el("p")
                    .class("workflow-notice danger")
                    .attr("role", "alert")
                    .text(err),
            );
        }
        let removal = if data.delete_confirm {
            el("article")
                .class("workflow-form")
                .child(crate::pages::setting("Delete this vault and its local backups?", "This removes every item, its history, browser pairings and the backups in this profile. Copies you exported elsewhere stay."))
                .child(
                    el("input")
                        .id("delete-vault-proof")
                        .class("proof-input")
                        .attr("type", "password")
                        .attr("placeholder", "Master password")
                        .attr("aria-label", "Master password")
                        .secret_value(&data.delete_proof)
                        .on_secret_input(|s| Msg::Workflow(WorkflowMsg::DeleteVaultProof(s))),
                )
                .children(data.delete_error.map(|err| {
                    el("p")
                        .class("workflow-notice danger")
                        .attr("role", "alert")
                        .text(err)
                }))
                .child(
                    el("div")
                        .class("workflow-actions form-end")
                        .child(
                            el("button")
                                .attr("type", "button")
                                .class("text-button")
                                .on_click(Msg::Workflow(WorkflowMsg::CancelDeleteVault))
                                .text("Cancel"),
                        )
                        .child(
                            el("button")
                                .id("confirm-delete-vault")
                                .attr("type", "button")
                                .class("danger-button")
                                .on_click(Msg::Workflow(WorkflowMsg::ConfirmDeleteVault))
                                .text("Delete permanently"),
                        ),
                )
        } else {
            el("article")
                .class("data-row")
                .child(crate::pages::setting(
                    "Delete this vault",
                    "This also deletes the backups in its folder.",
                ))
                .child(
                    el("button")
                        .id("delete-local-vault")
                        .attr("type", "button")
                        .class("secondary-button danger")
                        .on_click(Msg::Workflow(WorkflowMsg::RequestDeleteVault))
                        .text("Delete vault"),
                )
        };
        let danger_section = el("section")
            .class("settings-group")
            .child(el("h3").text("This device"))
            .child(el("div").class("settings-list").child(removal));
        if self.store.connected.data.is_some() {
            let s = &self.store.connected;
            let group = group.children(s.news(self.store.refresh_required));
            if s.export.is_some() {
                return group.child(self.export_panel());
            }
            if s.import_plan.is_some() {
                return group.child(self.import_panel());
            }
            return group
                .child(self.import_panel())
                .child(self.export_panel())
                .children(self.diagnostics())
                .child(danger_section);
        }
        let exported = |id: &str, title: &str, which: Exported, msg: WorkflowMsg| {
            el("article")
                .child(crate::pages::setting(
                    title,
                    "Anyone with this file can read it.",
                ))
                .child(self.export_toggle(id, title, which, msg))
        };
        group
            .child(
                el("section")
                    .class("settings-group")
                    .child(el("h3").text("Bring your data in"))
                    .child(import_section),
            )
            .child(
                el("section")
                    .class("settings-group")
                    .child(el("h3").text("Take your data out"))
                    .child(
                        el("div")
                            .class("settings-list")
                            .child(exported(
                                "export-json",
                                "Full export (JSON)",
                                Exported::Json,
                                WorkflowMsg::ExportJson,
                            ))
                            .children(self.exported_text(Exported::Json))
                            .child(exported(
                                "export-csv",
                                "Logins (CSV)",
                                Exported::Csv,
                                WorkflowMsg::ExportCsv,
                            ))
                            .children(self.exported_text(Exported::Csv)),
                    ),
            )
            .children(self.diagnostics())
            .child(danger_section)
    }

    fn attention_mark(&self, tab: SettingsTab) -> Vec<El<Msg>> {
        if !self.needs_attention(tab) {
            return vec![];
        }
        vec![
            el("span")
                .class("settings-section-attention")
                .attr("aria-hidden", "true"),
            el("span").class("sr-only").text(", needs attention"),
        ]
    }

    pub(super) fn settings(&self) -> El<Msg> {
        let active = self.workflows.settings_tab;
        let panel_id = |tab: SettingsTab| tab.id().replace("-tab-", "-panel-");
        let tabs = if self.compact_settings {
            let picker = self.workflows.settings_picker.view_with(
                Some(&active),
                |e| Msg::Workflow(WorkflowMsg::PickSettings(e)),
                |option, &tab| {
                    option
                        .children(self.attention_mark(tab))
                        .child(el("span").class("menu-check").child(icon("check", 16, 1.8)))
                },
            );
            let elsewhere = SettingsTab::ALL
                .into_iter()
                .find(|&tab| tab != active && self.needs_attention(tab));
            el("div")
                .class("sort-control")
                .child(
                    picker
                        .trigger
                        .class("sort-select-trigger")
                        .children(
                            elsewhere
                                .map(|tab| self.attention_mark(tab))
                                .into_iter()
                                .flatten(),
                        )
                        .child(chevron_down()),
                )
                .children(picker.popup.map(|p| p.class("choice-menu select-menu")))
        } else {
            el("div")
                .class("settings-sections")
                .attr("role", "tablist")
                .attr("aria-label", "Settings sections")
                .attr("aria-orientation", "vertical")
                .child(marker())
                .children(SettingsTab::ALL.into_iter().flat_map(|tab| {
                    let selected = active == tab;
                    let glyph = match tab {
                        SettingsTab::General => "sliders",
                        SettingsTab::Security => "lock",
                        SettingsTab::Account => "user",
                        SettingsTab::Sync => "refresh",
                        SettingsTab::Browser => "browser",
                        SettingsTab::Extras => "grid",
                        SettingsTab::Data => "folder",
                        SettingsTab::About => "info",
                    };
                    let button = el("button")
                        .id(tab.id())
                        .attr("type", "button")
                        .attr("role", "tab")
                        .class_if("active", selected)
                        .attr("aria-selected", &selected.to_string())
                        .attr("aria-controls", &panel_id(tab))
                        .attr("tabindex", if selected { "0" } else { "-1" })
                        .on_key(move |e| match e.key {
                            Key::Down | Key::Right => {
                                Some(Msg::Workflow(WorkflowMsg::SelectSettingsTab(tab.next())))
                            }
                            Key::Up | Key::Left => {
                                Some(Msg::Workflow(WorkflowMsg::SelectSettingsTab(tab.prev())))
                            }
                            Key::Home => Some(Msg::Workflow(WorkflowMsg::SelectSettingsTab(
                                SettingsTab::General,
                            ))),
                            Key::End => Some(Msg::Workflow(WorkflowMsg::SelectSettingsTab(
                                SettingsTab::About,
                            ))),
                            _ => None,
                        })
                        .on_click(Msg::Workflow(WorkflowMsg::SelectSettingsTab(tab)))
                        .child(icon(glyph, 16, 1.8))
                        .child(el("span").text(tab.label()))
                        .children(self.attention_mark(tab));
                    (tab == SettingsTab::About)
                        .then(|| el("hr").attr("aria-hidden", "true"))
                        .into_iter()
                        .chain([button])
                }))
        };
        let content = match active {
            SettingsTab::General => self.general_panel(),
            SettingsTab::Security => self.security_panel(),
            SettingsTab::Account => self.account_panel(),
            SettingsTab::Sync => self.sync_panel(),
            SettingsTab::Browser => self.browser_panel(),
            SettingsTab::Extras => self.extras_panel(),
            SettingsTab::Data => self.data_panel(),
            SettingsTab::About => self.about_panel(),
        };
        let panel = el("div")
            .class("settings-panel")
            .id(&panel_id(active))
            .attr(
                "role",
                if self.compact_settings {
                    "region"
                } else {
                    "tabpanel"
                },
            )
            .attr(
                "aria-labelledby",
                if self.compact_settings {
                    "settings-picker"
                } else {
                    active.id()
                },
            )
            .child(content);
        el("section").class("workspace utility-workspace").child(
            el("section")
                .class("settings-view")
                .child(
                    el("header")
                        .class("view-header")
                        .child(el("div").child(el("h2").text("Settings"))),
                )
                .child(el("div").class("settings-layout").child(tabs).child(panel)),
        )
    }
}
