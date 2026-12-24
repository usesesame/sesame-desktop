use super::*;
use crate::backend::{ItemPayload, SecretField};
use crate::workflows::WorkflowMsg;

impl Desktop {
    fn note_text_panel(&self, i: usize) -> El<Msg> {
        let shown = &self.workflows.revealed;
        let pending = self.store.saving_text();
        let toggle = Msg::Workflow(WorkflowMsg::RevealField(i, SecretField::SecureNoteBody));
        let panel = el("section")
            .class("workflow-field note-text-panel")
            .attr("aria-label", "Secure note");
        if shown.key != i || shown.field != Some(SecretField::SecureNoteBody) {
            let s = &self.store.connected;
            let locked = matches!(
                &self.logins[i].payload,
                ItemPayload::SecureNote { locked: true, .. }
            );
            let panel = panel.child(s.status(self.store.refresh_required));
            if s.note_lock == Some((i, !locked)) {
                return panel
                    .child(el("strong").text(if locked {
                        "Remove the extra lock from this note?"
                    } else {
                        "Lock this note?"
                    }))
                    .children(locked.then(|| s.proof_input("unlock-note-proof", "Master password")))
                    .child(
                        el("div")
                            .class("workflow-actions")
                            .child(s.button(
                                "note-lock-cancel",
                                "Cancel",
                                "text-button",
                                ServiceAction::Cancel,
                            ))
                            .child(s.button(
                                "note-lock-confirm",
                                if locked { "Unlock note" } else { "Lock note" },
                                "primary-button",
                                ServiceAction::ConfirmNoteLock,
                            )),
                    );
            }
            return panel
                .children(s.data.as_ref().map(|_| {
                    s.button(
                        "toggle-note-lock",
                        if locked { "Unlock note" } else { "Lock note" },
                        "text-button",
                        ServiceAction::NoteLock(i, !locked),
                    )
                }))
                .child(
                    el("button")
                        .id("show-note")
                        .attr("type", "button")
                        .class("secondary-button")
                        .attr_if(
                            "disabled",
                            "",
                            pending || !self.store.allows_secret_release(),
                        )
                        .on_click(toggle)
                        .text("Show note"),
                );
        }
        let serial = shown.serial;
        let timeout = "Sesame hides the note after 30 seconds. Unsaved changes stay until you save or discard them.";
        let mut panel = panel
            .child(el("label").attr("for", "note-text").text("Note"))
            .child(
                el("textarea")
                    .id("note-text")
                    .attr("aria-label", "Note")
                    .attr("dir", "auto")
                    .attr_if("disabled", "", pending)
                    .secret_value(&shown.value)
                    .on_secret_input(move |v| Msg::Workflow(WorkflowMsg::NoteText(serial, v))),
            )
            .child(el("p").class("muted").text(timeout));
        if shown.dirty && (shown.ask || self.store.asks_password()) {
            panel = panel
                .child(
                    el("label")
                        .attr("for", "note-password")
                        .text("Master password"),
                )
                .child(
                    el("input")
                        .id("note-password")
                        .attr("type", "password")
                        .attr("aria-label", "Master password")
                        .attr_if("disabled", "", pending)
                        .secret_value(&shown.proof)
                        .on_secret_input(move |v| {
                            Msg::Workflow(WorkflowMsg::NotePassword(serial, v))
                        }),
                );
        }
        if let Some(error) = &shown.error {
            panel = panel.child(
                el("p")
                    .class("error")
                    .attr("role", "alert")
                    .text(error.to_string()),
            );
        }
        let mut actions = el("div").class("workflow-actions").child(
            el("button")
                .id("hide-note")
                .attr("type", "button")
                .class("secondary-button")
                .on_click(toggle)
                .text(if shown.dirty && !pending {
                    "Discard changes"
                } else {
                    "Hide note"
                }),
        );
        if !shown.value.is_empty() && !pending {
            actions = actions.child(
                el("button")
                    .id("copy-note")
                    .attr("type", "button")
                    .class("secondary-button")
                    .on_click(Msg::Item(ItemMsg::CopyShownNote(serial)))
                    .text("Copy note"),
            );
        }
        if shown.dirty {
            actions = actions.child(
                el("button")
                    .id("save-note")
                    .attr("type", "button")
                    .class("primary-button")
                    .attr_if("disabled", "", pending)
                    .on_click(Msg::Workflow(WorkflowMsg::SaveNote(serial)))
                    .text(if pending { "Saving…" } else { "Save note" }),
            );
        }
        panel.child(actions)
    }

