//! Reusable HTTP clients and remote-service protocol adapters.

pub(crate) mod account_api;
pub(crate) mod account_service;
pub(crate) mod breach;
pub(crate) mod capabilities;
pub(crate) mod email_alias;
pub(crate) mod public_updates;
pub(crate) mod server_address;
pub(crate) mod server_trust;
pub(crate) mod service_account;
pub(crate) mod support_report;
pub(crate) mod sync;
pub(crate) mod sync_floor;
#[cfg(test)]
pub(crate) mod test_server;
pub(crate) mod trusted_time;
pub(crate) mod update_freshness;
pub(crate) mod website_icons;

pub(crate) use sesame_app::network::ensure_crypto_provider;
