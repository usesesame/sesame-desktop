use super::*;
use crate::backend::{Change, Failure, RecordKind};
use crate::item_actions::ItemMsg;
use crate::worker::{Outcome, Request};

#[derive(Clone, Debug)]
pub enum Step {
    Open,
    Proof(Secret),
    Run,
    Close,
}

enum Stage {
    Ready,
    Running,
    Found(u32),
}

pub(super) struct LoginCheck {
    id: String,
    stage: Stage,
    ask: bool,
    changed: u32,
    proof: Secret,
    error: Option<String>,
}

const UNREACHABLE: &str = "Sesame couldn't reach the breach check. Try again.";

impl Desktop {
    pub(super) fn check_login(&mut self, key: usize, step: Step, cx: &mut Context<Msg>) {
        if self.page != Some(Page::Vault) || self.list.selected != Some(key) {
            return;
        }
        let Some(id) = self.record_id(key) else {
            return;
        };
        let asks = self.store.asks_password();
        let changed = self.logins[key].changed;
        if self
            .store
            .login_check
            .as_ref()
            .is_some_and(|check| check.id != id || check.changed != changed)
        {
            self.store.login_check = None;
        }
        let allowed = self.can_check_login(key);
        let check = self.store.login_check.as_mut();
        match (step, check) {
            (Step::Open, None) if allowed => {
                self.store.login_check = Some(LoginCheck {
                    id,
                    stage: Stage::Ready,
                    ask: asks,
                    changed,
                    proof: Secret::new(),
                    error: None,
                });
                cx.focus(if asks {
                    "check-password"
                } else {
                    "check-login"
                });
            }
            (Step::Proof(value), Some(check)) => check.proof = value,
            (Step::Close, Some(_)) => {
                self.store.login_check = None;
                cx.focus("check-breach");
            }
            (Step::Run, Some(check)) if !matches!(check.stage, Stage::Running) => {
                if check.ask && check.proof.is_empty() {
                    cx.focus("check-password");
                    return;
                }
                let proof = check.ask.then(|| std::mem::take(&mut check.proof));
                let Some(stamp) = self.store.connected.data.as_ref().map(|data| data.stamp) else {
                    return;
                };
                let started = self
                    .store
                    .submit_mutation(
                        Request::Change(stamp, Change::CheckLogin(id, proof)),
                        store::MutationKind::LoginCheck,
                        cx,
                    )
                    .is_ok();
                if let Some(check) = self.store.login_check.as_mut() {
                    check.error = (!started).then(|| "Sesame is busy. Try again.".into());
                    check.stage = if started {
                        Stage::Running
                    } else {
                        Stage::Ready
                    };
                }
            }
            _ => {}
        }
    }

    pub(super) fn login_check_started(&mut self, result: Outcome, cx: &mut Context<Msg>) {
        let Some(check) = self.store.login_check.as_mut() else {
            return;
        };
        let Err(failure) = result else { return };
        check.stage = Stage::Ready;
        check.error = match failure {
            Failure::Denied => {
                let again = std::mem::replace(&mut check.ask, true);
                cx.focus("check-password");
                Some(
                    if again {
                        "Check your master password and try again."
                    } else {
                        "Enter your master password to check this login."
                    }
                    .into(),
                )
            }
            Failure::Said(reason) => Some(reason.to_string()),
            _ => Some("This item changed. Refresh the vault and try again.".into()),
        };
    }

    pub(super) fn login_checked(&mut self, epoch: u64, id: &str, found: Option<u32>) {
        let current = self
            .store
            .connected
            .data
            .as_ref()
            .is_some_and(|data| data.stamp.epoch == epoch);
        let Some(check) = self
            .store
            .login_check
            .as_mut()
            .filter(|check| check.id == id && matches!(check.stage, Stage::Running))
        else {
            return;
        };
        if !current {
            check.stage = Stage::Ready;
            check.error = Some("The vault changed during the check. Try again.".into());
            return;
        }
        check.error = found.is_none().then(|| UNREACHABLE.into());
        check.stage = found.map_or(Stage::Ready, Stage::Found);
    }

    fn can_check_login(&self, key: usize) -> bool {
        self.store.connected.data.is_some()
            && self.store.allows_secret_release()
            && self.logins.get(key).is_some_and(|login| {
                !login.deleted && login.kind == RecordKind::Login && login.has_password
            })
    }

    fn open_check(&self, key: usize) -> Option<&LoginCheck> {
        let id = self.record_id(key);
        self.store.login_check.as_ref().filter(|check| {
            Some(&check.id) == id.as_ref() && check.changed == self.logins[key].changed
        })
    }

    pub(super) fn login_check_link(&self, key: usize) -> Option<El<Msg>> {
        (self.can_check_login(key) && self.open_check(key).is_none()).then(|| {
            el("button")
                .key("login-breach-check")
                .id("check-breach")
                .attr("type", "button")
                .class("text-button")
                .on_click(Msg::Item(ItemMsg::Check(key, Step::Open)))
                .text("Check for breaches")
        })
    }

    pub(super) fn login_check_card(&self, key: usize) -> Option<El<Msg>> {
        if !self.can_check_login(key) {
            return None;
        }
        let check = self.open_check(key)?;
        let step = move |step| Msg::Item(ItemMsg::Check(key, step));
        let action = |id: &str, class: &str, label: &str, next: Step| {
            el("button")
                .id(id)
                .attr("type", "button")
                .class(class)
                .on_click(step(next))
                .text(label)
        };
        let running = matches!(check.stage, Stage::Running);
        let panel = el("section")
            .key("login-breach-check")
            .class("breach-check login-breach")
            .attr("aria-label", "Check for breaches");
        let text = match (&check.error, &check.stage) {
            (Some(error), _) => el("p").attr("role", "alert").text(error.clone()),
            (None, Stage::Found(0)) => el("p")
                .attr("role", "status")
                .text("Not found in known breaches."),
            (None, Stage::Found(count)) => el("p")
                .attr("role", "status")
                .class("breach-found")
                .text(format!(
                    "Found in known breaches {}. Replace this password.",
                    if *count == 1 {
                        "once".into()
                    } else {
                        format!("{count} times")
                    }
                )),
            (None, _) => el("p").attr("role", "status").text(
                "Your password stays here. Sesame sends Have I Been Pwned five characters of a one-way code.",
            ),
        };
        let proof = check.ask.then(|| {
            el("input")
                .id("check-password")
                .attr("type", "password")
                .attr("placeholder", "Master password")
                .attr("aria-label", "Master password")
                .attr_if("disabled", "", running)
                .secret_value(&check.proof)
                .on_secret_input(move |value| step(Step::Proof(value)))
                .on_key(shell::on_enter(step(Step::Run)))
        });
        let label = match check.stage {
            Stage::Running => "Checking…",
            Stage::Found(_) => "Check again",
            Stage::Ready => "Check password",
        };
        Some(
            panel.child(text).children(proof).child(
                el("div")
                    .class("workflow-actions")
                    .child(
                        action("check-login", "secondary-button", label, Step::Run)
                            .attr_if("disabled", "", running),
                    )
                    .child(action("check-close", "text-button", "Close", Step::Close)),
            ),
        )
    }
}
