use super::*;
struct CodeCard<'a> {
    avatar: El<Msg>,
    issuer: &'a str,
    account: &'a str,
    code: Option<&'a str>,
    remaining: u64,
    period: u64,
    ends: u64,
    copied: bool,
}

impl CodeCard<'_> {
    fn fill(self, button: El<Msg>) -> El<Msg> {
        let expiring = self.code.is_some() && self.remaining <= 5;
        let time = match self.code {
            Some(_) => format!("{} left", quantity(self.remaining as usize, "second")),
            None => "Code unavailable".into(),
        };
        button
            .attr("title", &time)
            .attr_if("disabled", "", self.code.is_none())
            .child(self.avatar)
            .child(
                el("span")
                    .class("authenticator-names")
                    .child(el("strong").text(self.issuer))
                    .child(el("small").text(self.account)),
            )
            .child(
                el("span")
                    .class("code-value")
                    .child(
                        el("code")
                            .key(self.ends / self.period.max(1))
                            .class("authenticator-code")
                            .class_if("expiring", expiring)
                            .text(self.code.map_or("--- ---".into(), widgets::spaced)),
                    )
                    .children(self.code.map(|_| {
                        let (glyph, width) = if self.copied {
                            ("check", 2.4)
                        } else {
                            ("copy", 1.7)
                        };
                        el("span")
                            .class("code-copy-hint")
                            .class_if("copied", self.copied)
                            .attr("aria-hidden", "true")
                            .child(icon(glyph, 18, width))
                    })),
            )
            .child(widgets::countdown(
                self.code.map(|_| self.remaining),
                self.period,
                self.ends / self.period.max(1),
                &time,
            ))
    }
}

impl Desktop {
    fn totp_form(&self) -> El<Msg> {
        let auth = &self.workflows.auth;
        let mut form = el("div").class("workflow-form").child(
            el("div")
                .class("workflow-form-row")
                .child(
                    el("div")
                        .class("workflow-field")
                        .child(el("label").attr("for", "totp-issuer").text("Service"))
                        .child(
                            el("input")
                                .id("totp-issuer")
                                .attr("type", "text")
                                .attr("value", &auth.issuer_input)
                                .on_input(|v| Msg::Workflow(WorkflowMsg::TotpIssuer(v)))
                                .on_key(shell::on_enter(Msg::Workflow(WorkflowMsg::AddTotp))),
                        ),
                )
                .child(
                    el("div")
                        .class("workflow-field")
                        .child(el("label").attr("for", "totp-account").text("Account"))
                        .child(
                            el("input")
                                .id("totp-account")
                                .attr("type", "text")
                                .attr("value", &auth.account_input)
                                .on_input(|v| Msg::Workflow(WorkflowMsg::TotpAccount(v)))
                                .on_key(shell::on_enter(Msg::Workflow(WorkflowMsg::AddTotp))),
                        ),
                )
                .child(
                    el("div")
                        .class("workflow-field")
                        .child(el("label").attr("for", "totp-secret").text("Setup key"))
                        .child(
                            el("input")
                                .id("totp-secret")
                                .attr("type", "password")
                                .secret_value(&auth.secret_input)
                                .on_secret_input(|s| Msg::Workflow(WorkflowMsg::TotpSecret(s)))
                                .on_key(shell::on_enter(Msg::Workflow(WorkflowMsg::AddTotp))),
                        ),
                ),
        );
        if let Some(err) = auth.error {
            form = form.child(
                el("p")
                    .class("workflow-notice danger")
                    .attr("role", "alert")
                    .text(err),
            );
        }
        form.child(
            el("div")
                .class("workflow-actions form-end")
                .child(
                    action("totp-cancel", "text-button", WorkflowMsg::TotpForm(false))
                        .text("Cancel"),
                )
                .child(primary("totp-add", "Add code", WorkflowMsg::AddTotp)),
        )
    }
}
impl Desktop {
    fn code_search(&self) -> El<Msg> {
        el("div")
            .class("search-box authenticator-search")
            .child(icon("search", 18, 1.8))
            .child(
                el("input")
                    .id("totp-search")
                    .attr("placeholder", "Search codes")
                    .attr("aria-label", "Search codes")
                    .attr("value", &self.workflows.auth.query)
                    .on_input(|v| Msg::Workflow(WorkflowMsg::TotpSearch(v))),
            )
    }

