use super::*;
use crate::workflows::WorkflowMsg;
use std::collections::HashMap;

struct Kind {
    issue: Option<&'static str>,
    name: &'static str,
    short: &'static str,
    hint: &'static str,
    reason: &'static str,
    passed: &'static str,
    urgent: bool,
}

pub(super) const BREACHED: &str = "Logins with breached passwords";
pub(super) const TWO_FACTOR: &str = "Sites that offer two-step sign-in";
const EXPIRED_CARDS: &str = "Expired cards";
const EXPIRING_CARDS: &str = "Cards expiring soon";
const DUPLICATES: &str = "Duplicates";

const KINDS: [Kind; 13] = [
    Kind {
        issue: None,
        name: BREACHED,
        short: "Breached",
        hint: "Change these first, because other people may know them.",
        reason: "Breached password",
        passed: "",
        urgent: true,
    },
    Kind {
        issue: Some("weak-password"),
        name: "Weak passwords",
        short: "Weak",
        hint: "",
        reason: "Weak password",
        passed: "No weak passwords",
        urgent: true,
    },
    Kind {
        issue: Some("common-password"),
        name: "Common passwords",
        short: "Common",
        hint: "",
        reason: "Common password",
        passed: "No common passwords",
        urgent: true,
    },
    Kind {
        issue: Some("reused-password"),
        name: "Reused passwords",
        short: "Reused",
        hint: "",
        reason: "Reused password",
        passed: "No reused passwords",
        urgent: true,
    },
    Kind {
        issue: Some("compromised-pattern"),
        name: "Predictable patterns",
        short: "Predictable",
        hint: "",
        reason: "Unsafe password pattern",
        passed: "No predictable patterns",
        urgent: true,
    },
    Kind {
        issue: None,
        name: EXPIRED_CARDS,
        short: "Expired card",
        hint: "Replace these cards before a payment fails.",
        reason: "",
        passed: "No expired cards",
        urgent: true,
    },
    Kind {
        issue: None,
        name: EXPIRING_CARDS,
        short: "Card ends soon",
        hint: "These cards stop working within 30 days.",
        reason: "",
        passed: "No cards expiring soon",
        urgent: false,
    },
    Kind {
        issue: Some("old-password"),
        name: "Old passwords",
        short: "Over a year old",
        hint: "These passwords have stayed the same for over a year.",
        reason: "Not changed in over a year",
        passed: "No old passwords",
        urgent: false,
    },
    Kind {
        issue: Some("duplicate"),
        name: DUPLICATES,
        short: "Duplicate",
        hint: "Check whether you still need each login.",
        reason: "Possible duplicate",
        passed: "No duplicates",
        urgent: false,
    },
    Kind {
        issue: Some("url"),
        name: "Website address missing",
        short: "No website",
        hint: "",
        reason: "Website missing",
        passed: "Every login has a website",
        urgent: false,
    },
    Kind {
        issue: Some("totp"),
        name: "No two-step code saved",
        short: "No two-step code",
        hint: "Add one if the site supports it.",
        reason: "No two-step code",
        passed: "Every login has a two-step code",
        urgent: false,
    },
    Kind {
        issue: Some("recovery"),
        name: "Recovery details to review",
        short: "Recovery not checked",
        hint: "Check how you can recover access to these accounts.",
        reason: "Recovery not reviewed",
        passed: "Recovery details reviewed",
        urgent: false,
    },
    Kind {
        issue: None,
        name: TWO_FACTOR,
        short: "Can use two-step",
        hint: "Sesame can't tell if you turned it on there. If you did, add the code here.",
        reason: "",
        passed: "No known sites waiting for a code",
        urgent: false,
    },
];

const FIRST_LISTED: usize = 40;
const LIST_STEP: usize = 200;

#[derive(Default)]
pub(super) struct Shown {
    kind: Option<&'static str>,
    more: usize,
}

struct Set {
    key: String,
    head: Option<El<Msg>>,
    label: String,
    rows: Vec<(usize, usize)>,
    whole: bool,
}