    pub(super) fn login_card(&self) -> Vec<El<Msg>> {
        let Some(i) = self.list.selected else {
            return vec![
                el("div")
                    .class("select-entry state-panel")
                    .child(brand_mark("empty-brand size-lg"))
                    .child(el("h2").text("Select an item"))
                    .child(el("p").text("Its details will appear here.")),
            ];
        };
        let login = &self.logins[i];
        let mut meta = el("div").class("login-meta").child(match login.kind {
            backend::RecordKind::Login if login.site.is_empty() => el("button")
                .id("add-website")
                .attr("type", "button")
                .class("text-button")
                .on_click(Msg::BeginEdit(Some(i)))
                .text("Add website"),
            backend::RecordKind::Login => el("bdi").text(vault_text(&login.site)),
            kind => el("span").text(kind.label()),
        });
        if let Some(folder) = &login.folder {
            let collection = match folder {
                Destination::Named(name) => Collection::Folder(name),
                Destination::Stored(folder) => Collection::Stored(folder.clone()),
            };
            meta = meta.child(
                el("button")
                    .attr("type", "button")
                    .id("open-login-folder")
                    .class("login-folder")
                    .on_click(Msg::Collection(collection))
                    .child(icon("folder", 12, 1.8))
                    .child(el("bdi").text(vault_text(folder.label()))),
            );
        }
        if login.needs_work {
            meta = meta.child(
                el("span")
                    .class("issue-chip")
                    .child(icon("alert", 11, 1.8))
                    .text(super::security::issue_label(login.options.as_deref())),
            );
        }
        for (index, tag) in login.tags.iter().enumerate() {
            meta = meta.child(
                el("button")
                    .id(&format!("tag-{index}"))
                    .attr("type", "button")
                    .attr("title", "Show items with this tag")
                    .class("tag-chip")
                    .style("max-width:100%;overflow-wrap:anywhere")
                    .on_click(Msg::Collection(Collection::Tag(tag.clone())))
                    .child(el("bdi").text(vault_text(tag))),
            );
        }
        let favourite = login.favourite;
        let title_row = el("div")
            .class("login-title-row")
            .child(widgets::entry_avatar(login, true))
            .child(
                el("div")
                    .child(el("h2").child(el("bdi").text(vault_text(&login.title))))
                    .child(meta),
            )
            .child(
                el("div")
                    .class("login-title-actions")
                    .child(
                        el("button")
                            .id("toggle-favourite")
                            .attr("type", "button")
                            .class("card-favourite")
                            .class_if("active", favourite)
                            .attr(
                                "aria-label",
                                if favourite {
                                    "Remove from favourites"
                                } else {
                                    "Add to favourites"
                                },
                            )
                            .attr(
                                "title",
                                if favourite {
                                    "Remove from favourites"
                                } else {
                                    "Add to favourites"
                                },
                            )
                            .attr("aria-pressed", if favourite { "true" } else { "false" })
                            .attr_if("disabled", "", !self.store.allows_bulk_and_favourite())
                            .on_click(Msg::ToggleFavourite(i))
                            .child(icon(
                                if favourite { "star-filled" } else { "star" },
                                17,
                                1.8,
                            )),
                    )
                    .children(
                        (!matches!(&login.payload, ItemPayload::Stored { .. })
                            || self.store.can_add_items())
                        .then(|| {
                            el("button")
                                .class("more-button")
                                .id(if matches!(&login.payload, ItemPayload::Stored { .. }) {
                                    "edit-item"
                                } else {
                                    "edit-login"
                                })
                                .on_click(if login.kind == backend::RecordKind::Login {
                                    Msg::BeginEdit(Some(i))
                                } else {
                                    Msg::Workflow(WorkflowMsg::OpenTypedEdit(i))
                                })
                                .attr(
                                    "aria-label",
                                    if login.kind == backend::RecordKind::Login {
                                        "Edit login"
                                    } else {
                                        "Edit item"
                                    },
                                )
                                .attr(
                                    "title",
                                    if login.kind == backend::RecordKind::Login {
                                        "Edit login"
                                    } else {
                                        "Edit item"
                                    },
                                )
                                .child(icon("pencil", 17, 1.8))
                        }),
                    )
                    .children(self.store.allows_bulk_and_favourite().then(|| {
                        el("button")
                            .id(item_actions::MORE_ID)
                            .attr("type", "button")
                            .class("more-button")
                            .attr("aria-label", "More actions")
                            .attr("title", "More actions")
                            .attr("aria-haspopup", "menu")
                            .attr(
                                "aria-expanded",
                                &self
                                    .account_menu
                                    .is_some_and(|menu| menu.request.is_none())
                                    .to_string(),
                            )
                            .on_click(Msg::Item(ItemMsg::More(i)))
                            .child(icon("more", 17, 1.8))
                    })),
            );

        let can_release = self.store.allows_secret_release();
        let copy_row = |id: &str, label: &'static str, glyph, value: &str, copy: Msg, available| {
            let action = format!("Copy {}", label.to_lowercase());
            el("div")
                .key(id)
                .class("credential-row")
                .child(
                    el("div")
                        .class("credential-label")
                        .child(icon(glyph, 16, 1.8))
                        .child(el("span").text(label)),
                )
                .child(
                    el("code")
                        .class_if("concealed", id == "password" && available)
                        .child(el("bdi").text(vault_text(value))),
                )
                .child(
                    el("button")
                        .id(&format!("copy-{id}"))
                        .attr("type", "button")
                        .class("credential-button")
                        .attr("aria-label", &action)
                        .attr("title", &action)
                        .attr_if("disabled", "", !can_release || !available)
                        .on_click(copy)
                        .child(icon("copy", 15, 1.8)),
                )
        };

