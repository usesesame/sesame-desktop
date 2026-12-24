use super::*;
use crate::backend::RetentionPolicy;

impl Desktop {
    fn recorded_activity(&self) -> El<Msg> {
        use ServiceAction::*;
        let s = &self.store.connected;
        let since = s
            .activity
            .as_ref()
            .and_then(|log| log.since.as_ref())
            .map(|date| format!("Since {date}"));
        let mut panel = page(
            Page::Activity,
            since
                .as_deref()
                .unwrap_or("See when Sesame used your vault on this device."),
            None,
        )
        .child(s.status(self.store.refresh_required));
        if s.clear_activity {
            return workspace(
                panel.child(
                    el("div")
                        .class("workflow-confirm")
                        .child(el("strong").text("Clear activity on this device?"))
                        .child(el("p").text(
                            "This removes the activity record. Your vault items stay in place.",
                        ))
                        .child(s.proof_input("activity-proof", "Master password"))
                        .child(
                            el("div")
                                .class("workflow-actions")
                                .child(s.button(
                                    "activity-cancel",
                                    "Cancel",
                                    "text-button",
                                    ClearActivity(false),
                                ))
                                .child(s.button(
                                    "activity-confirm",
                                    "Clear activity",
                                    "secondary-button danger",
                                    ConfirmClear,
                                )),
                        ),
                ),
            );
        }
        let Some(log) = &s.activity else {
            return workspace(panel.child(s.button(
                "activity-read",
                if s.error.is_some() {
                    "Try again"
                } else {
                    "Load activity"
                },
                "secondary-button",
                Activity(0, false),
            )));
        };
        if let Some(days) = s.retention {
            let shorter = days < log.retention_days;
            return workspace(
                panel.child(
                    el("div")
                        .class("workflow-confirm")
                        .child(el("strong").text(format!("Keep activity for {days} days?")))
                        .children(shorter.then(|| {
                            el("p").text("Sesame will remove older activity from this device.")
                        }))
                        .children(
                            shorter.then(|| s.proof_input("retention-proof", "Master password")),
                        )
                        .child(
                            el("div")
                                .class("workflow-actions")
                                .child(s.button(
                                    "retention-cancel",
                                    "Cancel",
                                    "text-button",
                                    Retention(None),
                                ))
                                .child(s.button(
                                    "retention-save",
                                    "Save",
                                    "primary-button",
                                    ConfirmRetention,
                                )),
                        ),
                ),
            );
        }
        let next = log.query.offset.saturating_add(log.rows.len() as u32);
        panel = panel
            .child(
                el("div")
                    .class("workflow-actions")
                    .child(s.button(
                        "activity-filter",
                        if log.query.refused {
                            "Show all"
                        } else {
                            "Refused and unanswered"
                        },
                        "secondary-button",
                        Activity(0, !log.query.refused),
                    ))
                    .child(s.button(
                        "activity-reload",
                        "Refresh",
                        "text-button",
                        Activity(0, log.query.refused),
                    ))
                    .child(s.button(
                        "activity-clear-log",
                        "Clear activity",
                        "text-button",
                        ClearActivity(true),
                    )),
            )
            .child(
                el("div")
                    .class("workflow-actions")
                    .child(el("span").text("Keep activity for"))
                    .children([30, 90, 180, 365].into_iter().map(|days| {
                        s.button(
                            &format!("retention-{days}"),
                            &format!("{days} days"),
                            if days == log.retention_days {
                                "secondary-button"
                            } else {
                                "text-button"
                            },
                            Retention(Some(days)),
                        )
                        .attr(
                            "aria-pressed",
                            if days == log.retention_days {
                                "true"
                            } else {
                                "false"
                            },
                        )
                        .attr_if(
                            "disabled",
                            "",
                            days == log.retention_days,
                        )
                    })),
            );
        if let Some(text) = &log.notice {
            panel = panel.child(
                el("p")
                    .class("workflow-notice")
                    .attr("role", "status")
                    .text(text),
            );
        }
        if let Some(id) = &log.query.item {
            let title = s
                .data
                .as_ref()
                .and_then(|data| data.desktop.row_keys.get(id.as_str()))
                .and_then(|&key| self.logins.get(key))
                .map_or("a removed item".into(), |item| vault_text(&item.title));
            panel = panel.child(
                el("p")
                    .class("activity-scope-line")
                    .text("Showing activity for ")
                    .child(el("bdi").text(title))
                    .text(". ")
                    .child(s.button(
                        "activity-all-items",
                        "Show all activity",
                        "text-button",
                        AllActivity,
                    )),
            );
        }
        if log.rows.is_empty() {
            panel = panel.child(el("p").class("activity-empty").text(if log.query.refused {
                "No refused or unanswered requests."
            } else {
                "No activity recorded."
            }));
        } else {
            let days = log
                .rows
                .chunk_by(|earlier, later| earlier.day == later.day)
                .map(|rows| {
                    el("section")
                        .key(rows[0].day.clone())
                        .class("activity-day")
                        .child(
                            el("header")
                                .class("activity-day-heading")
                                .child(el("h3").text(&rows[0].day))
                                .child(el("span").text(quantity(rows.len(), "event"))),
                        )
                        .child(self.activity_rows(rows, false))
                });
            panel = panel.child(el("div").class("activity-list").children(days));
        }
        workspace(
            panel.child(
                el("div")
                    .class("workflow-actions")
                    .children((log.query.offset > 0).then(|| {
                        s.button(
                            "activity-previous",
                            "Newer",
                            "secondary-button",
                            Activity(log.query.offset.saturating_sub(50), log.query.refused),
                        )
                    }))
                    .children((next < log.total).then(|| {
                        s.button(
                            "activity-next",
                            "Older",
                            "secondary-button",
                            Activity(next, log.query.refused),
                        )
                    })),
            ),
        )
    }

