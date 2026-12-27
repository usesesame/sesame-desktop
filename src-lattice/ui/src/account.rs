use super::*;
use crate::integrations::IntegrationMsg;
use crate::pages::{form_card, setting};
use crate::workflows::WorkflowMsg;
use backend::{AccountHealth, AccountView, Change, OwnServer, SyncAction};
use connected::ServiceAction;
use worker::{Outcome, Request};

const UNCHECKED: &str = "Sesame couldn't check this link. Try again.";

#[derive(Default)]
pub(super) struct Account {
    pub(super) asking: Option<u64>,
    waiting: bool,
    answered: bool,
    asked: bool,
    shown: bool,
    view: Option<AccountView>,
    problem: Option<&'static str>,
}

impl Account {
    pub(super) fn stale(&mut self) {
        self.asked = false;
    }

    fn checking(&self) -> bool {
        self.asking.is_some() || self.waiting
    }
}

pub(super) fn carries_code(input: &str) -> bool {
    input.split_once('#').is_some_and(|(_, fragment)| {
        fragment.split('&').any(|part| {
            part.strip_prefix("code=")
                .is_some_and(|code| !code.is_empty())
        })
    })
}

fn grouped(fingerprint: &str) -> String {
    let letters: Vec<char> = fingerprint.chars().collect();
    letters
        .chunks(8)
        .map(|part| part.iter().collect::<String>())
        .collect::<Vec<_>>()
        .join(" ")
}

fn section(title: &str, rows: El<Msg>) -> El<Msg> {
    el("section")
        .class("settings-group")
        .key(title)
        .child(el("h3").text(title))
        .child(rows)
}

fn facts(server: &OwnServer, named: bool) -> El<Msg> {
    let fact = |label: &str, value: String, class: &str| {
        [
            el("dt").text(label),
            el("dd").class(class).child(el("bdi").text(value)),
        ]
    };
    el("dl")
        .class("server-facts")
        .children(fact(
            "Address",
            vault_text(&server.address),
            "server-address",
        ))
        .children(
            (named && !server.name.is_empty())
                .then(|| fact("Name", vault_text(&server.name), ""))
                .into_iter()
                .flatten(),
        )
        .children(fact(
            "Fingerprint",
            grouped(&server.fingerprint),
            "server-fingerprint",
        ))
}

pub(super) fn unreadable(services: &connected::State, problem: &str) -> El<Msg> {
    el("div").class("settings-list").child(
        el("article")
            .child(crate::pages::setting(problem, ""))
            .child(services.button(
                "sync-refresh",
                "Refresh",
                "secondary-button",
                ServiceAction::Refresh,
            )),
    )
}

impl Desktop {
    pub(super) fn watch_account(&mut self, cx: &mut Context<Msg>) {
        let shown = self.page == Some(Page::Settings)
            && self.workflows.settings_tab == SettingsTab::Account;
        if !shown {
            self.store.account.asked &= !self.store.account.shown;
            self.store.account.shown = false;
            if self.page.is_none() || self.store.account.view.is_some() {
                return;
            }
        }
        if shown && !self.store.account.shown && self.store.account.problem.is_some() {
            self.store.account.asked = false;
        }
        self.store.account.shown = shown;
        let Some((stamp, linked)) = self.store.connected.data.as_ref().map(|data| {
            let linked = data.desktop.sync.as_ref().map(|sync| sync.linked.is_some());
            (data.stamp, linked == Some(true))
        }) else {
            return;
        };
        if !linked || self.store.account.asked || self.store.account.checking() {
            return;
        }
        if let Ok(ticket) = self
            .store
            .submit(Request::Change(stamp, Change::CheckAccount), cx)
        {
            self.store.account.asking = Some(ticket);
            self.store.account.asked = true;
            self.store.account.answered = false;
            self.store.account.problem = None;
        }
    }

    pub(super) fn account_asked(&mut self, result: Outcome) {
        let account = &mut self.store.account;
        account.asking = None;
        account.waiting = result.is_ok() && !account.answered;
        account.problem = result.is_err().then_some(UNCHECKED);
    }

