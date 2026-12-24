use super::*;

impl Editor {
    pub(super) fn msg(&self, action: Action) -> Msg {
        Msg::Edit(self.serial, action)
    }

    fn label(&self, id: &str, label: &str, field: El<Msg>) -> El<Msg> {
        let error = self.error.filter(|e| e.0 == id).map(|(_, message)| {
            self.said
                .as_deref()
                .filter(|_| [SAVE_FAILED.1, ALIAS_FAILED].contains(&message))
                .unwrap_or(message)
        });
        el("label")
            .key(id)
            .attr("for", id)
            .child(el("span").class("editor-caption").child(el("strong").text(label)).children(match id {
                "login-url"=>Some("Used for opening and browser filling. Sesame treats www as the same site."),
                "login-websites"=>Some("One http or https address per line. Sesame fills on these only when browser filling is set to Whole site."),
                "login-tags"=>Some("Optional. Separate tags with commas."),
                "login-folder"=>Some("Optional. Create and rename folders from the vault organizer."),
                "login-username"=>Some("What the site calls a sign-in name, if it is not your email"),
                "login-email"=>Some("Only if the site asks for this separately from a username"),
                "login-recovery-email"|"login-recovery-phone"=>Some("Optional"),
                _=>None,
            }.map(|hint|el("span").class("field-hint").text(hint))))
            .child(
                field
                    .id(id)
                    .attr("aria-label", label)
                    .attr_if("aria-invalid", "true", error.is_some())
                    .attr_if("aria-describedby", "login-error", error.is_some())
                    .attr_if("disabled", "", self.pending.is_some()),
            )
            .children(error.map(|message| {
                el("span")
                    .class("login-error")
                    .id("login-error")
                    .attr("role", "alert")
                    .text(message)
            }))
    }

    fn input(&self, field: Field, value: &str, placeholder: &str) -> El<Msg> {
        let (id, label, max) = field.spec();
        let serial = self.serial;
        let multiline = matches!(field, Field::Notes | Field::Websites);
        let mut input = el(if multiline { "textarea" } else { "input" })
            .attr("value", value)
            .attr("placeholder", placeholder)
            .attr("dir", "auto")
            .attr_if("required", "", matches!(field, Field::Name))
            .attr("maxlength", &max.to_string())
            .on_input(move |s| Msg::Edit(serial, Action::Change(field, s)));
        if !multiline {
            input = input.on_key(on_enter(self.msg(Action::Save)));
        }
        self.label(id, label, input)
    }

    pub(super) fn action(&self, id: &str, label: &str, class: &str, action: Action) -> El<Msg> {
        el("button")
            .id(id)
            .attr("type", "button")
            .class(class)
            .attr("aria-label", label)
            .attr_if("disabled", "", self.pending.is_some())
            .on_click(self.msg(action))
    }

    fn password(&self) -> El<Msg> {
        let serial = self.serial;
        let password = el("input")
            .id("login-password")
            .attr("aria-label", "Password")
            .attr("type", if self.reveal { "text" } else { "password" })
            .attr("maxlength", "8192")
            .attr("spellcheck", "false")
            .attr_if("disabled", "", self.pending.is_some())
            .attr(
                "placeholder",
                if self.target.is_some() {
                    "Leave blank to keep the saved password"
                } else {
                    ""
                },
            )
            .secret_value(&self.password)
            .on_key(on_enter(self.msg(Action::Save)))
            .on_secret_input(move |s| Msg::Edit(serial, Action::Password(s)));
        let visible = if self.reveal {
            "Hide password"
        } else if self.password.is_empty() && self.saved_password {
            "Show saved password"
        } else {
            "Show password"
        };
        let tools = el("span")
            .class("password-field")
            .child(password)
            .child(
                self.action("login-reveal", visible, "icon-button", Action::Reveal)
                    .attr("title", visible)
                    .attr_if(
                        "disabled",
                        "",
                        self.password.is_empty() && !self.saved_password,
                    )
                    .attr("aria-pressed", if self.reveal { "true" } else { "false" })
                    .child(icon(if self.reveal { "eye-off" } else { "eye" }, 15, 1.8)),
            )
            .child(
                self.action(
                    "login-generate",
                    "Generate a password",
                    "icon-button",
                    Action::Generate,
                )
                .attr("title", "Generate a password")
                .child(icon("refresh", 15, 1.8)),
            )
            .child(
                self.action(
                    "login-generator-options",
                    "Password options",
                    "icon-button",
                    Action::ToggleGenerator,
                )
                .attr("title", "Password options")
                .attr(
                    "aria-expanded",
                    if self.generator_open { "true" } else { "false" },
                )
                .child(icon("settings", 15, 1.8)),
            );
        el("div")
            .class("password-group")
            .child(el("label").attr("for", "login-password").text("Password"))
            .child(tools)
            .children(
                self.error
                    .filter(|err| err.0 == "login-password")
                    .map(|(_, text)| {
                        el("span")
                            .id("login-error")
                            .class("login-error")
                            .attr("role", "alert")
                            .text(text)
                    }),
            )
    }