    pub(crate) fn activity_view(&self) -> El<Msg> {
        if self.store.connected.data.is_some() {
            return self.recorded_activity();
        }
        let state = &self.workflows;
        let entries = &state.activity;
        let mut panel = page(
            Page::Activity,
            "See when Sesame used your vault on this device.",
            None,
        );
        if entries.is_empty() {
            panel = panel.child(
                el("p")
                    .class("activity-empty")
                    .text("No activity recorded."),
            );
        } else {
            let rows = el("ul")
                .class("activity-rows")
                .children(entries.iter().map(|event| {
                    el("li")
                        .key(event.id)
                        .class("activity-row")
                        .child(el("time").text(&event.when))
                        .child(
                            el("div")
                                .class("activity-row-body")
                                .child(
                                    el("span")
                                        .class("activity-sentence")
                                        .text(event.kind.label())
                                        .text(" · ")
                                        .child(el("bdi").text(vault_text(&event.target))),
                                )
                                .child(el("small").text(&event.outcome)),
                        )
                }));
            panel = panel.child(
                el("div").class("activity-list").child(
                    el("section")
                        .class("activity-day")
                        .child(
                            el("header")
                                .class("activity-day-heading")
                                .child(el("h3").text("Recent activity"))
                                .child(el("span").text(quantity(entries.len(), "event"))),
                        )
                        .child(rows),
                ),
            );
        }
        let enabled = state.retention != RetentionPolicy::Off;
        let retention = settings::switch(
            if enabled {
                "retention-off"
            } else {
                "retention-on"
            },
            "Record activity",
            enabled,
            Msg::Workflow(WorkflowMsg::ActivityRetention(if enabled {
                RetentionPolicy::Off
            } else {
                RetentionPolicy::Days30
            })),
        );
        let mut settings = el("div").class("settings-list").child(
            el("article")
                .child(setting(
                    "Record activity",
                    "Keep up to 200 recent events in memory.",
                ))
                .child(retention),
        );
        if !entries.is_empty() {
            settings = settings.child(if state.clearing {
                el("article")
                    .child(setting("Clear all activity?", "You cannot undo this."))
                    .child(button(
                        "activity-cancel",
                        "Cancel",
                        WorkflowMsg::ActivityConfirm(false),
                    ))
                    .child(primary(
                        "activity-confirm",
                        "Clear activity",
                        WorkflowMsg::ActivityConfirm(true),
                    ))
            } else {
                el("article")
                    .child(setting("Clear activity", "Remove the events listed here."))
                    .child(button(
                        "activity-clear",
                        "Clear activity",
                        WorkflowMsg::ActivityClear,
                    ))
            });
        }
        workspace(
            panel.child(
                el("section")
                    .class("settings-group activity-settings")
                    .child(el("h3").class("section-title").text("Activity settings"))
                    .child(settings),
            ),
        )
    }
}
