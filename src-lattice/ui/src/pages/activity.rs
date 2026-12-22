use super::*;
use crate::backend::RetentionPolicy;

impl Desktop {
    pub(crate) fn activity_view(&self) -> El<Msg> {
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