    pub(super) fn account_checked(&mut self, epoch: u64, view: AccountView) {
        let current = self
            .store
            .connected
            .data
            .as_ref()
            .is_some_and(|data| data.stamp.epoch == epoch);
        let account = &mut self.store.account;
        account.waiting = false;
        account.answered = true;
        if current {
            account.view = Some(view);
        } else {
            account.asked = false;
        }
    }

    pub(super) fn needs_attention(&self, tab: SettingsTab) -> bool {
        match tab {
            SettingsTab::Account => self
                .store
                .account
                .view
                .as_ref()
                .and_then(|view| view.plan.as_ref())
                .is_some_and(|plan| plan.payment_due),
            SettingsTab::About => self.integrations.about.available.is_some(),
            _ => false,
        }
    }

    pub(super) fn sync_is_off_at_server(&self) -> bool {
        self.store
            .account
            .view
            .as_ref()
            .is_some_and(|view| view.sync_off)
    }

    pub(super) fn account_settings(&self, data: &backend::Services) -> El<Msg> {
        use ServiceAction::*;
        let s = &self.store.connected;
        let panel = el("div")
            .class("settings-groups")
            .key("account")
            .children(s.news(self.store.refresh_required));
        let Some(info) = &data.desktop.sync else {
            return panel.child(unreadable(s, "Sesame couldn't read your account link."));
        };
        match s.sync_form {
            Some(SyncAction::Link) => return panel.child(self.link_form()),
            Some(SyncAction::Pair) => return panel.child(self.pair_form()),
            Some(SyncAction::Unlink) => return panel.child(self.unlink_form(info)),
            _ => {}
        }
        let list = || el("div").class("settings-list");
        let own = info.server.as_ref();
        let linked = info.linked.is_some();
        let mut panel = panel;
        if own.is_none() {
            let row = if linked {
                self.link_row(info, None)
            } else {
                el("article")
                    .child(setting(
                        "Not linked",
                        &self.ended().unwrap_or_else(|| {
                            "Use a one-time code from your Sesame account. This doesn't upload your vault.".into()
                        }),
                    ))
                    .child(el("div").class("settings-service-actions").child(s.button(
                        "sync-link",
                        "Link desktop",
                        "primary-button settings-manage",
                        SyncForm(SyncAction::Link),
                    )))
            };
            panel = panel.child(section("Sesame account", list().child(row)));
        }
        if let Some(plan) = self
            .store
            .account
            .view
            .as_ref()
            .filter(|_| linked && own.is_none())
            .and_then(|view| view.plan.as_ref())
        {
            let row = el("article")
                .class("settings-service-row")
                .child(
                    el("div")
                        .class("setting-copy")
                        .child(el("strong").text(&plan.title))
                        .children((!plan.detail.is_empty()).then(|| el("p").text(&plan.detail))),
                )
                .child(
                    el("div")
                        .class("settings-service-actions")
                        .children(
                            plan.payment_due.then(|| {
                                el("span").class("status-pill warning").text("Payment due")
                            }),
                        )
                        .children(plan.action.as_ref().map(|action| {
                            el("button")
                                .id("plan-action")
                                .attr("type", "button")
                                .class(if plan.payment_due {
                                    "primary-button settings-manage"
                                } else {
                                    "secondary-button settings-manage"
                                })
                                .on_click(Msg::Workflow(WorkflowMsg::Integration(
                                    IntegrationMsg::OpenExternalUrl(action.url.clone()),
                                )))
                                .text(action.label)
                        })),
                );
            panel = panel.child(section("Plan", list().child(row)));
        }
        let server = match own {
            Some(server) => self.link_row(info, Some(server)),
            None if linked => el("article").child(setting(
                "Not paired",
                "Disconnect your Sesame account first.",
            )),
            None => el("article")
                .child(setting("Pair with a server", ""))
                .child(s.row_button(
                    "server-pair",
                    "Pair",
                    "Pair with a server",
                    SyncForm(SyncAction::Pair),
                )),
        };
        panel.child(section("Your own server", list().child(server)))
    }

    fn ended(&self) -> Option<String> {
        self.store
            .account
            .view
            .as_ref()
            .filter(|view| view.health == AccountHealth::Ended)
            .map(|view| view.detail.clone())
    }

