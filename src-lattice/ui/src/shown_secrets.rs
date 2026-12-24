use crate::{
    Desktop, Page, backend::SecretField, integrations::KeyRotationStage, item_form::Hidden,
    workflows::SetupStage,
};

#[derive(PartialEq)]
pub(super) enum Shown {
    Detail(usize, SecretField),
    Code(usize),
    Login(u64),
    Saved(u64),
    Item(Hidden),
    Generated,
    SetupKit,
    NewKit,
    RotationKit,
    PairingCode,
    Prompt(u64),
}

impl Desktop {
    pub(super) fn shown_secrets(&self) -> Vec<Shown> {
        let mut shown = Vec::new();
        let revealed = &self.workflows.revealed;
        shown.extend(
            revealed
                .field
                .map(|field| Shown::Detail(revealed.key, field)),
        );
        shown.extend(
            self.list
                .selected
                .filter(|&key| self.list.detail && self.code_for(key).is_some())
                .map(Shown::Code),
        );
        self.editor.shown_secrets(&mut shown);
        if let Some(form) = &self.workflows.typed_create {
            shown.extend(form.shown.iter().copied().map(Shown::Item));
        }
        let tools = &self.workflows.tools;
        if self.page == Some(Page::Tools)
            && (!tools.generated.is_empty() || !tools.recent.is_empty())
        {
            shown.push(Shown::Generated);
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
