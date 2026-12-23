// Tests opt out of `unwrap_used`: a panic in a test is a correct failure report.
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

mod adapters;
mod browser_fill;
use sesame_app::application::browser_pairing;
mod commands;
#[cfg(feature = "wdio")]
mod desktop_e2e;
mod diagnostics;
#[cfg(any(windows, test))]
mod machine_path;
#[cfg(test)]
mod record_secret_save_tests;
#[cfg(test)]
mod record_writes_tests;
mod rollback_guard;
mod terminal;
mod vault;

pub(crate) use sesame_app::{application, browser_protocol, cli_protocol, release, sync};
#[cfg(fuzzing)]
pub use sync::fuzz_entry as sync_fuzz;

pub(crate) use adapters::network::website_icons;
pub(crate) use adapters::platform::{
    app_identity, browser_host, capabilities, clipboard, desktop_settings, desktop_shell,
    session_guard,
};
pub(crate) use sesame_platform::{browser_pipe, crash_protection, dll_search, terminal_client};

#[allow(unused_imports)]
use vault::*;

#[allow(unused_imports)]
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
#[allow(unused_imports)]
use std::fs;
#[allow(unused_imports)]
use zeroize::{Zeroize, Zeroizing};

macro_rules! sesame_invoke_handler {
    ($($extra:path),* $(,)?) => {
        tauri::generate_handler![
            commands::get_vault_status,
            commands::create_vault,
            commands::resume_recovery_setup,
            commands::complete_recovery_setup,
            commands::unlock_vault,
            commands::change_master_password,
            commands::get_recovery_replacement_status,
            commands::request_recovery_replacement,
            commands::cancel_recovery_replacement,
            commands::complete_recovery_replacement,
            commands::unlock_recovery_vault,
            commands::set_unlock_pin,
            commands::remove_unlock_pin,
            commands::unlock_pin_vault,
            commands::enable_windows_hello,
            commands::disable_windows_hello,
            commands::unlock_with_windows_hello,
            commands::set_auto_lock_minutes,
            commands::record_activity,
            commands::get_vault_snapshot,
            commands::get_quick_access_status,
            commands::search_quick_access_items,
            commands::copy_quick_access_field,
            commands::open_quick_access_item,
            commands::get_login_card,
            commands::search_items,
            commands::suggest_field_values,
            commands::check_password_strength,
            commands::check_password_breach,
            commands::start_login_breach_scan,
            commands::get_login_breach_scan_status,
            commands::cancel_login_breach_scan,
            commands::auto_type,
            commands::get_login_summary,
            commands::get_duplicate_groups,
            commands::refresh_totp,
            commands::copy_totp_code,
            commands::list_totp_codes,
            commands::save_login,
            commands::mark_login_recovery_not_applicable,
            commands::set_login_folders,
            commands::bulk_assign_folder,
            commands::add_items_tag,
            commands::create_folder,
            commands::rename_folder,
            commands::delete_folder,
            commands::set_item_favourite,
            commands::record_item_use,
            commands::delete_login,
            commands::get_identity,
            commands::save_identity,
            commands::delete_identity,
            rollback_guard::get_rollback_notice,
            rollback_guard::accept_rollback,
            commands::get_secure_note,
            commands::save_secure_note,
            commands::set_secure_note_lock,
            commands::delete_secure_note,
            commands::get_card,
            commands::save_card,
            commands::delete_card,
            commands::get_wifi_network,
            commands::save_wifi_network,
            commands::delete_wifi_network,
            commands::get_ssh_key,
            commands::save_ssh_key,
            commands::delete_ssh_key,
            commands::get_software_license,
            commands::save_software_license,
            commands::delete_software_license,
            commands::get_document,
            commands::save_document,
            commands::delete_document,
            commands::add_document_attachment,
            commands::save_document_attachment,
            commands::remove_document_attachment,
            commands::get_custom_record,
            commands::save_custom_record,
            commands::delete_custom_record,
            commands::preview_trashed_item,
            commands::restore_trashed_item,
            commands::delete_trashed_item,
            commands::empty_trash,
            commands::preview_history_version,
            commands::restore_history_version,
            commands::merge_duplicate_logins,
            commands::get_merge_comparison,
            commands::choose_import_file,
            commands::preview_import,
            commands::commit_import,
            commands::cancel_import,
            commands::create_backup,
            commands::choose_backup_export_destination,
            commands::export_backup,
            commands::choose_csv_export_destination,
            commands::export_vault_csv,
            commands::choose_json_export_destination,
            commands::export_vault_json,
            commands::choose_recovery_kit_destination,
            commands::export_recovery_kit,
            commands::delete_local_vault,
            commands::choose_backup_for_restore,
            commands::inspect_backup,
            commands::verify_backup,
            commands::restore_backup,
            commands::lock_vault,
            commands::get_recovery_health,
            commands::grant_presence,
            commands::check_release_presence,
            commands::reveal_login_secret,
            commands::check_login_breach,
            commands::release_item_field,
            commands::copy_item_field,
            commands::link_desktop_service,
            commands::inspect_custom_server,
            commands::link_custom_server,
            commands::get_service_connection_status,
            commands::get_service_account,
            commands::disconnect_service,
            commands::check_desktop_update,
            commands::download_and_install_desktop_update,
            commands::record_diagnostic,
            commands::get_diagnostic_status,
            commands::choose_diagnostics_destination,
            commands::export_diagnostics,
            commands::clear_diagnostics,
            commands::prepare_diagnostics_report,
            commands::send_diagnostics_report,
            commands::save_diagnostics_report,
            commands::close_diagnostics_report,
            adapters::platform::external_url::open_external_url,
            adapters::platform::external_url::open_sesame_page,
            commands::get_browser_integration_status,
            commands::repair_browser_integration,
            commands::manage_browser_pairing,
            commands::get_browser_approval_wait,
            commands::get_pending_browser_unlock,
            commands::get_pending_browser_fill,
            commands::resolve_browser_fill,
            commands::get_pending_browser_save,
            commands::resolve_browser_save,
            commands::never_save_browser_site,
            commands::list_never_save_sites,
            commands::remove_never_save_site,
            commands::get_email_alias_settings,
            commands::save_email_alias_settings,
            commands::remove_email_alias_settings,
            commands::create_email_alias,
            commands::get_pending_browser_identity_fill,
            commands::resolve_browser_identity_fill,
            commands::get_pending_browser_card_fill,
            commands::resolve_browser_card_fill,
            commands::get_pending_browser_totp_fill,
            commands::resolve_browser_totp_fill,
            commands::get_pending_browser_change,
            commands::resolve_browser_change,
            commands::get_pending_browser_create,
            commands::resolve_browser_create,
            commands::list_pending_changes,
            commands::keep_pending_change,
            commands::go_back_pending_change,
            commands::discard_pending_login,
            commands::get_release_record,
            commands::get_release_record_status,
            commands::get_release_record_hint,
            commands::set_release_record_retention,
            commands::clear_release_record,
            commands::get_pending_terminal_request,
            commands::get_terminal_approval_wait,
            commands::resolve_terminal_request,
            commands::set_terminal_clipboard_clear_seconds,
            commands::list_terminal_permissions,
            commands::forget_terminal_permissions,
            commands::get_terminal_status,
            capabilities::get_platform_capabilities,
            clipboard::copy_secret,
            clipboard::clear_clipboard_if_unchanged,
            desktop_shell::set_tray_enabled,
            desktop_shell::set_quick_access_shortcut,
            desktop_shell::get_autostart_enabled,
            desktop_shell::set_autostart_enabled,
            desktop_settings::get_website_icons_enabled,
            desktop_settings::set_website_icons_enabled,
            desktop_settings::get_screen_capture_allowed,
            desktop_settings::set_screen_capture_allowed,
            desktop_settings::get_require_password_for_secrets,
            desktop_settings::set_require_password_for_secrets,
            desktop_settings::save_desktop_preferences,
            website_icons::get_website_icon,
            website_icons::clear_website_icon_cache,
            website_icons::get_website_icon_cache_status,
            commands::sync::sync_status,
            commands::sync::sync_local_status,
            commands::sync::sync_server_offers_sync,
            commands::sync::sync_create_vault,
            commands::sync::sync_disable,
            commands::sync::sync_reset_vault,
            commands::sync_pairing::sync_pairing_code,
            commands::sync_pairing::sync_cancel_pairing,
            commands::sync_pairing::sync_approve_with_code,
            commands::sync_pairing::sync_join_with_code,
            commands::sync_transfer::sync_upload_vault,
            commands::sync_transfer::sync_download_vault,
            commands::sync_transfer::sync_take_new_key,
            commands::sync_transfer::sync_confirm_new_kit,
            commands::sync_transfer::sync_check_fork_again,
            commands::sync_transfer::sync_conflict_details,
            commands::sync_transfer::sync_resolve_conflict,
            commands::sync_transfer::sync_list_conflict_backups,
            commands::sync_transfer::sync_restore_conflict_backup,
            commands::sync_transfer::sync_remove_device,
            commands::sync_transfer::sync_rotate_vault_key,
            commands::sync_transfer::sync_upgrade_device_key,
            commands::sync_transfer::sync_prepare_key_change,
            commands::sync_transfer::sync_cancel_key_change,
            commands::sync_transfer::sync_coordinator_status,
            commands::sync_transfer::sync_now,
            $($extra,)*
        ]
    };
}

