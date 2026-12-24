use super::*;
impl Desktop {
    fn totp_form(&self) -> El<Msg> {
        let auth = &self.workflows.auth;
        let mut form = el("div").class("workflow-form").child(
            el("div")
                .class("workflow-form-row")
                .child(
                    el("div")
                        .class("workflow-field")
                        .child(el("label").attr("for", "totp-issuer").text("Issuer"))
                        .child(
                            el("input")
                                .id("totp-issuer")
                                .attr("type", "text")
                                .attr("value", &auth.issuer_input)
                                .on_input(|v| Msg::Workflow(WorkflowMsg::TotpIssuer(v))),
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
                                .on_input(|v| Msg::Workflow(WorkflowMsg::TotpAccount(v))),
                        ),
                )
                .child(
                    el("div")
                        .class("workflow-field")
                        .child(el("label").attr("for", "totp-secret").text("Base32 secret"))
                        .child(
                            el("input")
                                .id("totp-secret")
                                .attr("type", "password")
                                .secret_value(&auth.secret_input)
                                .on_secret_input(|s| Msg::Workflow(WorkflowMsg::TotpSecret(s))),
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
                .class("workflow-actions")
                .child(button(
                    "totp-cancel",
                    "Cancel",
                    WorkflowMsg::TotpForm(false),
                ))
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
        let panel = page(
            Page::Authenticator,
            "Select an account to copy its current code.",
            self.store.allows_login_options().then(|| {
                state.button(
                    "auth-choose",
                    if state.choose_account {
                        "Cancel"
                    } else {
                        "Add code"
                    },
                    "primary-button",
                    ServiceAction::ChooseAccount(!state.choose_account),
                )
            }),
        )
        .children(self.copy.status());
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
        if state.error.is_some() {
            return workspace(panel.child(state.status(true)));
        }
        let Some(codes) = &state.codes else {
            return workspace(panel.child(notice("Loading codes…")));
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
        let query = self.workflows.auth.query.trim().to_lowercase();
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
        let panel = panel.child(self.code_search());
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
            panel.child(el("ul").class("authenticator-list utility-list").children(
                shown.into_iter().map(|(i, entry)| {
                    let remaining = entry.expires_at.saturating_sub(now);
                    let expired = remaining == 0 || remaining > entry.period;
                    let progress = remaining as f64 * 100.0 / entry.period.max(1) as f64;
                    let issuer = vault_text(&entry.title);
                    let time = format!("{} left", quantity(remaining as usize, "second"));
                    el("li")
                        .key(i)
                        .child(
                            el("button")
                                .class("authenticator-row")
                                .id(&format!("totp-copy-{i}"))
                                .attr("type", "button")
                                .attr_if("disabled", "", expired)
                                .attr("aria-label", &format!("Copy code for {issuer}"))
                                .on_click(state.msg(ServiceAction::CopyCode(i)))
                                .child(match login(&entry.id) {
                                    Some(row) => widgets::entry_avatar(row, false),
                                    None => el("span")
                                        .class("entry-avatar")
                                        .attr("aria-hidden", "true")
                                        .text(issuer.chars().take(1).collect::<String>()),
                                })
                                .child(
                                    el("span")
                                        .class("authenticator-names")
                                        .child(el("strong").text(&issuer))
                                        .child(el("small").text(vault_text(&entry.site))),
                                )
                                .child(
                                    el("code")
                                        .class("authenticator-code")
                                        .class_if("expiring", remaining <= 5)
                                        .text(if expired {
                                            "------"
                                        } else {
                                            entry.value.expose()
                                        }),
                                )
                                .child(
                                    el("span")
                                        .class("code-countdown")
                                        .style(&format!("--totp-progress:{progress}%"))
                                        .attr("role", "img")
                                        .attr("aria-label", &time)
                                        .class_if("expiring", remaining <= 5)
                                        .child(el("small").text(remaining.to_string())),
                                )
                                .child(el("span").class("copy-state").child(icon("copy", 16, 1.8))),
                        )
                        .children(self.store.allows_login_options().then(|| {
                            el("div")
                                .class("code-actions")
                                .child(
                                    state
                                        .button(
                                            &format!("code-edit-{i}"),
                                            "Edit",
                                            "text-button",
                                            ServiceAction::ManageCode(i, false),
                                        )
                                        .attr("aria-label", &format!("Edit code for {issuer}")),
                                )
                                .child(
                                    state
                                        .button(
                                            &format!("code-remove-{i}"),
                                            "Remove",
                                            "text-button",
                                            ServiceAction::ManageCode(i, true),
                                        )
                                        .attr("aria-label", &format!("Remove code for {issuer}")),
                                )
                        }))
                }),
            )),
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
        let search = self.code_search();
        let panel = page(
            Page::Authenticator,
            "Select an account to copy its current code.",
            Some(search),
        );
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
                .class("authenticator-list utility-list")
                .children(entries.map(|entry| {
                    let code = crypto_util::totp_code(
                        entry.secret_b32.expose(),
                        auth.now_secs,
                        entry.period,
                        entry.digits,
                    );
                    let invalid = code.is_err();
                    let (code, remaining) = code.unwrap_or_else(|_| ("------".into(), 0));
                    let progress = remaining as f64 * 100. / entry.period.max(1) as f64;
                    let time = if invalid {
                        "Code unavailable".to_string()
                    } else {
                        format!("{} left", quantity(remaining as usize, "second"))
                    };
                    let issuer = vault_text(&entry.issuer);
                    let account = vault_text(&entry.account);
                    el("li")
                        .key(entry.id)
                        .child(
                            action(
                                &format!("totp-copy-{}", entry.id),
                                "authenticator-row",
                                WorkflowMsg::CopyTotp(entry.id),
                            )
                            .attr("aria-label", &format!("Copy code for {issuer} {account}"))
                            .attr("title", &time)
                            .attr_if("disabled", "", invalid)
                            .child(
                                el("span")
                                    .class("entry-avatar")
                                    .text(issuer.chars().take(1).collect::<String>()),
                            )
                            .child(
                                el("span")
                                    .class("authenticator-names")
                                    .child(el("strong").text(&issuer))
                                    .child(el("small").text(&account)),
                            )
                            .child(
                                el("code")
                                    .class("authenticator-code")
                                    .class_if("expiring", remaining <= 5)
                                    .text(code),
                            )
                            .child(
                                el("span")
                                    .class("code-countdown")
                                    .style(&format!("--totp-progress:{progress}%"))
                                    .attr("role", "img")
                                    .attr("aria-label", &time)
                                    .class_if("expiring", !invalid && remaining <= 5)
                                    .child(el("small").text(if invalid {
                                        "?".to_string()
                                    } else {
                                        remaining.to_string()
                                    })),
                            )
                            .child(el("span").class("copy-state").child(icon("copy", 16, 1.8))),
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
                    .children(self.copy.status())
                    .child(result)
                    .child(if auth.adding {
                        self.totp_form()
                    } else {
                        el("div").class("workflow-actions").child(button(
                            "totp-show-form",
                            "Add code",
                            WorkflowMsg::TotpForm(true),
                        ))
                    }),
            ),
        )
    }
}
