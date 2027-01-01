#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

pub use sesame_app::application::browser_pairing;
pub use sesame_app::{application, browser_protocol, cli_protocol};
use sesame_platform::rollback_record as rollback;
use sesame_platform::{browser_pipe, terminal_origin};
pub use sesame_platform::{crash_protection, dll_search, terminal_client};
mod account;
mod activity;
mod attachments;
#[cfg(windows)]
mod autotype;
mod backups;
mod breach;
mod browser;
pub mod browser_host;
mod browser_prompt;
pub mod diagnostics;
pub mod edition;
mod preferences;
pub mod profile;
#[cfg(target_os = "linux")]
pub mod restart;
#[cfg(windows)]
pub mod startup;
mod website_icons;
pub fn protect_helper() -> std::io::Result<()> {
    dll_search::harden_process()?;
    #[cfg(windows)]
    crash_protection::harden_process()?;
    Ok(())
}
pub mod host;
mod imports;
mod item_use;
pub mod items;
mod live;
pub mod paths;
pub mod quick_window;
pub mod services;
mod syncing;
#[cfg(any(target_os = "linux", windows))]
mod terminal;
pub fn run_terminal_client(arguments: &[std::ffi::OsString]) -> i32 {
    #[cfg(windows)]
    if let Some(request) = sesame_platform::machine_path::requested(arguments)
        && edition::INSTALLED
    {
        return sesame_platform::system_path::run(request);
    }
    run_terminal_command(arguments)
}
pub fn run_terminal_command(arguments: &[std::ffi::OsString]) -> i32 {
    terminal_client::run_from_environment(arguments, env!("CARGO_PKG_VERSION"))
}
mod unsaved_kit;
pub mod updater_bridge;
mod vault_key;

#[cfg(test)]
mod tests;