#[derive(Default)]
pub(super) struct Findings {
    rows: [Vec<usize>; KINDS.len()],
    clear: Vec<&'static str>,
    listed: Vec<(usize, usize)>,
    problems: HashMap<usize, Vec<usize>>,
    groups: Vec<Vec<usize>>,
}

pub(super) fn finding_kind(name: &str) -> Option<&'static str> {
    KINDS.iter().find(|kind| kind.name == name)?.issue
}

pub(super) fn needs_a_look(issues: &[&str]) -> bool {
    KINDS
        .iter()
        .any(|kind| kind.urgent && kind.issue.is_some_and(|issue| issues.contains(&issue)))
}

pub(super) fn issue_label(options: Option<&backend::LoginOptions>, breached: bool) -> String {
    let kinds = options.map_or(&[][..], |options| &options.issue_kinds);
    let mut reasons = KINDS
        .iter()
        .filter(|kind| match kind.issue {
            Some(issue) => kinds.contains(&issue),
            None => breached && kind.name == BREACHED,
        })
        .map(|kind| kind.reason);
    let first = reasons.next().unwrap_or("Needs a look");
    match reasons.count() {
        0 => first.into(),
        more => format!("{first} and {more} more"),
    }
}

pub(super) fn slug(name: &str) -> String {
    name.to_lowercase().replace(' ', "-")
}

fn row_id(key: usize, kind: usize) -> String {
    format!("finding-{}-{key}", slug(KINDS[kind].name))
}

fn heading(title: &str, hint: &str, count: usize) -> El<Msg> {
    el("div")
        .class("finding-row")
        .child(
            el("div")
                .class("finding-title")
                .child(el("h3").text(title))
                .child(el("strong").text(count.to_string())),
        )
        .children((!hint.is_empty()).then(|| el("p").text(hint)))
}

