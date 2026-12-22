use crate::application::record_writes::card_from_input;
use crate::commands::record_commands::impl_record_commands;
use crate::vault::types::{Card, CardInput, DeleteCardResult, SaveCardResult};

impl_record_commands! {
    item: Card,
    input: CardInput,
    variant: Card,
    save_result: SaveCardResult,
    delete_result: DeleteCardResult,
    from_input: card_from_input,
    get_fn: get_card,
    save_fn: save_card,
    save_in_state_fn: save_card_in_state,
    delete_fn: delete_card,
    missing_noun: "card",
    save_unlock_msg: "Unlock your vault before saving a card.",
    delete_unlock_msg: "Unlock your vault before deleting a card.",
    delete_empty_msg: "Choose a saved card to delete.",
    extra_carry: |item, existing| item.legacy_fields = existing.legacy_fields.clone(),
}