        let secret_row = |id: &str, label: &str, glyph, field: SecretField, available| {
            let revealed = self.revealed_secret_for(i, field);
            let display = match revealed {
                Some(text) => text,
                None if available => "••••••••••••",
                None if field == SecretField::Password => "No password saved",
                None => "Not saved",
            };
            let reveal_label = if revealed.is_some() {
                format!("Hide {}", label.to_lowercase())
            } else {
                format!("Reveal {}", label.to_lowercase())
            };
            let copy_label = format!("Copy {}", label.to_lowercase());
            let copy_msg = if field == SecretField::Password {
                Msg::CopyPassword(i)
            } else {
                Msg::Workflow(WorkflowMsg::CopyField(i, field))
            };
            el("div")
                .key(id)
                .class("credential-row")
                .child(
                    el("div")
                        .class("credential-label")
                        .child(icon(glyph, 16, 1.8))
                        .child(el("span").text(label)),
                )
                .child(
                    el("code")
                        .id(&format!("value-{id}"))
                        .class_if("concealed", available && revealed.is_none())
                        .child(el("bdi").text(vault_text(display))),
                )
                .child(
                    el("div")
                        .class("workflow-actions")
                        .child(
                            el("button")
                                .id(&format!("reveal-{id}"))
                                .attr("type", "button")
                                .class("credential-button")
                                .attr("aria-label", &reveal_label)
                                .attr("title", &reveal_label)
                                .attr_if("disabled", "", !can_release || !available)
                                .on_click(Msg::Workflow(WorkflowMsg::RevealField(i, field)))
                                .child(icon(
                                    if revealed.is_some() { "eye-off" } else { "eye" },
                                    15,
                                    1.8,
                                )),
                        )
                        .child(
                            el("button")
                                .id(&format!("copy-{id}"))
                                .attr("type", "button")
                                .class("credential-button")
                                .attr("aria-label", &copy_label)
                                .attr("title", &copy_label)
                                .attr_if("disabled", "", !can_release || !available)
                                .on_click(copy_msg)
                                .child(icon("copy", 15, 1.8)),
                        ),
                )
        };

        let plain_row = |id: &str, label: &str, glyph, value: &str| {
            el("div")
                .key(id)
                .class("credential-row")
                .child(
                    el("div")
                        .class("credential-label")
                        .child(icon(glyph, 16, 1.8))
                        .child(el("span").text(label)),
                )
                .child(el("code").child(el("bdi").text(if value.is_empty() {
                    "Not saved".into()
                } else {
                    vault_text(value)
                })))
        };

        let copied_row = |id: &str, label: &str, glyph, value: &str, field: Plain| {
            let copy = format!("Copy {}", label.to_lowercase());
            plain_row(id, label, glyph, value).children((!value.is_empty()).then(|| {
                el("button")
                    .id(&format!("copy-{id}"))
                    .attr("type", "button")
                    .class("credential-button")
                    .attr("aria-label", &copy)
                    .attr("title", &copy)
                    .attr_if("disabled", "", !can_release)
                    .on_click(Msg::Item(ItemMsg::Copy(i, field)))
                    .child(icon("copy", 15, 1.8))
            }))
        };