    fn generator_view(&self) -> El<Msg> {
        use GeneratorOption::*;
        let settings = self.generator;
        let (strength, score) = crypto_util::evaluate_strength(self.password.expose());
        let length = settings.length;
        el("section")
            .class("editor-generator")
            .attr("aria-label", "Password options")
            .child(
                el("div")
                    .class("editor-generator-top")
                    .child(el("strong").text(if self.password.is_empty() {
                        "Not generated yet"
                    } else {
                        strength.label()
                    }))
                    .child(el("span").text(format!("{length} characters"))),
            )
            .child(
                el("div")
                    .class("strength-track")
                    .child(el("span").style(&format!("width:{score}%"))),
            )
            .child(
                el("div")
                    .class("length-setting")
                    .child(el("strong").text("Length"))
                    .child(
                        el("div")
                            .class("length-stepper")
                            .child(
                                self.action(
                                    "login-shorter",
                                    "Shorten password",
                                    "text-button",
                                    Action::Length(-1),
                                )
                                .attr_if("disabled", "", length <= 12)
                                .text("−"),
                            )
                            .child(el("output").text(length.to_string()))
                            .child(
                                self.action(
                                    "login-longer",
                                    "Lengthen password",
                                    "text-button",
                                    Action::Length(1),
                                )
                                .attr_if("disabled", "", length >= 64)
                                .text("+"),
                            ),
                    ),
            )
            .child(
                el("div").class("generator-toggles").children(
                    [
                        (Upper, "Uppercase", "upper"),
                        (Lower, "Lowercase", "lower"),
                        (Digits, "Numbers", "numbers"),
                        (Symbols, "Symbols", "symbols"),
                        (AvoidSimilar, "Avoid similar characters", "similar"),
                    ]
                    .into_iter()
                    .map(|(option, label, id)| {
                        let mut current = self.generator;
                        let enabled = *option.option(&mut current);
                        self.action(
                            &format!("login-generator-{id}"),
                            label,
                            "editor-toggle",
                            Action::ToggleOption(option),
                        )
                        .class_if("active", enabled)
                        .attr("aria-pressed", if enabled { "true" } else { "false" })
                        .child(
                            el("span")
                                .class("toggle-check")
                                .children(enabled.then(|| icon("check", 12, 2.0))),
                        )
                        .child(el("span").text(label))
                    }),
                ),
            )
    }

    fn check(&self, id: &str, label: &str, detail: &str, checked: bool, action: Action) -> El<Msg> {
        self.action(id, label, "recovery-applicability", action)
            .attr("role", "checkbox")
            .attr("aria-checked", if checked { "true" } else { "false" })
            .child(
                el("span")
                    .class("check-box")
                    .children(checked.then(|| icon("check", 14, 2.0))),
            )
            .child(
                el("span")
                    .class("recovery-copy")
                    .child(el("strong").text(label))
                    .child(el("small").text(detail)),
            )
    }

