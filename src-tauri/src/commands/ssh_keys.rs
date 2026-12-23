use crate::application::record_writes::ssh_key_from_input;
use crate::commands::record_commands::impl_record_commands;
use crate::vault::types::{DeleteSshKeyResult, SaveSshKeyResult, SshKey, SshKeyInput};

impl_record_commands! {
    item: SshKey,
    input: SshKeyInput,
    variant: SshKey,
    save_result: SaveSshKeyResult,
    delete_result: DeleteSshKeyResult,
    from_input: ssh_key_from_input,
    get_fn: get_ssh_key,
    save_fn: save_ssh_key,
    save_in_state_fn: save_ssh_key_in_state,
    delete_fn: delete_ssh_key,
    missing_noun: "key",
    save_unlock_msg: "Unlock your vault before saving a key.",
    delete_unlock_msg: "Unlock your vault before deleting a key.",
    delete_empty_msg: "Choose a saved key to delete.",
}