fn passed_list(clear: &[&'static str]) -> El<Msg> {
    el("ul")
        .class("clear-list")
        .children(clear.iter().map(|text| {
            el("li")
                .key(*text)
                .class("finding-row clear")
                .child(icon("check", 15, 2.0))
                .child(el("span").text(*text))
        }))
}

impl Findings {
    pub(super) fn any(&self) -> bool {
        self.rows.iter().any(|rows| !rows.is_empty())
    }

    pub(super) fn any_passed(&self) -> bool {
        !self.clear.is_empty()
    }

    pub(super) fn first(&self) -> Option<(usize, &'static str)> {
        let &(key, kind) = self.listed.first()?;
        Some((key, KINDS[kind].name))
    }

    fn kinds(&self) -> impl Iterator<Item = usize> {
        (0..KINDS.len()).filter(|&kind| !self.rows[kind].is_empty())
    }

    fn sort_out(&mut self) {
        for (kind, rows) in self.rows.iter().enumerate() {
            if KINDS[kind].name == TWO_FACTOR {
                continue;
            }
            for &key in rows {
                let known = self.problems.entry(key).or_default();
                if known.is_empty() {
                    self.listed.push((key, kind));
                }
                known.push(kind);
            }
        }
    }

    fn told(&self, key: usize, chosen: Option<usize>) -> String {
        let mut words: Vec<String> = self
            .problems
            .get(&key)
            .into_iter()
            .flatten()
            .filter(|&&kind| Some(kind) != chosen)
            .map(|&kind| KINDS[kind].short.to_owned())
            .collect();
        for word in words.iter_mut().skip(usize::from(chosen.is_none())) {
            *word = word.to_lowercase();
        }
        let text = match words.len() {
            0 => return String::new(),
            1 | 2 => words.join(", "),
            more => format!("{}, {} and {} more", words[0], words[1], more - 2),
        };
        match chosen {
            Some(_) => format!("Also {text}"),
            None => text,
        }
    }
}

impl Desktop {
    pub(super) fn found(&self) -> Findings {
        let mut found = Findings::default();
        let connected = &self.store.connected;
        let live = || {
            self.logins
                .iter()
                .enumerate()
                .filter(|(_, login)| !login.deleted && login.kind == backend::RecordKind::Login)
        };
        if !self.store.backed_by_vault() {
            let sample = self.sample_findings();
            for (issue, rows) in [
                ("weak-password", sample.weak),
                ("reused-password", sample.reused),
                ("url", sample.missing),
                ("duplicate", sample.duplicates.concat()),
            ] {
                let kind = KINDS.iter().position(|kind| kind.issue == Some(issue));
                let kind = kind.expect("known issue");
                if rows.is_empty() && issue != "duplicate" {
                    found.clear.push(KINDS[kind].passed);
                }
                found.rows[kind] = rows;
            }
            found.groups = sample.duplicates;
            found.sort_out();
            return found;
        }
        let all_checked = live().all(|(_, login)| login.options.is_some());
        for (index, kind) in KINDS.iter().enumerate() {
            let known = match (kind.issue, &connected.data) {
                (Some(issue), _) => {
                    found.rows[index] = live()
                        .filter(|(_, login)| {
                            let options = login.options.as_ref();
                            options.is_some_and(|options| options.issue_kinds.contains(&issue))
                        })
                        .map(|(key, _)| key)
                        .collect();
                    all_checked
                }
                (None, Some(data)) => {
                    found.rows[index] = match kind.name {
                        BREACHED => self.breached_logins(),
                        EXPIRED_CARDS => security::ending_cards(data, backend::CardEnds::Expired),
                        EXPIRING_CARDS => security::ending_cards(data, backend::CardEnds::Soon),
                        _ => security::without_second_step(data),
                    };
                    kind.name != BREACHED
                }
                (None, None) => false,
            };
            if known && found.rows[index].is_empty() {
                found.clear.push(kind.passed);
            }
        }
        if let Some(data) = &connected.data {
            let keys = &data.desktop.row_keys;
            found.groups = data
                .desktop
                .duplicates
                .iter()
                .map(|group| {
                    group
                        .iter()
                        .filter_map(|login| keys.get(login.id.as_str()).copied())
                        .collect()
                })
                .collect();
        }
        found.sort_out();
        found
    }

    fn chosen_kind(&self, found: &Findings) -> Option<usize> {
        let mut kinds = found.kinds();
        let first = kinds.next()?;
        if kinds.next().is_none() || found.listed.is_empty() {
            return Some(first);
        }
        let name = self.findings.kind?;
        let mut kinds = found.kinds();
        kinds.find(|&kind| KINDS[kind].name == name)
    }

    pub(super) fn choose_findings(&mut self, kind: Option<&'static str>) {
        self.findings = Shown { kind, more: 0 };
    }

    pub(super) fn more_findings(&mut self, cx: &mut Context<Msg>) {
        let before = self.finding_ids().len();
        self.findings.more += LIST_STEP;
        if let Some(id) = self.finding_ids().get(before) {
            cx.focus(id);
        }
    }

    pub(super) fn focus_finding(&self, key: usize, cx: &mut Context<Msg>) {
        let end = format!("-{key}");
        if let Some(id) = self.finding_ids().iter().find(|id| id.ends_with(&end)) {
            cx.focus(id);
        }
    }

    fn finding_ids(&self) -> Vec<String> {
        let found = self.found();
        self.finding_sets(&found, self.chosen_kind(&found))
            .iter()
            .flat_map(|set| &set.rows)
            .map(|&(key, kind)| row_id(key, kind))
            .collect()
    }

    fn finding_sets(&self, found: &Findings, chosen: Option<usize>) -> Vec<Set> {
        let mut sets = match chosen {
            Some(kind) if KINDS[kind].name == DUPLICATES => self.duplicate_sets(found, kind),
            Some(kind) => vec![Set {
                key: "rows".into(),
                head: None,
                label: KINDS[kind].name.into(),
                rows: found.rows[kind].iter().map(|&key| (key, kind)).collect(),
                whole: false,
            }],
            None => [("Fix these first", true), ("When you have time", false)]
                .into_iter()
                .filter_map(|(title, urgent)| {
                    let rows: Vec<_> = found
                        .listed
                        .iter()
                        .copied()
                        .filter(|&(_, kind)| KINDS[kind].urgent == urgent)
                        .collect();
                    (!rows.is_empty()).then(|| Set {
                        key: slug(title),
                        head: Some(heading(title, "", rows.len())),
                        label: title.into(),
                        rows,
                        whole: false,
                    })
                })
                .collect(),
        };
        let mut room = FIRST_LISTED + self.findings.more;
        sets.retain_mut(|set| {
            let fits = room > 0;
            if !set.whole {
                set.rows.truncate(room);
            }
            room = room.saturating_sub(set.rows.len());
            fits
        });
        sets
    }

    fn duplicate_sets(&self, found: &Findings, kind: usize) -> Vec<Set> {
        let connected = &self.store.connected;
        let mut sets: Vec<_> = found
            .groups
            .iter()
            .enumerate()
            .filter(|(_, group)| !group.is_empty())
            .map(|(index, group)| {
                let first = &self.logins[group[0]];
                let site = if first.site.is_empty() {
                    &first.title
                } else {
                    &first.site
                };
                let label = format!("{} logins for {}", group.len(), vault_text(site));
                let merge = if self.store.backed_by_vault() {
                    connected.button(
                        &format!("compare-{index}"),
                        "Compare and merge",
                        "secondary-button",
                        ServiceAction::Compare(index),
                    )
                } else {
                    let (keep, other) = (group[0], group[1]);
                    el("button")
                        .class("secondary-button")
                        .attr("type", "button")
                        .id(&format!("merge-dup-{keep}-{other}"))
                        .on_click(Msg::Workflow(WorkflowMsg::SecurityMergeDuplicates(
                            keep, other,
                        )))
                        .text("Merge")
                };
                Set {
                    key: format!("group-{index}"),
                    head: Some(
                        el("div")
                            .class("duplicate-head")
                            .child(el("h4").text(label.as_str()))
                            .child(merge),
                    ),
                    label,
                    rows: group.iter().map(|&key| (key, kind)).collect(),
                    whole: true,
                }
            })
            .collect();
        let alone: Vec<_> = found.rows[kind]
            .iter()
            .filter(|key| !found.groups.iter().any(|group| group.contains(key)))
            .map(|&key| (key, kind))
            .collect();
        if !alone.is_empty() {
            sets.push(Set {
                key: "rows".into(),
                head: None,
                label: DUPLICATES.into(),
                rows: alone,
                whole: false,
            });
        }
        sets
    }

    fn finding_entry(
        &self,
        found: &Findings,
        (key, kind): (usize, usize),
        chosen: Option<usize>,
    ) -> El<Msg> {
        let login = &self.logins[key];
        let told = found.told(key, chosen);
        el("li").key(key).child(
            el("button")
                .id(&row_id(key, kind))
                .attr("type", "button")
                .class("checkup-login")
                .on_click(Msg::OpenFinding(key, KINDS[kind].name))
                .child(widgets::entry_avatar(login, false))
                .child(
                    el("span")
                        .class("checkup-login-text")
                        .child(el("strong").text(vault_text(&login.title)))
                        .child(el("small").text(vault::entry_subtitle(login))),
                )
                .children((!told.is_empty()).then(|| {
                    el("span")
                        .class("finding-reason")
                        .class_if(
                            "breach-found",
                            chosen.is_none() && KINDS[kind].name == BREACHED,
                        )
                        .text(told)
                }))
                .child(icon("chevron-right", 15, 1.8)),
        )
    }

    fn kind_buttons(&self, found: &Findings, chosen: Option<usize>) -> El<Msg> {
        let entry = |kind: Option<usize>| {
            let (name, short, count) = match kind {
                Some(kind) => (KINDS[kind].name, KINDS[kind].short, found.rows[kind].len()),
                None => ("Everything", "Everything", found.listed.len()),
            };
            let active = kind == chosen;
            el("button")
                .key(name)
                .id(&format!("show-{}", slug(name)))
                .attr("type", "button")
                .class_if("active", active)
                .attr_if("aria-current", "true", active)
                .on_click(Msg::ShowFindings(kind.map(|kind| KINDS[kind].name)))
                .child(el("span").text(short))
                .child(el("strong").text(count.to_string()))
        };
        let (urgent, later): (Vec<_>, Vec<_>) = found.kinds().partition(|&kind| KINDS[kind].urgent);
        let line = |name: &'static str| el("hr").key(name).attr("aria-hidden", "true");
        el("nav")
            .class("finding-kinds")
            .attr("aria-label", "Kinds of problem")
            .child(selection::marker())
            .children((!found.listed.is_empty()).then(|| entry(None)))
            .children((!urgent.is_empty()).then(|| line("urgent")))
            .children(urgent.into_iter().map(|kind| entry(Some(kind))))
            .children((!later.is_empty()).then(|| line("later")))
            .children(later.into_iter().map(|kind| entry(Some(kind))))
    }

    pub(super) fn findings_view(&self, found: &Findings) -> El<Msg> {
        let connected = &self.store.connected;
        let chosen = self.chosen_kind(found);
        let several = found.kinds().count() > 1;
        let name = chosen.map_or("Everything", |kind| KINDS[kind].name);
        let total = match chosen {
            Some(kind) => found.rows[kind].len(),
            None => found.listed.len(),
        };
        let sets = self.finding_sets(found, chosen);
        let shown: usize = sets.iter().map(|set| set.rows.len()).sum();
        let panel = el("section")
            .key(name)
            .class("finding-panel")
            .attr("aria-label", "Security findings")
            .children(chosen.map(|kind| heading(name, KINDS[kind].hint, total)))
            .children(
                self.compares_here(found)
                    .then(|| connected.status(self.store.refresh_required)),
            )
            .children(sets.into_iter().map(|set| {
                el("div")
                    .key(set.key)
                    .class("finding-group")
                    .class_if("duplicate-group", set.whole)
                    .children(set.head)
                    .child(
                        el("ul")
                            .class("checkup-logins finding-logins")
                            .attr("aria-label", &set.label)
                            .children(
                                set.rows
                                    .into_iter()
                                    .map(|row| self.finding_entry(found, row, chosen)),
                            ),
                    )
            }))
            .children((shown < total).then(|| {
                el("div")
                    .key("more")
                    .class("finding-more")
                    .child(el("span").text(format!("Showing {shown} of {total}")))
                    .child(
                        el("button")
                            .id(&format!("more-{}", slug(name)))
                            .attr("type", "button")
                            .class("secondary-button")
                            .on_click(Msg::MoreFindings)
                            .text("Show more"),
                    )
            }));
        el("div")
            .class("finding-layout")
            .class_if("several", several)
            .children(several.then(|| self.kind_buttons(found, chosen)))
            .child(panel)
            .children(found.any_passed().then(|| self.passed_checks(found)))
    }

    pub(super) fn compares_here(&self, found: &Findings) -> bool {
        !self.store.connected.confirm_scan
            && self
                .chosen_kind(found)
                .is_some_and(|kind| KINDS[kind].name == DUPLICATES)
    }

    pub(super) fn passed_checks(&self, found: &Findings) -> El<Msg> {
        let count = found.clear.len();
        if count < 3 {
            return passed_list(&found.clear).class("clear-findings");
        }
        el("div")
            .class("clear-findings")
            .child(
                el("button")
                    .id("clear-findings")
                    .attr("type", "button")
                    .class("expander")
                    .attr("aria-expanded", &self.clear_open.to_string())
                    .on_click(Msg::ToggleClear)
                    .child(icon("chevron-right", 15, 1.8))
                    .child(el("span").text(format!("{count} checks passed"))),
            )
            .child(widgets::reveal(self.clear_open, passed_list(&found.clear)))
    }
}
