use crate::{
    Desktop, Msg, Page,
    backend::SecretField,
    integrations::KeyRotationStage,
    item_form::Hidden,
    workflows::{SetupStage, Tool},
};

#[derive(Debug, PartialEq)]
pub(super) enum Shown {
    Page(Page),
    Tool(Tool),
    Generated(u64),
    Checked,
    Door,
    Proof,
    Item(usize),
    ItemSecret(usize, SecretField),
    LoginForm(u64),
    LoginPassword(u64),
    LoginSaved(u64),
    LoginField(usize),
    ItemForm,
    ItemFormSecret(Hidden),
    ItemFormField(usize),
    SetupKit,
    NewKit,
    RotationKit,
    PairingCode,
    Prompt(u64),
}

impl Msg {
    pub(super) fn opens_or_closes_a_list(&self) -> bool {
        matches!(self, Self::Edit(_, action) if action.opens_or_closes_a_list())
    }
}

impl Desktop {
    pub(super) fn edits_or_filters_secrets(&self) -> bool {
        self.editor.active()
            || self.workflows.typed_create.is_some()
            || self.workflows.revealed.field.is_some()
            || self.page == Some(Page::Authenticator)
    }

    pub(super) fn shown_secrets(&self) -> Vec<Shown> {
        let mut shown = Vec::new();
        shown.extend(self.page.map(Shown::Page));
        if self.page == Some(Page::Tools) {
            shown.push(Shown::Tool(self.workflows.tools.mode));
            shown.push(Shown::Generated(self.workflows.tools.discarded));
            shown.extend(self.workflows.tools.peek.then_some(Shown::Checked));
        }
        shown.extend(self.unlock.peek.then_some(Shown::Door));
        shown.extend(self.store.connected.proof_shown.then_some(Shown::Proof));
        shown.extend(
            self.list
                .selected
                .filter(|_| self.list.detail)
                .map(Shown::Item),
        );
        let revealed = &self.workflows.revealed;
        shown.extend(
            revealed
                .field
                .map(|field| Shown::ItemSecret(revealed.key, field)),
        );
        self.editor.shown_secrets(&mut shown);
        if let Some(form) = &self.workflows.typed_create {
            shown.push(Shown::ItemForm);
            shown.extend(form.shown.iter().copied().map(Shown::ItemFormSecret));
            let fields = form.fields.custom.iter().enumerate();
            shown.extend(
                fields
                    .filter(|(_, field)| !field.hidden)
                    .map(|(index, _)| Shown::ItemFormField(index)),
            );
        }
        if self.workflows.setup.stage == SetupStage::RecoveryKit {
            shown.push(Shown::SetupKit);
        }
        if self.new_kit().is_some() {
            shown.push(Shown::NewKit);
        }
        let sync = &self.integrations.sync;
        if matches!(sync.key_rotation, KeyRotationStage::Prepared { .. }) {
            shown.push(Shown::RotationKit);
        }
        if sync.pairing_code.is_some() {
            shown.push(Shown::PairingCode);
        }
        shown.extend(self.approval.shown_secret().map(Shown::Prompt));
        shown
    }
}
