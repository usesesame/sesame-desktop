use super::*;
use crate::{pages::setting, settings::switch};
mod connection;
mod preferences;
mod sync;
use crate::integrations::{
    ACCOUNT_LINKED, ApprovalDecision, BrowserApprovalKind, ForkChoice, IntegrationMsg,
    KeyRotationStage, UpdateStatus, host_of,
};
use crate::workflows::WorkflowMsg;

fn imsg(msg: IntegrationMsg) -> Msg {
    Msg::Workflow(WorkflowMsg::Integration(msg))
}

impl Desktop {
    pub(super) fn account_panel(&self) -> El<Msg> {
        if let Some(data) = &self.store.connected.data {
            return self.account_settings(data);
        }
        let acct = &self.integrations.account;
        let done = self.toasts.finished(ACCOUNT_LINKED);
        let (title, detail) = if acct.linked {
            (
                "Connected",
                acct.account_label.as_deref().unwrap_or("Sesame account"),
            )
        } else {
            ("Not linked", "Link an account to set up Sync.")
        };
        let action = if done {
            el("button")
                .id("account-disconnect")
                .attr("type", "button")
                .class("secondary-button done-button")
                .child(icon("check", 16, 2.4))
                .child(el("span").text("Connected"))
        } else if acct.linked {
            el("button")
                .id("account-disconnect")
                .attr("type", "button")
                .class("secondary-button")
                .on_click(imsg(IntegrationMsg::AccountDisconnect))
                .text("Disconnect")
        } else {
            el("button")
                .id("account-link-default")
                .attr("type", "button")
                .class("primary-button")
                .on_click(imsg(IntegrationMsg::AccountLinkDefault))
                .text("Link account")
        };
        el("div")
            .class("settings-groups")
            .key("account")
            .child(
                el("section")
                    .class("settings-group")
                    .child(el("h3").text("Sesame account"))
                    .child(
                        el("div").class("settings-list").child(
                            el("article")
                                .child(
                                    el("div")
                                        .class("setting-copy")
                                        .child(el("strong").text(title))
                                        .child(el("p").text(detail)),
                                )
                                .child(el("div").class("workflow-actions").child(action)),
                        ),
                    ),
            )
            .children((!acct.linked).then(|| self.own_server_form()))
    }

    fn own_server_form(&self) -> El<Msg> {
        let acct = &self.integrations.account;
        let found = acct.inspected_server.as_deref();
        let next = if found.is_some() {
            IntegrationMsg::AccountLinkCustom
        } else {
            IntegrationMsg::AccountInspectCustom
        };
        let (id, class, label) = if found.is_some() {
            ("account-link-custom", "primary-button", "Link server")
        } else {
            ("account-inspect-custom", "secondary-button", "Check server")
        };
        el("section")
            .class("settings-group")
            .child(el("h3").text("Your own server"))
            .child(
                el("div")
                    .class("workflow-form")
                    .child(
                        el("div")
                            .class("field-row")
                            .child(
                                el("input")
                                    .id("account-custom-server")
                                    .attr("type", "text")
                                    .attr("aria-label", "Server address")
                                    .attr("placeholder", "https://vault.example")
                                    .attr("value", &acct.custom_server_input)
                                    .attr_if("aria-invalid", "true", acct.error.is_some())
                                    .attr_if(
                                        "aria-describedby",
                                        "account-server-note",
                                        acct.error.is_some() || found.is_some(),
                                    )
                                    .on_input(|v| imsg(IntegrationMsg::AccountCustomInput(v)))
                                    .on_key(shell::on_enter(imsg(next.clone()))),
                            )
                            .child(
                                el("button")
                                    .id(id)
                                    .attr("type", "button")
                                    .class(class)
                                    .attr_if(
                                        "disabled",
                                        "",
                                        acct.custom_server_input.trim().is_empty(),
                                    )
                                    .on_click(imsg(next))
                                    .text(label),
                            ),
                    )
                    .children(acct.error.map(|error| {
                        el("p")
                            .id("account-server-note")
                            .class("form-error")
                            .attr("role", "alert")
                            .text(error)
                    }))
                    .children(found.map(|origin| {
                        el("p")
                            .id("account-server-note")
                            .class("field-found")
                            .attr("role", "status")
                            .child(icon("check", 16, 2.4))
                            .child(el("span").text(format!("{} is ready to link", host_of(origin))))
                    })),
            )
    }