        let credentials = match &login.payload {
            ItemPayload::Stored { fields, .. } => el("section")
                .class("credentials-panel login-credentials")
                .attr("aria-label", "Saved item details")
                .children(fields.iter().enumerate().map(|(index, field)| {
                    let id = format!("item-field-{index}");
                    let label = vault_text(&field.label);
                    if field.slot.is_some() {
                        secret_row(&id, &label, "lock", SecretField::CustomField(index), true)
                    } else {
                        copied_row(&id, &label, "file-text", &field.value, Plain::Stored(index))
                    }
                })),
            ItemPayload::Login => el("section")
                .class("credentials-panel login-credentials")
                .attr("aria-label", "Login details")
                .child(copy_row(
                    "username",
                    "Username",
                    "user",
                    if login.username.is_empty() {
                        "No username saved"
                    } else {
                        &login.username
                    },
                    Msg::CopyUsername(i),
                    !login.username.is_empty(),
                ))
                .children(
                    login
                        .options
                        .as_ref()
                        .filter(|o| !o.email.is_empty())
                        .map(|o| {
                            copied_row(
                                "login-email-detail",
                                "Email",
                                "mail",
                                &o.email,
                                Plain::Email,
                            )
                        }),
                )
                .child(secret_row(
                    "password",
                    "Password",
                    "key",
                    SecretField::Password,
                    login.has_password,
                ))
                .children(
                    (self.store.connected.data.is_some()
                        && login.options.as_ref().is_some_and(|o| o.has_totp))
                    .then(|| self.code_row(i)),
                )
                .child(copy_row(
                    "website",
                    "Website",
                    "globe",
                    if login.site.is_empty() {
                        "No website saved"
                    } else {
                        &login.site
                    },
                    Msg::CopyWebsite(i),
                    !login.site.is_empty(),
                ))
                .children(
                    login
                        .options
                        .iter()
                        .flat_map(|o| o.websites.lines())
                        .enumerate()
                        .map(|(index, url)| {
                            copied_row(
                                &format!("login-website-{index}"),
                                "Additional website",
                                "globe",
                                url,
                                Plain::Website(index),
                            )
                        }),
                )
                .children(login.options.iter().flat_map(|o| {
                    [
                        (
                            "login-recovery-email",
                            "Recovery email",
                            "mail",
                            &o.recovery_email,
                            Plain::RecoveryEmail,
                        ),
                        (
                            "login-recovery-phone",
                            "Recovery phone",
                            "phone",
                            &o.recovery_phone,
                            Plain::RecoveryPhone,
                        ),
                    ]
                    .into_iter()
                    .filter(|row| !row.3.is_empty())
                    .map(|(id, label, glyph, value, field)| {
                        copied_row(id, label, glyph, value, field)
                    })
                }))
                .children(login.options.as_ref().and_then(|o| {
                    if o.recovery_not_applicable {
                        return Some(plain_row(
                            "login-recovery",
                            "Recovery",
                            "shield",
                            "This site has no recovery options",
                        ));
                    }
                    let reviewed = o.backup_code_count > 0
                        || !o.recovery_email.is_empty()
                        || !o.recovery_phone.is_empty();
                    (!reviewed && self.store.connected.data.is_some()).then(|| {
                        plain_row("login-recovery", "Recovery", "shield", "Not reviewed").children(
                            (!self.fixes_recovery()).then(|| {
                                el("button")
                                    .id("no-recovery-options")
                                    .attr("type", "button")
                                    .class("text-button")
                                    .attr_if("disabled", "", self.store.mutation_blocked())
                                    .on_click(Msg::Item(ItemMsg::NoRecovery(i)))
                                    .text("No recovery options")
                            }),
                        )
                    })
                }))
                .children(
                    login
                        .options
                        .as_ref()
                        .filter(|o| o.matching == backend::WebsiteMatch::Never)
                        .map(|_| {
                            plain_row(
                                "login-filling",
                                "Browser filling",
                                "browser",
                                "Off for this login",
                            )
                        }),
                )
                .children(
                    login
                        .options
                        .as_ref()
                        .filter(|o| o.backup_code_count > 0)
                        .map(|_| {
                            secret_row(
                                "login-backup",
                                "Backup codes",
                                "key",
                                SecretField::BackupCodes,
                                true,
                            )
                        }),
                )
                .children(
                    login
                        .options
                        .iter()
                        .flat_map(|o| o.custom.iter())
                        .enumerate()
                        .map(|(index, field)| {
                            let id = format!("login-custom-{index}");
                            let label = vault_text(&field.label);
                            if field.hidden {
                                secret_row(
                                    &id,
                                    &label,
                                    "lock",
                                    SecretField::CustomField(index),
                                    field.kept_from.is_some() || !field.value.is_empty(),
                                )
                            } else {
                                copied_row(
                                    &id,
                                    &label,
                                    "file-text",
                                    field.value.expose(),
                                    Plain::Custom(index),
                                )
                            }
                        }),
                )
                .child({
                    let mut actions = el("div").class("workflow-actions");
                    if !login.site.is_empty() {
                        actions = actions.child(
                            el("button")
                                .id("open-website")
                                .attr("type", "button")
                                .class("secondary-button")
                                .on_click(Msg::Item(ItemMsg::OpenSite(i)))
                                .child(icon("globe", 15, 1.8))
                                .text("Open site"),
                        );
                    }
                    actions
                }),
            ItemPayload::Identity {
                full_name,
                email,
                phone,
                address,
                company,
            } => el("section")
                .class("credentials-panel login-credentials")
                .attr("aria-label", "Identity details")
                .child(plain_row("id-name", "Full name", "user", full_name))
                .child(plain_row("id-email", "Email", "user", email))
                .child(plain_row("id-phone", "Phone", "user", phone))
                .child(plain_row("id-company", "Company", "folder", company))
                .child(plain_row("id-address", "Address", "globe", address)),
            ItemPayload::Card {
                holder,
                brand,
                last4,
                expiry_month,
                expiry_year,
                has_number,
                has_cvv,
            } => {
                let expiry = if expiry_year.is_empty() {
                    expiry_month.clone()
                } else {
                    format!("{expiry_month}/{expiry_year}")
                };
                let summary = if last4.is_empty() {
                    brand.clone()
                } else {
                    format!("{brand} ending in {last4}")
                };
                el("section")
                    .class("credentials-panel login-credentials")
                    .attr("aria-label", "Card details")
                    .child(plain_row("card-holder", "Cardholder", "user", holder))
                    .child(plain_row("card-brand", "Card", "key", &summary))
                    .child(plain_row("card-expiry", "Expiry", "key", &expiry))
                    .child(secret_row(
                        "card-number",
                        "Card number",
                        "key",
                        SecretField::CardNumber,
                        *has_number,
                    ))
                    .child(secret_row(
                        "card-cvv",
                        "Security code",
                        "lock",
                        SecretField::CardCvv,
                        *has_cvv,
                    ))
            }
            ItemPayload::Wifi {
                ssid,
                security,
                has_passphrase,
            } => el("section")
                .class("credentials-panel login-credentials")
                .attr("aria-label", "Wi-Fi details")
                .child(plain_row("wifi-ssid", "Network name", "globe", ssid))
                .child(plain_row("wifi-security", "Security", "shield", security))
                .child(secret_row(
                    "wifi-passphrase",
                    "Passphrase",
                    "key",
                    SecretField::WifiPassphrase,
                    *has_passphrase,
                )),
            ItemPayload::SshKey {
                key_type,
                public_key,
                fingerprint,
                has_private_key,
                has_passphrase,
            } => el("section")
                .class("credentials-panel login-credentials")
                .attr("aria-label", "SSH key details")
                .child(plain_row("ssh-type", "Key type", "file-key", key_type))
                .child(plain_row("ssh-public", "Public key", "key", public_key))
                .child(plain_row(
                    "ssh-fingerprint",
                    "Fingerprint",
                    "shield",
                    fingerprint,
                ))
                .child(secret_row(
                    "ssh-private",
                    "Private key",
                    "lock",
                    SecretField::SshPrivateKey,
                    *has_private_key,
                ))
                .child(secret_row(
                    "ssh-passphrase",
                    "Passphrase",
                    "key",
                    SecretField::SshPassphrase,
                    *has_passphrase,
                )),
            ItemPayload::SoftwareLicense {
                product,
                registered_email,
                expiry,
                has_license_key,
            } => el("section")
                .class("credentials-panel login-credentials")
                .attr("aria-label", "Software license details")
                .child(plain_row("lic-product", "Product", "folder", product))
                .child(plain_row(
                    "lic-email",
                    "Registered email",
                    "user",
                    registered_email,
                ))
                .child(plain_row("lic-expiry", "Renewal or expiry", "key", expiry))
                .child(secret_row(
                    "lic-key",
                    "License key",
                    "key",
                    SecretField::LicenseKey,
                    *has_license_key,
                )),
            ItemPayload::CustomRecord { category, fields } => {
                let mut panel = el("section")
                    .class("credentials-panel login-credentials")
                    .attr("aria-label", "Custom record details")
                    .child(plain_row("custom-category", "Category", "folder", category));
                for (idx, field) in fields.iter().enumerate() {
                    if field.sensitive {
                        panel = panel.child(secret_row(
                            &format!("custom-field-{idx}"),
                            "Secret field",
                            "lock",
                            SecretField::CustomField(idx),
                            true,
                        ));
                    } else {
                        panel = panel.child(
                            el("div")
                                .key(format!("custom-field-{idx}"))
                                .class("credential-row")
                                .child(
                                    el("div")
                                        .class("credential-label")
                                        .child(el("span").text(vault_text(&field.label))),
                                )
                                .child(el("code").child(el("bdi").text(vault_text(&field.value)))),
                        );
                    }
                }
                panel
            }
            ItemPayload::SecureNote { .. } if self.store.backed_by_vault() => {
                self.note_text_panel(i)
            }
            ItemPayload::SecureNote { locked, body } => {
                let mut panel = el("section")
                    .class("credentials-panel login-credentials")
                    .attr("aria-label", "Secure note")
                    .child(
                        el("div").class("workflow-actions").child(
                            el("button")
                                .id("toggle-note-lock")
                                .attr("type", "button")
                                .class("secondary-button")
                                .on_click(Msg::Workflow(WorkflowMsg::ToggleNoteLock(i)))
                                .child(icon("lock", 15, 1.8))
                                .text(if *locked { "Unlock note" } else { "Lock note" }),
                        ),
                    );
                if *locked {
                    panel = panel.child(secret_row(
                        "secure-note-body",
                        "Locked note body",
                        "lock",
                        SecretField::SecureNoteBody,
                        true,
                    ));
                } else {
                    panel = panel.child(
                        el("p")
                            .id("secure-note-plain")
                            .class("item-notes")
                            .attr("dir", "auto")
                            .text(if body.is_empty() {
                                "No note body saved.".into()
                            } else {
                                vault_text(body)
                            }),
                    );
                }
                panel
            }
            ItemPayload::Document {
                description,
                attachments,
            } => {
                let mut panel = el("section")
                    .class("credentials-panel login-credentials")
                    .attr("aria-label", "Document attachments")
                    .child(plain_row(
                        "doc-description",
                        "Description",
                        "folder",
                        description,
                    ));
                for att in attachments {
                    panel = panel.child(
                        el("div")
                            .key(att.id.clone())
                            .class("workflow-row")
                            .child(
                                el("div")
                                    .class("workflow-row-main")
                                    .child(el("strong").text(vault_text(&att.file_name)))
                                    .child(el("small").text(format!(
                                        "{} bytes, {}",
                                        att.size_bytes,
                                        vault_text(&att.mime)
                                    ))),
                            )
                            .child(
                                el("button")
                                    .id(&format!("remove-att-{}", att.id))
                                    .attr("type", "button")
                                    .class("text-button")
                                    .on_click(Msg::Workflow(WorkflowMsg::RemoveAttachment(
                                        i,
                                        att.id.clone(),
                                    )))
                                    .text("Remove"),
                            ),
                    );
                }
                panel.child(
                    el("div").class("workflow-actions").child(
                        el("button")
                            .id("add-sample-attachment")
                            .attr("type", "button")
                            .class("secondary-button")
                            .on_click(Msg::Workflow(WorkflowMsg::AddAttachment(
                                i,
                                "attachment.pdf".into(),
                                4096,
                                "application/pdf".into(),
                            )))
                            .text("Add attachment"),
                    ),
                )
            }
        };