    fn link_row(&self, info: &backend::SyncDetails, server: Option<&OwnServer>) -> El<Msg> {
        use ServiceAction::*;
        let s = &self.store.connected;
        let account = &self.store.account;
        let view = account.view.as_ref();
        let device = info
            .linked
            .as_deref()
            .filter(|name| !name.is_empty())
            .map_or_else(|| "this desktop".into(), vault_text);
        let title = match server {
            Some(server) if !server.name.is_empty() => vault_text(&server.name),
            Some(_) => "Paired server".into(),
            None => view
                .and_then(|view| view.name.as_deref())
                .map_or_else(|| "Linked".into(), vault_text),
        };
        let trouble = view.filter(|view| view.health != AccountHealth::Good);
        let copy = el("div")
            .class("setting-copy")
            .child(el("strong").text(title))
            .child(el("p").text(format!("Linked as {device}.")))
            .children(
                trouble
                    .map(|view| el("p").class("server-problem").text(&view.detail))
                    .or_else(|| {
                        account
                            .problem
                            .map(|text| el("p").class("server-problem").text(text))
                    }),
            )
            .children(self.sync_is_off_at_server().then(|| {
                el("p").text(if server.is_some() {
                    "Sync is off on this server."
                } else {
                    "Sync isn't available for this account yet."
                })
            }))
            .children(
                info.holds_records
                    .then(|| el("p").text("Leave Sync before you disconnect.")),
            );
        let (label, tone) = match view {
            _ if account.checking() => ("Checking…", "status-pill neutral"),
            Some(view) if view.health == AccountHealth::Good => (view.label, "status-pill"),
            Some(view) if view.health == AccountHealth::Waiting => {
                (view.label, "status-pill offline")
            }
            Some(view) => (view.label, "status-pill warning"),
            None => ("Not checked", "status-pill neutral"),
        };
        let retry = !account.checking() && (trouble.is_some() || view.is_none());
        el("article")
            .class("settings-service-row settings-row-expandable")
            .child(copy)
            .child(
                el("div")
                    .class("settings-service-actions")
                    .child(
                        el("span")
                            .id("account-state")
                            .class(tone)
                            .attr("role", "status")
                            .text(label),
                    )
                    .children(retry.then(|| {
                        s.row_button(
                            "account-retry",
                            "Retry",
                            "Retry the link check",
                            CheckAccount,
                        )
                    }))
                    .child(
                        s.button(
                            "sync-unlink",
                            "Disconnect",
                            "text-button",
                            SyncForm(SyncAction::Unlink),
                        )
                        .attr_if("disabled", "", info.holds_records),
                    ),
            )
            .children(server.map(|server| facts(server, false)))
    }

    fn form(&self, detail: &str) -> El<Msg> {
        el("article").child(el("p").text(detail))
    }

    fn form_actions(&self, submit: Option<(&str, ServiceAction)>) -> El<Msg> {
        let s = &self.store.connected;
        el("div")
            .class("workflow-actions")
            .child(s.button(
                "sync-cancel",
                "Cancel",
                "text-button",
                ServiceAction::Cancel,
            ))
            .children(
                submit.map(|(label, action)| {
                    s.button("sync-submit", label, "primary-button", action)
                }),
            )
    }

    fn code_field(&self, label: &str, submit: ServiceAction) -> El<Msg> {
        let s = &self.store.connected;
        let serial = s.serial;
        el("div")
            .class("workflow-field")
            .child(el("label").attr("for", "sync-code").text(label))
            .child(
                el("input")
                    .id("sync-code")
                    .attr("type", "password")
                    .attr_if("disabled", "", s.writing)
                    .secret_value(&s.sync_code)
                    .on_secret_input(move |value| {
                        Msg::Service(serial, ServiceAction::SyncCode(value))
                    })
                    .attr_if("aria-invalid", "true", s.code_error().is_some())
                    .attr_if(
                        "aria-describedby",
                        "sync-code-error",
                        s.code_error().is_some(),
                    )
                    .on_key(shell::on_enter(s.msg(submit))),
            )
            .children(
                s.code_error()
                    .map(|error| crate::widgets::trouble_note("sync-code-error", error)),
            )
    }