    pub(super) fn browser_panel(&self) -> El<Msg> {
        if let Some(data) = &self.store.connected.data {
            return self.connected_preferences(data, true);
        }
        let br = &self.integrations.browser;
        let group = el("div").class("settings-groups").key("browser");
        let changes = br.pending_changes.iter().map(|change| {
            let answer = |id: &str, class: &str, label: &str, message: IntegrationMsg| {
                preferences::action(
                    &format!("browser-{id}-change-{}", change.id),
                    label,
                    class,
                    message,
                )
            };
            el("article")
                .key(change.id)
                .class("browser-change")
                .child(self.avatar_titled(&change.title, None))
                .child(setting(&change.title, &change.detail))
                .child(
                    el("div")
                        .class("workflow-actions")
                        .child(answer(
                            "goback",
                            "text-button",
                            "Keep the old one",
                            IntegrationMsg::BrowserGoBackPendingChange(change.id),
                        ))
                        .child(answer(
                            "keep",
                            "primary-button settings-manage",
                            "Use the new one",
                            IntegrationMsg::BrowserKeepPendingChange(change.id),
                        )),
                )
        });
        let waiting = (!br.pending_changes.is_empty()).then(|| {
            preferences::group(
                "Changes to approve",
                el("div").class("settings-list").children(changes),
            )
        });
        let extension = el("article")
            .child(setting(
                if br.paired {
                    br.paired_browser.as_deref().unwrap_or("Paired")
                } else if br.installed {
                    "Pair a browser"
                } else {
                    "Not connected"
                },
                if !br.installed {
                    "Repair the connection to fill logins."
                } else if br.paired {
                    "Paired with this vault."
                } else {
                    "It can then fill logins from this vault."
                },
            ))
            .child(
                el("div")
                    .class("workflow-actions")
                    .children((br.paired || !br.installed).then(|| {
                        preferences::action(
                            "browser-repair",
                            "Repair",
                            "text-button",
                            IntegrationMsg::BrowserRepair,
                        )
                        .attr("aria-label", "Repair the browser connection")
                    }))
                    .child(preferences::action(
                        "browser-toggle-pair",
                        if br.paired { "Unpair" } else { "Pair" },
                        if br.paired || !br.pending_changes.is_empty() {
                            "secondary-button settings-manage"
                        } else {
                            "primary-button settings-manage"
                        },
                        IntegrationMsg::BrowserTogglePair,
                    )),
            );
        let entry = el("input")
            .attr("type", "text")
            .attr("placeholder", "example.com")
            .attr("value", &br.never_save_input)
            .on_input(|value| imsg(IntegrationMsg::BrowserNeverSaveInput(value)));
        let entry = shell::enters(
            entry,
            (!br.never_save_input.trim().is_empty())
                .then(|| imsg(IntegrationMsg::BrowserAddNeverSave)),
        );
        let sites = el("div")
            .class("settings-list")
            .child(
                el("article").class("workflow-form settings-form").child(
                    el("div")
                        .class("workflow-form-row inline")
                        .child(preferences::field(
                            "browser-never-save-input",
                            "Website",
                            entry,
                        ))
                        .child(
                            preferences::action(
                                "browser-add-never-save",
                                "Add",
                                "secondary-button",
                                IntegrationMsg::BrowserAddNeverSave,
                            )
                            .attr_if(
                                "disabled",
                                "",
                                br.never_save_input.trim().is_empty(),
                            ),
                        ),
                ),
            )
            .children(br.never_save_sites.iter().enumerate().map(|(index, site)| {
                preferences::site(site).key(site.clone()).child(
                    preferences::action(
                        &format!("browser-remove-never-save-{index}"),
                        "Remove",
                        "secondary-button settings-manage",
                        IntegrationMsg::BrowserRemoveNeverSave(site.clone()),
                    )
                    .attr("aria-label", &format!("Remove {site}")),
                )
            }));
        group
            .children(waiting)
            .child(preferences::group(
                "Browser extension",
                el("div").class("settings-list").child(extension),
            ))
            .child(preferences::group("Never save on these sites", sites))
    }