        let status = el("div")
            .class("copy-status")
            .attr("role", "status")
            .attr("aria-live", "polite")
            .text(self.copy.notice.unwrap_or_default());
        let notes = el("section")
            .class("details-section")
            .child(
                el("div")
                    .class("section-heading")
                    .child(el("h3").text("Notes"))
                    .children((!login.notes.is_empty() && can_release).then(|| {
                        el("button")
                            .id("copy-notes")
                            .attr("type", "button")
                            .class("credential-button")
                            .attr("aria-label", "Copy notes")
                            .attr("title", "Copy notes")
                            .on_click(Msg::Item(ItemMsg::Copy(i, Plain::Notes)))
                            .child(icon("copy", 15, 1.8))
                    })),
            )
            .child(el("p").class("item-notes").attr("dir", "auto").text(
                if login.notes.is_empty() {
                    "No notes saved for this account.".into()
                } else {
                    vault_text(&login.notes)
                },
            ));

        let mut cards = vec![title_row.key(format!("title-{i}"))];
        cards.extend(self.security_fix(i));
        cards.push(credentials.key(format!("credentials-{i}")));
        if let ItemPayload::Stored {
            kind: backend::RecordKind::Document,
            attachments,
            ..
        } = &login.payload
        {
            cards.push(self.document_files(i, attachments));
        }
        if cfg!(windows)
            && self.store.backed_by_vault()
            && self.store.allows_secret_release()
            && login.kind == backend::RecordKind::Login
            && login.has_password
            && !self.workflows.presence.active()
        {
            cards.push(
                el("button")
                    .key("auto-type")
                    .id("auto-type")
                    .attr("type", "button")
                    .class("secondary-button")
                    .on_click(Msg::Workflow(WorkflowMsg::AutoType(i)))
                    .text("Auto-type login"),
            );
        }
        if let Some((_, key, due, _)) = &self.store.typing
            && *key == i
        {
            let seconds = due
                .saturating_duration_since(std::time::Instant::now())
                .as_secs_f32()
                .ceil() as u32;
            let message = if seconds == 0 {
                "Waiting for the target window.".into()
            } else {
                format!("Switch to the target field. Sesame will type in {seconds} s.")
            };
            cards.push(
                el("div")
                    .key("presence-prompt")
                    .class("presence-prompt")
                    .child(el("strong").attr("role", "status").text(message))
                    .child(
                        el("button")
                            .id("presence-cancel")
                            .attr("type", "button")
                            .class("secondary-button")
                            .on_click(Msg::Workflow(WorkflowMsg::CancelPresence))
                            .text("Cancel auto-type"),
                    ),
            );
        } else if self.workflows.presence.active() && self.workflows.presence.key == i {
            let auto_type = self.workflows.presence.kind == Some(backend::ReleaseKind::AutoType);
            let mut prompt = el("div")
                .key("presence-prompt")
                .id("presence-prompt")
                .class("presence-prompt")
                .child(el("strong").text(if auto_type{"Confirm your master password. In four seconds, Sesame will type this login into the focused window."}else{"Confirm your master password to continue"}))
                .child(
                    el("div")
                        .class("workflow-form-row")
                        .child(
                            el("input")
                                .id("presence-proof")
                                .attr("type", "password")
                                .attr("placeholder", "Master password")
                                .attr("aria-label", "Master password for verification")
                                .secret_value(&self.workflows.presence.proof)
                                .on_secret_input(|s| Msg::Workflow(WorkflowMsg::PresenceProof(s))),
                        )
                        .child(
                            el("button")
                                .id("presence-submit")
                                .attr("type", "button")
                                .class("primary-button")
                                .on_click(Msg::Workflow(WorkflowMsg::SubmitPresence))
                                .text(if auto_type{"Start countdown"}else{"Verify"}),
                        )
                        .child(
                            el("button")
                                .id("presence-cancel")
                                .attr("type", "button")
                                .class("text-button")
                                .on_click(Msg::Workflow(WorkflowMsg::CancelPresence))
                                .text("Cancel"),
                        ),
                );
            if let Some(err) = &self.workflows.presence.error {
                prompt = prompt.child(el("p").class("error-message").text(err.to_string()));
            }
            cards.push(prompt);
        }
        cards.extend(self.pending_changes(pending_changes::Place::Item));
        cards.extend(self.login_check_card(i));
        cards.push(status.key("copy-status"));
        if let Some(err) = self.integrations.about.link_error {
            cards.push(
                el("p")
                    .key("detail-link-error")
                    .id("detail-link-error")
                    .class("workflow-notice danger")
                    .attr("role", "alert")
                    .text(err),
            );
        }
        if login.kind == backend::RecordKind::Login || !login.notes.is_empty() {
            cards.push(notes.key("notes"));
        }
        let imported = self.imported_fields(i);
        if !imported.is_empty() {
            cards.push(
                el("section")
                    .key("imported-fields")
                    .id("imported-fields")
                    .class("credentials-panel login-credentials")
                    .attr("aria-label", "Imported fields")
                    .child(
                        el("div")
                            .class("section-heading")
                            .child(el("h3").text("Imported fields")),
                    )
                    .children(imported.iter().enumerate().map(|(index, field)| {
                        let id = format!("imported-{index}");
                        let label = vault_text(&field.label);
                        if field.secret {
                            secret_row(&id, &label, "lock", SecretField::Imported(index), true)
                        } else {
                            copied_row(
                                &id,
                                &label,
                                "file-text",
                                &field.value,
                                Plain::Imported(index),
                            )
                        }
                    })),
            );
        }
        cards.extend(self.item_activity(i));
        cards
    }
}

