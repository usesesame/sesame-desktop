use super::*;
use crate::integrations::IntegrationMsg;
use crate::workflows::WorkflowMsg;
use backend::{Report, ReportLink, ReportReceipt};
use connected::ServiceAction;

const CONTENTS: &str = "It lists the diagnostic events of the last 30 days, each with its time to the minute, area, code, level and session label, and a crash number for a crash, plus the Sesame version, platform and Sync state. The times show when you used Sesame. It never holds vault contents, passwords, item names, addresses, file paths or error text.";

pub(super) struct Shown {
    pub held: Arc<Report>,
    pub offered: bool,
    pub sending: bool,
    pub receipt: Option<ReportReceipt>,
}

impl Shown {
    pub(super) fn new(held: Arc<Report>) -> Self {
        Self {
            offered: held.link != ReportLink::OwnServer,
            held,
            sending: false,
            receipt: None,
        }
    }

    pub(super) fn sends(&self) -> bool {
        self.held.can_send && self.offered && self.receipt.is_none()
    }
}

fn opening(link: ReportLink) -> &'static str {
    match link {
        ReportLink::Account => {
            "This is the exact text Sesame sends, together with this desktop's account link."
        }
        _ => "This is the exact text Sesame sends.",
    }
}

fn who_can_tell(link: ReportLink) -> &'static str {
    match link {
        ReportLink::Account => "Support can tie it to your account.",
        ReportLink::Anonymous => {
            "This desktop is not linked to a Sesame account, so the report is not tied to any account."
        }
        ReportLink::OwnServer => {
            "This report goes to Sesame support and not to your own server. It is not tied to any account and does not name the server. Sending it shows Sesame this computer's internet address, as any request does."
        }
        ReportLink::Unknown => {
            "Sesame could not read this desktop's link to an account or a server, so a sent report goes without any link and is not tied to an account."
        }
    }
}

fn left_out(lines: u64) -> Option<String> {
    match lines {
        0 => None,
        1 => Some("Sesame left out 1 line of the local log because it did not pass its checks, was older than 30 days or did not fit in the report.".into()),
        _ => Some(format!("Sesame left out {lines} lines of the local log because they did not pass its checks, were older than 30 days or did not fit in the report.")),
    }
}

impl Desktop {
    pub(super) fn report_panel(&self, shown: &Shown) -> El<Msg> {
        use ServiceAction::*;
        let s = &self.store.connected;
        if let Some(receipt) = &shown.receipt {
            return el("article")
                .class("workflow-form report-panel")
                .child(el("strong").text("Report sent"))
                .child(
                    el("p").text(
                        "Quote this code in a support request so support can find the report.",
                    ),
                )
                .child(
                    el("p")
                        .id("report-code")
                        .class("workflow-code")
                        .text(&receipt.code),
                )
                .children(receipt.notes.iter().map(|note| el("p").text(note)))
                .child(
                    el("div")
                        .class("workflow-actions")
                        .child(s.button("report-copy", "Copy code", "text-button", CopyReportCode))
                        .children(receipt.support.as_ref().map(|link| {
                            el("button")
                                .id("report-support")
                                .attr("type", "button")
                                .class("secondary-button")
                                .on_click(Msg::Workflow(WorkflowMsg::Integration(
                                    IntegrationMsg::OpenExternalUrl(link.clone()),
                                )))
                                .text("Open the support page")
                        }))
                        .child(s.button("report-close", "Done", "primary-button", Cancel)),
                );
        }
        let held = &shown.held;
        let own = held.link == ReportLink::OwnServer;
        let save_first = !held.can_send || own || held.link == ReportLink::Unknown;
        let class = |first| {
            if first {
                "primary-button"
            } else {
                "secondary-button"
            }
        };
        let send = if shown.sends() {
            Some(s.button(
                "report-send",
                "Send to Sesame support",
                class(!save_first),
                SendReport,
            ))
        } else {
            (held.can_send && !shown.offered).then(|| {
                s.button(
                    "report-offer",
                    "Send to Sesame support instead",
                    "text-button",
                    OfferReport,
                )
            })
        };
        let save = s.button(
            "report-save",
            "Save to a file",
            class(save_first),
            SaveReport,
        );
        let actions = el("div").class("workflow-actions").child(s.button(
            "report-close",
            "Close",
            "text-button",
            Cancel,
        ));
        let actions = if save_first {
            actions.children(send).child(save)
        } else {
            actions.child(save).children(send)
        };
        el("article")
            .class("workflow-form report-panel")
            .child(el("strong").text("Diagnostics report"))
            .child(el("p").text(format!("{} {CONTENTS}", opening(held.link))))
            .children(if !held.can_send {
                Some("This build of Sesame has no address for Sesame support, so you can save the report to a file but not send it.")
            } else {
                shown.offered.then(|| who_can_tell(held.link))
            }.map(|note| el("p").text(note)))
            .children(left_out(held.left_out).map(|note| el("p").text(note)))
            .child(
                el("div").class("report-box").child(
                    el("pre")
                        .id("report-text")
                        .class("report-text")
                        .attr("tabindex", "0")
                        .attr("aria-label", "Report text")
                        .text(&*held.text),
                ),
            )
            .child(actions)
    }
}
