use super::*;
use crate::backend::RecordKind;
use crate::shell::opening_panel;
use crate::workflows::{SetupStage, WorkflowMsg};

fn setup_lock_button() -> El<Msg> {
    el("button")
        .id("setup-interrupt-recovery")
        .attr("type", "button")
        .class("text-button unlock-alternative")
        .on_click(Msg::Workflow(WorkflowMsg::SetupInterruptRecovery))
        .text("Lock and finish later")
}

fn note_tags(form: &workflows::TypedCreateForm, pending: bool) -> El<Msg> {
    el("label").child(el("span").text("Tags")).child(
        el("input")
            .id("typed-tags")
            .attr("type", "text")
            .attr("placeholder", "Separate tags with commas")
            .attr_if("disabled", "", pending)
            .attr("value", &form.extra)
            .on_input(|v| Msg::Workflow(WorkflowMsg::TypedExtra(v))),
    )
}

fn welcome_card() -> El<Msg> {
    let step = |mark, text: &str| {
        el("li")
            .child(icon(mark, 17, 1.8))
            .child(el("span").text(text))
    };
    el("section")
        .class("unlock-card")
        .attr("aria-labelledby", "welcome-heading")
        .child(el("h1").id("welcome-heading").text("Welcome to Sesame"))
        .child(el("p").text(
            "Your passwords stay in an encrypted vault on this computer unless you turn on Sync.",
        ))
        .child(
            el("ul")
                .class("welcome-steps")
                .child(step("vault", "Choose a master password."))
                .child(step("file-key", "Save your recovery kit."))
                .child(step("key", "Set a PIN if you want one.")),
        )
        .child(
            el("button")
                .id("setup-start")
                .attr("type", "button")
                .class("primary-button full")
                .on_click(Msg::Workflow(WorkflowMsg::SetupStart))
                .text("Start setup"),
        )
        .child(
            el("button")
                .id("setup-restore-mode")
                .attr("type", "button")
                .class("text-button")
                .on_click(Msg::Workflow(WorkflowMsg::SetupRestoreMode(true)))
                .text("Restore a backup"),
        )
        .child(
            el("p")
                .class("tiny-note")
                .text("Already use Sync? Finish setup, then open Sync in Settings. Your synced vault replaces this one."),
        )
}

