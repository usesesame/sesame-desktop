#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

use sesame_app::application::browser_pairing;
use sesame_app::{application, browser_protocol, cli_protocol};

pub const APP_IDENTIFIER: &str = "app.usesesame.desktop";

pub mod autotype;
pub mod browser_host;
pub mod browser_pipe;
pub mod certificate_environment;
pub mod crash_protection;
pub mod dll_search;
pub mod held_installer;
#[cfg(target_os = "linux")]
pub mod linux_update;
pub mod local_time;
pub mod machine_path;
pub mod rollback_record;
pub mod screen_capture;
#[cfg(windows)]
pub mod system_path;
pub mod terminal_client;
#[cfg(any(target_os = "linux", windows))]
pub mod terminal_origin;
mod terminal_text_tables;
pub mod wiping_allocator;
