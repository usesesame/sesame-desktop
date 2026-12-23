use super::*;
use backend::{ItemField, RecordKind};
use workflows::{TypedCreateForm, WorkflowMsg};

#[derive(Clone, Debug)]
pub enum Edit {
    Value(&'static str, Secret),
    Clear(&'static str),
    Add,
    Remove(usize),
    Label(usize, String),
    Custom(usize, Secret),
    Type(usize, &'static str),
}

fn message(edit: Edit) -> Msg {
    Msg::Workflow(WorkflowMsg::ItemField(edit))
}

impl TypedCreateForm {
    pub(super) fn load_stored(&mut self, fields: &[backend::StoredField], tags: &[String]) {
        self.fields.custom.clear();
        self.fields.values.insert("tags", tags.join(", ").into());
        for field in fields {
            match field.key {
                Some(key) if field.slot.is_some() => {
                    self.saved_hidden.insert(key);
                }
                Some(key) => {
                    self.fields.values.insert(key, field.value.clone().into());
                }
                None => self.fields.custom.push(backend::ExtraField {
                    label: field.label.clone(),
                    value: field.value.clone().into(),
                    hidden: field.slot.is_some(),
                    date: field.date,
                    kept_from: field.slot.as_ref().map(|_| self.fields.custom.len()),
                }),
            }
        }
        self.inferred =
            self.fields.value("brand").is_empty() && self.fields.value("key_type").is_empty();
    }

    pub(super) fn heading(&self) -> &'static str {
        if self.editing.is_some() {
            return match self.kind {
                RecordKind::Card => "Edit card",
                RecordKind::Identity => "Edit identity",
                RecordKind::Wifi => "Edit Wi-Fi network",
                RecordKind::SshKey => "Edit SSH key",
                RecordKind::SoftwareLicense => "Edit software licence",
                RecordKind::Document => "Edit document",
                _ => "Edit custom record",
            };
        }
        match self.kind {
            RecordKind::Card => "Add a card",
            RecordKind::Identity => "Add an identity",
            RecordKind::Wifi => "Add a Wi-Fi network",
            RecordKind::SshKey => "Add an SSH key",
            RecordKind::SoftwareLicense => "Add a software licence",
            RecordKind::Document => "Add a document",
            _ => "Add a custom record",
        }
    }

    pub(super) fn save_label(&self) -> &'static str {
        match self.kind {
            RecordKind::Card => "Save card",
            RecordKind::Identity => "Save identity",
            RecordKind::Wifi => "Save network",
            RecordKind::SshKey => "Save key",
            RecordKind::SoftwareLicense => "Save licence",
            RecordKind::Document => "Save document",
            _ => "Save record",
        }
    }

    pub(super) fn update_item(&mut self, edit: Edit, cx: &mut Context<Msg>) {
        let custom = &mut self.fields.custom;
        match edit {
            Edit::Value(key, value)
                if !self.fields.clear.contains(key)
                    && self.kind.fields().iter().any(|f| f.key == key) =>
            {
                let value = if self.kind == RecordKind::Card {
                    card_value(key, value)
                } else {
                    value
                };
                self.fields.values.insert(key, value);
                if matches!(key, "brand" | "key_type") {
                    self.inferred = self.fields.value(key).trim().is_empty();
                } else if self.inferred {
                    match key {
                        "number" => {
                            let network = card_network(self.fields.value(key)).unwrap_or_default();
                            self.fields.values.insert("brand", network.into());
                        }
                        "private_key" | "public_key" => {
                            let kind = ssh_type(
                                self.fields.value("public_key"),
                                self.fields.value("private_key"),
                            )
                            .unwrap_or_default();
                            self.fields.values.insert("key_type", kind.into());
                        }
                        _ => {}
                    }
                }
            }
            Edit::Clear(key) if self.saved_hidden.contains(key) => {
                if !self.fields.clear.remove(key) {
                    self.fields.clear.insert(key);
                    self.fields.values.remove(key);
                }
            }
            Edit::Add
                if self.kind == RecordKind::CustomRecord
                    && custom.len() < sesame_core::custom_fields::RECORD_FIELDS.max_fields =>
            {
                cx.focus(&format!("item-label-{}", custom.len()));
                custom.push(Default::default());
            }
            Edit::Remove(i) if i < custom.len() => {
                custom.remove(i);
                cx.focus("item-add-field");
            }
            Edit::Label(i, label) if i < custom.len() => custom[i].label = label,
            Edit::Custom(i, value) if i < custom.len() => custom[i].value = value,
            Edit::Type(i, kind) if i < custom.len() && custom[i].kept_from.is_none() => {
                if custom[i].hidden && kind != "secret" {
                    custom[i].value = Secret::new();
                }
                custom[i].hidden = kind == "secret";
                custom[i].date = kind == "date";
            }
            _ => return,
        }
        self.error = None;
    }

    fn item_input(&self, field: &ItemField, pending: bool) -> El<Msg> {
        let key = field.key;
        let saved = self.saved_hidden.contains(key);
        let clearing = self.fields.clear.contains(key);
        let hint = if clearing {
            "Will be removed"
        } else if saved {
            "Leave blank to keep"
        } else {
            match key {
                "expiry_month" => "MM",
                "expiry_year" => "YYYY",
                "tags" => "Separate tags with commas",
                "security_type" => "e.g. WPA3",
                "key_type" => "e.g. Ed25519",
                "purchase_date" | "issue_date" | "expiry_date" => "YYYY-MM-DD",
                _ => "",
            }
        };
        let input = if matches!(key, "notes" | "public_key" | "private_key") {
            el("textarea")
        } else {
            el("input").attr("type", if field.hidden { "password" } else { "text" })
        };
        let mut input = input
            .id(&format!("item-{key}"))
            .attr("maxlength", &field.limit.to_string())
            .attr("placeholder", hint)
            .attr_if("disabled", "", pending || clearing)
            .attr("spellcheck", "false")
            .on_secret_input(move |s| message(Edit::Value(key, s)));
        if let Some(value) = self.fields.values.get(key) {
            input = input.secret_value(value);
        }
        if !saved {
            return el("label").child(el("span").text(field.label)).child(input);
        }
        el("div")
            .class("saved-item-field")
            .child(
                el("div")
                    .class("editor-caption")
                    .child(
                        el("label")
                            .attr("for", &format!("item-{key}"))
                            .text(field.label),
                    )
                    .child(
                        el("button")
                            .class("text-button")
                            .attr("type", "button")
                            .id(&format!("item-clear-{key}"))
                            .attr(
                                "aria-label",
                                &format!(
                                    "{} {}",
                                    if clearing {
                                        "Keep saved"
                                    } else {
                                        "Remove saved"
                                    },
                                    field.label.to_lowercase()
                                ),
                            )
                            .attr_if("disabled", "", pending)
                            .on_click(message(Edit::Clear(key)))
                            .text(if clearing { "Keep" } else { "Remove" }),
                    ),
            )
            .child(input)
    }

    pub(super) fn item_fields(&self, mut body: El<Msg>, pending: bool, ask: bool) -> El<Msg> {
        if self.kind == RecordKind::CustomRecord {
            for (i, field) in self.fields.custom.iter().enumerate() {
                let kind = if field.hidden {
                    "secret"
                } else if field.date {
                    "date"
                } else {
                    "text"
                };
                body = body.child(
                    el("div")
                        .key(i)
                        .class("item-custom")
                        .child(
                            el("div")
                                .class("item-options")
                                .children(
                                    [("text", "Text"), ("secret", "Hidden"), ("date", "Date")]
                                        .into_iter()
                                        .map(|(key, label)| {
                                            el("button")
                                                .id(&format!("item-{key}-{i}"))
                                                .class("workflow-chip")
                                                .class_if("active", kind == key)
                                                .attr("type", "button")
                                                .attr(
                                                    "aria-pressed",
                                                    if kind == key { "true" } else { "false" },
                                                )
                                                .attr_if(
                                                    "disabled",
                                                    "",
                                                    pending || field.kept_from.is_some(),
                                                )
                                                .on_click(message(Edit::Type(i, key)))
                                                .text(label)
                                        }),
                                )
                                .child(
                                    el("button")
                                        .class("icon-button")
                                        .attr("type", "button")
                                        .id(&format!("item-remove-{i}"))
                                        .attr("aria-label", "Remove field")
                                        .attr_if("disabled", "", pending)
                                        .on_click(message(Edit::Remove(i)))
                                        .child(icon("trash", 14, 1.8)),
                                ),
                        )
                        .child(
                            el("div")
                                .class("editor-two-column item-pair")
                                .child(
                                    el("label").child(el("span").text("Field name")).child(
                                        el("input")
                                            .attr("type", "text")
                                            .attr("maxlength", "160")
                                            .id(&format!("item-label-{i}"))
                                            .attr("value", &field.label)
                                            .attr_if("disabled", "", pending)
                                            .on_input(move |v| message(Edit::Label(i, v))),
                                    ),
                                )
                                .child(
                                    el("label").child(el("span").text("Value")).child(
                                        el("input")
                                            .attr(
                                                "type",
                                                if field.hidden { "password" } else { "text" },
                                            )
                                            .id(&format!("item-value-{i}"))
                                            .attr("maxlength", "4000")
                                            .attr_if("disabled", "", pending)
                                            .attr(
                                                "placeholder",
                                                if field.kept_from.is_some() {
                                                    "Leave blank to keep"
                                                } else if field.date {
                                                    "YYYY-MM-DD"
                                                } else {
                                                    ""
                                                },
                                            )
                                            .secret_value(&field.value)
                                            .on_secret_input(move |v| message(Edit::Custom(i, v))),
                                    ),
                                ),
                        ),
                );
            }
            body = body.child(
                el("button")
                    .id("item-add-field")
                    .attr("type", "button")
                    .class("text-button")
                    .attr_if(
                        "disabled",
                        "",
                        pending
                            || self.fields.custom.len()
                                >= sesame_core::custom_fields::RECORD_FIELDS.max_fields,
                    )
                    .on_click(message(Edit::Add))
                    .text("Add field"),
            );
        }
        let mut fields = self.kind.fields().iter();
        while let Some(field) = fields.next() {
            let input = self.item_input(field, pending);
            if matches!(
                field.key,
                "expiry_month"
                    | "security_code"
                    | "email"
                    | "city"
                    | "postal_code"
                    | "issue_date"
                    | "purchased_from"
            ) && let Some(next) = fields.next()
            {
                body = body.child(
                    el("div")
                        .class("editor-two-column item-pair")
                        .child(input)
                        .child(self.item_input(next, pending)),
                );
            } else {
                body = body.child(input);
            }
        }
        body.children(ask.then(|| self.proof_field(pending)))
    }

    pub(super) fn proof_field(&self, pending: bool) -> El<Msg> {
        el("label").child(el("span").text("Master password")).child(
            el("input")
                .id("typed-proof")
                .attr("type", "password")
                .attr_if("disabled", "", pending)
                .secret_value(&self.proof)
                .on_secret_input(|s| Msg::Workflow(WorkflowMsg::TypedProof(s))),
        )
    }
}

fn card_value(key: &str, value: Secret) -> Secret {
    let limit = match key {
        "number" => 19,
        "expiry_month" => 2,
        "expiry_year" => 4,
        _ => return value,
    };
    let mut digits = Secret::with_capacity(limit);
    for digit in value
        .expose()
        .chars()
        .filter(char::is_ascii_digit)
        .take(limit)
    {
        digits.push(digit);
    }
    if key == "expiry_month" && matches!(digits.expose().as_bytes(), [b'2'..=b'9']) {
        let mut month = Secret::from("0");
        month.push_str(digits.expose());
        return month;
    }
    digits
}

fn card_network(number: &str) -> Option<&'static str> {
    match number.trim_start().as_bytes() {
        [b'3', b'4' | b'7', ..] => Some("American Express"),
        [b'3', b'0', b'0'..=b'5', ..] | [b'3', b'6' | b'8' | b'9', ..] => Some("Diners Club"),
        [b'4', ..] => Some("Visa"),
        [b'5', b'1'..=b'5', ..] | [b'2', b'2'..=b'7', ..] => Some("Mastercard"),
        [b'6', b'0', b'1', b'1', ..] | [b'6', b'5', ..] | [b'6', b'4', b'4'..=b'9', ..] => {
            Some("Discover")
        }
        [b'3', b'5', b'2', b'8' | b'9', ..] | [b'3', b'5', b'3'..=b'8', ..] => Some("JCB"),
        [b'6', b'2', ..] => Some("UnionPay"),
        _ => None,
    }
}

