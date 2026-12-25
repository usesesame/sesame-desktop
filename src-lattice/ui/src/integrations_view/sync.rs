use super::{
    preferences::{action, field, group},
    *,
};
use crate::backend::{SyncHeadline, SyncTone};
use std::borrow::Cow;

const QUIET: &str = "text-button";
const PLAIN: &str = "secondary-button settings-manage";
pub(super) const RISKY: &str = "secondary-button settings-manage danger";

pub(super) fn state(headline: &SyncHeadline, detail: &str, runs: u64) -> El<Msg> {
    let (mark, glyph) = match headline.tone {
        SyncTone::Fine => ("ok", "check"),
        SyncTone::Busy => ("busy", "refresh"),
        SyncTone::Trouble => ("warn", "alert"),
    };
    el("div")
        .class("sync-state")
        .child(
            el("span")
                .key(runs)
                .class("sync-state-mark status-mark")
                .class(mark)
                .attr("aria-hidden", "true")
                .child(icon(glyph, 20, 2.2)),
        )
        .child(setting(headline.words(), detail))
}

fn side(title: &str, here: bool, detail: &str, choice: El<Msg>) -> El<Msg> {
    el("div")
        .class("sync-side")
        .child(
            el("div")
                .class("sync-side-name")
                .child(device_mark(title))
                .child(el("strong").child(el("bdi").text(title)))
                .children(here.then(|| el("span").class("here-tag").text("This device"))),
        )
        .children(detail.split('\n').map(|line| el("p").text(line)))
        .child(choice)
}

fn device_mark(name: &str) -> El<Msg> {
    let name = name.to_lowercase();
    let portable = ["laptop", "book", "thinkpad"]
        .iter()
        .any(|word| name.contains(word));
    icon(if portable { "laptop" } else { "monitor" }, 20, 1.7)
}

fn row(title: &str, detail: &str) -> El<Msg> {
    el("article").child(setting(title, detail))
}

fn list() -> El<Msg> {
    el("div").class("settings-list")
}

fn choices(buttons: [El<Msg>; 2]) -> El<Msg> {
    el("div").class("workflow-actions").children(buttons)
}

impl Desktop {
    pub(crate) fn sync_in_trouble(&self) -> bool {
        self.sync_headline()
            .is_some_and(|headline| headline.tone == SyncTone::Trouble)
    }