    fn attached_codes(&self) -> El<Msg> {
        let state = &self.store.connected;
        let query = self.workflows.auth.query.trim().to_lowercase();
        let long = state.codes.as_ref().is_some_and(|codes| codes.len() > 6);
        let search =
            (!state.choose_account && (long || !query.is_empty())).then(|| self.code_search());
        let add = self.store.allows_login_options().then(|| {
            state.button(
                "auth-choose",
                if state.choose_account {
                    "Cancel"
                } else {
                    "Add code"
                },
                if state.choose_account {
                    "secondary-button"
                } else {
                    "primary-button"
                },
                ServiceAction::ChooseAccount(!state.choose_account),
            )
        });
        let tools = el("div")
            .class("header-tools")
            .children(search)
            .children(add);
        let panel = page(Page::Authenticator, "", Some(tools));
        if state.choose_account {
            let accounts = self.logins.iter().enumerate().filter(|(_, l)| {
                !l.deleted
                    && l.kind == backend::RecordKind::Login
                    && l.options.as_ref().is_some_and(|o| !o.has_totp)
            });
            return workspace(
                panel.child(
                    el("section")
                        .class("workflow-form")
                        .child(el("h3").text("Choose a login"))
                        .child(state.button(
                            "code-new-login",
                            "New login",
                            "secondary-button",
                            ServiceAction::AddCode(None),
                        ))
                        .child(el("ul").class("checkup-logins").children(accounts.map(
                            |(i, row)| {
                                el("li").key(i).child(
                                    el("button")
                                        .class("checkup-login")
                                        .attr("type", "button")
                                        .on_click(state.msg(ServiceAction::AddCode(Some(i))))
                                        .child(
                                            el("span")
                                                .class("checkup-login-text")
                                                .child(el("strong").text(vault_text(&row.title)))
                                                .child(el("small").text(vault_text(&format!(
                                                    "{} {}",
                                                    row.username, row.site
                                                )))),
                                        ),
                                )
                            },
                        ))),
                ),
            );
        }
        let Some(codes) = &state.codes else {
            if state.reading.is_none() {
                return workspace(panel.child(empty("alert", "Codes didn't load", "")).child(
                    el("div").class("workflow-actions").child(state.button(
                        "codes-refresh",
                        "Refresh vault",
                        "secondary-button",
                        ServiceAction::Refresh,
                    )),
                ));
            }
            return workspace(
                panel
                    .child(
                        el("p")
                            .class("sr-only")
                            .attr("role", "status")
                            .text("Loading codes…"),
                    )
                    .child(widgets::skeleton(5)),
            );
        };
        if codes.is_empty() {
            return workspace(
                panel
                    .child(empty(
                        "shield",
                        "No codes yet",
                        "Codes saved with your logins appear here.",
                    ))
                    .child(
                        el("div").class("workflow-actions").child(
                            el("button")
                                .id("codes-import")
                                .attr("type", "button")
                                .class("secondary-button")
                                .on_click(Msg::OpenImport)
                                .text("Import codes"),
                        ),
                    ),
            );
        }
        let now = workflows::current_unix_secs();
        let login = |id: &str| {
            let rows = &state.data.as_ref()?.desktop.row_keys;
            self.logins.get(*rows.get(id)?)
        };
        let shown: Vec<_> = codes
            .iter()
            .enumerate()
            .filter(|(_, entry)| {
                query.is_empty()
                    || entry.title.to_lowercase().contains(&query)
                    || entry.site.to_lowercase().contains(&query)
                    || login(&entry.id).is_some_and(|row| row.username_lower.contains(&query))
            })
            .collect();
        if shown.is_empty() {
            return workspace(
                panel.child(
                    el("p")
                        .class("authenticator-status")
                        .id("totp-no-results")
                        .attr("role", "status")
                        .text("No codes match your search."),
                ),
            );
        }
        workspace(
            panel.child(
                el("ul")
                    .class("authenticator-list")
                    .children(shown.into_iter().map(|(i, entry)| {
                        let remaining = entry.expires_at.saturating_sub(now);
                        let live = (1..=entry.period).contains(&remaining);
                        let issuer = vault_text(&entry.title);
                        let row = login(&entry.id);
                        let account = row
                            .map(|row| row.username.as_str())
                            .filter(|name| !name.is_empty())
                            .unwrap_or(&entry.site);
                        let card = CodeCard {
                            avatar: row.map_or_else(
                                || widgets::title_avatar(&issuer, None),
                                |row| widgets::entry_avatar(row, false),
                            ),
                            issuer: &issuer,
                            account: &vault_text(account),
                            code: live.then(|| entry.value.expose()),
                            remaining,
                            period: entry.period,
                            ends: entry.expires_at,
                            copied: self.copy.confirms_card(&entry.id),
                        };
                        let manage = |id: String, glyph, label: &str, remove: bool| {
                            let label = format!("{label} code for {issuer}");
                            state
                                .button(
                                    &id,
                                    "",
                                    "icon-button",
                                    ServiceAction::ManageCode(i, remove),
                                )
                                .attr("aria-label", &label)
                                .attr("title", &label)
                                .child(icon(glyph, 16, 1.8))
                        };
                        el("li")
                            .key(i)
                            .class("code-card")
                            .child(
                                card.fill(
                                    el("button")
                                        .class("authenticator-row")
                                        .id(&format!("totp-copy-{i}"))
                                        .attr("type", "button")
                                        .attr("aria-label", &format!("Copy code for {issuer}"))
                                        .on_click(state.msg(ServiceAction::CopyCode(i))),
                                ),
                            )
                            .children(self.store.allows_login_options().then(|| {
                                el("div")
                                    .class("code-actions")
                                    .child(manage(
                                        format!("code-edit-{i}"),
                                        "pencil",
                                        "Edit",
                                        false,
                                    ))
                                    .child(manage(
                                        format!("code-remove-{i}"),
                                        "trash",
                                        "Remove",
                                        true,
                                    ))
                            }))
                    })),
            ),
        )
    }

