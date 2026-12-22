use super::*;
use crate::workflows::{ScanStatus, WorkflowMsg};

impl Desktop {
    fn checkup_login(&self, index: usize) -> El<Msg> {
        let login = &self.logins[index];
        el("li").key(index).child(
            el("button")
                .attr("type", "button")
                .class("checkup-login")
                .on_click(Msg::OpenLogin(index))
                .child(
                    el("span").class("entry-avatar checkup-login-avatar").child(
                        el("span")
                            .class("website-icon-content")
                            .text(vault_text(&login.initials)),
                    ),
                )
                .child(
                    el("span")
                        .class("checkup-login-text")
                        .child(el("strong").text(vault_text(&login.title)))
                        .child(el("small").text(if login.site.is_empty() {
                            "No website saved".into()
                        } else {
                            vault_text(&login.site)
                        })),
                )
                .child(icon("chevron-right", 15, 1.8)),
        )
    }

    fn finding(&self, glyph: &str, title: &str, detail: &str, indices: &[usize]) -> El<Msg> {
        el("div")
            .class("finding-group")
            .key(title)
            .child(
                el("div")
                    .class("finding-row")
                    .child(el("span").class("finding-icon").child(icon(glyph, 15, 1.8)))
                    .child(
                        el("div")
                            .child(el("h3").text(title))
                            .child(el("p").text(detail)),
                    )
                    .child(el("strong").text(indices.len().to_string())),
            )
            .child(
                el("ul")
                    .class("checkup-logins finding-logins")
                    .attr("aria-label", title)
                    .children(indices.iter().map(|&i| self.checkup_login(i))),
            )
    }

    fn clear_findings(&self, clear: Vec<(&str, &str)>) -> El<Msg> {
        let count = clear.len();
        el("details")
            .class("clear-findings")
            .attr_if("open", "", self.clear_open)
            .child(
                el("summary")
                    .on_click(Msg::ToggleClear)
                    .child(icon("chevron-right", 15, 1.8))
                    .child(el("span").text("No issues"))
                    .child(
                        el("span")
                            .class("clear-findings-count")
                            .text(if count == 1 {
                                "1 category clear".into()
                            } else {
                                format!("{count} categories clear")
                            }),
                    ),
            )
            .children(self.clear_open.then(|| {
                el("ul")
                    .class("clear-list")
                    .children(clear.into_iter().map(|(glyph, title)| {
                        el("li")
                            .key(title)
                            .class("finding-row clear")
                            .child(el("span").class("finding-icon").child(icon(glyph, 15, 1.8)))
                            .child(el("div").child(el("h3").text(title)))
                    }))
            }))
    }

    fn breach_panel(&self) -> El<Msg> {
        let status = self.workflows.scan_status;
        let unavailable = self.store.backed_by_vault();
        let message = if unavailable {
            "Breach checks are unavailable for this vault."
        } else {
            match status {
                ScanStatus::Idle => "See how a breach check works using sample data.",
                ScanStatus::Scanning(_) => "Checking sample data…",
                ScanStatus::Complete => "Sample result for a fictional account.",
            }
        };
        let mut panel = el("section")
            .class("breach-check")
            .attr("aria-label", "Breach check")
            .child(
                el("div")
                    .class("breach-check-head")
                    .child(
                        el("span")
                            .class("breach-check-icon")
                            .child(icon("shield", 17, 1.8)),
                    )
                    .child(
                        el("div")
                            .child(el("h3").text("Breach check"))
                            .child(el("p").attr("role", "status").text(message)),
                    ),
            );
        if unavailable {
            return panel;
        }
        if status == ScanStatus::Complete {
            panel = panel.child(
                el("ul").class("checkup-logins breach-check-list").child(
                    el("li").class("checkup-login").child(
                        el("span")
                            .class("checkup-login-text")
                            .child(el("strong").text("Northwind Mail"))
                            .child(el("small").text("Sample password found in a breach")),
                    ),
                ),
            );
        }
        let scanning = matches!(status, ScanStatus::Scanning(_));
        panel.child(
            el("button")
                .class("primary-button")
                .attr("type", "button")
                .id(if scanning {
                    "breach-cancel"
                } else {
                    "breach-start"
                })
                .on_click(Msg::Workflow(if scanning {
                    WorkflowMsg::SecurityCancelScan
                } else {
                    WorkflowMsg::SecurityStartScan
                }))
                .text(if scanning {
                    "Cancel scan"
                } else {
                    "Run sample check"
                }),
        )
    }

