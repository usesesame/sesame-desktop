//! Host platform, Tauri-shell, and native-host integration adapters.

pub(crate) mod app_identity;
pub(crate) mod autotype;
pub(crate) mod browser_host;
pub(crate) mod browser_pipe;
pub(crate) mod capabilities;
pub(crate) mod clipboard;
pub(crate) mod crash_protection;
pub(crate) mod desktop_settings;
pub(crate) mod desktop_shell;
pub(crate) mod dll_search;
pub(crate) mod external_url;
pub(crate) mod native_confirm;
pub(crate) mod navigation_guard;
pub(crate) mod profile_access;
pub(crate) mod session_guard;
#[cfg(windows)]
pub(crate) mod system_path;
#[cfg(any(target_os = "linux", windows))]
pub(crate) mod terminal_origin;
#[cfg(any(windows, test))]
pub(crate) mod update_install;
pub(crate) mod web_engine;
#[cfg(any(
    test,
    all(target_os = "linux", not(debug_assertions), not(feature = "wdio"))
))]
pub(crate) mod webview_environment;
pub(crate) mod webview_policy;
#[cfg(target_os = "linux")]
pub(crate) mod webview_sandbox;