impl Desktop {
    pub(super) fn setup_screen(&self) -> El<Msg> {
        let setup = &self.workflows.setup;
        let card = match setup.stage {
            SetupStage::Welcome => welcome_card(),
            SetupStage::CreatePassword if setup.restoring => el("section").class("unlock-card")
                .child(el("h1").text("Restore a backup"))
                .child(el("p").text("Enter the backup's password or recovery kit, then choose its .sesame file."))
                .child(el("form")
                    .child(el("label").attr("for","setup-password").text("Backup password or recovery kit"))
                    .child(el("input").id("setup-password").attr("type","password").secret_value(&setup.password)
                        .on_secret_input(|s|Msg::Workflow(WorkflowMsg::SetupPassword(s))))
                    .children(setup.error.as_ref().map(|err|el("p").class("form-error").attr("role","alert").text(err.to_string())))
                    .child(el("button").id("setup-restore").class("primary-button full").attr("type","submit")
                        .on_click(Msg::Workflow(WorkflowMsg::SetupRestore)).text("Choose file"))
                    .child(el("button").class("text-button").attr("type","button").on_click(Msg::Workflow(WorkflowMsg::SetupRestoreMode(false))).text("Create a new vault"))),
            SetupStage::CreatePassword => {
                let (strength, score) = self.strength_label_for(setup.password.expose());
                let typed = setup.password.expose().chars().count();
                let verdict = match typed {
                    0..12 => "At least 12 characters",
                    _ => crypto_util::password_weakness(setup.password.expose())
                        .unwrap_or(strength),
                };
                let mut form = el("form")
                    .child(el("label").attr("for", "setup-password").text("Master password"))
                    .child(self.door_field(
                        el("input")
                            .id("setup-password")
                            .secret_value(&setup.password)
                            .on_secret_input(|s| Msg::Workflow(WorkflowMsg::SetupPassword(s))),
                        true,
                    ))
                    .child(
                        el("p")
                            .class("door-strength")
                            .child(widgets::pins(strength, if typed == 0 { 0 } else { score }))
                            .child(el("span").text(verdict)),
                    )
                    .child(
                        el("label")
                            .attr("for", "setup-confirm")
                            .text("Confirm master password"),
                    )
                    .child(self.door_field(
                        el("input")
                            .id("setup-confirm")
                            .secret_value(&setup.confirm)
                            .on_secret_input(|s| Msg::Workflow(WorkflowMsg::SetupConfirm(s))).on_key(shell::on_enter(Msg::Workflow(WorkflowMsg::SetupCreateVault))),
                        false,
                    ));
                if let Some(err) = &setup.error {
                    form = form.child(
                        el("p")
                            .class("form-error")
                            .attr("role", "alert")
                            .text(err.to_string()),
                    );
                }
                form = form.child(
                    el("button")
                        .id("setup-create")
                        .attr("type", "button")
                        .class("primary-button full")
                        .on_click(Msg::Workflow(WorkflowMsg::SetupCreateVault))
                        .text("Create vault"),
                );
                el("section")
                    .class("unlock-card")
                    .child(el("h1").text("Create your vault"))
                    .child(el("p").text(
                        "Pick a password you'll remember. Sesame can't reset it.",
                    ))
                    .child(form)
                    .children(self.store.backed_by_vault().then(||el("button").id("setup-restore-mode").class("text-button").attr("type","button")
                        .on_click(Msg::Workflow(WorkflowMsg::SetupRestoreMode(true))).text("Restore a backup")))
            }
            SetupStage::RecoveryKit if self.store.backed_by_vault() => el("section")
                .class("unlock-card")
                .child(el("h1").text("Your recovery kit"))
                .child(el("p").text("Write it down with the hyphens and keep it private. Anyone who has it can open your vault."))
                .child(vault_key::kit_code(&setup.recovery_kit).id("setup-recovery-kit"))
                .children(self.can_copy_setup_kit().then(||if setup.kit_saved{
                    el("p").attr("role","status").text("Saved to a file.")
                }else{el("div").class("workflow-form kit-file")
                    .child(el("label").attr("for","kit-save-proof").text("Master password, to save it as a text file"))
                    .child(el("input").id("kit-save-proof").attr("type","password").secret_value(&setup.password)
                        .on_secret_input(|s|Msg::Workflow(WorkflowMsg::SetupPassword(s))))
                    .child(el("button").class("secondary-button").attr("type","button").on_click(Msg::Workflow(WorkflowMsg::SetupSaveKit)).text("Save to a file"))
                    .children(setup.error.as_ref().map(|err|el("p").class("form-error").attr("role","alert").text(err.to_string())))
                }))
                .child(el("button").id("setup-saved").class("primary-button full")
                    .attr_if("aria-describedby", "kit-shortcut", self.can_copy_setup_kit())
                    .on_key(|event| {
                        (matches!(event.key, Key::Char('c' | 'C'))
                            && !event.repeat && !event.modifiers.alt && event.modifiers.shift
                            && !event.modifiers.logo && event.modifiers.ctrl)
                            .then_some(Msg::Workflow(WorkflowMsg::SetupCopyKit))
                    })
                    .on_click(Msg::Workflow(WorkflowMsg::SetupCompleteRecovery)).text("I saved the kit"))
                .children(self.can_copy_setup_kit().then(|| {
                    let keys = if cfg!(target_os = "macos") { "Command+Shift+C" } else { "Ctrl+Shift+C" };
                    el("p").id("kit-shortcut").class("tiny-note").text(format!("{keys} on this button copies the kit. Your clipboard history may keep it."))
                }))
                .child(setup_lock_button())
                .children(self.copy.status()),
            SetupStage::RecoveryInterrupted if self.store.backed_by_vault() => el("section")
                .class("unlock-card")
                .child(el("h1").text("Confirm your kit"))
                .child(el("p").text("Enter it with the hyphens. If you replace a lost kit, the old one stops working."))
                .child(el("form")
                    .child(el("label").attr("for","setup-proof").text("Recovery kit"))
                    .child(el("input").id("setup-proof").attr("type","password").secret_value(&setup.confirm)
                        .on_secret_input(|v| Msg::Workflow(WorkflowMsg::SetupProof(v))).on_key(shell::on_enter(Msg::Workflow(WorkflowMsg::SetupCompleteRecovery))))
                    .children(setup.error.as_ref().map(|error| el("p").id("setup-error").class("form-error").attr("role","alert").text(error.to_string())))
                    .child(el("button").id("setup-complete-recovery").attr("type","submit").class("primary-button full")
                        .on_click(Msg::Workflow(WorkflowMsg::SetupCompleteRecovery)).text("Open vault"))
                    .child(el("button").id("setup-resume-recovery").attr("type","button").class("secondary-button")
                        .on_click(Msg::Workflow(WorkflowMsg::SetupResumeRecovery)).text("Replace lost kit"))
                    .child(setup_lock_button())),
            SetupStage::RecoveryKit => el("section")
                .class("unlock-card")
                .child(el("h1").text("Save your recovery kit"))
                .child(el("p").text(
                    "Store this recovery kit offline. It unlocks your vault if you forget your master password.",
                ))
                .child(
                    el("code")
                        .id("setup-recovery-kit")
                        .class("workflow-code")
                        .text(setup.recovery_kit.expose()),
                )
                .child(
                    el("div")
                        .class("workflow-actions")
                        .child(
                            el("button")
                                .id("setup-complete-recovery")
                                .attr("type", "button")
                                .class("primary-button")
                                .on_click(Msg::Workflow(WorkflowMsg::SetupCompleteRecovery))
                                .text("I saved the kit"),
                        )
                        .child(
                            el("button")
                                .id("setup-interrupt-recovery")
                                .attr("type", "button")
                                .class("text-button")
                                .on_click(Msg::Workflow(WorkflowMsg::SetupInterruptRecovery))
                                .text("Finish later"),
                        ),
                ),
            SetupStage::RecoveryInterrupted => el("section")
                .class("unlock-card")
                .child(el("h1").text("Finish recovery setup"))
                .child(el("p").text(
                    "Your vault is ready, but you still need to confirm your recovery kit.",
                ))
                .child(
                    el("button")
                        .id("setup-resume-recovery")
                        .attr("type", "button")
                        .class("primary-button full")
                        .on_click(Msg::Workflow(WorkflowMsg::SetupResumeRecovery))
                        .text("Resume setup"),
                ),
            SetupStage::NotNeeded | SetupStage::Complete => self.unlock_screen(),
        };
        opening_panel(false, card)
    }