    fn link_form(&self) -> El<Msg> {
        section(
            "Link this desktop",
            form_card(
                self.form("Enter the one-time code from your Sesame account.")
                    .child(
                        self.code_field(
                            "Desktop code",
                            ServiceAction::SubmitSync(SyncAction::Link),
                        ),
                    )
                    .child(self.store.connected.proof_submits(
                        "sync-proof",
                        "Master password",
                        ServiceAction::SubmitSync(SyncAction::Link),
                    ))
                    .child(self.form_actions(Some((
                        "Link desktop",
                        ServiceAction::SubmitSync(SyncAction::Link),
                    )))),
            ),
        )
    }

    fn unlink_form(&self, info: &backend::SyncDetails) -> El<Msg> {
        section(
            if info.server.is_some() {
                "Disconnect from your server"
            } else {
                "Disconnect account"
            },
            form_card(self.form("Your vault stays on this computer. You'll need a new one-time code to reconnect.")
                .child(
                    self.store
                        .connected
                        .proof_field("sync-proof", "Master password"),
                )
                .child(self.form_actions(Some((
                    "Disconnect",
                    ServiceAction::SubmitSync(SyncAction::Unlink),
                ))))),
        )
    }

    fn pair_form(&self) -> El<Msg> {
        let s = &self.store.connected;
        let serial = s.serial;
        if let Some(found) = &s.server_check {
            let form = el("article")
                .child(facts(&found.server, true))
                .child(if found.fingerprint_in_link {
                    el("p").text("The fingerprint matches your pairing link.")
                } else {
                    el("p").class("server-problem").text(
                        "Your link had no fingerprint. Compare this one with your server first.",
                    )
                })
                .children(
                    found
                        .plain_http
                        .then(|| el("p").text("This address uses plain http on this computer.")),
                )
                .child(el("p").text(
                    "This sends the code and this device's name, not your vault. Pair only with a server you trust.",
                ))
                .child(s.proof_submits(
                    "sync-proof",
                    "Master password",
                    ServiceAction::SubmitSync(SyncAction::Pair),
                ))
                .child(self.form_actions(Some((
                    "Pair",
                    ServiceAction::SubmitSync(SyncAction::Pair),
                ))));
            return section("Check this server", form_card(form));
        }
        let typed = !s.sync_server.trim().is_empty();
        let mut form = self
            .form("Paste a pairing link, or enter your server's address and a one-time code.")
            .child(
                el("div")
                    .class("workflow-field")
                    .child(
                        el("label")
                            .attr("for", "sync-address")
                            .text("Pairing link or server address"),
                    )
                    .child(shell::enters(
                        el("input")
                            .id("sync-address")
                            .attr("placeholder", "https://sesame.example.com")
                            .attr("maxlength", "2048")
                            .attr_if("disabled", "", s.writing)
                            .attr("value", &s.sync_server)
                            .on_input(move |value| {
                                Msg::Service(serial, ServiceAction::SyncServer(value))
                            }),
                        s.pairing_ready().then(|| s.msg(ServiceAction::CheckServer)),
                    )),
            );
        if typed && !carries_code(&s.sync_server) {
            form = form.child(self.code_field("One-time pairing code", ServiceAction::CheckServer));
        }
        let mut actions = self.form_actions(None);
        actions = actions.child(
            s.button(
                "server-check",
                "Check server",
                "primary-button",
                ServiceAction::CheckServer,
            )
            .attr_if("disabled", "", s.writing || !s.pairing_ready()),
        );
        section("Pair with your own server", form_card(form.child(actions)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_link_that_carries_a_code_hides_the_code_field() {
        for (input, carries) in [
            ("https://sync.example.test", false),
            ("https://sync.example.test/#code=", false),
            ("https://sync.example.test/#fingerprint=ab", false),
            ("https://sync.example.test/#fingerprint=ab&code=one", true),
            ("https://sync.example.test/?code=one", false),
        ] {
            assert_eq!(carries_code(input), carries, "{input}");
        }
        assert_eq!(grouped("0123456789abcdefab"), "01234567 89abcdef ab");
    }
}