    fn two_factor(&self, o: &backend::LoginOptions) -> El<Msg> {
        let serial = self.serial;
        let clearing = self.changes.totp.as_ref().is_some_and(Secret::is_empty);
        let value = self.changes.totp.clone().unwrap_or_default();
        el("section")
            .class("editor-section")
            .child(
                el("div")
                    .child(el("h3").text("Two-factor code"))
                    .child(el("p").text("Paste the base32 secret or the full otpauth:// link.")),
            )
            .child(
                self.label(
                    "login-totp",
                    "2FA secret",
                    el("input")
                        .attr("type", "password")
                        .attr("maxlength", "8192")
                        .attr(
                            "placeholder",
                            if clearing {
                                "The saved code will be removed"
                            } else if o.has_totp {
                                "Leave blank to keep the saved secret"
                            } else {
                                "Optional"
                            },
                        )
                        .secret_value(&value)
                        .on_secret_input(move |s| Msg::Edit(serial, Action::Totp(s))),
                ),
            )
            .children(o.has_totp.then(|| {
                let label = if clearing {
                    "Keep saved code"
                } else {
                    "Remove saved code"
                };
                self.action(
                    "login-remove-totp",
                    label,
                    "text-button",
                    Action::RemoveTotp,
                )
                .text(label)
            }))
    }

    fn recovery(&self, o: &backend::LoginOptions) -> El<Msg> {
        let serial = self.serial;
        let mut section =
            el("section")
                .class("editor-section")
                .child(
                    el("div")
                        .child(el("h3").text("Account recovery"))
                        .child(el("p").text("Keep only the options this site actually offers.")),
                )
                .child(self.check(
                    "login-no-recovery",
                    "This site has no separate recovery options",
                    "Use this when there are no backup codes, recovery email, or recovery phone.",
                    o.recovery_not_applicable,
                    Action::NoRecovery,
                ))
                .children(self.error.filter(|err| err.0 == "login-no-recovery").map(
                    |(_, text)| {
                        el("span")
                            .id("login-error")
                            .class("login-error")
                            .attr("role", "alert")
                            .text(text)
                    },
                ));
        if o.recovery_not_applicable {
            return section;
        }
        if self.attached {
            section = section.child(
                self.label(
                    "login-backup-codes",
                    "Backup codes",
                    el("textarea")
                        .attr("maxlength", "513000")
                        .attr("spellcheck", "false")
                        .attr(
                            "placeholder",
                            if o.backup_code_count == 0 {
                                "One code per line…"
                            } else {
                                "Type new codes to replace the saved ones…"
                            },
                        )
                        .secret_value(&self.changes.backup_codes)
                        .on_secret_input(move |codes| {
                            Msg::Edit(serial, Action::BackupCodes(codes))
                        }),
                ),
            );
            if o.backup_code_count > 0 {
                section = section.child(self.check(
                    "login-keep-codes",
                    &format!(
                        "Keep the {} saved backup code{}",
                        o.backup_code_count,
                        if o.backup_code_count == 1 { "" } else { "s" }
                    ),
                    "New codes replace the saved ones. Clear this to remove them.",
                    !self.changes.remove_backup_codes,
                    Action::KeepCodes,
                ));
            }
        }
        section.child(
            el("div")
                .class("editor-two-column")
                .child(self.input(Field::RecoveryEmail, &o.recovery_email, ""))
                .child(self.input(Field::RecoveryPhone, &o.recovery_phone, "")),
        )
    }

