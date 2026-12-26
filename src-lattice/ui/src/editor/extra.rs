use super::*;
use backend::LoginField;

#[derive(Clone, Debug)]
pub enum FieldEdit {
    Add,
    Remove(usize),
    Label(usize, String),
    Value(usize, Secret),
    Hidden(usize),
    Clear(usize),
}

impl FieldEdit {
    pub(super) fn control(&self) -> String {
        match self {
            Self::Add | Self::Remove(_) => "login-add-field".into(),
            Self::Label(i, _) => format!("extra-name-{i}"),
            Self::Value(i, _) | Self::Clear(i) => format!("extra-value-{i}"),
            Self::Hidden(i) => format!("extra-hidden-{i}"),
        }
    }
}

impl Editor {
    pub(super) fn edit_field(&mut self, edit: FieldEdit, cx: &mut Context<Msg>) -> bool {
        let Some(options) = &self.fields.options else {
            return false;
        };
        let fields = self
            .changes
            .custom
            .get_or_insert_with(|| options.custom.clone());
        match edit {
            FieldEdit::Add => {
                if !sesame_core::custom_fields::login_field_count_allowed(
                    fields.len() + 1,
                    options.custom.len(),
                ) {
                    return false;
                }
                cx.focus(&format!("extra-name-{}", fields.len()));
                fields.push(LoginField::default());
            }
            FieldEdit::Remove(i) if i < fields.len() => {
                fields.remove(i);
                cx.focus("login-add-field");
            }
            FieldEdit::Remove(_) => return false,
            FieldEdit::Hidden(i) => {
                let Some(field) = fields.get_mut(i) else {
                    return false;
                };
                field.hidden = !field.hidden;
            }
            FieldEdit::Clear(i) => {
                let Some(field) = fields.get_mut(i) else {
                    return false;
                };
                field.kept_from = None;
            }
            FieldEdit::Label(i, value) => {
                let Some(field) = fields.get_mut(i) else {
                    return false;
                };
                field.label = value;
            }
            FieldEdit::Value(i, value) => {
                let Some(field) = fields.get_mut(i) else {
                    return false;
                };
                field.value = value;
            }
        }
        true
    }

    pub(super) fn custom(&self) -> &[LoginField] {
        let saved = self.fields.options.as_ref().map(|o| o.custom.as_slice());
        self.changes.custom.as_deref().or(saved).unwrap_or_default()
    }

    pub(super) fn custom_fields(&self) -> El<Msg> {
        let options = self.fields.options.as_ref().unwrap();
        let fields = self.custom();
        let serial = self.serial;
        el("section")
            .class("editor-section login-fields-editor")
            .child(el("h3").text("Custom fields"))
            .children(fields.iter().enumerate().map(|(i, field)| {
                let kept = field.saved_value().is_some();
                let n = i + 1;
                let name = el("input")
                    .id(&format!("extra-name-{i}"))
                    .attr("aria-label", &format!("Field {n} name"))
                    .attr("placeholder", "Name")
                    .attr("maxlength", "160")
                    .attr("value", &field.label)
                    .attr_if("disabled", "", self.pending.is_some())
                    .on_input(move |s| Msg::Edit(serial, Action::Custom(FieldEdit::Label(i, s))));
                let value = el("input")
                    .id(&format!("extra-value-{i}"))
                    .attr("aria-label", &format!("Field {n} value"))
                    .attr("type", if field.hidden { "password" } else { "text" })
                    .attr("maxlength", "20000")
                    .attr(
                        "placeholder",
                        if kept && field.hidden {
                            "Saved value kept"
                        } else {
                            "Value"
                        },
                    )
                    .attr_if("disabled", "", self.pending.is_some())
                    .secret_value(&field.value)
                    .on_secret_input(move |s| {
                        Msg::Edit(serial, Action::Custom(FieldEdit::Value(i, s)))
                    });
                let hidden = self
                    .action(
                        &format!("extra-hidden-{i}"),
                        &format!("Field {n} hidden"),
                        "login-field-hidden",
                        Action::Custom(FieldEdit::Hidden(i)),
                    )
                    .attr("role", "switch")
                    .attr("aria-checked", if field.hidden { "true" } else { "false" })
                    .child(
                        el("span")
                            .class("switch")
                            .class_if("active", field.hidden)
                            .child(widgets::knob()),
                    )
                    .child(el("span").text("Hidden"));
                let remove = self
                    .action(
                        &format!("extra-remove-{i}"),
                        &format!("Remove field {n}"),
                        "icon-button",
                        Action::Custom(FieldEdit::Remove(i)),
                    )
                    .child(icon("trash", 14, 1.8));
                el("div")
                    .key(i)
                    .class("login-field")
                    .child(
                        el("div")
                            .class("login-field-row")
                            .child(name)
                            .child(value)
                            .child(hidden)
                            .child(remove),
                    )
                    .children(kept.then(|| {
                        if field.hidden {
                            self.action(
                                &format!("extra-clear-{i}"),
                                "Remove saved value",
                                "text-button",
                                Action::Custom(FieldEdit::Clear(i)),
                            )
                            .text("Remove saved value")
                        } else {
                            el("p").text("Saving this removes the saved hidden value.")
                        }
                    }))
            }))
            .children(
                self.error
                    .filter(|err| err.0 == "login-add-field")
                    .map(|(_, text)| {
                        el("span")
                            .id("login-error")
                            .class("login-error")
                            .attr("role", "alert")
                            .text(text)
                    }),
            )
            .child(
                self.action(
                    "login-add-field",
                    "Add field",
                    "secondary-button login-field-add",
                    Action::Custom(FieldEdit::Add),
                )
                .attr_if(
                    "disabled",
                    "",
                    !sesame_core::custom_fields::login_field_count_allowed(
                        fields.len() + 1,
                        options.custom.len(),
                    ),
                )
                .child(icon("plus", 14, 1.8))
                .child(el("span").text("Add field")),
            )
    }
}