    pub(super) fn about_panel(&self) -> El<Msg> {
        let about = &self.integrations.about;
        let update_copy = match &about.update_status {
            UpdateStatus::UnsupportedOnLinux => "Update Sesame through your system package.",
            UpdateStatus::Idle => "The preview doesn't check for updates.",
            UpdateStatus::Checking => "Preview: checking…",
            UpdateStatus::UpToDate => "Preview check finished. No update server was contacted.",
            UpdateStatus::Available {
                receipt_verified: true,
                ..
            } => "A signed update receipt is ready.",
            UpdateStatus::Available {
                receipt_verified: false,
                ..
            } => "The update receipt needs checking first.",
            UpdateStatus::Cancelled => "Update check cancelled.",
        };
        let native = self.store.backed_by_vault();
        let checking = about.checking.is_some();
        let available = about
            .available
            .as_ref()
            .map(|update| crate::updater::available_message(&update.version, update.installs));
        let (releases_label, releases_url) =
            crate::updater::release_link(native && available.is_some());
        let unavailable = native && self.store.connected.data.is_none();
        let progress = about.progress_line().filter(|_| checking);
        let update_copy = if unavailable {
            "Unavailable for this vault."
        } else if native {
            if checking {
                progress.as_deref().unwrap_or("Checking for updates…")
            } else {
                about
                    .update_message
                    .as_deref()
                    .or(available.as_deref())
                    .unwrap_or_default()
            }
        } else {
            update_copy
        };
        let group = el("div").class("settings-groups").key("about");
        let mut update_row = el("article").child(
            el("div")
                .class("setting-copy")
                .child(el("strong").text(format!("Version {}", env!("CARGO_PKG_VERSION"))))
                .child(
                    el("p")
                        .attr_if("role", "status", progress.is_none() || about.installing())
                        .text(update_copy),
                )
                .children(about.details().filter(|_| native && !unavailable)),
        );
        if !unavailable && (native || about.updates_supported) {
            update_row = update_row.child(
                el("div")
                    .class("workflow-actions")
                    .child(
                        el("button")
                            .id("about-check-update")
                            .attr_if("aria-disabled", "true", checking)
                            .attr("type", "button")
                            .class("secondary-button settings-manage")
                            .on_click(imsg(IntegrationMsg::UpdateCheck))
                            .text(
                                if about
                                    .available
                                    .as_ref()
                                    .is_some_and(|update| update.installs)
                                {
                                    "Install update"
                                } else {
                                    "Check for updates"
                                },
                            ),
                    )
                    .children((checking && !about.installing()).then(|| {
                        el("button")
                            .id("about-cancel-update")
                            .attr("type", "button")
                            .class("text-button")
                            .on_click(imsg(IntegrationMsg::UpdateCancel))
                            .text("Cancel")
                    })),
            );
        }
        let checks = self
            .store
            .connected
            .data
            .as_ref()
            .and_then(|data| data.desktop.update_checks)
            .map(|enabled| {
                el("article")
                    .child(setting("Check automatically", "Sesame checks once a day."))
                    .child(switch(
                        "automatic-updates",
                        "Check automatically",
                        enabled,
                        self.store
                            .connected
                            .msg(ServiceAction::UpdateChecks(!enabled)),
                    ))
            });
        let link = |id: &str, label: &str, url: &str| {
            preferences::action(
                id,
                label,
                "text-button",
                IntegrationMsg::OpenExternalUrl(url.into()),
            )
        };
        let links = el("div")
            .class("about-links")
            .child(link("about-releases", releases_label, releases_url))
            .child(link(
                "about-help",
                "Get help",
                "https://usesesame.app/support",
            ))
            .child(link(
                "about-privacy",
                "Privacy",
                "https://usesesame.app/privacy",
            ))
            .child(link(
                "about-source",
                "Source code",
                "https://github.com/usesesame/sesame-desktop",
            ))
            .child(link(
                "about-licence",
                "Licence",
                "https://github.com/usesesame/sesame-desktop/blob/main/LICENSE",
            ));
        group
            .child(
                el("section")
                    .class("about-brand")
                    .child(widgets::brand_mark("about-mark"))
                    .child(el("h3").text("Sesame"))
                    .child(links),
            )
            .child(preferences::group(
                "Updates",
                el("div")
                    .class("settings-list")
                    .child(update_row)
                    .children(checks),
            ))
            .children(self.samples())
    }