macro_rules! sesame_handler {
    () => {
        sesame_invoke_handler![]
    };
}

#[cfg(feature = "wdio")]
macro_rules! sesame_wdio_handler {
    () => {
        sesame_invoke_handler![
            desktop_e2e::desktop_e2e_config,
            commands::wdio_issue_file_choice,
        ]
    };
}

#[cfg(all(windows, not(debug_assertions)))]
const WEBVIEW2_ENVIRONMENT_OVERRIDES: [&str; 7] = [
    "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS",
    "WEBVIEW2_WAIT_FOR_SCRIPT_DEBUGGER",
    "WEBVIEW2_PIPE_FOR_SCRIPT_DEBUGGER",
    "WEBVIEW2_USER_DATA_FOLDER",
    "WEBVIEW2_BROWSER_EXECUTABLE_FOLDER",
    "WEBVIEW2_RELEASE_CHANNELS",
    "WEBVIEW2_CHANNEL_SEARCH_KIND",
];

#[cfg(all(windows, not(debug_assertions)))]
fn prepare_release_webview_environment() {
    for variable in WEBVIEW2_ENVIRONMENT_OVERRIDES {
        std::env::remove_var(variable);
    }
}

#[cfg(all(target_os = "linux", not(debug_assertions), not(feature = "wdio")))]
fn prepare_release_webview_environment() {
    adapters::platform::webview_environment::remove_inspection_variables();
}