fn ssh_type(public: &str, private: &str) -> Option<&'static str> {
    let public = public.trim_start();
    if public.starts_with("ssh-ed25519") {
        Some("ed25519")
    } else if public.starts_with("ssh-rsa") || private.contains("BEGIN RSA PRIVATE KEY") {
        Some("rsa")
    } else if public.starts_with("ecdsa-") || private.contains("BEGIN EC PRIVATE KEY") {
        Some("ecdsa")
    } else if public.starts_with("ssh-dss") || private.contains("BEGIN DSA PRIVATE KEY") {
        Some("dsa")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn card_numbers_and_expiry_follow_the_desktop_editor() {
        for (field, input, expected) in [
            ("number", "4242 4242 4242 4242-1234", "4242424242424242123"),
            ("number", " --- ", ""),
            ("expiry_month", "9", "09"),
            ("expiry_month", "1", "1"),
            ("expiry_month", "123", "12"),
            ("expiry_year", "20/300", "2030"),
            ("notes", "Keep 1, 2", "Keep 1, 2"),
        ] {
            assert!(card_value(field, input.into()).expose() == expected);
        }
    }

    #[test]
    fn known_prefixes_propose_a_network_or_key_type() {
        assert_eq!(card_network("4"), Some("Visa"));
        assert_eq!(card_network("37"), Some("American Express"));
        assert_eq!(card_network("5"), None);
        assert_eq!(ssh_type("ssh-ed25519 example", ""), Some("ed25519"));
        assert_eq!(ssh_type("", "unknown"), None);
    }
}