    pub(crate) fn sync_headline(&self) -> Option<Cow<'_, SyncHeadline>> {
        if let Some(data) = &self.store.connected.data {
            let details = data.desktop.sync.as_ref()?;
            return details.headline.as_ref().map(Cow::Borrowed);
        }
        let sync = &self.integrations.sync;
        sync.enabled.then(|| {
            Cow::Owned(SyncHeadline {
                label: format!(
                    "Synced vault · {}",
                    if sync.fork_detected {
                        "Two devices changed this vault"
                    } else {
                        "Up to date"
                    }
                ),
                tone: if sync.fork_detected {
                    SyncTone::Trouble
                } else {
                    SyncTone::Fine
                },
                needs_attention: sync.fork_detected,
            })
        })
    }

    pub(crate) fn sync_panel(&self) -> El<Msg> {
        if let Some(data) = &self.store.connected.data {
            return self.connected_sync(data);
        }
        let panel = el("div").class("settings-groups").key("sync");
        let Some(headline) = self.sync_headline() else {
            return panel.child(self.sync_setup());
        };
        panel
            .child(self.sync_now(&headline))
            .child(self.sync_device_rows())
            .child(self.sync_recovery())
            .child(self.sync_stop())
    }

    fn sync_setup(&self) -> El<Msg> {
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
                el("div").class("sync-step-actions").child(action(
                    "sync-enable",
                    "Enable Sync",
                    "primary-button",
                    IntegrationMsg::SyncEnable,
                ))
            }));
        let steps = [link, start].into_iter().enumerate().map(|(i, body)| {
            let current = (i == 1) == linked;
            let done = i == 0 && linked;
            el("li")
                .key(i)
                .class("sync-step")
                .class_if("current", current)
                .attr_if("aria-current", "step", current)
                .class_if("done", done)
                .child(if done {
                    el("span")
                        .class("sync-step-number")
                        .child(icon("check", 14, 2.4))
                } else {
                    el("span")
                        .class("sync-step-number")
                        .text((i + 1).to_string())
                })
                .child(body)
        });
        group(
            "Set up Sync",
            el("ol").class("settings-list sync-steps").children(steps),
        )
    }

    fn sync_now(&self, headline: &SyncHeadline) -> El<Msg> {
        let sync = &self.integrations.sync;
        let when = match sync.last_sync.as_deref() {
            Some("Just now") => "Last synced just now".to_owned(),
            Some(when) => format!("Last synced {when}"),
            None => "Not synced yet".to_owned(),
        };
        let forked = sync.fork_detected;
        let named = |current: bool, otherwise: &str| {
            let mut devices = sync.devices.iter();
            devices
                .find(|device| device.current == current)
                .map_or_else(|| otherwise.to_owned(), |device| vault_text(&device.name))
        };
        let (here, there) = (named(true, "this device"), named(false, "the other device"));
        let about = if forked {
            "Keep one. Sesame saves a copy of the other."
        } else {
            &when
        };
        let rows =
            list()
                .child(
                    el("article")
                        .child(state(headline, about, sync.sync_count))
                        .children((!forked).then(|| {
                            action("sync-now", "Sync now", PLAIN, IntegrationMsg::SyncNow)
                        })),
                )
                .children(forked.then(|| {
                    el("article")
                        .id("sync-fork-panel")
                        .class("sync-fork")
                        .child(side(
                            &here,
                            true,
                            &sync.fork_local_summary,
                            action(
                                "sync-resolve-local",
                                &format!("Keep {here}"),
                                PLAIN,
                                IntegrationMsg::SyncResolveFork(ForkChoice::KeepLocal),
                            ),
                        ))
                        .child(side(
                            &there,
                            false,
                            &sync.fork_remote_summary,
                            action(
                                "sync-resolve-remote",
                                &format!("Keep {there}"),
                                PLAIN,
                                IntegrationMsg::SyncResolveFork(ForkChoice::UseRemote),
                            ),
                        ))
                }));
        group("Sync", rows)
    }

    fn sync_device_rows(&self) -> El<Msg> {
        let sync = &self.integrations.sync;
        let devices = sync.devices.iter().map(|device| {
            let old = device.key_version < 2 && !sync.fork_detected;
            let mut facts = Vec::new();
            if device.current {
                facts.push("This device");
            }
            if old {
                facts.push("Needs an update");
            }
            el("article")
                .child(device_mark(&device.name))
                .child(setting(&device.name, &facts.join(" · ")))
                .key(device.id.clone())
                .class_if("needs-care", old)
                .children(old.then(|| {
                    action(
                        &format!("sync-upgrade-{}", device.id),
                        "Update",
                        PLAIN,
                        IntegrationMsg::SyncUpgradeDeviceKey(device.id.clone()),
                    )
                }))
                .children((!device.current).then(|| {
                    action(
                        &format!("sync-remove-{}", device.id),
                        "Remove",
                        RISKY,
                        IntegrationMsg::SyncRemoveDevice(device.id.clone()),
                    )
                    .attr("aria-label", &format!("Remove {}", device.name))
                }))
        });
        let add = match &sync.pairing_code {
            Some(code) => el("article")
                .key("code")
                .child(
                    el("div")
                        .class("setting-copy")
                        .child(el("strong").text("Type this on the new device"))
                        .child(
                            el("p")
                                .id("sync-pairing-code-display")
                                .class("sync-pairing-code")
                                .text(code.expose()),
                        ),
                )
                .child(action(
                    "sync-cancel-pairing",
                    "Cancel",
                    QUIET,
                    IntegrationMsg::SyncCancelPairing,
                )),
            None => el("article")
                .child(icon("plus", 20, 1.7))
                .child(setting(
                    "Add a device",
                    "Show a code here, or enter the one it shows.",
                ))
                .key("add")
                .child(choices([
                    action(
                        "sync-enter-code",
                        "Enter code",
                        PLAIN,
                        IntegrationMsg::SyncEnterCode,
                    )
                    .attr("aria-expanded", &sync.entering_code.to_string()),
                    action(
                        "sync-generate-pairing",
                        "Show code",
                        PLAIN,
                        IntegrationMsg::SyncGeneratePairing,
                    ),
                ])),
        };
        let code = el("input")
            .attr("type", "password")
            .secret_value(&sync.join_code_input)
            .attr_if("aria-invalid", "true", sync.error.is_some())
            .on_secret_input(|value| imsg(IntegrationMsg::SyncJoinCodeInput(value)))
            .on_key(shell::on_enter(imsg(IntegrationMsg::SyncApprovePairing)));
        let approve = sync.entering_code.then(|| {
            el("article")
                .key("approve")
                .class("workflow-form settings-form")
                .child(
                    el("div")
                        .class("workflow-form-row inline")
                        .child(field("sync-join-code", "Code from your other device", code))
                        .child(action(
                            "sync-approve-pairing",
                            "Approve",
                            "primary-button",
                            IntegrationMsg::SyncApprovePairing,
                        )),
                )
                .children(
                    sync.error
                        .map(|error| widgets::trouble_note("sync-join-error", error)),
                )
        });
        group(
            "Devices",
            list().children(devices).child(add).children(approve),
        )
    }

    fn sync_recovery(&self) -> El<Msg> {
        let sync = &self.integrations.sync;
        let key = match &sync.key_rotation {
            KeyRotationStage::Idle => {
                row("Vault key", "Changing it also replaces your recovery kit.")
                    .key("key")
                    .child(action(
                        "sync-prepare-rotation",
                        "Change",
                        PLAIN,
                        IntegrationMsg::SyncPrepareKeyRotation,
                    ))
            }
            KeyRotationStage::Prepared { new_kit } => el("article")
                .key("new-key")
                .class("workflow-form")
                .child(el("strong").text("Save your new recovery kit"))
                .child(el("code").class("workflow-code").text(new_kit.expose()))
                .child(choices([
                    action(
                        "sync-cancel-rotation",
                        "Cancel",
                        QUIET,
                        IntegrationMsg::SyncCancelKeyRotation,
                    ),
                    action(
                        "sync-confirm-rotation",
                        "I saved it",
                        "primary-button settings-manage",
                        IntegrationMsg::SyncConfirmKeyRotation,
                    ),
                ])),
        };
        let copies = sync.conflict_backups.iter().map(|copy| {
            row(&copy.summary, &copy.created_at)
                .key(copy.id.clone())
                .child(action(
                    &format!("sync-restore-backup-{}", copy.id),
                    if copy.restored { "Restored" } else { "Restore" },
                    QUIET,
                    IntegrationMsg::SyncRestoreConflictBackup(copy.id.clone()),
                ))
        });
        group("Recovery", list().child(key).children(copies))
    }

    fn sync_stop(&self) -> El<Msg> {
        let reset = if self.integrations.sync.reset_confirm {
            el("article")
                .key("confirm")
                .class("workflow-form")
                .child(setting(
                    "Delete the synced vault?",
                    "Your other devices stop syncing. Items on this device stay.",
                ))
                .child(choices([
                    action(
                        "sync-cancel-reset",
                        "Cancel",
                        QUIET,
                        IntegrationMsg::SyncCancelReset,
                    ),
                    action(
                        "sync-confirm-reset",
                        "Delete",
                        "danger-button settings-manage",
                        IntegrationMsg::SyncConfirmReset,
                    ),
                ]))
        } else {
            row(
                "Delete the synced vault",
                "This deletes the server copy for every device.",
            )
            .key("delete")
            .child(
                action(
                    "sync-request-reset",
                    "Delete",
                    RISKY,
                    IntegrationMsg::SyncRequestReset,
                )
                .attr("aria-label", "Delete the synced vault"),
            )
        };
        group(
            "Stop syncing",
            list()
                .child(
                    row("Leave Sync", "Your items stay on this device.").child(
                        action("sync-disable", "Leave", PLAIN, IntegrationMsg::SyncDisable)
                            .attr("aria-label", "Leave Sync"),
                    ),
                )
                .child(reset),
        )
    }
}
