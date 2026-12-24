use super::*;
use crate::workflows::{SettingsTab, WorkflowMsg};

#[derive(Default)]
pub(super) struct Panels {
    pub(super) diagnostics_open: bool,
    pub(super) data_tab: bool,
}

pub(super) fn settings_tab_id(data: bool) -> &'static str {
    if data {
        SettingsTab::Data.id()
    } else {
        SettingsTab::General.id()
    }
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
        .child(el("span"))
}

impl Desktop {
    fn diagnostics(&self) -> El<Msg> {
        if self.store.backed_by_vault() {
            use ServiceAction::*;
            let s = &self.store.connected;
            let section = el("section")
                .class("settings-group")
                .child(el("h3").text("Local diagnostics"));
            let Some(data) = s.data.as_ref() else {
                return section;
            };
            if let Some(report) = &s.report {
                return section.child(self.report_panel(report));
            }
            let count = data.desktop.diagnostics;
            let mut row = el("article")
                .class("workflow-form")
                .child(el("p").text(match count {
                    Some(1) => "One event is stored on this device.".to_owned(),
                    Some(n) => format!("{n} events are stored on this device."),
                    None => "Sesame couldn't read the local log.".to_owned(),
                }));
            if s.clearing_diagnostics {
                row = row
                    .child(el("strong").text("Clear the diagnostic log on this device?"))
                    .child(el("p").text("Your vault activity stays in Activity."))
                    .child(
                        el("div")
                            .class("workflow-actions")
                            .child(s.button(
                                "diagnostics-confirm",
                                "Clear log",
                                "secondary-button",
                                ConfirmDiagnostics,
                            ))
                            .child(s.button("cancel-diagnostics", "Cancel", "text-button", Cancel)),
                    );
            } else {
                row = row
                    .child(el("p").text("You see the exact report before you save or send it."))
                    .child(
                        el("div")
                            .class("workflow-actions")
                            .child(
                                s.button(
                                    "diagnostics-export",
                                    "View report",
                                    "secondary-button",
                                    OpenReport,
                                )
                                .attr_if(
                                    "disabled",
                                    "",
                                    count.is_none_or(|n| n == 0),
                                ),
                            )
                            .child(s.button(
                                "diagnostics-clear",
                                "Clear log",
                                "text-button",
                                ClearDiagnostics,
                            )),
                    );
            }
            return section.child(row);
        }

        let mut detail = el("details")
            .class("diagnostics-detail")
            .attr_if("open", "", self.preferences.diagnostics_open)
            .child(
                el("summary")
                    .on_click(Msg::ToggleDiagnostics)
                    .child(icon("chevron-right", 14, 1.8))
                    .text("Recent activity"),
            );
        if self.preferences.diagnostics_open && self.workflows.data.diagnostics_count > 0 {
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
            detail = detail.child(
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
            );
        }
        el("section")
            .class("settings-group")
            .attr("aria-labelledby", "settings-group-data-diagnostics")
            .child(
                el("h3")
                    .id("settings-group-data-diagnostics")
                    .text("Diagnostics"),
            )
            .child(
                el("div").class("settings-list").child(
                    el("article")
                        .class("settings-row-expandable")
                        .child(
                            el("div")
                                .class("setting-copy")
                                .child(el("strong").text("Local diagnostics"))
                                .child(el("p").text(format!(
                                    "{} events stored. Events record categories and timing only.",
                                    self.workflows.data.diagnostics_count
                                ))),
                        )
                        .child(
                            el("div")
                                .class("diagnostic-actions")
                                .child(
                                    el("button")
                                        .id("diagnostics-export")
                                        .attr("type", "button")
                                        .class("secondary-button settings-manage")
                                        .on_click(Msg::Workflow(WorkflowMsg::ExportDiagnostics))
                                        .text("Export"),
                                )
                                .child(
                                    el("button")
                                        .id("diagnostics-clear")
                                        .attr("type", "button")
                                        .class("text-button")
                                        .on_click(Msg::Workflow(WorkflowMsg::ClearDiagnostics))
                                        .text("Clear"),
                                ),
                        )
                        .child(detail),
                ),
            )
    }