#[cfg(not(any(
    all(windows, not(debug_assertions)),
    all(target_os = "linux", not(debug_assertions), not(feature = "wdio"))
)))]
fn prepare_release_webview_environment() {}

#[allow(clippy::expect_used)]
pub fn run() {
    // Before Tauri or WebView2 loads any optional DLL; a failure restores the unsafe search path.
    if dll_search::harden_process().is_err() {
        std::process::exit(1);
    }
    if crash_protection::harden_process().is_err() {
        std::process::exit(1);
    }
    prepare_release_webview_environment();
    #[cfg(target_os = "linux")]
    let sandbox = adapters::platform::webview_sandbox::prepare();
    let context = tauri::generate_context!();
    #[cfg(target_os = "linux")]
    if let Err(unavailable) = sandbox {
        adapters::platform::webview_sandbox::refuse(context, unavailable);
        return;
    }
    let (browser_approvals, terminal_approvals) = approval_states();
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            desktop_shell::show_main_window(app);
        }))
        .plugin(adapters::platform::navigation_guard::plugin())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec![desktop_shell::MINIMIZED_LAUNCH_ARG]),
        ))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, _shortcut, event| {
                    if event.state == tauri_plugin_global_shortcut::ShortcutState::Pressed {
                        desktop_shell::toggle_quick_access(app);
                    }
                })
                .build(),
        )
        .manage(vault::VaultState::default())
        .manage(commands::BreachScanState::default())
        .manage(commands::FileSelectionState::default())
        .manage(browser_approvals)
        .manage(browser_pairing::Pairings::default())
        .manage(terminal_approvals)
        .manage(terminal::TerminalListener::default())
        .manage(terminal::TerminalAllowances::default())
        .manage(release::ReleasePresence::default())
        .manage(rollback_guard::RollbackGuard::default())
        .manage(desktop_shell::DesktopShellState::default())
        .manage(clipboard::ClipboardGuard::default())
        .manage(diagnostics::DiagnosticReportState::default())
        .setup(|app| {
            if !adapters::platform::profile_access::claim(app) {
                return Ok(());
            }
            if let Some(public_key) =
                adapters::network::public_updates::updater_public_key_if_configured()
            {
                app.handle().plugin(
                    tauri_plugin_updater::Builder::new()
                        .pubkey(public_key)
                        .build(),
                )?;
            }
            diagnostics::install_panic_hook(app.handle().clone());
            commands::load_release_record_settings(app.handle());
            desktop_settings::load_presence_settings(app.handle());
            desktop_shell::setup(app)?;
            desktop_shell::register_startup_shortcut(app);
            match browser_host::install() {
                Ok(_) => {
                    diagnostics::record_browser_host_registration(app.handle(), "registration_ok")
                }
                Err(error) => diagnostics::record_browser_host_registration(
                    app.handle(),
                    error.diagnostic_code(),
                ),
            }
            if browser_fill::start(app.handle().clone()).is_err() {
                diagnostics::record_browser_host_registration(app.handle(), "pipe_server_failed");
            }
            let _ = terminal::start(app.handle().clone());
            session_guard::start(app.handle().clone());
            Ok(())
        })
        .on_window_event(desktop_shell::handle_window_event);

    let builder = builder
        .manage(sync::coordinator::Coordinator::new())
        .manage(sync::key_change::PreparedKeyChange::default());

    #[cfg(feature = "wdio")]
    let builder = builder.invoke_handler(sesame_wdio_handler!());
    #[cfg(not(feature = "wdio"))]
    let builder = builder.invoke_handler(sesame_handler!());

    builder
        .build(context)
        .expect("error while building Sesame desktop application")
        .run(|app, event| {
            if matches!(event, tauri::RunEvent::ExitRequested { .. }) {
                desktop_shell::lock_vault_if_unlocked(app);
                browser_fill::cancel_pending_approvals(app);
            }
            if matches!(event, tauri::RunEvent::Exit) {
                use tauri::Manager;
                clipboard::release(&app.state::<clipboard::ClipboardGuard>());
            }
        });
}