    pub(super) fn approval_dialog(&self) -> Option<El<Msg>> {
        if let Some(pending) = &self.integrations.browser.pending_approval {
            let answer =
                |decision| imsg(IntegrationMsg::BrowserResolveApproval(pending.id, decision));
            let site = pending
                .origin
                .split_once("://")
                .map_or(pending.origin.as_str(), |(_, site)| site);
            let (label, detail) = pending
                .summary
                .split_once('\n')
                .unwrap_or((&pending.summary, ""));
            return Some(sample_approval(SampleApproval {
                title: pending.kind.question(site),
                asks: ("Requesting page", &pending.origin),
                choice: approval::Choice {
                    kind: pending.kind.record(),
                    label: label.into(),
                    detail: detail.into(),
                    note: String::new(),
                    action: pending.kind.action(),
                },
                approve: answer(ApprovalDecision::Approve),
                decline: answer(ApprovalDecision::Decline),
                never: pending
                    .kind
                    .supports_never_save()
                    .then(|| answer(ApprovalDecision::NeverSave)),
            }));
        }
        let request = self.integrations.terminal.pending_request.as_ref()?;
        Some(sample_approval(SampleApproval {
            title: "A terminal wants to read an item".into(),
            asks: ("Command", &request.command),
            choice: approval::Choice {
                label: request.item_label.clone(),
                action: "Approve",
                ..Default::default()
            },
            approve: imsg(IntegrationMsg::TerminalResolve(request.id, true)),
            decline: imsg(IntegrationMsg::TerminalResolve(request.id, false)),
            never: None,
        }))
    }

    pub(super) fn trigger_sample_browser_approval(&mut self) {
        self.integrations.browser.pending_approval =
            Some(crate::integrations::PendingBrowserApproval {
                id: 99,
                kind: BrowserApprovalKind::LoginFill,
                origin: "https://github.com".into(),
                summary: "GitHub\nalex-example".into(),
            });
    }
}

struct SampleApproval<'a> {
    title: String,
    asks: (&'a str, &'a str),
    choice: approval::Choice,
    approve: Msg,
    decline: Msg,
    never: Option<Msg>,
}

fn sample_approval(request: SampleApproval) -> El<Msg> {
    let button = |id: &'static str, class: &'static str, message: Msg, text: &str| {
        el("button")
            .id(id)
            .attr("type", "button")
            .class(class)
            .on_click(message)
            .text(text)
    };
    let (label, value) = request.asks;
    let glyph = if label == "Command" { "code" } else { "globe" };
    let choice = approval::approval_row(&request.choice);
    el("div")
        .class("modal-backdrop native-editor")
        .dialog(
            "approval-heading",
            "approval-decline",
            SEARCH_ID,
            request.decline.clone(),
        )
        .child(
            el("section")
                .class("modal login-editor confirm-edit approval-modal")
                .child(
                    el("header")
                        .class("editor-header")
                        .child(el("h2").id("approval-heading").text(&request.title))
                        .child(approval::asking(label, glyph, el("code").text(value))),
                )
                .child(el("div").class("editor-fields").child(choice))
                .child(
                    el("footer")
                        .class("login-actions-bar")
                        .children(request.never.map(|message| {
                            button(
                                "approval-never-save",
                                "text-button",
                                message,
                                "Never for this site",
                            )
                        }))
                        .child(button(
                            "approval-decline",
                            "secondary-button",
                            request.decline,
                            "Decline",
                        ))
                        .child(button(
                            "approval-approve",
                            "primary-button",
                            request.approve,
                            request.choice.action,
                        )),
                ),
        )
}