#[derive(Default)]
pub(super) struct CopyFeedback {
    serial: u64,
    pending: Option<&'static str>,
    activity: Option<(backend::ActivityKind, String, &'static str)>,
    pub(super) used: Option<(usize, backend::UseKind)>,
    notice: Option<&'static str>,
    timer: Option<latticeui::ui::TimerId>,
}

impl CopyFeedback {
    pub(super) fn status(&self) -> Option<El<Msg>> {
        self.notice.map(|message| {
            el("p")
                .id("utility-copy-feedback")
                .class("utility-feedback")
                .attr("role", "status")
                .text(message)
        })
    }

    pub(super) fn begin(&mut self, label: &'static str) {
        self.serial = self.serial.wrapping_add(1);
        self.pending = Some(label);
        self.activity = None;
        self.used = None;
    }

    pub(super) fn begin_totp(&mut self, issuer: String) {
        self.begin("Authenticator code copied");
        self.record_on_success(backend::ActivityKind::TotpCopied, issuer, "Copied");
    }

    pub(super) fn record_on_success(
        &mut self,
        kind: backend::ActivityKind,
        title: String,
        detail: &'static str,
    ) {
        self.activity = Some((kind, title, detail));
    }

    pub(super) fn result(&self, success: bool) -> Option<Msg> {
        self.pending.map(|_| Msg::CopyResult(self.serial, success))
    }