fn approval_states() -> (browser_fill::BrowserFillState, terminal::CliApprovalState) {
    let slot = application::approval_slot::ApprovalSlot::default();
    (
        browser_fill::BrowserFillState::sharing(slot.clone()),
        terminal::CliApprovalState::sharing(slot),
    )
}

#[cfg(target_os = "linux")]
pub fn run_terminal_command() -> Option<i32> {
    let arguments: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    if !arguments
        .first()
        .is_some_and(terminal_client::is_terminal_verb)
    {
        return None;
    }
    Some(terminal_client::run_from_environment(
        &arguments,
        app_identity::APP_VERSION,
    ))
}

#[cfg(not(target_os = "linux"))]
pub fn run_terminal_command() -> Option<i32> {
    None
}

pub fn run_terminal_client() -> i32 {
    if dll_search::harden_process().is_err() {
        return terminal_client::EXIT_FAILED;
    }
    #[cfg(windows)]
    if crash_protection::harden_process().is_err() {
        return terminal_client::EXIT_FAILED;
    }
    let arguments: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    #[cfg(windows)]
    if let Some(request) = machine_path::requested(&arguments) {
        return adapters::platform::system_path::run(request);
    }
    terminal_client::run_from_environment(&arguments, app_identity::APP_VERSION)
}

pub fn run_browser_host() {
    // Same DLL search hardening before the sidecar's first native-messaging request.
    if dll_search::harden_process().is_err() {
        std::process::exit(1);
    }
    #[cfg(windows)]
    if crash_protection::harden_process().is_err() {
        std::process::exit(1);
    }
    browser_host::run();
}