    fn website_icon_settings(&self) -> El<Msg> {
        let connected = &self.store.connected;
        let Some(data) = connected.data.as_ref() else {
            return el("article").child(pages::setting(
                "Website icons",
                "Website icons are unavailable for this vault.",
            ));
        };
        let icons = &data.desktop.icons;
        let status = if icons.loading {
            "Loading icons.".to_owned()
        } else {
            format!(
                "{} cached icons, {:.1} KB.",
                icons.count,
                icons.bytes as f64 / 1024.
            )
        };
        let description = format!(
            "Sesame fetches each site's icon once and keeps it for 30 days, so each saved site sees one request. {status}"
        );
        let mut row = el("article")
            .class("settings-row-expandable")
            .child(pages::setting("Website icons", &description));
        if connected.confirm_icons {
            row = row.child(
                el("div")
                    .class("workflow-form workflow-field")
                    .child(connected.proof_input("icons-proof", "Master password"))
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
                    .child(
                        connected
                            .button(
                                "clear-icon-cache",
                                "Clear cache",
                                "text-button",
                                ServiceAction::WebsiteIcons(None),
                            )
                            .attr_if("disabled", "", icons.bytes == 0 && !icons.loading),
                    )
                    .child(switch(
                        "toggle-website-icons",
                        "Website icons",
                        icons.enabled,
                        connected.msg(ServiceAction::WebsiteIcons(Some(!icons.enabled))),
                    )),
            );
        }
        if connected.writing
            || connected.error.is_some()
            || connected.success.is_some()
            || self.store.refresh_required
        {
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
                            .child(el("strong").text("Theme"))
                            .child(el("p").text("System follows your device's appearance.")),
                    )
                    .child(themes),
            )
            .child(if self.store.backed_by_vault() {
                self.website_icon_settings()
            } else {
                let count = prefs.icon_cache_count;
                let description = match count {
                    0 => "The preview has no sample icons.".into(),
                    1 => "The preview has one sample icon.".into(),
                    _ => format!("The preview has {count} sample icons."),
                };
                el("article")
                    .child(pages::setting("Website icons", &description))
                    .child(
                        el("div")
                            .class("website-icon-actions")
                            .child(
                                el("button")
                                    .id("clear-icon-cache")
                                    .attr_if("disabled", "", count == 0)
                                    .attr("type", "button")
                                    .class("text-button")
                                    .on_click(Msg::Workflow(WorkflowMsg::ClearWebsiteIconCache))
                                    .text("Clear cache"),
                            )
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
        if let Some(notice) = &prefs.notice {
            group = group.child(
                el("p")
                    .class("workflow-notice")
                    .attr("role", "status")
                    .text(notice),
            );
        }
        if let Some(err) = prefs.error {
            group = group.child(
                el("p")
                    .class("workflow-notice danger")
                    .attr("role", "alert")
                    .text(err),
            );
        }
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
                el("div")
                    .class("workflow-form")
                    .child(connected.proof_input("hello-password", "Master password"))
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
                    )
            } else {
                el("div").class("settings-list").child(
                    el("article")
                        .child(crate::pages::setting(
                            "Unlock with Windows Hello",
                            "Use Windows Hello to open this vault on this device.",
                        ))
                        .child(switch(
                            "toggle-hello",
                            label,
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
                    .child(el("h3").text("This device"))
                    .children(self.store.connected.data.as_ref().map(|_|self.store.connected.status(self.store.refresh_required)))
                    .child(
                        el("div")
                            .class("settings-list")
                            .child(
                                el("article")
                                    .child(
                                        el("div")
                                            .class("setting-copy")
                                            .child(el("strong").text("Automatic lock"))
                                            .child(el("p").text(format!(
                                                "Locks after {} without using Sesame. Activity in other apps does not count.",
                                                if prefs.auto_lock_minutes == 1 {
                                                    "1 minute".into()
                                                } else {
                                                    format!("{} minutes", prefs.auto_lock_minutes)
                                                }
                                            ))),
                                    )
                                    .child(
                                        el("div").class("auto-lock-options").child(marker()).children(
                                            [1u32, 5, 15, 30].into_iter().map(|m| {
                                                el("button")
                                                    .key(m)
                                                    .id(&format!("autolock-{m}"))
                                                    .attr("type", "button")
                                                    .attr("aria-pressed",&(prefs.auto_lock_minutes==m).to_string())
                                                    .class_if("active", prefs.auto_lock_minutes == m)
                                                    .on_click(Msg::Workflow(
                                                        WorkflowMsg::SetAutoLockMinutes(m),
                                                    ))
                                                    .text(format!("{m} min"))
                                            }),
                                        ),
                                    ),
                            )
                            .child(
                                el("article")
                                    .child(
                                        el("div")
                                            .class("setting-copy")
                                            .child(el("strong").text("Clipboard timeout"))
                                            .child(el("p").text(format!(
                                                "Clears copied secrets after {} seconds.",
                                                prefs.clipboard_seconds
                                            ))),
                                    )
                                    .child(
                                        el("div").class("clipboard-clear-options").child(marker()).children(
                                            [10u32, 30, 60].into_iter().map(|s| {
                                                el("button")
                                                    .key(s)
                                                    .id(&format!("clipboard-{s}"))
                                                    .attr("type", "button")
                                                    .attr("aria-pressed",&(prefs.clipboard_seconds==s).to_string())
                                                    .class_if("active", prefs.clipboard_seconds == s)
                                                    .on_click(Msg::Workflow(
                                                        WorkflowMsg::SetClipboardSeconds(s),
                                                    ))
                                                    .text(format!("{s} s"))
                                            }),
                                        ),
                                    ),
                            )
                            .children(connected.data.iter().flat_map(|data| self.password_switches(&data.desktop)))
                            .children((!self.store.backed_by_vault()).then(||
                                el("article")
                                    .child(
                                        el("div")
                                            .class("setting-copy")
                                            .child(el("strong").text("Presence confirmation"))
                                            .child(el("p").text(
                                                "Require confirmation before revealing or copying secrets.",
                                            )),
                                    )
                                    .child(
                                        switch("toggle-strict-presence","Presence confirmation",prefs.strict_presence,Msg::Workflow(WorkflowMsg::ToggleStrictPresence)),
                                    )
                            ))
                            .children((!self.store.backed_by_vault()).then(||
                                el("article")
                                    .child(
                                        el("div")
                                            .class("setting-copy")
                                            .child(el("strong").text("Screen capture preference"))
                                            .child(el("p").text(
                                                "This preview cannot block screen capture.",
                                            )),
                                    )
                                    .child(
                                        switch("toggle-screen-capture","Allow screen capture",prefs.screen_capture_allowed,Msg::Workflow(WorkflowMsg::ToggleScreenCapture)),
                                    )
                            )),
                    ),
            )
            .children(self.store.has_sign_in().then(|| self.device_pin_form()))
            .children(connected.data.as_ref().map(|data| self.vault_key_section(&data.desktop)))
            .children((!self.store.backed_by_vault()).then(||
                el("section")
                    .class("settings-group")
                    .child(el("h3").text("Your vault key"))
                    .child(
                        el("div")
                            .class("workflow-form")
                            .child(
                                el("div")
                                    .class("workflow-form-row")
                                    .child(
                                        el("div")
                                            .class("workflow-field")
                                            .child(
                                                el("label")
                                                    .attr("for", "change-pass-current")
                                                    .text("Current password or recovery kit"),
                                            )
                                            .child(
                                                el("input")
                                                    .id("change-pass-current")
                                                    .attr("type", "password")
                                                    .secret_value(&prefs.change_current)
                                                    .on_secret_input(|s| {
                                                        Msg::Workflow(
                                                            WorkflowMsg::ChangePassCurrent(s),
                                                        )
                                                    }),
                                            ),
                                    )
                                    .child(
                                        el("div")
                                            .class("workflow-field")
                                            .child(
                                                el("label")
                                                    .attr("for", "change-pass-next")
                                                    .text("New password"),
                                            )
                                            .child(
                                                el("input")
                                                    .id("change-pass-next")
                                                    .attr("type", "password")
                                                    .secret_value(&prefs.change_next)
                                                    .on_secret_input(|s| {
                                                        Msg::Workflow(WorkflowMsg::ChangePassNext(
                                                            s,
                                                        ))
                                                    }),
                                            ),
                                    )
                                    .child(
                                        el("div")
                                            .class("workflow-field")
                                            .child(
                                                el("label")
                                                    .attr("for", "change-pass-confirm")
                                                    .text("Confirm new password"),
                                            )
                                            .child(
                                                el("input")
                                                    .id("change-pass-confirm")
                                                    .attr("type", "password")
                                                    .secret_value(&prefs.change_confirm)
                                                    .on_secret_input(|s| {
                                                        Msg::Workflow(
                                                            WorkflowMsg::ChangePassConfirm(s),
                                                        )
                                                    }),
                                            ),
                                    )
                                    .child(
                                        el("button")
                                            .id("submit-change-password")
                                            .attr("type", "button")
                                            .class("primary-button")
                                            .on_click(Msg::Workflow(
                                                WorkflowMsg::SubmitChangePassword,
                                            ))
                                            .text("Change password"),
                                    ),
                            )
                            .children((!self.store.backed_by_vault()).then(|| {
                                el("div")
                                    .class("workflow-form-row")
                                    .child(
                                        el("div")
                                            .class("workflow-field")
                                            .child(
                                                el("label")
                                                    .attr("for", "settings-pin-input")
                                                    .text("Unlock PIN"),
                                            )
                                            .child(
                                                el("input")
                                                    .id("settings-pin-input")
                                                    .attr("type", "password")
                                                    .secret_value(&prefs.pin_draft)
                                                    .on_secret_input(|s| {
                                                        Msg::Workflow(WorkflowMsg::PinDraft(s))
                                                    }),
                                            ),
                                    )
                                    .child(
                                        el("button")
                                            .id("settings-enable-pin")
                                            .attr("type", "button")
                                            .class("secondary-button")
                                            .on_click(Msg::Workflow(WorkflowMsg::EnablePin))
                                            .text(if prefs.pin_enabled {
                                                "Update PIN"
                                            } else {
                                                "Enable PIN"
                                            }),
                                    )
                                    .children(prefs.pin_enabled.then(|| {
                                        el("button")
                                            .id("settings-remove-pin")
                                            .attr("type", "button")
                                            .class("text-button")
                                            .on_click(Msg::Workflow(WorkflowMsg::RemovePin))
                                            .text("Remove PIN")
                                    }))
                            }))
                            .children((!self.store.backed_by_vault()).then(||
                                el("div")
                                    .class("workflow-actions")
                                    .child(
                                        el("button")
                                            .id("settings-export-recovery")
                                            .attr("type", "button")
                                            .class("secondary-button")
                                            .on_click(Msg::Workflow(
                                                WorkflowMsg::ExportRecoveryKit,
                                            ))
                                            .text("Export recovery kit"),
                                    )
                                    .child(
                                        el("button")
                                            .id("settings-replace-recovery")
                                            .attr("type", "button")
                                            .class("text-button")
                                            .on_click(Msg::Workflow(
                                                WorkflowMsg::ReplaceRecoveryKit,
                                            ))
                                            .text("Replace recovery kit"),
                                    )
                            ))
                    )
            ));
        group
    }

    fn device_pin_form(&self) -> El<Msg> {
        let prefs = &self.workflows.security_prefs;
        let fields = &prefs.device;
        let busy = self.store.pin_busy();
        let field = |id: &'static str,
                     label: &'static str,
                     value: &Secret,
                     update: fn(Secret) -> WorkflowMsg| {
            el("div")
                .class("workflow-field")
                .child(el("label").attr("for", id).text(label))
                .child(
                    el("input")
                        .id(id)
                        .attr("type", "password")
                        .attr_if("disabled", "", busy)
                        .secret_value(value)
                        .on_secret_input(move |v| Msg::Workflow(update(v))),
                )
        };
        let mut row = el("div").class("workflow-form-row").child(field(
            "device-password",
            "Master password",
            &fields.password,
            WorkflowMsg::DevicePassword,
        ));
        row = if prefs.pin_enabled {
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
        el("section").class("settings-group workflow-form").key(if prefs.pin_enabled { "remove-pin" } else { "set-pin" })
            .child(el("h3").text("Unlock PIN"))
            .child(el("p").class("workflow-meta").text(if prefs.pin_enabled {
                if prefs.windows_hello_available {
                    "Sesame changes the vault key, deletes the backups in this vault folder and turns off Windows Hello. With Sync on, it removes only the PIN."
                } else {
                    "Sesame changes the vault key and deletes the backups in this vault folder. With Sync on, it removes only the PIN."
                }
            } else {
                "Choose 6 to 12 digits. Avoid sequences and repeated digits."
            }))
            .children(fields.error.as_ref().map(|err| el("p").id("device-error").attr("role","alert").class("workflow-notice danger").text(err.to_string())))
            .children(fields.notice.map(|notice| el("p").id("device-notice").attr("role","status").class("workflow-notice").text(notice)))
            .child(row.child(el("button").id("save-device-pin").class("secondary-button").attr("type","button")
                .attr_if("disabled","",busy).on_click(Msg::Workflow(WorkflowMsg::SaveDevicePin))
                .text(if busy { "Saving…" } else if prefs.pin_enabled { "Remove PIN" } else { "Set PIN" })))
    }

    fn export_panel(&self) -> El<Msg> {
        use ServiceAction::{BeginExport, Cancel, ConfirmExport};
        use backend::ExportFormat::*;
        let s = &self.store.connected;
        let section = el("section")
            .class("settings-group")
            .child(el("h3").text("Export"));
        if let Some(format) = s.export {
            let warning = match format {
                Backup => {
                    "This encrypted backup needs your vault password or recovery kit to open."
                }
                Csv => {
                    "Anyone with this file can read your passwords. It holds logins only, and identities go in a second file. Open it in a password manager, because a spreadsheet can run a saved value as a formula."
                }
                Json => {
                    "Anyone with this file can read every item, including attachments and Trash. It leaves out previous versions."
                }
            };
            section.child(
                el("div")
                    .class("workflow-form")
                    .child(s.status(self.store.refresh_required))
                    .child(
                        el("p")
                            .class_if("workflow-notice danger", format != Backup)
                            .text(warning),
                    )
                    .child(s.proof_input("export-proof", "Master password"))
                    .child(
                        el("div")
                            .class("workflow-actions")
                            .child(s.button("export-cancel", "Cancel", "text-button", Cancel))
                            .child(s.button(
                                "export-save",
                                "Choose destination",
                                "primary-button",
                                ConfirmExport,
                            )),
                    ),
            )
        } else {
            section.child(el("p").class("workflow-meta").text("Use an encrypted backup to keep a copy of your vault. CSV and JSON files are readable without a password."))
                .child(el("div").class("workflow-actions").children([(Backup,"Encrypted backup"),(Csv,"Export CSV"),(Json,"Export JSON")].into_iter().enumerate().map(|(i,(format,label))|s.button(&format!("export-file-{i}"),label,"secondary-button",BeginExport(format)))))
        }
    }

    fn import_panel(&self) -> El<Msg> {
        use ServiceAction::*;
        let s = &self.store.connected;
        let mut group = el("section")
            .class("settings-group")
            .child(el("h3").text("Import"))
            .child(s.status(self.store.refresh_required));
        if let Some(plan) = &s.import_plan {
            let count = if s.include_duplicates {
                plan.total
            } else {
                plan.total.saturating_sub(plan.duplicates)
            };
            let line = |label: &'static str, n: usize| {
                el("article")
                    .key(label)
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
                            .map(|&(label, n)| line(label, n).class("import-reason")),
                    )
                });
                group = group.child(
                    el("div")
                        .id("import-accounting")
                        .class("settings-list")
                        .child(el("article").child(
                            el("strong").text(format!("What happens to each {noun} in this file")),
                        ))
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
            if plan.duplicates > 0 {
                list = list.child(
                    el("article").child(el("span").text("Exact matches")).child(
                        s.button(
                            "include-matches",
                            if s.include_duplicates {
                                "Include copies"
                            } else {
                                "Skip copies"
                            },
                            "secondary-button",
                            ToggleDuplicates,
                        )
                        .attr(
                            "aria-pressed",
                            if s.include_duplicates {
                                "true"
                            } else {
                                "false"
                            },
                        ),
                    ),
                );
            }
            group=group.child(list).child(el("div").class("workflow-form")
                .children(plan.notes.iter().map(|note| el("p").key(note.clone()).class("workflow-meta").text(note)))
                .child(el("p").class("workflow-meta").text("Logins you already have are never overwritten. Export files are not encrypted, so delete this one after you check the import."))
                .child(s.proof_input("import-proof","Master password"))
                .child(el("div").class("workflow-actions")
                .child(s.button("import-cancel","Cancel","text-button",Cancel))
                .child(s.button("import-commit",&format!("Import {count} {}",if count==1{"item"}else{"items"}),"primary-button",ConfirmImport).attr_if("disabled","",count==0))));
        } else {
            group=group.child(el("p").class("workflow-meta").text("Choose your export format, then select the file. Sesame will show what it can import before saving anything. Bitwarden CSV holds only logins, so use Bitwarden JSON for everything else."))
            .child(el("div").class("workflow-actions").children(backend::IMPORT_SOURCES.iter().enumerate().map(|(i,&(_,label))|
                s.button(&format!("import-source-{i}"),label,"secondary-button",ChooseImport(i)))));
        }
        group
    }

    fn data_panel(&self) -> El<Msg> {
        let data = &self.workflows.data;
        let mut group = el("div").class("settings-groups").key("data");
        if let Some(notice) = &data.notice {
            group = group.child(
                el("p")
                    .class("workflow-notice")
                    .attr("role", "status")
                    .text(notice),
            );
        }
        if !self.store.backed_by_vault() {
            for (id, name, content) in [
                (
                    "data-export-output",
                    "Exported items",
                    data.last_export.as_ref(),
                ),
                (
                    "diagnostics-output",
                    "Exported diagnostics",
                    data.diagnostics_export.as_ref(),
                ),
            ] {
                if let Some(content) = content {
                    group = group.child(
                        el("label")
                            .class("workflow-field")
                            .child(el("span").text(name))
                            .child(
                                el("textarea")
                                    .id(id)
                                    .attr("readonly", "")
                                    .attr("value", content),
                            ),
                    );
                }
            }
        }
        let mut import_section = el("div")
            .class("workflow-form")
            .child(
                el("div")
                    .class("workflow-field")
                    .child(
                        el("label")
                            .attr("for", "import-csv-input")
                            .text("CSV or JSON import"),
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
                    .child(
                        el("button")
                            .id("import-preview")
                            .attr("type", "button")
                            .class("secondary-button")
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
                    }))
                    .children(data.import_preview.is_some().then(|| {
                        el("button")
                            .attr("type", "button")
                            .class("text-button")
                            .on_click(Msg::Workflow(WorkflowMsg::CancelImport))
                            .text("Cancel")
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
        let mut danger_section = el("section")
            .class("settings-group")
            .child(el("h3").text("Local vault removal"))
            .child(
                el("div").class("workflow-actions").child(
                    el("button")
                        .id("delete-local-vault")
                        .attr("type", "button")
                        .class("secondary-button")
                        .on_click(Msg::Workflow(WorkflowMsg::RequestDeleteVault))
                        .text("Delete local vault"),
                ),
            );
        if let Some(err) = data.delete_error.filter(|_| !data.delete_confirm) {
            group = group.child(
                el("p")
                    .class("workflow-notice danger")
                    .attr("role", "alert")
                    .text(err),
            );
        }
        if data.delete_confirm {
            let mut box_el = el("div")
                .class("workflow-confirm")
                .child(el("strong").text("Delete this vault and its local backups?"))
                .child(el("p").text("This removes every item, the history, saved browser pairings and backups in this profile. Copies you exported elsewhere stay on disk."))
                .child(el("label").attr("for","delete-vault-proof").text("Master password"))
                .child(
                    el("input")
                        .id("delete-vault-proof")
                        .attr("type", "password")
                        .secret_value(&data.delete_proof)
                        .on_secret_input(|s| Msg::Workflow(WorkflowMsg::DeleteVaultProof(s))),
                );
            if let Some(err) = data.delete_error {
                box_el = box_el.child(
                    el("p")
                        .class("workflow-notice danger")
                        .attr("role", "alert")
                        .text(err),
                );
            }
            box_el = box_el.child(
                el("div")
                    .class("workflow-actions")
                    .child(
                        el("button")
                            .id("confirm-delete-vault")
                            .attr("type", "button")
                            .class("primary-button")
                            .on_click(Msg::Workflow(WorkflowMsg::ConfirmDeleteVault))
                            .text("Delete permanently"),
                    )
                    .child(
                        el("button")
                            .attr("type", "button")
                            .class("text-button")
                            .on_click(Msg::Workflow(WorkflowMsg::CancelDeleteVault))
                            .text("Cancel"),
                    ),
            );
            danger_section = danger_section.child(box_el);
        }
        if self.store.connected.data.is_some() {
            let s = &self.store.connected;
            if s.export.is_some() {
                return group.child(self.export_panel());
            }
            if s.import_plan.is_some() {
                return group.child(self.import_panel());
            }
            return group
                .child(self.export_panel())
                .child(self.import_panel())
                .child(self.diagnostics())
                .child(danger_section);
        }
        group
            .child(
                el("section")
                    .class("settings-group")
                    .child(el("h3").text("Import and export"))
                    .child(import_section)
                    .child(
                        el("div")
                            .class("workflow-actions")
                            .child(
                                el("button")
                                    .id("export-csv")
                                    .attr("type", "button")
                                    .class("secondary-button")
                                    .on_click(Msg::Workflow(WorkflowMsg::ExportCsv))
                                    .text("Export CSV"),
                            )
                            .child(
                                el("button")
                                    .id("export-json")
                                    .attr("type", "button")
                                    .class("secondary-button")
                                    .on_click(Msg::Workflow(WorkflowMsg::ExportJson))
                                    .text("Export JSON"),
                            ),
                    ),
            )
            .child(self.diagnostics())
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
                .children(picker.popup.map(|p| p.class("choice-menu sort-menu")))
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
                        SettingsTab::General => "monitor",
                        SettingsTab::Security => "lock",
                        SettingsTab::Account => "user",
                        SettingsTab::Sync => "refresh",
                        SettingsTab::Browser => "browser",
                        SettingsTab::Extras => "plus",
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