    fn form(&self, folder: El<Msg>, matching: El<Msg>, aliases: bool) -> El<Msg> {
        let f = &self.fields;
        let folder = if self.missing_folder {
            folder
                .attr("aria-valuetext", "Choose a folder")
                .child(el("span").text("Choose a folder"))
        } else {
            folder
        };
        let mut form = el("div")
            .class("editor-fields")
            .id("login-fields")
            .child(self.input(Field::Name, &f.name, "e.g. GitHub…"))
            .child(self.input(Field::Website, &f.website, "e.g. github.com…"));
        if let Some(text) = &self.hints.note {
            form = form.child(
                el("p")
                    .class("suggestion-note")
                    .attr("role", "status")
                    .text(text),
            );
        }
        if let Some(o) = &f.options {
            let note = match o.matching {
                WebsiteMatch::Exact => {
                    "Sesame offers this login only on the saved address and its www form."
                }
                WebsiteMatch::Site => {
                    "Sesame also offers this login on other addresses under the same site, such as a sign-in subdomain, and says so before it fills."
                }
                WebsiteMatch::Never => {
                    "Sesame never offers this login in the browser. You can still copy it from here."
                }
            };
            form = form
                .child(self.input(Field::Websites, &o.websites, "https://github.com/login"))
                .child(self.label(
                    "login-matching",
                    "Browser filling",
                    matching.class("sort-select-trigger").child(chevron_down()),
                ))
                .child(el("p").class("suggestion-note").text(note));
        }
        form = form
            .child(self.input(Field::Tags, &f.tags, ""))
            .children(self.tag_hints())
            .child(self.label(
                "login-folder",
                "Folder",
                folder.class("sort-select-trigger").child(chevron_down()),
            ));
        if let Some(folder) = self.hints.folder.as_ref().filter(|_| f.folder.is_none()) {
            let label = format!("Put it in {}", vault_text(folder.label()));
            form = form.child(
                el("div")
                    .class("suggestion-note tag-hints")
                    .child(el("span").text("You use this folder for the same site."))
                    .child(
                        self.action(
                            "login-use-folder",
                            &label,
                            "text-button",
                            Action::SuggestedFolder,
                        )
                        .text(label),
                    ),
            );
        }
        let username = self.input(Field::Username, &f.username, "");
        if let Some(o) = &f.options {
            form = form.child(
                el("div")
                    .class("editor-two-column")
                    .child(username)
                    .child(self.input(Field::Email, &o.email, ""))
                    .children((aliases && o.email.is_empty()).then(|| {
                        self.action(
                            "login-create-alias",
                            "Create alias",
                            "text-button",
                            Action::CreateAlias,
                        )
                        .text(if self.creating_alias {
                            "Creating alias…"
                        } else {
                            "Create alias"
                        })
                    })),
            );
        } else {
            form = form.child(username);
        }
        form = form
            .child(self.password())
            .children(self.generator_open.then(|| self.generator_view()));
        if let Some(o) = &f.options {
            if self.attached {
                form = form.child(self.two_factor(o));
            }
            form = form.child(self.recovery(o));
        }
        form.child(self.input(
            Field::Notes,
            &f.notes,
            "Anything useful to remember about this account…",
        ))
        .children(f.options.as_ref().map(|_| self.custom_fields()))
    }