    pub(crate) fn authenticator_view(&self) -> El<Msg> {
        if self.store.connected.data.is_some() && self.store.allows_secret_release() {
            return self.attached_codes();
        }
        if self.store.backed_by_vault() {
            return workspace(page(Page::Authenticator, "", None).child(empty(
                "shield",
                "Codes unavailable",
                "This preview cannot read codes from this vault.",
            )));
        }
        let auth = &self.workflows.auth;
        let query = auth.query.trim().to_lowercase();
        let tools = el("div")
            .class("header-tools")
            .child(self.code_search())
            .children(
                (!auth.adding)
                    .then(|| primary("totp-show-form", "Add code", WorkflowMsg::TotpForm(true))),
            );
        let panel = page(Page::Authenticator, "", Some(tools));
        let mut entries = auth
            .entries
            .iter()
            .filter(|e| {
                e.account.to_lowercase().contains(&query)
                    || e.issuer.to_lowercase().contains(&query)
            })
            .peekable();
        let result = if auth.entries.is_empty() {
            empty(
                "shield",
                "No codes yet",
                "Add an account to generate codes here.",
            )
            .id("totp-empty")
        } else if entries.peek().is_none() {
            el("p")
                .class("authenticator-status")
                .id("totp-no-results")
                .attr("role", "status")
                .text("No codes match your search.")
        } else {
            el("ul")
                .class("authenticator-list")
                .children(entries.map(|entry| {
                    let code = crypto_util::totp_code(
                        entry.secret_b32.expose(),
                        auth.now_secs,
                        entry.period,
                        entry.digits,
                    );
                    let (code, remaining) =
                        code.map_or((None, 0), |(code, left)| (Some(code), left));
                    let issuer = vault_text(&entry.issuer);
                    let account = vault_text(&entry.account);
                    let card = CodeCard {
                        avatar: self.avatar_titled(&entry.issuer, None),
                        issuer: &issuer,
                        account: &account,
                        code: code.as_deref(),
                        remaining,
                        period: entry.period,
                        ends: auth.now_secs + remaining,
                        copied: self.copy.confirms_card(&entry.id.to_string()),
                    };
                    el("li")
                        .key(entry.id)
                        .class("code-card")
                        .child(
                            card.fill(
                                action(
                                    &format!("totp-copy-{}", entry.id),
                                    "authenticator-row",
                                    WorkflowMsg::CopyTotp(entry.id),
                                )
                                .attr("aria-label", &format!("Copy code for {issuer} {account}")),
                            ),
                        )
                        .child(symbol(
                            &format!("totp-remove-{}", entry.id),
                            "trash",
                            &format!("Remove {issuer} {account}"),
                            WorkflowMsg::RemoveTotp(entry.id),
                        ))
                }))
        };
        workspace(
            panel.child(
                el("div")
                    .class("authenticator-results")
                    .children(auth.adding.then(|| self.totp_form()))
                    .child(result),
            ),
        )
    }
}
