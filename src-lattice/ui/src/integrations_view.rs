use super::*;
use crate::{pages::setting, settings::switch};
mod connection;
mod preferences;
use crate::integrations::{
    ApprovalDecision, BrowserApprovalKind, ForkChoice, IntegrationMsg, KeyRotationStage,
    UpdateStatus,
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
        let status_text = if acct.linked {
            acct.account_label.as_deref().unwrap_or("Sesame account")
        } else {
            "Link an account to set up Sync."
        };
        let mut group = el("div").class("settings-groups").key("account");
        if let Some(notice) = &acct.notice {
            group = group.child(
                el("p")
                    .class("workflow-notice")
                    .attr("role", "status")
                    .text(notice),
            );
        }
        if let Some(err) = acct.error {
            group = group.child(
                el("p")
                    .class("workflow-notice danger")
                    .attr("role", "alert")
                    .text(err),
            );
        }
        group = group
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
                                        .child(el("strong").text(if acct.linked {
                                            "Connected"
                                        } else {
                                            "Not linked"
                                        }))
                                        .child(el("p").text(status_text)),
                                )
                                .child(el("div").class("workflow-actions").child(if acct.linked {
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
                                })),
                        ),
                    ),
            )
            .child(
                el("section")
                    .class("settings-group")
                    .child(el("h3").text("Your own server"))
                    .child(
                        el("div")
                            .class("workflow-form")
                            .child(
                                el("div")
                                    .class("workflow-field")
                                    .child(
                                        el("label")
                                            .attr("for", "account-custom-server")
                                            .text("Server address"),
                                    )
                                    .child(
                                        el("input")
                                            .id("account-custom-server")
                                            .attr("type", "text")
                                            .attr("placeholder", "https://vault.example")
                                            .attr("value", &acct.custom_server_input)
                                            .on_input(|v| {
                                                imsg(IntegrationMsg::AccountCustomInput(v))
                                            }),
                                    ),
                            )
                            .child(
                                el("div")
                                    .class("workflow-actions")
                                    .child(
                                        el("button")
                                            .id("account-inspect-custom")
                                            .attr("type", "button")
                                            .class("secondary-button")
                                            .on_click(imsg(IntegrationMsg::AccountInspectCustom))
                                            .text("Check server"),
                                    )
                                    .child(
                                        el("button")
                                            .id("account-link-custom")
                                            .attr("type", "button")
                                            .class("secondary-button")
                                            .on_click(imsg(IntegrationMsg::AccountLinkCustom))
                                            .text("Link server"),
                                    ),
                            ),
                    ),
            );
        group
    }

    pub(super) fn sync_panel(&self) -> El<Msg> {
        if let Some(data) = &self.store.connected.data {
            return self.connected_sync(data);
        }
        let sync = &self.integrations.sync;
        let mut group = el("div").class("settings-groups").key("sync");
        if let Some(notice) = &sync.notice {
            group = group.child(
                el("p")
                    .class("workflow-notice")
                    .attr("role", "status")
                    .text(notice),
            );
        }
        if let Some(err) = sync.error {
            group = group.child(
                el("p")
                    .class("workflow-notice danger")
                    .attr("role", "alert")
                    .text(err),
            );
        }
        if !sync.enabled {
            let linked = self.integrations.account.linked;
            let link = el("div")
                .class("sync-step-body")
                .child(el("strong").text("Link this desktop"))
                .child(el("p").text(if linked {
                    "This desktop is linked."
                } else {
                    "Link a Sesame account or use your own server."
                }))
                .children((!linked).then(|| {
                    el("div").class("sync-step-actions").child(
                        el("button")
                            .class("secondary-button")
                            .id("sync-open-account")
                            .attr("type", "button")
                            .on_click(Msg::Workflow(WorkflowMsg::SelectSettingsTab(
                                workflows::SettingsTab::Account,
                            )))
                            .text("Open Account"),
                    )
                }));
            let start = el("div")
                .class("sync-step-body")
                .child(el("strong").text("Start a synced vault"))
                .child(el("p").text(if linked {
                    "Try Sync with the sample vault."
                } else {
                    "Link this desktop first."
                }))
                .children(linked.then(|| {
                    el("div").class("sync-step-actions").child(
                        el("button")
                            .id("sync-enable")
                            .attr("type", "button")
                            .class("primary-button")
                            .on_click(imsg(IntegrationMsg::SyncEnable))
                            .text("Enable Sync"),
                    )
                }));
            let steps = el("ol").class("settings-list sync-steps").children(
                [link, start].into_iter().enumerate().map(|(i, body)| {
                    let current = (i == 1) == linked;
                    el("li")
                        .key(i)
                        .class("sync-step")
                        .class_if("current", current)
                        .attr_if("aria-current", "step", current)
                        .child(
                            el("span")
                                .class("sync-step-number")
                                .text((i + 1).to_string()),
                        )
                        .child(body)
                }),
            );
            return group.child(
                el("section")
                    .class("settings-group")
                    .child(el("h3").text("Set up Sync"))
                    .child(steps),
            );
        }
        let status_copy = format!(
            "Last sync: {}.",
            sync.last_sync.as_deref().unwrap_or("Never")
        );
        let mut status_actions = el("div")
            .class("workflow-actions")
            .child(
                el("button")
                    .id("sync-now")
                    .attr("type", "button")
                    .class("primary-button")
                    .on_click(imsg(IntegrationMsg::SyncNow))
                    .text("Sync now"),
            )
            .child(
                el("button")
                    .id("sync-disable")
                    .attr("type", "button")
                    .class("secondary-button")
                    .on_click(imsg(IntegrationMsg::SyncDisable))
                    .text("Disable Sync"),
            );
        status_actions = status_actions
            .child(
                el("button")
                    .id("sync-check-fork")
                    .attr("type", "button")
                    .class("secondary-button")
                    .on_click(imsg(IntegrationMsg::SyncCheckFork))
                    .text("Check for conflicts"),
            )
            .child(
                el("button")
                    .id("sync-request-reset")
                    .attr("type", "button")
                    .class("text-button")
                    .on_click(imsg(IntegrationMsg::SyncRequestReset))
                    .text("Reset Sync"),
            );
        group = group.child(
            el("section")
                .class("settings-group")
                .child(el("h3").text("Sync status"))
                .child(
                    el("div").class("settings-list").child(
                        el("article")
                            .child(
                                el("div")
                                    .class("setting-copy")
                                    .child(el("strong").text("Sync enabled"))
                                    .child(el("p").text(status_copy)),
                            )
                            .child(status_actions),
                    ),
                ),
        );
        if sync.reset_confirm {
            group = group.child(
                el("div")
                    .class("workflow-confirm")
                    .child(el("strong").text("Reset the synced vault?"))
                    .child(el("p").text("This clears the synced history and unpairs your other devices. Items on this device stay."))
                    .child(
                        el("div")
                            .class("workflow-actions")
                            .child(
                                el("button")
                                    .id("sync-confirm-reset")
                                    .attr("type", "button")
                                    .class("secondary-button")
                                    .on_click(imsg(IntegrationMsg::SyncConfirmReset))
                                    .text("Reset"),
                            )
                            .child(
                                el("button")
                                    .id("sync-cancel-reset")
                                    .attr("type", "button")
                                    .class("text-button")
                                    .on_click(imsg(IntegrationMsg::SyncCancelReset))
                                    .text("Cancel"),
                            ),
                    ),
            );
        }
        if sync.fork_detected {
            group = group.child(
                el("div")
                    .id("sync-fork-panel")
                    .class("workflow-confirm")
                    .child(el("strong").text("Sync conflict"))
                    .child(el("p").text(&sync.fork_local_summary))
                    .child(el("p").text(&sync.fork_remote_summary))
                    .child(
                        el("div")
                            .class("workflow-actions")
                            .child(
                                el("button")
                                    .id("sync-resolve-local")
                                    .attr("type", "button")
                                    .class("secondary-button")
                                    .on_click(imsg(IntegrationMsg::SyncResolveFork(
                                        ForkChoice::KeepLocal,
                                    )))
                                    .text("Keep local"),
                            )
                            .child(
                                el("button")
                                    .id("sync-resolve-remote")
                                    .attr("type", "button")
                                    .class("secondary-button")
                                    .on_click(imsg(IntegrationMsg::SyncResolveFork(
                                        ForkChoice::UseRemote,
                                    )))
                                    .text("Use remote"),
                            ),
                    ),
            );
        }
        let device_rows = el("ul")
            .class("workflow-list")
            .children(sync.devices.iter().map(|dev| {
                let mut actions = el("div").class("workflow-actions");
                if dev.key_version < 2 {
                    actions = actions.child(
                        el("button")
                            .id(&format!("sync-upgrade-{}", dev.id))
                            .attr("type", "button")
                            .class("secondary-button")
                            .on_click(imsg(IntegrationMsg::SyncUpgradeDeviceKey(dev.id.clone())))
                            .text("Upgrade key"),
                    );
                }
                if !dev.current {
                    actions = actions.child(
                        el("button")
                            .id(&format!("sync-remove-{}", dev.id))
                            .attr("type", "button")
                            .class("text-button")
                            .on_click(imsg(IntegrationMsg::SyncRemoveDevice(dev.id.clone())))
                            .text("Remove"),
                    );
                }
                el("li")
                    .key(dev.id.clone())
                    .class("workflow-row")
                    .child(
                        el("div")
                            .class("workflow-row-main")
                            .child(el("strong").text(&dev.name))
                            .child(el("small").text(format!(
                                "Key v{}{}",
                                dev.key_version,
                                if dev.current { " · This device" } else { "" }
                            ))),
                    )
                    .child(actions)
            }));
        let mut pairing_section = el("section")
            .class("settings-group")
            .child(el("h3").text("Devices and key rotation"))
            .child(device_rows)
            .child(
                el("div")
                    .class("workflow-form")
                    .child(
                        el("div")
                            .class("workflow-field")
                            .child(
                                el("label")
                                    .attr("for", "sync-join-code")
                                    .text("Code from your other device"),
                            )
                            .child(
                                el("input")
                                    .id("sync-join-code")
                                    .attr("type", "password")
                                    .secret_value(&sync.join_code_input)
                                    .on_secret_input(|s| {
                                        imsg(IntegrationMsg::SyncJoinCodeInput(s))
                                    }),
                            ),
                    )
                    .child(
                        el("div")
                            .class("workflow-actions")
                            .child(
                                el("button")
                                    .id("sync-generate-pairing")
                                    .attr("type", "button")
                                    .class("secondary-button")
                                    .on_click(imsg(IntegrationMsg::SyncGeneratePairing))
                                    .text("Generate pairing code"),
                            )
                            .child(
                                el("button")
                                    .id("sync-approve-pairing")
                                    .attr("type", "button")
                                    .class("secondary-button")
                                    .on_click(imsg(IntegrationMsg::SyncApprovePairing))
                                    .text("Approve device"),
                            )
                            .child(
                                el("button")
                                    .id("sync-cancel-pairing")
                                    .attr("type", "button")
                                    .class("text-button")
                                    .on_click(imsg(IntegrationMsg::SyncCancelPairing))
                                    .text("Cancel pairing"),
                            ),
                    ),
            );
        if let Some(code) = &sync.pairing_code {
            pairing_section = pairing_section.child(
                el("p")
                    .id("sync-pairing-code-display")
                    .class("workflow-code")
                    .text(code.expose()),
            );
        }
        match &sync.key_rotation {
            KeyRotationStage::Idle => {
                pairing_section = pairing_section.child(
                    el("div").class("workflow-actions").child(
                        el("button")
                            .id("sync-prepare-rotation")
                            .attr("type", "button")
                            .class("secondary-button")
                            .on_click(imsg(IntegrationMsg::SyncPrepareKeyRotation))
                            .text("Rotate vault key"),
                    ),
                );
            }
            KeyRotationStage::Prepared { new_kit } => {
                pairing_section = pairing_section.child(
                    el("div")
                        .class("workflow-confirm")
                        .child(el("strong").text("Confirm your new recovery kit"))
                        .child(el("code").class("workflow-code").text(new_kit.expose()))
                        .child(
                            el("div")
                                .class("workflow-actions")
                                .child(
                                    el("button")
                                        .id("sync-confirm-rotation")
                                        .attr("type", "button")
                                        .class("secondary-button")
                                        .on_click(imsg(IntegrationMsg::SyncConfirmKeyRotation))
                                        .text("Confirm"),
                                )
                                .child(
                                    el("button")
                                        .id("sync-cancel-rotation")
                                        .attr("type", "button")
                                        .class("text-button")
                                        .on_click(imsg(IntegrationMsg::SyncCancelKeyRotation))
                                        .text("Cancel"),
                                ),
                        ),
                );
            }
        }
        group = group.child(pairing_section);
        if !sync.conflict_backups.is_empty() {
            group = group.child(
                el("section")
                    .class("settings-group")
                    .child(el("h3").text("Conflict backups"))
                    .child(el("ul").class("workflow-list").children(
                        sync.conflict_backups.iter().map(|b| {
                            el("li")
                                .key(b.id.clone())
                                .class("workflow-row")
                                .child(
                                    el("div")
                                        .class("workflow-row-main")
                                        .child(el("strong").text(&b.id))
                                        .child(
                                            el("small")
                                                .text(format!("{} · {}", b.summary, b.created_at)),
                                        ),
                                )
                                .child(
                                    el("button")
                                        .id(&format!("sync-restore-backup-{}", b.id))
                                        .attr("type", "button")
                                        .class("secondary-button")
                                        .on_click(imsg(IntegrationMsg::SyncRestoreConflictBackup(
                                            b.id.clone(),
                                        )))
                                        .text(if b.restored { "Restored" } else { "Restore" }),
                                )
                        }),
                    )),
            );
        }
        group
    }

    pub(super) fn browser_panel(&self) -> El<Msg> {
        if let Some(data) = &self.store.connected.data {
            return self.connected_preferences(data, true);
        }
        let br = &self.integrations.browser;
        let mut group = el("div").class("settings-groups").key("browser");
        if let Some(notice) = &br.notice {
            group = group.child(
                el("p")
                    .class("workflow-notice")
                    .attr("role", "status")
                    .text(notice),
            );
        }
        if let Some(err) = br.error {
            group = group.child(
                el("p")
                    .class("workflow-notice danger")
                    .attr("role", "alert")
                    .text(err),
            );
        }
        group = group
            .child(
                el("section")
                    .class("settings-group")
                    .child(el("h3").text("Extension"))
                    .child(
                        el("div").class("settings-list").child(
                            el("article")
                                .child(setting(
                                    if br.paired {
                                        br.paired_browser.as_deref().unwrap_or("Paired")
                                    } else {
                                        "Not paired"
                                    },
                                    if !br.installed {
                                        "Repair the connection to fill logins."
                                    } else if br.paired {
                                        ""
                                    } else {
                                        "Pair your browser to fill logins."
                                    },
                                ))
                                .child(
                                    el("div")
                                        .class("workflow-actions")
                                        .child(
                                            el("button")
                                                .id("browser-toggle-pair")
                                                .attr("type", "button")
                                                .class("primary-button")
                                                .on_click(imsg(IntegrationMsg::BrowserTogglePair))
                                                .text(if br.paired {
                                                    "Unpair browser"
                                                } else {
                                                    "Pair browser"
                                                }),
                                        )
                                        .child(
                                            el("button")
                                                .id("browser-repair")
                                                .attr("type", "button")
                                                .class("secondary-button")
                                                .on_click(imsg(IntegrationMsg::BrowserRepair))
                                                .text("Repair connection"),
                                        ),
                                ),
                        ),
                    ),
            )
            .child(
                el("section")
                    .class("settings-group")
                    .child(el("h3").text("Never save on these sites"))
                    .child(
                        el("div")
                            .class("settings-list")
                            .child(
                                el("article").class("workflow-form settings-form").child(
                                    el("div")
                                        .class("workflow-form-row")
                                        .child(
                                            el("div")
                                                .class("workflow-field")
                                                .child(
                                                    el("label")
                                                        .attr("for", "browser-never-save-input")
                                                        .text("Website"),
                                                )
                                                .child(
                                                    el("input")
                                                        .id("browser-never-save-input")
                                                        .attr("type", "text")
                                                        .attr("placeholder", "https://example.com")
                                                        .attr("value", &br.never_save_input)
                                                        .on_input(|v| {
                                                            imsg(
                                                                IntegrationMsg::BrowserNeverSaveInput(
                                                                    v,
                                                                ),
                                                            )
                                                        }),
                                                ),
                                        )
                                        .child(
                                            el("button")
                                                .id("browser-add-never-save")
                                                .attr("type", "button")
                                                .class("secondary-button")
                                                .on_click(imsg(IntegrationMsg::BrowserAddNeverSave))
                                                .text("Add website"),
                                        ),
                                ),
                            )
                            .children(br.never_save_sites.iter().enumerate().map(|(idx, site)| {
                                preferences::line(site)
                                    .key(site.clone())
                                    .child(
                                        el("button")
                                            .id(&format!("browser-remove-never-save-{idx}"))
                                            .attr("type", "button")
                                            .class("text-button")
                                            .attr("aria-label", &format!("Remove {site}"))
                                            .on_click(imsg(IntegrationMsg::BrowserRemoveNeverSave(
                                                site.clone(),
                                            )))
                                            .text("Remove"),
                                    )
                            })),
                    ),
            );
        if !br.pending_changes.is_empty() {
            group = group.child(
                el("section")
                    .class("settings-group")
                    .child(el("h3").text("Pending browser updates"))
                    .child(el("ul").class("workflow-list").children(
                        br.pending_changes.iter().map(|chg| {
                            el("li")
                                .key(chg.id)
                                .class("workflow-row")
                                .child(
                                    el("div")
                                        .class("workflow-row-main")
                                        .child(el("strong").text(&chg.title))
                                        .child(
                                            el("small")
                                                .text(format!("{} · {}", chg.origin, chg.detail)),
                                        ),
                                )
                                .child(
                                    el("div")
                                        .class("workflow-actions")
                                        .child(
                                            el("button")
                                                .id(&format!("browser-keep-change-{}", chg.id))
                                                .attr("type", "button")
                                                .class("secondary-button")
                                                .on_click(imsg(
                                                    IntegrationMsg::BrowserKeepPendingChange(
                                                        chg.id,
                                                    ),
                                                ))
                                                .text("Keep"),
                                        )
                                        .child(
                                            el("button")
                                                .id(&format!("browser-goback-change-{}", chg.id))
                                                .attr("type", "button")
                                                .class("secondary-button")
                                                .on_click(imsg(
                                                    IntegrationMsg::BrowserGoBackPendingChange(
                                                        chg.id,
                                                    ),
                                                ))
                                                .text("Go back"),
                                        )
                                        .child(
                                            el("button")
                                                .id(&format!("browser-discard-change-{}", chg.id))
                                                .attr("type", "button")
                                                .class("text-button")
                                                .on_click(imsg(
                                                    IntegrationMsg::BrowserDiscardPendingChange(
                                                        chg.id,
                                                    ),
                                                ))
                                                .text("Discard"),
                                        ),
                                )
                        }),
                    )),
            );
        }
        group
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
            .map(|version| crate::updater::available_message(version.as_ref()));
        let unavailable = native && self.store.connected.data.is_none();
        let downloading = about.downloading().filter(|_| checking);
        let update_copy = if unavailable {
            "Unavailable for this vault."
        } else if native {
            if checking {
                downloading.as_deref().unwrap_or("Checking for updates…")
            } else {
                about
                    .update_message
                    .as_deref()
                    .or(available.as_deref())
                    .unwrap_or("See if there's a newer version.")
            }
        } else {
            update_copy
        };
        let mut group = el("div").class("settings-groups").key("about");
        if let Some(err) = about.link_error {
            group = group.child(
                el("p")
                    .class("workflow-notice danger")
                    .attr("role", "alert")
                    .text(err),
            );
        }
        let mut update_row = el("article").child(
            el("div")
                .class("setting-copy")
                .child(el("strong").text("Desktop updates"))
                .child(
                    el("p")
                        .attr_if("role", "status", downloading.is_none())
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
                            .attr_if("disabled", "", checking)
                            .attr("type", "button")
                            .class("secondary-button settings-manage")
                            .on_click(imsg(IntegrationMsg::UpdateCheck))
                            .text(if cfg!(windows) && available.is_some() {
                                "Install update"
                            } else {
                                "Check for updates"
                            }),
                    )
                    .child(
                        el("button")
                            .id("about-cancel-update")
                            .attr_if("hidden", "", native && !checking)
                            .attr("type", "button")
                            .class("text-button")
                            .on_click(imsg(IntegrationMsg::UpdateCancel))
                            .text("Cancel"),
                    ),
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
        group.child(
            el("section")
                .class("settings-group")
                .child(el("h3").text("About Sesame"))
                .child(
                    el("div")
                        .class("settings-list")
                        .child(
                            el("article")
                                .child(
                                    el("div")
                                        .class("setting-copy")
                                        .child(el("strong").text("Sesame"))
                                        .child(
                                            el("p").text(concat!(
                                                "Version ",
                                                env!("CARGO_PKG_VERSION")
                                            )),
                                        ),
                                )
                                .child(
                                    el("button")
                                        .id("about-releases")
                                        .attr("type", "button")
                                        .class("text-button")
                                        .on_click(imsg(IntegrationMsg::OpenExternalUrl(
                                            "https://github.com/usesesame/sesame-desktop/releases"
                                                .into(),
                                        )))
                                        .text(if native && available.is_some() {
                                            "What's new"
                                        } else {
                                            "Releases"
                                        }),
                                ),
                        )
                        .child(update_row)
                        .children(checks)
                        .child(
                            el("article")
                                .child(setting(
                                    "Source code",
                                    "Sesame is open source under the AGPL 3.0.",
                                ))
                                .child(
                                    el("button")
                                        .id("about-source")
                                        .attr("type", "button")
                                        .class("text-button")
                                        .on_click(imsg(IntegrationMsg::OpenExternalUrl(
                                            "https://github.com/usesesame/sesame-desktop".into(),
                                        )))
                                        .text("Source"),
                                ),
                        ),
                ),
        )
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
    let choice = approval::approval_row(&request.choice).child(button(
        "approval-approve",
        "primary-button",
        request.approve,
        request.choice.action,
    ));
    el("div")
        .class("modal-backdrop native-editor")
        .modal(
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
                        .child(el("h2").id("approval-heading").text(&request.title)),
                )
                .child(
                    el("div")
                        .class("editor-fields")
                        .child(
                            el("div")
                                .class("approval-origin")
                                .child(el("span").text(label))
                                .child(el("code").text(value)),
                        )
                        .child(choice),
                )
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
                            "text-button",
                            request.decline,
                            "Decline",
                        )),
                ),
        )
}