    pub(super) fn dialog(&self, refresh_required: bool, aliases: bool) -> El<Msg> {
        let folder = self.folders.view(
            (!self.missing_folder).then_some(&self.fields.folder),
            |event| self.msg(Action::Folder(event)),
        );
        let matching = self
            .matching
            .view(self.fields.options.as_ref().map(|o| &o.matching), |event| {
                self.msg(Action::Matching(event))
            });
        let deleting = matches!(self.step, Step::Delete);
        let discard = matches!(self.step, Step::Discard | Step::Delete);
        let inspecting = matches!(self.step, Step::Inspect(_));
        let showing = matches!(self.step, Step::Shown(_));
        let verifying = inspecting || matches!(self.step, Step::Verify(_));
        let (title, initial) = if showing {
            ("Saved password", "hide-editor-password")
        } else if verifying {
            ("Confirm password", "confirm-password")
        } else if deleting {
            ("Delete login?", "keep-editing")
        } else if discard {
            ("Discard changes?", "keep-editing")
        } else if self.target.is_some() {
            ("Edit login", "login-title")
        } else {
            ("Add a login", "login-title")
        };
        let pending = self.pending.is_some();
        let close = if discard {
            Action::Keep
        } else {
            Action::Cancel
        };
        let header = el("div")
            .class("editor-header")
            .child(el("h2").id("editor-heading").text(title))
            .child(
                el("button")
                    .id("editor-close")
                    .class("modal-close")
                    .attr("aria-label", "Close")
                    .attr_if("disabled", "", pending)
                    .on_click(self.msg(close))
                    .text("×"),
            );
        let actions = el("div").class("login-actions-bar");
        let body = el("div")
            .class("modal login-editor")
            .class_if("confirm-edit", discard || verifying || showing)
            .child(header)
            .child(if let Step::Shown(password) = &self.step {
                el("div")
                    .class("editor-fields")
                    .child(
                        el("input")
                            .id("editor-saved-password")
                            .attr("aria-label", "Saved password")
                            .attr("type", "text")
                            .attr("readonly", "")
                            .attr("spellcheck", "false")
                            .secret_value(password),
                    )
                    .child(
                        el("p")
                            .class("confirmation-copy")
                            .text("Sesame hides this password automatically."),
                    )
            } else if let Step::Verify(value) | Step::Inspect(value) = &self.step {
                let serial = self.serial;
                let input = el("input")
                    .attr("type", "password")
                    .attr("spellcheck", "false")
                    .attr("required", "")
                    .secret_value(value)
                    .on_key(on_enter(self.msg(Action::Verify)))
                    .on_secret_input(move |s| Msg::Edit(serial, Action::Proof(s)));
                el("div")
                    .class("editor-fields")
                    .key("confirmation")
                    .child(el("p").class("confirmation-copy").text(if inspecting {
                        "Enter your master password to show the saved password."
                    } else {
                        "Enter your master password to save these changes."
                    }))
                    .child(self.label("confirm-password", "Master password", input))
            } else {
                self.form(folder.trigger, matching.trigger, aliases)
                    .attr_if("hidden", "", discard)
            })
            .children(discard.then(|| {
                el("p").class("discard-copy").text(if deleting {
                    "This login will move to Trash. You can restore it within 30 days."
                } else {
                    "Your changes to this login will be lost."
                })
            }))
            .children((refresh_required && !discard).then(|| {
                el("div")
                    .class("login-error")
                    .id("refresh-error")
                    .attr("role", "alert")
                    .text(store::REFRESH_FAILED)
            }))
            .child(if showing {
                actions.child(
                    self.action(
                        "hide-editor-password",
                        "Hide password",
                        "primary-button",
                        Action::Cancel,
                    )
                    .text("Hide password"),
                )
            } else if discard {
                actions
                    .child(
                        el("button")
                            .class("secondary-button")
                            .id(if deleting {
                                "confirm-delete-login"
                            } else {
                                "discard"
                            })
                            .on_click(self.msg(if deleting {
                                Action::ConfirmDelete
                            } else {
                                Action::Discard
                            }))
                            .text(if deleting { "Delete login" } else { "Discard" }),
                    )
                    .child(
                        el("button")
                            .class("primary-button")
                            .id("keep-editing")
                            .on_click(self.msg(Action::Keep))
                            .text("Keep editing"),
                    )
            } else {
                actions
                    .children(
                        (self.can_delete && !verifying && !refresh_required).then(|| {
                            self.action(
                                "delete-login",
                                "Delete login",
                                "editor-delete",
                                Action::Delete,
                            )
                            .text("Delete login")
                        }),
                    )
                    .child(
                        el("button")
                            .class("secondary-button")
                            .id(if verifying {
                                "cancel-confirm"
                            } else {
                                "cancel-login"
                            })
                            .attr_if("disabled", "", pending)
                            .on_click(self.msg(Action::Cancel))
                            .text("Cancel"),
                    )
                    .child(if refresh_required {
                        el("button")
                            .key("refresh-vault")
                            .class("primary-button")
                            .id("refresh-vault")
                            .attr("aria-describedby", "refresh-error")
                            .on_click(Msg::Refresh)
                            .text("Refresh vault")
                    } else {
                        el("button")
                            .key("save-login")
                            .class("primary-button")
                            .id(if verifying {
                                "confirm-save"
                            } else {
                                "save-login"
                            })
                            .attr_if("disabled", "", pending)
                            .on_click(self.msg(if verifying {
                                Action::Verify
                            } else {
                                Action::Save
                            }))
                            .text(match (verifying, pending) {
                                (_, true) if inspecting => "Checking…",
                                (true, false) if inspecting => "Show password",
                                (true, false) => "Confirm and save",
                                (_, true) if self.creating_alias => "Creating alias…",
                                (_, true) => "Saving…",
                                _ => "Save login",
                            })
                    })
            });
        el("div")
            .key(format!("editor-{}", self.serial))
            .class("modal-backdrop native-editor")
            .modal(
                "editor-heading",
                initial,
                SEARCH_ID,
                self.msg(Action::Cancel),
            )
            .attr_if("aria-busy", "true", pending)
            .on_key(|e| {
                (matches!(e.key, Key::Char('l' | 'L'))
                    && (e.modifiers.ctrl || e.modifiers.logo)
                    && !e.modifiers.alt)
                    .then_some(Msg::Lock)
            })
            .child(body)
            .children(
                matching
                    .popup
                    .map(|p| p.class("choice-menu editor-folders")),
            )
            .children(folder.popup.map(|p| p.class("choice-menu editor-folders")))
    }
}