    pub(super) fn typed_create_dialog(&self) -> Option<El<Msg>> {
        let form = self.workflows.typed_create.as_ref()?;
        let attached = self.store.backed_by_vault();
        let rename = attached && form.editing.is_some() && form.kind == RecordKind::SecureNote;
        let item = attached && form.kind != RecordKind::SecureNote;
        let pending = self.store.saving_note_form();
        let ask = form.ask || self.store.asks_password();
        let (p_label, s_label, e_label, sec_label) = match form.kind {
            RecordKind::Login => ("Website", "Username", "Notes", Some("Password")),
            RecordKind::Identity => ("Full name", "Email", "Phone", None),
            RecordKind::Card => ("Cardholder", "Brand", "Expiry", Some("Card number")),
            RecordKind::Wifi => ("Network name", "Security", "Notes", Some("Wi-Fi password")),
            RecordKind::SshKey => ("Key type", "Public key", "Fingerprint", Some("Private key")),
            RecordKind::SoftwareLicense => {
                ("Product", "Registered email", "Expiry", Some("License key"))
            }
            RecordKind::CustomRecord => (
                "Category",
                "Field label",
                "Field value",
                Some("Secret value"),
            ),
            RecordKind::SecureNote if form.locked => {
                ("Summary", "Tag", "Extra", Some("Locked note text"))
            }
            RecordKind::SecureNote => ("Note text", "Tag", "Extra", None),
            RecordKind::Document => ("Description", "Attachment filename", "Notes", None),
        };
        let mut fields = el("div").class("editor-fields");
        if !attached && form.kind == RecordKind::Card {
            let expiry = Some(form.extra.as_str()).filter(|expiry| !expiry.is_empty());
            fields = fields.child(crate::item_form::card_face(
                &form.secondary,
                form.secret.expose(),
                &form.primary,
                expiry.unwrap_or("MM/YY"),
            ));
        }
        if item && form.kind == RecordKind::Card {
            fields = fields.child(form.card_preview());
        }
        fields = fields.child(
            el("label")
                .child(el("span").text(
                    if matches!(form.kind, RecordKind::Identity | RecordKind::Card) {
                        "Label"
                    } else if attached && !item {
                        "Title"
                    } else {
                        "Name"
                    },
                ))
                .child(
                    el("input")
                        .id("typed-title")
                        .attr_if("disabled", "", pending)
                        .attr("type", "text")
                        .attr(
                            "placeholder",
                            match form.kind {
                                RecordKind::Card => "Everyday card",
                                RecordKind::Identity => "Home",
                                _ => "",
                            },
                        )
                        .attr("value", &form.title)
                        .on_input(|v| Msg::Workflow(WorkflowMsg::TypedTitle(v)))
                        .on_key(shell::on_enter(Msg::Workflow(WorkflowMsg::SaveTypedCreate))),
                ),
        );
        if item {
            fields = form.item_fields(fields, pending, ask);
        } else if rename {
            fields = fields.child(note_tags(form, pending));
        } else if attached {
            fields = fields
                .child(
                    el("label").child(el("span").text("Note")).child(
                        el("textarea")
                            .id("typed-note")
                            .attr("maxlength", "20000")
                            .attr("spellcheck", "false")
                            .attr_if("disabled", "", pending)
                            .secret_value(&form.secret)
                            .on_secret_input(|s| Msg::Workflow(WorkflowMsg::TypedSecret(s))),
                    ),
                )
                .children(ask.then(|| form.proof_field(pending)))
                .child(note_tags(form, pending))
                .child(
                    el("label")
                        .class("recovery-confirm")
                        .child(
                            el("input")
                                .id("typed-note-lock")
                                .checkbox(form.locked, false)
                                .attr_if("disabled", "", pending)
                                .on_click(Msg::Workflow(WorkflowMsg::TypedToggleLocked)),
                        )
                        .child(el("span").text("Ask for my master password to open this note")),
                );
        } else if !attached {
            let text = |id: &'static str,
                        label: &str,
                        hint: Option<&str>,
                        value: &str,
                        update: fn(String) -> WorkflowMsg| {
                let mut input = el("input").id(id).attr("type", "text").attr("value", value);
                if let Some(hint) = hint {
                    input = input.attr("placeholder", hint);
                }
                el("label")
                    .child(el("span").text(label))
                    .child(input.on_input(move |v| Msg::Workflow(update(v))))
            };
            let primary = text(
                "typed-primary",
                p_label,
                None,
                &form.primary,
                WorkflowMsg::TypedPrimary,
            );
            let secondary = text(
                "typed-secondary",
                s_label,
                None,
                &form.secondary,
                WorkflowMsg::TypedSecondary,
            );
            let hint = (form.kind == RecordKind::Card).then_some("MM/YY");
            let extra = text(
                "typed-extra",
                e_label,
                hint,
                &form.extra,
                WorkflowMsg::TypedExtra,
            );
            let secret = sec_label.map(|label| {
                el("label").child(el("span").text(label)).child(
                    el("input")
                        .id("typed-secret")
                        .attr("type", "password")
                        .secret_value(&form.secret)
                        .on_secret_input(|s| Msg::Workflow(WorkflowMsg::TypedSecret(s))),
                )
            });
            fields = fields.child(primary).children(secret).child(
                el("div")
                    .class("editor-two-column")
                    .child(secondary)
                    .child(extra),
            );
        }
        if !attached && form.kind == RecordKind::SecureNote && form.editing.is_none() {
            fields = fields.child(
                el("button")
                    .id("typed-note-lock")
                    .attr("type", "button")
                    .class("secondary-button")
                    .on_click(Msg::Workflow(WorkflowMsg::TypedToggleLocked))
                    .text(if form.locked {
                        "Note lock enabled"
                    } else {
                        "Enable note lock"
                    }),
            );
        }
        let heading_text = if rename {
            "Edit note details".into()
        } else if item {
            form.heading().into()
        } else if attached {
            "Add secure note".into()
        } else if form.editing.is_some() {
            format!("Edit {}", form.kind.in_a_sentence())
        } else {
            format!("Add {}", form.kind.in_a_sentence())
        };
        let return_focus = if item && form.editing.is_some() {
            "edit-item"
        } else if form.editing.is_some() {
            "edit-login"
        } else {
            SEARCH_ID
        };
        Some(
            el("div")
                .class("modal-backdrop native-editor")
                .dialog(
                    "typed-heading",
                    "typed-title",
                    return_focus,
                    Msg::Workflow(WorkflowMsg::CancelTypedCreate),
                )
                .child(
                    el("section")
                        .class("modal login-editor")
                        .class("fits")
                        .class_if("card-editor", form.kind == RecordKind::Card)
                        .child(
                            el("header")
                                .class("editor-header")
                                .child(el("h2").id("typed-heading").text(heading_text))
                                .child(
                                    el("button")
                                        .class("modal-close")
                                        .id("typed-close")
                                        .attr("aria-label", "Close editor")
                                        .attr_if("disabled", "", pending)
                                        .attr("type", "button")
                                        .on_click(Msg::Workflow(WorkflowMsg::CancelTypedCreate))
                                        .text("×"),
                                ),
                        )
                        .child(fields)
                        .children(form.error.as_ref().map(|err| {
                            el("p")
                                .class("login-error item-error")
                                .attr("role", "alert")
                                .text(err.to_string())
                        }))
                        .child(if form.discarding {
                            el("footer")
                                .class("login-actions-bar")
                                .child(
                                    el("span")
                                        .attr("role", "status")
                                        .text("Discard your changes?"),
                                )
                                .child(
                                    el("button")
                                        .id("typed-discard")
                                        .attr("type", "button")
                                        .class("text-button")
                                        .on_click(Msg::Workflow(WorkflowMsg::CancelTypedCreate))
                                        .text("Discard"),
                                )
                                .child(
                                    el("button")
                                        .id("typed-keep")
                                        .attr("type", "button")
                                        .class("primary-button")
                                        .on_click(Msg::Workflow(WorkflowMsg::KeepTyping))
                                        .text("Keep editing"),
                                )
                        } else {
                            el("footer")
                                .class("login-actions-bar")
                                .child(
                                    el("button")
                                        .id("typed-cancel")
                                        .attr_if("disabled", "", pending)
                                        .attr("type", "button")
                                        .class("text-button")
                                        .on_click(Msg::Workflow(WorkflowMsg::CancelTypedCreate))
                                        .text("Cancel"),
                                )
                                .child(
                                    el("button")
                                        .id("typed-save")
                                        .attr_if("disabled", "", pending)
                                        .attr("type", "button")
                                        .class("primary-button")
                                        .on_click(Msg::Workflow(WorkflowMsg::SaveTypedCreate))
                                        .text(if pending { "Saving…" } else { "Save" }),
                                )
                        }),
                ),
        )
    }
}
