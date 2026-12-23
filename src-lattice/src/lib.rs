#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

pub use sesame_app::application::browser_pairing;
pub use sesame_app::{application, browser_protocol, cli_protocol};
#[cfg(test)]
mod browser_fill {
    pub use sesame_app::application::browser_pairing::parse_pipe_request;
}
mod activity;
mod attachments;
#[cfg(windows)]
mod autotype;
mod backups;
mod breach;
mod browser;
pub mod browser_host;
pub mod browser_pipe {
    include!("../../src-tauri/src/adapters/platform/browser_pipe/mod.rs");
}
pub mod crash_protection {
    include!("../../src-tauri/src/adapters/platform/crash_protection.rs");
}
pub mod diagnostics;
pub mod dll_search {
    include!("../../src-tauri/src/adapters/platform/dll_search.rs");
}
mod preferences;
mod website_icons;
pub fn protect_helper() -> std::io::Result<()> {
    dll_search::harden_process()?;
    #[cfg(windows)]
    crash_protection::harden_process()?;
    Ok(())
}
pub mod host;
mod imports;
pub mod items;
mod live;
pub mod paths;
pub mod quick_window;
mod rollback;
mod services;
mod syncing;
pub mod terminal_client {
    include!("../../src-tauri/src/terminal_client.rs");
}
mod terminal_origin {
    include!("../../src-tauri/src/adapters/platform/terminal_origin.rs");
}
mod terminal_text_tables {
    include!("../../src-tauri/src/terminal_text_tables.rs");
}
pub mod updater_bridge;

#[cfg(test)]
mod tests;
