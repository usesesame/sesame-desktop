use super::*;
use crate::workflows::{ScanStatus, WorkflowMsg};

const CHECKS: [(&str, &str, &str, &str, &str); 9] = [
    (
        "weak-password",
        "key",
        "Weak passwords",
        "Replace short or predictable passwords.",
        "weak password",
    ),
    (
        "common-password",
        "key",
        "Common passwords",
        "Replace these frequently used passwords.",
        "common password",
    ),
    (
        "reused-password",
        "copy",
        "Reused passwords",
        "Use a different password for each login.",
        "reused password",
    ),
    (
        "compromised-pattern",
        "shield-alert",
        "Known compromised patterns",
        "Choose passwords that avoid these predictable patterns.",
        "unsafe password pattern",
    ),
    (
        "old-password",
        "key",
        "Old passwords",
        "These passwords have stayed the same for over a year.",
        "not changed in over a year",
    ),
    (
        "duplicate",
        "copy",
        "Duplicates",
        "Check whether you still need each login.",
        "possible duplicate",
    ),
    (
        "url",
        "globe",
        "Website address missing",
        "Add a website to these logins.",
        "website missing",
    ),
    (
        "totp",
        "shield",
        "No 2FA code saved",
        "Add a code if the site supports it.",
        "2FA not saved",
    ),
    (
        "recovery",
        "shield",
        "Recovery details to review",
        "Check how you can recover access to these accounts.",
        "recovery not reviewed",
    ),
];

const FIRST_LISTED: usize = 5;
pub(super) const LIST_STEP: usize = 200;
pub(super) const BREACHED: &str = "Logins with breached passwords";
const EXPIRED_CARDS: &str = "Expired cards";
const EXPIRING_CARDS: &str = "Cards expiring soon";
pub(super) const TWO_FACTOR: &str = "Sites that offer 2FA";
const FINDINGS: [&str; 13] = {
    let mut names = [BREACHED; 13];
    let mut index = 0;
    while index < CHECKS.len() {
        names[index] = CHECKS[index].2;
        index += 1;
    }
    names[9] = EXPIRED_CARDS;
    names[10] = EXPIRING_CARDS;
    names[11] = TWO_FACTOR;
    names
};

pub(super) fn finding_kind(name: &str) -> Option<&'static str> {
    CHECKS
        .iter()
        .find(|check| check.2 == name)
        .map(|check| check.0)
}

pub(super) fn issue_label(options: Option<&backend::LoginOptions>) -> String {
    let Some(options) = options else {
        return "weak password".into();
    };
    let label = CHECKS
        .iter()
        .find(|c| options.issue_kinds.contains(&c.0))
        .map_or("needs attention", |c| c.4);
    match options.issue_kinds.len().saturating_sub(1) {
        0 => label.into(),
        extra => format!("{label} +{extra}"),
    }
}

