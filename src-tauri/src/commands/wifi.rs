use crate::application::record_writes::wifi_network_from_input;
use crate::commands::record_commands::impl_record_commands;
use crate::vault::types::{
    DeleteWifiNetworkResult, SaveWifiNetworkResult, WifiNetwork, WifiNetworkInput,
};

impl_record_commands! {
    item: WifiNetwork,
    input: WifiNetworkInput,
    variant: WifiNetwork,
    save_result: SaveWifiNetworkResult,
    delete_result: DeleteWifiNetworkResult,
    from_input: wifi_network_from_input,
    get_fn: get_wifi_network,
    save_fn: save_wifi_network,
    save_in_state_fn: save_wifi_network_in_state,
    delete_fn: delete_wifi_network,
    missing_noun: "network",
    save_unlock_msg: "Unlock your vault before saving a network.",
    delete_unlock_msg: "Unlock your vault before deleting a network.",
    delete_empty_msg: "Choose a saved network to delete.",
}
