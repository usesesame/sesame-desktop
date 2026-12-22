//! Saved Custom Records: a free list of labelled fields for anything that does not fit a typed item.

use crate::application::record_writes::custom_record_from_input;
use crate::commands::record_commands::impl_record_commands;

use crate::vault::types::{
    CustomRecord, CustomRecordInput, DeleteCustomRecordResult, SaveCustomRecordResult,
};

impl_record_commands! {
    item: CustomRecord,
    input: CustomRecordInput,
    variant: CustomRecord,
    save_result: SaveCustomRecordResult,
    delete_result: DeleteCustomRecordResult,
    from_input: custom_record_from_input,
    get_fn: get_custom_record,
    save_fn: save_custom_record,
    save_in_state_fn: save_custom_record_in_state,
    delete_fn: delete_custom_record,
    missing_noun: "record",
    save_unlock_msg: "Unlock your vault before saving a record.",
    delete_unlock_msg: "Unlock your vault before deleting a record.",
    delete_empty_msg: "Choose a saved record to delete.",
}
