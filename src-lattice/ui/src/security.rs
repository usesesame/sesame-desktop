use super::*;
use crate::workflows::{ScanStatus, WorkflowMsg};

pub(super) const NOTHING_FOUND: &str = "No issues found";
pub(super) const OTHER_CHECKS: &str = "A few things to check";

pub(super) fn ending_cards(data: &backend::Services, wanted: backend::CardEnds) -> Vec<usize> {
    let desktop = &data.desktop;
    let mut rows: Vec<_> = desktop
        .extras
        .iter()
        .filter(|(_, extra)| extra.card == Some(wanted))
        .filter_map(|(id, _)| desktop.row_keys.get(id.as_str()).copied())
        .collect();
    rows.sort_unstable();
    rows
}

pub(super) fn without_second_step(data: &backend::Services) -> Vec<usize> {
    let desktop = &data.desktop;
    desktop
        .two_factor
        .iter()
        .filter_map(|id| desktop.row_keys.get(id.as_str()).copied())
        .collect()
}

pub(super) fn in_good_shape(affected: usize, count: usize) -> String {
    format!("{} of {count} in good shape", count - affected)
}

impl Desktop {
    pub(super) fn breached_logins(&self) -> Vec<usize> {
        let Some(data) = &self.store.connected.data else {
            return Vec::new();
        };
        data.desktop
            .breach
            .findings
            .iter()
            .filter_map(|(id, _)| data.desktop.row_keys.get(id.as_str()).copied())
            .filter(|&key| self.logins.get(key).is_some_and(|login| !login.deleted))
            .collect()
    }

    fn breach_panel(&self, alone: bool, told: bool) -> El<Msg> {
        let main = if alone {
            "primary-button"
        } else {
            "secondary-button"
        };
        let connected = &self.store.connected;
        if let Some(data) = &connected.data {
            use ServiceAction::*;
            let scan = &data.desktop.breach;
            let found = !scan.findings.is_empty();
            let panel = el("section")
                .class("breach-check")
                .attr("aria-label", "Breach check")
                .child(
                    el("div").class("breach-check-head").child(
                        el("div").child(el("h3").text("Breach check")).child(
                            el("p")
                                .attr("role", "status")
                                .class_if("breach-check-found", found)
                                .text(&scan.message),
                        ),
                    ),
                )
                .children(told.then(|| connected.status(self.store.refresh_required)));
            if connected.confirm_scan {
                return panel.child(
                    el("div")
                        .class("workflow-form")
                        .child(el("p").text(
                            "Sesame sends Have I Been Pwned five characters of a one-way code for each password.",
                        ))
                        .child(connected.proof_submits("scan-password", "Master password", StartScan))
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
                        main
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
                ScanStatus::Idle => "Try it with sample data.",
                ScanStatus::Scanning(_) => "Checking sample data…",
                ScanStatus::Complete => "Sample result for a fictional account.",
            }
        };
        let mut panel = el("section")
            .class("breach-check")
            .attr("aria-label", "Breach check")
            .child(
                el("div").class("breach-check-head").child(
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
                .class(main)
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

    pub(super) fn other_checks(&self) -> bool {
        let ends = [backend::CardEnds::Expired, backend::CardEnds::Soon];
        self.store.connected.data.as_ref().is_some_and(|data| {
            !data.desktop.breach.findings.is_empty()
                || ends
                    .iter()
                    .any(|&ends| !ending_cards(data, ends).is_empty())
                || !without_second_step(data).is_empty()
        })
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
        let found = self.found();
        let affected = if self.store.backed_by_vault() {
            connected.data.as_ref().map(|data| {
                let only_breached = self
                    .breached_logins()
                    .into_iter()
                    .filter_map(|key| self.logins[key].options.as_ref())
                    .filter(|options| options.issue_kinds.is_empty())
                    .count();
                (count.saturating_sub(data.desktop.good_logins) + only_breached).min(count)
            })
        } else {
            Some(found.affected())
        };
        let first = found.first();
        let issues = found.any();
        let heading = match affected {
            _ if !issues && count == 0 => "No saved logins".into(),
            None if !issues => "Login details".into(),
            _ if !issues => NOTHING_FOUND.into(),
            Some(1) => "1 login needs a look".into(),
            Some(logins @ 2..) => format!("{logins} logins need a look"),
            _ => OTHER_CHECKS.into(),
        };
        let total = match (affected, count) {
            (Some(affected), 1..) => in_good_shape(affected, count),
            (_, 1) => "1 login".into(),
            _ => format!("{count} logins"),
        };
        el("section").class("workspace utility-workspace").child(
            el("section")
                .class("checkup-view")
                .child(
                    el("header")
                        .class("view-header")
                        .child(el("div").child(el("h2").text("Security"))),
                )
                .children(self.workflows.security_notice.as_ref().map(|text| {
                    el("p")
                        .class("workflow-notice")
                        .attr("role", "status")
                        .text(text)
                }))
                .child(
                    el("div")
                        .class("security-stage")
                        .class_if("with-findings", issues)
                        .child(
                            el("div")
                                .child(el("h3").class("security-verdict").text(heading))
                                .children(
                                    (count > 0).then(|| el("p").id("security-total").text(total)),
                                )
                                .children(first.map(|(key, name)| {
                                    el("button")
                                        .id("start-fixing")
                                        .attr("type", "button")
                                        .class("primary-button")
                                        .on_click(Msg::OpenFinding(key, name))
                                        .text("Start fixing")
                                })),
                        )
                        .children(
                            affected
                                .filter(|_| count > 0)
                                .map(|affected| opening::dial(affected, count)),
                        ),
                )
                .child(self.breach_panel(first.is_none(), !self.compares_here(&found)))
                .children(if issues {
                    Some(self.findings_view(&found))
                } else {
                    (found.any_passed() && count > 0).then(|| self.passed_checks(&found))
                }),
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
                .child(s.proof_field("merge-proof", "Master password"))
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
