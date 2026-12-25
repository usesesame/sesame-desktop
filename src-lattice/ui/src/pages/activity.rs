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
        let mut panel = page(Page::Activity, since.as_deref().unwrap_or_default(), None)
            .child(s.status(self.store.refresh_required));
        if s.clear_activity {
            return workspace(
                panel.child(
                    el("div")
                        .class("workflow-confirm")
                        .child(el("strong").text("Clear activity on this device?"))
                        .child(el("p").text("Your vault items stay."))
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
                        .children(
                            shorter.then(|| {
                                el("p").text("This deletes older activity on this device.")
                            }),
                        )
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
        let shown = |id: &str, label: &str, refused: bool| {
            let chosen = log.query.refused == refused;
            s.button(
                id,
                label,
                if chosen { "active" } else { "" },
                Activity(0, refused),
            )
            .key(id)
            .attr("aria-pressed", if chosen { "true" } else { "false" })
        };
        panel = panel.child(
            el("div")
                .class("page-tools")
                .child(
                    el("div")
                        .class("auto-lock-options")
                        .attr("role", "group")
                        .attr("aria-label", "Show")
                        .child(selection::marker())
                        .child(shown("activity-all", "Everything", false))
                        .child(shown("activity-filter", "Refused and unanswered", true)),
                )
                .child(
                    s.button(
                        "activity-reload",
                        "",
                        "icon-button",
                        Activity(0, log.query.refused),
                    )
                    .attr("aria-label", "Refresh")
                    .attr("title", "Refresh")
                    .child(icon("refresh", 17, 1.8)),
                ),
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
        let retention = el("div")
            .class("settings-list activity-retention")
            .child(
                el("article").child(setting("Keep activity for", "")).child(
                    el("div")
                        .class("auto-lock-options")
                        .attr("role", "group")
                        .attr("aria-label", "Keep activity for")
                        .child(selection::marker())
                        .children([30, 90, 180, 365].into_iter().map(|days| {
                            let kept = days == log.retention_days;
                            s.button(
                                &format!("retention-{days}"),
                                &format!("{days} days"),
                                if kept { "active" } else { "" },
                                Retention((!kept).then_some(days)),
                            )
                            .key(days)
                            .attr("aria-pressed", if kept { "true" } else { "false" })
                        })),
                ),
            )
            .child(
                el("article").child(setting("Clear activity", "")).child(
                    s.button(
                        "activity-clear-log",
                        "Clear",
                        "secondary-button settings-manage",
                        ClearActivity(true),
                    )
                    .attr("aria-label", "Clear activity"),
                ),
            );
        workspace(
            panel
                .child(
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
                )
                .child(retention),
        )
    }

    pub(crate) fn activity_view(&self) -> El<Msg> {
        if self.store.connected.data.is_some() {
            return self.recorded_activity();
        }
        let state = &self.workflows;
        let entries = &state.activity;
        let mut panel = page(Page::Activity, "", None);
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
                .child(setting("Record activity", ""))
                .child(retention),
        );
        if !entries.is_empty() {
            settings = settings.child(if state.clearing {
                el("article")
                    .child(setting("Clear all activity?", "You can't undo this."))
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
                el("article").child(setting("Clear activity", "")).child(
                    button("activity-clear", "Clear", WorkflowMsg::ActivityClear)
                        .attr("aria-label", "Clear activity"),
                )
            });
        }
        workspace(
            panel.child(
                el("section")
                    .class("settings-group")
                    .child(el("h3").class("section-title").text("Activity settings"))
                    .child(settings),
            ),
        )
    }
}
