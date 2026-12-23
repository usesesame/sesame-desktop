#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

use sesame_app::application::browser_pairing;
use sesame_app::{application, browser_protocol, cli_protocol};

pub mod autotype;
pub mod browser_host;
pub mod browser_pipe;
pub mod crash_protection;
pub mod dll_search;
pub mod held_installer;
pub mod rollback_record;
pub mod terminal_client;
#[cfg(any(target_os = "linux", windows))]
pub mod terminal_origin;
mod terminal_text_tables;