    pub(super) fn finish(
        &mut self,
        id: u64,
        success: bool,
        cx: &mut Context<Msg>,
        workflows: &mut workflows::Workflows,
    ) -> Option<(usize, backend::UseKind)> {
        if id != self.serial {
            return None;
        }
        let label = self.pending.take()?;
        let used = self.used.take().filter(|_| success);
        if let Some((kind, title, detail)) = self.activity.take()
            && success
        {
            workflows.log_activity(kind, &title, detail);
        }
        if let Ok(timer) = cx.after(std::time::Duration::from_secs(3), Msg::ClearCopy(id)) {
            self.timer = Some(timer);
            self.notice = Some(if success {
                label
            } else {
                "Couldn't copy. Try again."
            });
        }
        used
    }

    pub(super) fn expire(&mut self, id: u64, cx: &mut Context<Msg>) {
        if id == self.serial {
            self.clear(cx);
        }
    }

    pub(super) fn clear(&mut self, cx: &mut Context<Msg>) {
        if let Some(timer) = self.timer.take() {
            cx.cancel(timer);
        }
        self.pending = None;
        self.activity = None;
        self.used = None;
        self.notice = None;
    }
}

impl Desktop {
    fn document_files(&self, index: usize, files: &[backend::AttachmentMeta]) -> El<Msg> {
        use crate::connected::{DocumentAction as File, ServiceAction as Action};
        let s = &self.store.connected;
        let mut section = el("section")
            .key("document-files")
            .class("details-section")
            .child(
                el("div")
                    .class("section-heading")
                    .child(el("h3").text("Attachments"))
                    .child(
                        s.button(
                            "attachment-add",
                            "Attach file",
                            "secondary-button",
                            Action::File(index, File::Attach),
                        )
                        .attr_if(
                            "disabled",
                            "",
                            s.writing || files.len() >= 5,
                        ),
                    ),
            )
            .child(s.status(self.store.refresh_required));
        if files.is_empty() {
            section = section.child(
                el("p")
                    .class("item-notes")
                    .text("Add up to five files, each up to 5 MB."),
            );
        }
        for (i, file) in files.iter().enumerate() {
            section = section.child(
                el("div")
                    .key(i)
                    .class("workflow-row")
                    .child(
                        el("div")
                            .class("workflow-row-main")
                            .child(el("strong").text(vault_text(&file.file_name)))
                            .child(
                                el("small").text(format!("{} KB", file.size_bytes.div_ceil(1024))),
                            ),
                    )
                    .child(s.button(
                        &format!("attachment-save-{i}"),
                        "Save as…",
                        "text-button",
                        Action::File(index, File::Save(i)),
                    ))
                    .child(s.button(
                        &format!("attachment-remove-{i}"),
                        "Remove",
                        "text-button",
                        Action::File(index, File::Remove(i)),
                    )),
            );
        }
        if let Some((i, action)) = s.file
            && i == index
        {
            let (prompt, button) = match action {
                File::Attach => (
                    "Choose a file to store in this document.".into(),
                    "Choose file",
                ),
                File::Save(n) => (
                    format!(
                        "Save an unencrypted copy of {}?",
                        vault_text(&files[n].file_name)
                    ),
                    "Choose destination",
                ),
                File::Remove(n) => (
                    format!(
                        "Remove {} from this document?",
                        vault_text(&files[n].file_name)
                    ),
                    "Remove file",
                ),
            };
            section = section.child(
                el("div")
                    .class("presence-prompt")
                    .child(el("strong").text(prompt))
                    .child(
                        el("div")
                            .class("workflow-form-row")
                            .child(s.proof_input("file-proof", "Master password"))
                            .child(s.button(
                                "file-confirm",
                                button,
                                "primary-button",
                                Action::ConfirmFile(index),
                            ))
                            .child(s.button(
                                "file-cancel",
                                "Cancel",
                                "text-button",
                                Action::Cancel,
                            )),
                    ),
            );
        }
        section
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use latticeui::platform::{App, ClipboardRequest};
    use latticeui::view::Action;
    use std::time::Duration;

    type Test = Runtime<Desktop, latticeui::layout::FixedAdvance>;

    fn preview(model: Desktop) -> Test {
        Application::new(model).into_runtime(
            stylist(Stylesheet::parse(""), 1000., 760., false),
            latticeui::layout::FixedAdvance,
        )
    }

    fn detail() -> Test {
        preview(Desktop::scene(false, true, "detail"))
    }

    fn click(rt: &mut Test, id: &str) {
        let node = input::node(rt, id).unwrap();
        rt.apply(vec![Action::Click(node)]);
    }

    fn publish(rt: &Test, success: bool) {
        let result = rt.program.copy.result(success).unwrap();
        rt.sender().send(result).unwrap();
    }

    struct Forgets(std::rc::Rc<std::cell::Cell<usize>>);

    impl latticeui::layout::TextMeasure for Forgets {
        fn measure(
            &mut self,
            text: &str,
            style: &latticeui::style::computed::ComputedStyle,
            width: Option<f32>,
        ) -> (f32, f32) {
            latticeui::layout::FixedAdvance.measure(text, style, width)
        }

        fn forget(&mut self) {
            self.0.set(self.0.get() + 1);
        }
    }

    #[test]
    fn hiding_a_password_forgets_the_text_that_was_drawn() {
        let forgets = std::rc::Rc::new(std::cell::Cell::new(0));
        let mut rt = Application::new(Desktop::scene(false, true, "detail")).into_runtime(
            stylist(Stylesheet::parse(""), 1000., 760., false),
            Forgets(forgets.clone()),
        );
        let click = |rt: &mut Runtime<Desktop, Forgets>| {
            let node = input::node(rt, "reveal-password").unwrap();
            rt.apply(vec![Action::Click(node)]);
        };
        click(&mut rt);
        assert!(!rt.program.workflows.revealed.value.is_empty());
        let shown = forgets.get();
        click(&mut rt);
        assert!(rt.program.workflows.revealed.value.is_empty());
        assert_eq!(forgets.get(), shown + 1);
        click(&mut rt);
        let shown = forgets.get();
        rt.advance(crate::workflows::REVEAL_TIMEOUT);
        assert!(rt.program.workflows.revealed.value.is_empty());
        assert_eq!(forgets.get(), shown + 1);
    }

    #[test]
    fn copy_feedback_waits_for_publication_and_rejects_stale_results() {
        let mut rt = detail();
        click(&mut rt, "copy-username");
        assert!(matches!(
            rt.clipboard().as_slice(),
            [ClipboardRequest::Copy {
                sensitive: false,
                ..
            }]
        ));
        assert!(rt.program.copy.notice.is_none());
        publish(&rt, false);
        rt.advance(Duration::ZERO);
        assert_eq!(rt.program.copy.notice, Some("Couldn't copy. Try again."));
        let old = rt.program.copy.serial;
        rt.advance(Duration::from_secs(2));
        click(&mut rt, "copy-password");
        assert!(
            matches!(rt.clipboard().as_slice(), [ClipboardRequest::Copy {sensitive:true,clear_after:Some(d),..}] if *d == Duration::from_secs(30))
        );
        let sender = rt.sender();
        sender.send(Msg::CopyResult(old, true)).unwrap();
        rt.advance(Duration::ZERO);
        assert!(rt.program.copy.notice.is_none());
        publish(&rt, true);
        sender.send(Msg::ClearCopy(old)).unwrap();
        rt.advance(Duration::ZERO);
        rt.advance(Duration::from_secs(1));
        assert_eq!(rt.program.copy.notice, Some("Password copied"));
        rt.advance(Duration::from_secs(2));
        assert!(rt.program.copy.notice.is_none());
    }

    #[test]
    fn opening_the_folder_keeps_search_and_discards_a_late_result() {
        let mut rt = detail();
        let folder = rt.program.folder(1).unwrap().to_string();
        rt.program.list.query = "goo".into();
        click(&mut rt, "copy-website");
        assert_eq!(rt.clipboard().len(), 1);
        publish(&rt, true);
        click(&mut rt, "open-login-folder");
        rt.advance(Duration::ZERO);
        let model = &rt.program;
        assert!(model.copy.notice.is_none());
        assert_eq!(model.query(), "goo");
        assert_eq!(model.list.collection.label(), folder);
        assert_eq!(model.shown_indices(), &[1]);
    }

    #[test]
    fn missing_website_has_no_export_action() {
        let mut model = Desktop::scene(false, true, "detail");
        model.list.selected = model.logins.iter().position(|login| login.site.is_empty());
        let mut rt = preview(model);
        let node = input::node(&rt, "copy-website").unwrap();
        assert!(
            rt.view()
                .doc
                .element(node)
                .unwrap()
                .get_attr("disabled")
                .is_some()
        );
        click(&mut rt, "copy-website");
        assert!(rt.clipboard().is_empty());
    }

    #[test]
    fn website_copy_needs_an_active_detail_and_feedback_cannot_cross_lock() {
        let mut rt = detail();
        let site = rt.program.logins[1].site.clone();
        let sender = rt.sender();
        sender.send(Msg::CopyWebsite(1)).unwrap();
        rt.advance(Duration::ZERO);
        assert!(rt.clipboard().is_empty());
        click(&mut rt, "copy-website");
        assert!(
            matches!(rt.clipboard().as_slice(), [ClipboardRequest::Copy {text, sensitive:false,clear_after:None}] if text.expose()==site)
        );
        publish(&rt, true);
        rt.advance(Duration::ZERO);
        assert_eq!(rt.program.copy.notice, Some("Website copied"));
        click(&mut rt, "copy-password");
        sender.send(Msg::Lock).unwrap();
        publish(&rt, true);
        rt.advance(Duration::ZERO);
        assert!(rt.program.page.is_none());
        assert!(rt.clipboard().is_empty());
        assert!(rt.program.copy.notice.is_none());
    }
}
