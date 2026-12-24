use super::*;
use crate::security::{BREACHED, TWO_FACTOR};
use backend::LoginOptions;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Site,
    Website,
    Code,
    Recovery,
    Edit,
    Compare,
}

const PASSWORDS: [(&str, &str); 5] = [
    (
        "weak-password",
        "This password is short or has too little variety.",
    ),
    ("common-password", "This is a commonly guessed password."),
    ("reused-password", "Another login uses the same password."),
    (
        "compromised-pattern",
        "This password has a pattern attackers often try.",
    ),
    (
        "old-password",
        "This password has not changed in over a year.",
    ),
];

impl Desktop {
    fn password_problems(&self, id: Option<&str>, options: Option<&LoginOptions>) -> Vec<&str> {
        let breached = self.store.connected.data.as_ref().is_some_and(|data| {
            let findings = &data.desktop.breach.findings;
            findings.iter().any(|(found, _)| Some(found.as_str()) == id)
        });
        breached
            .then_some("This password appears in a known breach.")
            .into_iter()
            .chain(
                PASSWORDS.iter().filter_map(|(kind, text)| {
                    options?.issue_kinds.contains(kind).then_some(*text)
                }),
            )
            .collect()
    }

    fn duplicate_group(&self, key: usize) -> Option<usize> {
        let id = self.record_id(key)?;
        let groups = &self.store.connected.data.as_ref()?.desktop.duplicates;
        groups
            .iter()
            .position(|group| group.iter().any(|login| login.id == id))
    }

    pub(super) fn security_fix(&self, key: usize) -> Option<El<Msg>> {
        let name = self.list.fix?;
        let login = self.logins.get(key)?;
        let data = self.store.connected.data.as_ref()?;
        let options = login.options.as_deref();
        let has = |kind| options.is_some_and(|o| o.issue_kinds.contains(&kind));
        let blocked = self.store.mutation_blocked();
        let step = |step, label: &str, class: &str| {
            el("button")
                .id(&format!("fix-{}", label.to_lowercase().replace(' ', "-")))
                .attr("type", "button")
                .class(class)
                .attr_if("disabled", "", blocked && step != Step::Site)
                .on_click(Msg::Item(ItemMsg::Fix(key, step)))
                .text(label)
        };
        let mut actions = el("div").class("pending-change-actions");
        let main = "secondary-button";
        let kind = security::finding_kind(name);
        let text = match kind {
            Some("url") if has("url") => {
                actions = actions.child(step(Step::Website, "Add website", main));
                "This login has no website. Add its sign-in page so Sesame can open and fill it."
                    .to_owned()
            }
            Some("totp") if has("totp") => {
                actions = actions.child(step(Step::Code, "Add 2FA", main));
                "This login has no 2FA code. Add one if the site supports it.".to_owned()
            }
            Some("recovery") if has("recovery") => {
                actions = actions
                    .child(step(Step::Recovery, "Add details", main))
                    .child(
                        el("button")
                            .id("fix-no-recovery")
                            .attr("type", "button")
                            .class("text-button")
                            .attr_if("disabled", "", blocked)
                            .on_click(Msg::Item(ItemMsg::NoRecovery(key)))
                            .text("No recovery options"),
                    );
                "Save the recovery options this site offers, or mark that it has none.".to_owned()
            }
            Some("duplicate") if has("duplicate") => {
                self.duplicate_group(key)?;
                actions = actions.child(step(Step::Compare, "Compare and merge", main));
                "Another login may be for the same account. Compare them and keep the details you trust."
                    .to_owned()
            }
            None if name == TWO_FACTOR => {
                let id = self.record_id(key)?;
                if !data.desktop.two_factor.contains(&id) {
                    return None;
                }
                actions = actions.child(step(Step::Code, "Add 2FA", main));
                "This site offers 2FA. Turn it on there, then save the code here.".to_owned()
            }
            _ if name == BREACHED || PASSWORDS.iter().any(|(known, _)| kind == Some(*known)) => {
                let mut lines = self.password_problems(self.record_id(key).as_deref(), options);
                if lines.is_empty() {
                    return None;
                }
                actions = actions
                    .child(if login.site.is_empty() {
                        step(Step::Website, "Add website", main)
                    } else {
                        lines.push("Change it on the site, then save the new one here.");
                        step(Step::Site, "Change on site", main)
                    })
                    .child(step(Step::Edit, "Edit login", "text-button"));
                lines.join(" ")
            }
            _ => return None,
        };
        Some(
            el("section")
                .key("security-fix")
                .id("security-fix")
                .class("pending-changes security-fix")
                .attr("aria-label", "What to fix")
                .child(
                    el("div")
                        .class("pending-change")
                        .child(el("p").text(text))
                        .child(actions),
                ),
        )
    }

    pub(super) fn fixes_recovery(&self) -> bool {
        self.list.fix.and_then(security::finding_kind) == Some("recovery")
    }

    pub(super) fn follow_fix(&mut self, key: usize, step: Step, cx: &mut Context<Msg>) {
        if !self.list.detail || self.list.selected != Some(key) {
            return;
        }
        let field = match step {
            Step::Site => return self.item_action(ItemMsg::OpenSite(key), cx),
            Step::Code => return self.edit_code(Some(key), false, cx),
            Step::Compare => {
                let Some(group) = self.duplicate_group(key) else {
                    return;
                };
                self.update(Msg::Navigate(Page::Security), cx);
                let compare = self.store.connected.msg(ServiceAction::Compare(group));
                return self.update(compare, cx);
            }
            Step::Website => "login-url",
            Step::Recovery => "login-recovery-email",
            Step::Edit => "login-password",
        };
        self.edit_item(key, cx);
        cx.focus(field);
    }
}