    pub(super) fn checkup(&self) -> El<Msg> {
        let live = self
            .logins
            .iter()
            .enumerate()
            .filter(|(_, l)| !l.deleted && l.kind == backend::RecordKind::Login);
        let count = live.clone().count();
        let missing: Vec<_> = live
            .filter(|(_, l)| l.site.is_empty())
            .map(|(i, _)| i)
            .collect();
        let (weak, reused_groups) = self.password_audit();
        let reused: Vec<_> = reused_groups.into_iter().flatten().collect();
        let duplicates = self.duplicate_login_groups();
        let mut clear = Vec::new();
        let mut findings = el("div").class("findings-list");
        let mut issues = false;
        for (glyph, title, hint, rows, id) in [
            (
                "key",
                "Weak passwords",
                "Replace short or predictable passwords.",
                weak,
                "weak-passwords-group",
            ),
            (
                "copy",
                "Reused passwords",
                "Use a different password for each login.",
                reused,
                "reused-passwords-group",
            ),
            (
                "globe",
                "Missing websites",
                "Add a website to these logins.",
                missing,
                "missing-sites-group",
            ),
        ] {
            if rows.is_empty() {
                if !self.store.backed_by_vault() || glyph == "globe" {
                    clear.push((glyph, title));
                }
            } else {
                issues = true;
                findings = findings.child(self.finding(glyph, title, hint, &rows).id(id));
            }
        }
        if !duplicates.is_empty() {
            issues = true;
            findings = findings.child(
                el("div")
                    .class("finding-group")
                    .key("duplicates")
                    .child(
                        el("div")
                            .class("finding-row")
                            .child(
                                el("span")
                                    .class("finding-icon")
                                    .child(icon("copy", 15, 1.8)),
                            )
                            .child(el("div").child(el("h3").text("Duplicate logins")))
                            .child(el("strong").text(duplicates.len().to_string())),
                    )
                    .child(el("ul").class("checkup-logins finding-logins").children(
                        duplicates.into_iter().map(|group| {
                            let (keep, other) = (group[0], group[1]);
                            el("li")
                                .key(keep)
                                .class("checkup-login")
                                .child(
                                    el("span")
                                        .class("checkup-login-text")
                                        .child(
                                            el("strong").text(vault_text(&self.logins[keep].title)),
                                        )
                                        .child(
                                            el("small")
                                                .text(format!("{} matching entries", group.len())),
                                        ),
                                )
                                .children((!self.store.backed_by_vault()).then(|| {
                                    el("button")
                                        .class("secondary-button")
                                        .attr("type", "button")
                                        .id(&format!("merge-dup-{keep}-{other}"))
                                        .on_click(Msg::Workflow(
                                            WorkflowMsg::SecurityMergeDuplicates(keep, other),
                                        ))
                                        .text("Merge")
                                }))
                        }),
                    )),
            );
        }
        if !clear.is_empty() && count > 0 {
            findings = findings.child(self.clear_findings(clear));
        }
        let heading = if issues {
            "Review your vault"
        } else if count == 0 {
            "No saved logins"
        } else if self.store.backed_by_vault() {
            "Login details"
        } else {
            "No issues found"
        };
        el("section").class("workspace utility-workspace").child(
            el("section")
                .class("checkup-view")
                .child(
                    el("header")
                        .class("view-header")
                        .child(el("div").child(el("h2").text("Security")))
                        .child(el("span").class("view-count").id("security-total").text(
                            if count == 1 {
                                "1 login".into()
                            } else {
                                format!("{count} logins")
                            },
                        )),
                )
                .children(self.workflows.security_notice.as_ref().map(|text| {
                    el("p")
                        .class("workflow-notice")
                        .attr("role", "status")
                        .text(text)
                }))
                .child(
                    el("div")
                        .class("security-layout")
                        .child(
                            el("section")
                                .attr("aria-label", "Security findings")
                                .child(el("h3").class("section-title").text(heading))
                                .child(findings),
                        )
                        .child(self.breach_panel()),
                ),
        )
    }
}