impl Desktop {
    fn checkup_login(&self, index: usize, finding: Option<&'static str>) -> El<Msg> {
        let login = &self.logins[index];
        el("li").key(index).child(
            el("button")
                .attr("type", "button")
                .class("checkup-login")
                .on_click(match finding {
                    Some(name) => Msg::OpenFinding(index, name),
                    None => Msg::OpenLogin(index),
                })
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
            .child(self.finding_rows(title, indices).class("finding-logins"))
    }

    fn finding_rows(&self, title: &str, indices: &[usize]) -> El<Msg> {
        let connected = &self.store.connected;
        let name = FINDINGS.into_iter().find(|name| *name == title);
        let open = connected
            .finding
            .filter(|(open, _)| Some(*open) == name)
            .map(|(_, shown)| shown);
        let total = indices.len();
        let shown = match (connected.data.is_some(), open) {
            (false, _) => total,
            (true, Some(shown)) => shown.min(total),
            (true, None) => FIRST_LISTED.min(total),
        };
        let list = el("ul")
            .class("checkup-logins")
            .attr("aria-label", title)
            .children(
                indices
                    .iter()
                    .take(shown)
                    .map(|&index| self.checkup_login(index, name)),
            );
        let Some(name) = name.filter(|_| connected.data.is_some() && total > FIRST_LISTED) else {
            return list;
        };
        let id = name.to_lowercase().replace(' ', "-");
        let step = |id: &str, label: &str, action| {
            connected.button(id, label, "text-button breach-check-more", action)
        };
        let more = open.is_some() && shown < total;
        let label = match open {
            Some(_) => "Show fewer".to_owned(),
            None if total > LIST_STEP => "Show more".to_owned(),
            None => format!("Show all {total}"),
        };
        list.child(
            el("li")
                .key("show-all")
                .children(more.then(|| {
                    el("span")
                        .key("count")
                        .class("checkup-logins-more")
                        .text(format!("Showing {shown} of {total}"))
                }))
                .children(more.then(|| {
                    step(
                        &format!("more-{id}"),
                        "Show more",
                        ServiceAction::ShowMore(name),
                    )
                    .key("more")
                }))
                .child(
                    step(
                        &format!("show-{id}"),
                        &label,
                        ServiceAction::ShowFinding(name),
                    )
                    .key("toggle")
                    .attr(
                        "aria-expanded",
                        if open.is_some() { "true" } else { "false" },
                    ),
                ),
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
        let connected = &self.store.connected;
        if let Some(data) = &connected.data {
            use ServiceAction::*;
            let scan = &data.desktop.breach;
            let found = !scan.findings.is_empty();
            let mut panel = el("section")
                .class("breach-check")
                .attr("aria-label", "Breach check")
                .child(
                    el("div")
                        .class("breach-check-head")
                        .child(
                            el("span")
                                .class("breach-check-icon")
                                .class_if("found", found)
                                .child(icon(
                                    if found { "shield-alert" } else { "shield" },
                                    17,
                                    1.8,
                                )),
                        )
                        .child(
                            el("div").child(el("h3").text("Breach check")).child(
                                el("p")
                                    .attr("role", "status")
                                    .class_if("breach-check-found", found)
                                    .text(&scan.message),
                            ),
                        ),
                )
                .child(connected.status(self.store.refresh_required));
            if connected.confirm_scan {
                return panel.child(
                    el("div")
                        .class("workflow-form")
                        .child(connected.proof_input("scan-password", "Master password"))
                        .child(
                            el("div")
                                .class("workflow-actions")
                                .child(connected.button(
                                    "scan-back",
                                    "Cancel",
                                    "text-button",
                                    Cancel,
                                ))
                                .child(connected.button(
                                    "breach-start",
                                    "Check passwords",
                                    "primary-button",
                                    StartScan,
                                )),
                        ),
                );
            }
            if found {
                let keys: Vec<_> = scan
                    .findings
                    .iter()
                    .filter_map(|(id, _)| data.desktop.row_keys.get(id.as_str()).copied())
                    .filter(|&key| self.logins.get(key).is_some_and(|login| !login.deleted))
                    .collect();
                panel = panel.child(self.finding_rows(BREACHED, &keys));
            }
            return panel.child(if scan.running {
                connected.button("breach-cancel", "Stop check", "secondary-button", StopScan)
            } else {
                connected.button(
                    "breach-prepare",
                    if scan.finished {
                        "Check again"
                    } else {
                        "Check passwords"
                    },
                    if scan.finished {
                        "secondary-button"
                    } else {
                        "primary-button"
                    },
                    PrepareScan,
                )
            });
        }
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

    fn duplicate_groups(&self) -> El<Msg> {
        let connected = &self.store.connected;
        let groups = connected
            .data
            .iter()
            .flat_map(|data| data.desktop.duplicates.iter().enumerate())
            .filter_map(|(index, logins)| {
                let first = logins.first()?;
                let name = if first.site.is_empty() {
                    &first.title
                } else {
                    &first.site
                };
                Some(
                    el("div")
                        .key(format!("merge-group-{index}"))
                        .class("workflow-actions")
                        .child(el("strong").text(format!(
                            "{} logins for {}",
                            logins.len(),
                            vault_text(name)
                        )))
                        .child(connected.button(
                            &format!("compare-{index}"),
                            "Compare and merge",
                            "secondary-button",
                            ServiceAction::Compare(index),
                        )),
                )
            });
        el("div")
            .key("duplicate-groups")
            .class("duplicate-groups finding-logins")
            .children(groups)
    }

    fn pick_duplicates(&self, group: usize, picked: &[bool]) -> Option<El<Msg>> {
        let connected = &self.store.connected;
        let logins = connected.data.as_ref()?.desktop.duplicates.get(group)?;
        let chosen = picked.iter().filter(|on| **on).count();
        Some(
            el("section").class("workspace utility-workspace").child(
                el("section")
                    .class("checkup-view merge-logins")
                    .child(
                        el("header")
                            .class("view-header")
                            .child(el("h2").text("Merge logins"))
                            .child(connected.button(
                                "cancel-merge",
                                "Cancel",
                                "secondary-button",
                                ServiceAction::Cancel,
                            )),
                    )
                    .child(
                        el("h3")
                            .class("section-title")
                            .text("Which logins are for the same account?"),
                    )
                    .children(
                        logins
                            .iter()
                            .zip(picked)
                            .enumerate()
                            .map(|(index, (login, on))| {
                                let details: Vec<_> = [&login.username, &login.site]
                                    .into_iter()
                                    .filter(|text| !text.is_empty())
                                    .map(|text| vault_text(text))
                                    .chain((!login.reason.is_empty()).then(|| login.reason.into()))
                                    .collect();
                                connected
                                    .button(
                                        &format!("pick-login-{index}"),
                                        "",
                                        if *on {
                                            "secondary-button merge-choice active"
                                        } else {
                                            "secondary-button merge-choice"
                                        },
                                        ServiceAction::Pick(index),
                                    )
                                    .attr("role", "checkbox")
                                    .attr("aria-checked", if *on { "true" } else { "false" })
                                    .child(
                                        el("span")
                                            .class("checkup-login-text")
                                            .child(el("strong").text(vault_text(&login.title)))
                                            .child(el("small").text(details.join(" · "))),
                                    )
                            }),
                    )
                    .child(connected.status(self.store.refresh_required))
                    .child(
                        connected
                            .button(
                                "compare-picked",
                                &format!("Compare {chosen} logins"),
                                "primary-button",
                                ServiceAction::ComparePicked,
                            )
                            .attr_if("disabled", "", chosen < 2),
                    ),
            ),
        )
    }

    pub(super) fn checkup(&self) -> El<Msg> {
        let connected = &self.store.connected;
        if let Some(merge) = &connected.merge {
            return merge.view(connected, self.store.refresh_required);
        }
        if let Some((group, picked)) = &connected.picking
            && let Some(view) = self.pick_duplicates(*group, picked)
        {
            return view;
        }
        let live = self
            .logins
            .iter()
            .enumerate()
            .filter(|(_, l)| !l.deleted && l.kind == backend::RecordKind::Login);
        let count = live.clone().count();
        let mut clear = Vec::new();
        let mut findings = el("div").class("findings-list");
        let mut issues = connected
            .data
            .as_ref()
            .is_some_and(|data| !data.desktop.breach.findings.is_empty());
        if self.store.backed_by_vault() {
            if let Some(data) = &connected.data {
                findings = findings.child(connected.status(self.store.refresh_required));
                for (title, hint, wanted) in [
                    (
                        EXPIRED_CARDS,
                        "Replace these cards before a payment fails.",
                        backend::CardEnds::Expired,
                    ),
                    (
                        EXPIRING_CARDS,
                        "These cards stop working within 30 days.",
                        backend::CardEnds::Soon,
                    ),
                ] {
                    let mut rows: Vec<_> = data
                        .desktop
                        .extras
                        .iter()
                        .filter(|(_, extra)| extra.card == Some(wanted))
                        .filter_map(|(id, _)| data.desktop.row_keys.get(id.as_str()).copied())
                        .collect();
                    rows.sort_unstable();
                    if rows.is_empty() {
                        clear.push(("card", title));
                    } else {
                        issues = true;
                        findings = findings.child(self.finding("card", title, hint, &rows));
                    }
                }
            }
            for (kind, glyph, title, hint, _) in CHECKS {
                let rows: Vec<_> = live
                    .clone()
                    .filter_map(|(i, l)| {
                        l.options.as_ref()?.issue_kinds.contains(&kind).then_some(i)
                    })
                    .collect();
                if !rows.is_empty() {
                    issues = true;
                    findings = findings.child(self.finding(glyph, title, hint, &rows).key(kind));
                    if kind == "duplicate" {
                        findings = findings.child(self.duplicate_groups());
                    }
                } else if live.clone().all(|(_, l)| l.options.is_some()) {
                    clear.push((glyph, title));
                }
            }
            if let Some(data) = &connected.data {
                let rows: Vec<_> = data
                    .desktop
                    .two_factor
                    .iter()
                    .filter_map(|id| data.desktop.row_keys.get(id.as_str()).copied())
                    .collect();
                if rows.is_empty() {
                    clear.push(("shield", TWO_FACTOR));
                } else {
                    issues = true;
                    findings = findings.child(self.finding(
                        "shield",
                        TWO_FACTOR,
                        "Sesame can't tell whether you have turned it on.",
                        &rows,
                    ));
                }
            }
        } else {
            let missing: Vec<_> = live
                .filter(|(_, l)| l.site.is_empty())
                .map(|(i, _)| i)
                .collect();
            let (weak, reused_groups) = self.password_audit();
            let reused: Vec<_> = reused_groups.into_iter().flatten().collect();
            let duplicates = self.duplicate_login_groups();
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
                                                el("strong")
                                                    .text(vault_text(&self.logins[keep].title)),
                                            )
                                            .child(
                                                el("small").text(format!(
                                                    "{} matching entries",
                                                    group.len()
                                                )),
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
        }
        if !clear.is_empty() && count > 0 {
            findings = findings.child(self.clear_findings(clear));
        }
        let heading = if issues {
            "Review your vault"
        } else if count == 0 {
            "No saved logins"
        } else if connected.data.is_some() {
            "No issues found"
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
                            match (&connected.data, count) {
                                (Some(data), 1..) => {
                                    format!("{} of {count} in good shape", data.desktop.good_logins)
                                }
                                (_, 1) => "1 login".into(),
                                _ => format!("{count} logins"),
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

pub(super) struct Merge {
    comparison: std::sync::Arc<sesame_core::MergeComparison>,
    keep: usize,
    sources: Vec<Option<usize>>,
}
impl Merge {
    pub(super) fn new(comparison: std::sync::Arc<sesame_core::MergeComparison>) -> Self {
        let sources = comparison
            .fields
            .iter()
            .map(|field| {
                let mut candidates = field
                    .options
                    .iter()
                    .enumerate()
                    .filter(|(_, option)| option.present);
                let first = candidates.next()?.0;
                candidates.next().is_none().then_some(first)
            })
            .collect();
        Self {
            comparison,
            keep: 0,
            sources,
        }
    }
    pub(super) fn keep(&mut self, index: usize) {
        if index < self.comparison.entries.len() {
            self.keep = index;
        }
    }
    pub(super) fn choose(&mut self, field: usize, entry: usize) {
        let Some(candidate) = self.comparison.entries.get(entry) else {
            return;
        };
        if self
            .comparison
            .fields
            .get(field)
            .and_then(|f| f.options.get(entry))
            .is_some_and(|o| o.present && o.entry_id == candidate.id)
        {
            self.sources[field] = Some(entry);
        }
    }
    pub(super) fn request(&self) -> Option<sesame_core::MergeDuplicateLoginsRequest> {
        let mut choices = sesame_core::MergeChoices::default();
        for (i, field) in self
            .comparison
            .fields
            .iter()
            .enumerate()
            .filter(|(_, f)| f.differs)
        {
            let index = self.sources[i]?;
            let option = field.options.get(index)?;
            if !option.present || option.entry_id != self.comparison.entries.get(index)?.id {
                return None;
            }
            let slot = match field.field.as_str() {
                "title" => &mut choices.title,
                "url" => &mut choices.url,
                "username" => &mut choices.username,
                "email" => &mut choices.email,
                "password" => &mut choices.password,
                "totp" => &mut choices.totp,
                "notes" => &mut choices.notes,
                "recoveryEmail" => &mut choices.recovery_email,
                "recoveryPhone" => &mut choices.recovery_phone,
                "backupCodes" => &mut choices.backup_codes,
                "matchRule" => &mut choices.match_rule,
                "customFields" => &mut choices.custom_fields,
                _ => return None,
            };
            *slot = Some(option.entry_id.clone());
        }
        let keep_id = self.comparison.entries.get(self.keep)?.id.clone();
        let remove_ids = self
            .comparison
            .entries
            .iter()
            .filter(|c| c.id != keep_id)
            .map(|c| c.id.clone())
            .collect();
        Some(sesame_core::MergeDuplicateLoginsRequest {
            keep_id,
            remove_ids,
            choices,
        })
    }
    fn view(&self, s: &connected::State, blocked: bool) -> El<Msg> {
        use ServiceAction::*;
        let mut panel=el("section").class("checkup-view merge-logins")
            .child(el("header").class("view-header").child(el("h2").text("Merge logins"))
                .child(s.button("cancel-merge","Cancel","secondary-button",Cancel)))
            .child(el("h3").class("section-title").text("Which login do you want to keep?"))
            .child(el("p").text("Sesame saves a backup before it removes the other logins. They won't appear in Trash."));
        for (i, candidate) in self.comparison.entries.iter().enumerate() {
            let selected = i == self.keep;
            let label = format!(
                "{}. {} · {} · {} · Version {}",
                i + 1,
                vault_text(&candidate.title),
                vault_text(&candidate.site),
                vault_text(&candidate.username),
                candidate.revision
            );
            panel = panel.child(
                s.button(
                    &format!("keep-login-{i}"),
                    &label,
                    if selected {
                        "secondary-button merge-choice active"
                    } else {
                        "secondary-button merge-choice"
                    },
                    KeepLogin(i),
                )
                .attr("aria-pressed", if selected { "true" } else { "false" }),
            );
        }
        for (i, field) in self
            .comparison
            .fields
            .iter()
            .enumerate()
            .filter(|(_, f)| f.differs)
        {
            let mut row = el("div")
                .class("workflow-actions")
                .key(format!("source-{i}"));
            for (j, option) in field.options.iter().enumerate().filter(|(_, o)| o.present) {
                let selected = self.sources[i] == Some(j);
                let label = if field.secret {
                    format!("Use from login {}", j + 1)
                } else {
                    format!(
                        "{}. {}",
                        j + 1,
                        vault_text(option.value.as_deref().unwrap_or_default())
                    )
                };
                row = row.child(
                    s.button(
                        &format!("field-{i}-{j}"),
                        &label,
                        if selected {
                            "secondary-button merge-choice active"
                        } else {
                            "secondary-button merge-choice"
                        },
                        UseField(i, j),
                    )
                    .attr("aria-pressed", if selected { "true" } else { "false" }),
                );
            }
            panel = panel
                .child(el("h3").class("section-title").text(&field.label))
                .child(row);
        }
        el("section").class("workspace utility-workspace").child(
            panel
                .child(s.status(blocked))
                .child(s.proof_input("merge-proof", "Master password"))
                .child(
                    s.button(
                        "merge-logins",
                        "Merge logins",
                        "primary-button",
                        MergeLogins,
                    )
                    .attr_if(
                        "disabled",
                        "",
                        blocked || self.request().is_none(),
                    ),
                ),
        )
    }
}

#[cfg(test)]
mod comparison_tests {
    use super::Merge;
    use sesame_core::{MergeCandidate, MergeComparison, MergeField, MergeFieldOption};

    #[test]
    fn merge_requires_explicit_sources_and_refuses_a_mismatched_entry() {
        let mut comparison = MergeComparison {
            entries: ["one", "two"]
                .into_iter()
                .map(|id| MergeCandidate {
                    id: id.into(),
                    title: "Fictional".into(),
                    site: "example.test".into(),
                    username: String::new(),
                    updated_at: 1,
                    revision: 1,
                })
                .collect(),
            fields: vec![MergeField {
                field: "password".into(),
                label: "Password".into(),
                secret: true,
                differs: true,
                options: ["one", "two"]
                    .into_iter()
                    .map(|id| MergeFieldOption {
                        entry_id: id.into(),
                        value: None,
                        present: true,
                    })
                    .collect(),
            }],
        };
        comparison.fields[0].options[0].entry_id = "other".into();
        let mut merge = Merge::new(std::sync::Arc::new(comparison));
        assert!(merge.request().is_none());
        merge.choose(0, 0);
        merge.choose(0, 12);
        assert!(merge.request().is_none());
        merge.choose(0, 1);
        let request = merge.request().unwrap();
        assert_eq!(request.keep_id, "one");
        assert_eq!(request.remove_ids, vec!["two"]);
        assert_eq!(request.choices.password.as_deref(), Some("two"));
        merge.keep(1);
        assert_eq!(merge.request().unwrap().remove_ids, vec!["one"]);
    }
}
