use crate::application::record_writes::software_license_from_input;
use crate::commands::record_commands::impl_record_commands;
use crate::vault::types::{
    DeleteSoftwareLicenseResult, SaveSoftwareLicenseResult, SoftwareLicense, SoftwareLicenseInput,
};

impl_record_commands! {
    item: SoftwareLicense,
    input: SoftwareLicenseInput,
    variant: SoftwareLicense,
    save_result: SaveSoftwareLicenseResult,
    delete_result: DeleteSoftwareLicenseResult,
    from_input: software_license_from_input,
    get_fn: get_software_license,
    save_fn: save_software_license,
    save_in_state_fn: save_software_license_in_state,
    delete_fn: delete_software_license,
    missing_noun: "licence",
    save_unlock_msg: "Unlock your vault before saving a licence.",
    delete_unlock_msg: "Unlock your vault before deleting a licence.",
    delete_empty_msg: "Choose a saved licence to delete.",
}
