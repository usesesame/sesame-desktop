use serde::Serialize;
use tauri::{AppHandle, Manager, State, WebviewWindow};

use crate::adapters::desktop_effects::DesktopHostEffects;
use std::path::{Path, PathBuf};

use crate::adapters::network::account_service::{
    read_service_token, service_api_base_url, service_connection_path,
};
use crate::adapters::network::support_report::{
    destination_for, explain_refusal, link_fingerprint, post_report, read_link, SentReport,
    SupportSendFailure,
};
use crate::application::browser_fill::{
    never_save_browser_site_in_state, never_save_sites_in_state, remove_never_save_site_in_state,
    resolve_browser_card_fill_in_state, resolve_browser_change_in_state,
    resolve_browser_create_in_state, resolve_browser_fill_in_state,
    resolve_browser_identity_fill_in_state, resolve_browser_save_in_state,
    resolve_browser_totp_fill_in_state, ApprovalAnswer, BrowserSaveAnswer,
};
use crate::application::file_choices::{resolve_path, FilePurpose, FileSelectionState};
use crate::application::pending_changes::{
    discard_pending_login_in_state, go_back_pending_change_in_state, keep_pending_change_in_state,
    list_pending_changes_in_state, PendingChangeList,
};
use crate::commands::lifecycle::off_window_thread;
use crate::vault::ServiceConnectionFile;
use crate::vault::{VaultResult, VaultState};
use crate::{browser_fill, browser_host, diagnostics};

#[derive(Serialize, ts_rs::TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticsReportView {
    report_id: String,
    link_id: String,
    text: String,
    event_count: usize,
    dropped_lines: u64,
    linkage: diagnostics::ReportLinkage,
    can_send: bool,
}

fn require_main_window(window: &WebviewWindow) -> VaultResult<()> {
    if window.label() != "main" {
        return Err("This window cannot use the diagnostics report.".into());
    }
    Ok(())
}

fn sync_state_name(app: &AppHandle) -> Option<String> {
    sync_state_name_at(&super::sync::local_data_dir(app).ok()?)
}

fn sync_state_name_at(local_data: &Path) -> Option<String> {
    let store = crate::application::sync::SyncStore::new(local_data.to_path_buf());
    let state = store.load_state().ok()?;
    Some(
        crate::application::sync::local_status_for(state.as_ref(), store.identity_present(), false)
            .state,
    )
}

fn unix_now() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}

pub(crate) struct ReportSources {
    pub log: PathBuf,
    pub local_data: Option<PathBuf>,
    pub connection: PathBuf,
    pub official_base_url: Option<String>,
}

fn report_sources(app: &AppHandle) -> VaultResult<ReportSources> {
    Ok(ReportSources {
        log: diagnostics::log_path(app)?,
        local_data: super::sync::local_data_dir(app).ok(),
        connection: service_connection_path(app)?,
        official_base_url: service_api_base_url().ok(),
    })
}

pub(crate) fn prepare_in(
    sources: &ReportSources,
    held: &diagnostics::DiagnosticReportState,
) -> VaultResult<DiagnosticsReportView> {
    let sync_state = sources.local_data.as_deref().and_then(sync_state_name_at);
    let (linkage, connection) =
        read_link(&sources.connection, sources.official_base_url.as_deref());
    let link_id = link_fingerprint(connection.as_ref());
    let built = diagnostics::build_report_at(&sources.log, sync_state.as_deref(), linkage)?;
    let report_id = held.hold(
        built.text.clone(),
        linkage,
        built.event_count,
        link_id.clone(),
    )?;
    Ok(DiagnosticsReportView {
        report_id,
        link_id,
        text: built.text,
        event_count: built.event_count,
        dropped_lines: built.dropped_lines,
        linkage,
        can_send: sources.official_base_url.is_some(),
    })
}

pub(crate) async fn send_in(
    sources: &ReportSources,
    held: &diagnostics::DiagnosticReportState,
    report_id: &str,
    read_token: impl FnOnce(&ServiceConnectionFile) -> VaultResult<String>,
) -> VaultResult<SentReport> {
    let report = held.held_for(report_id)?;
    let (current, connection) =
        read_link(&sources.connection, sources.official_base_url.as_deref());
    if link_fingerprint(connection.as_ref()) != report.link_id {
        return Err(SupportSendFailure::ConnectionChanged.into());
    }
    let destination = destination_for(
        sources.official_base_url.as_deref(),
        report.linkage,
        current,
        connection.as_ref(),
        read_token,
    )?;
    let mut sent = post_report(&destination, report.text.as_bytes(), unix_now())
        .await
        .map_err(|failure| explain_refusal(failure, report.linkage, report.event_count))?;
    sent.support_url =
        crate::adapters::platform::external_url::support_report_link(&sent.report_code);
    Ok(sent)
}

#[tauri::command]
pub fn record_diagnostic(app: AppHandle, input: diagnostics::DiagnosticInput) -> VaultResult<()> {
    diagnostics::record(&app, input)
}

#[tauri::command]
pub fn get_diagnostic_status(app: AppHandle) -> VaultResult<diagnostics::DiagnosticStatus> {
    diagnostics::status(&app)
}

#[tauri::command]
pub fn export_diagnostics(
    app: AppHandle,
    window: WebviewWindow,
    token: Option<String>,
    destination: Option<String>,
    selection: State<'_, FileSelectionState>,
) -> VaultResult<String> {
    require_main_window(&window)?;
    let destination = resolve_path(
        &selection,
        token.as_deref(),
        destination.as_deref(),
        FilePurpose::DiagnosticsExport,
        true,
    )?;
    diagnostics::export(&app, &destination, sync_state_name(&app).as_deref())
}

#[tauri::command]
pub async fn prepare_diagnostics_report(
    app: AppHandle,
    window: WebviewWindow,
    held: State<'_, diagnostics::DiagnosticReportState>,
) -> VaultResult<DiagnosticsReportView> {
    require_main_window(&window)?;
    prepare_in(&report_sources(&app)?, &held)
}

#[tauri::command]
pub async fn send_diagnostics_report(
    app: AppHandle,
    window: WebviewWindow,
    held: State<'_, diagnostics::DiagnosticReportState>,
    report_id: String,
) -> VaultResult<SentReport> {
    require_main_window(&window)?;
    send_in(
        &report_sources(&app)?,
        &held,
        &report_id,
        read_service_token,
    )
    .await
}

#[tauri::command]
pub fn save_diagnostics_report(
    window: WebviewWindow,
    report_id: String,
    token: Option<String>,
    destination: Option<String>,
    selection: State<'_, FileSelectionState>,
    held: State<'_, diagnostics::DiagnosticReportState>,
) -> VaultResult<String> {
    require_main_window(&window)?;
    let report = held.held_for(&report_id)?;
    let destination = resolve_path(
        &selection,
        token.as_deref(),
        destination.as_deref(),
        FilePurpose::DiagnosticsExport,
        true,
    )?;
    diagnostics::save_report(&destination, &report.text)
}

#[tauri::command]
pub fn close_diagnostics_report(
    window: WebviewWindow,
    held: State<'_, diagnostics::DiagnosticReportState>,
    report_id: String,
) -> VaultResult<()> {
    require_main_window(&window)?;
    held.release_for(&report_id);
    Ok(())
}

#[tauri::command]
pub fn clear_diagnostics(
    app: AppHandle,
    window: WebviewWindow,
    held: State<'_, diagnostics::DiagnosticReportState>,
) -> VaultResult<()> {
    require_main_window(&window)?;
    held.release();
    diagnostics::clear(&app)
}

#[tauri::command]
pub fn get_browser_integration_status() -> VaultResult<browser_host::BrowserIntegrationStatus> {
    Ok(browser_host::status())
}

#[tauri::command]
pub fn manage_browser_pairing(
    window: WebviewWindow,
    vault: State<'_, VaultState>,
    pairings: State<'_, crate::browser_pairing::Pairings>,
    approvals: State<'_, browser_fill::BrowserFillState>,
    action: String,
) -> VaultResult<String> {
    require_main_window(&window)?;
    let result = pairings.manage(&vault, &action)?;
    if action == "forget" {
        approvals.cancel_pending();
    }
    Ok(result)
}

#[tauri::command]
pub fn repair_browser_integration(
    app: AppHandle,
) -> VaultResult<browser_host::BrowserIntegrationStatus> {
    match browser_host::install() {
        Ok(status) => {
            diagnostics::record_browser_host_registration(&app, "registration_ok");
            Ok(status)
        }
        Err(error) => {
            diagnostics::record_browser_host_registration(&app, error.diagnostic_code());
            Err(error.message().to_string())
        }
    }
}

#[tauri::command]
pub async fn resolve_browser_fill(
    app: AppHandle,
    approval_id: String,
    login_id: Option<String>,
) -> VaultResult<ApprovalAnswer> {
    off_window_thread(app, move |app| {
        resolve_browser_fill_in_state(
            &app.state::<browser_fill::BrowserFillState>(),
            &DesktopHostEffects::new(app),
            &approval_id,
            login_id,
        )
    })
    .await
}

#[tauri::command]
pub fn get_browser_approval_wait(state: State<'_, browser_fill::BrowserFillState>) -> u64 {
    state.approval_wait().as_millis() as u64
}

#[tauri::command]
pub fn get_pending_browser_fill(
    state: State<'_, browser_fill::BrowserFillState>,
) -> Option<browser_fill::BrowserFillRequestEvent> {
    browser_fill::pending(state)
}

#[tauri::command]
pub async fn resolve_browser_save(
    app: AppHandle,
    approval_id: String,
    approved: bool,
    selected_id: Option<String>,
) -> VaultResult<BrowserSaveAnswer> {
    off_window_thread(app, move |app| {
        resolve_browser_save_in_state(
            &app.state::<browser_fill::BrowserFillState>(),
            &app.state::<VaultState>(),
            &DesktopHostEffects::new(app),
            &approval_id,
            approved,
            selected_id,
        )
    })
    .await
}

#[tauri::command]
pub fn never_save_browser_site(
    app: AppHandle,
    state: State<'_, browser_fill::BrowserFillState>,
    vault: State<'_, VaultState>,
    approval_id: String,
) -> VaultResult<Vec<String>> {
    never_save_browser_site_in_state(&state, &vault, &DesktopHostEffects::new(&app), &approval_id)
}

#[tauri::command]
pub fn list_never_save_sites(vault: State<'_, VaultState>) -> VaultResult<Vec<String>> {
    never_save_sites_in_state(&vault)
}

#[tauri::command]
pub fn remove_never_save_site(
    vault: State<'_, VaultState>,
    origin: String,
) -> VaultResult<Vec<String>> {
    remove_never_save_site_in_state(&vault, &origin)
}

#[tauri::command]
pub fn get_pending_browser_save(
    state: State<'_, browser_fill::BrowserFillState>,
) -> Option<browser_fill::BrowserSaveRequestEvent> {
    browser_fill::pending_save(state)
}

#[tauri::command]
pub async fn resolve_browser_identity_fill(
    app: AppHandle,
    approval_id: String,
    identity_id: Option<String>,
) -> VaultResult<ApprovalAnswer> {
    off_window_thread(app, move |app| {
        resolve_browser_identity_fill_in_state(
            &app.state::<browser_fill::BrowserFillState>(),
            &DesktopHostEffects::new(app),
            &approval_id,
            identity_id,
        )
    })
    .await
}

#[tauri::command]
pub fn get_pending_browser_identity_fill(
    state: State<'_, browser_fill::BrowserFillState>,
) -> Option<browser_fill::BrowserIdentityRequestEvent> {
    browser_fill::pending_identity(state)
}

#[tauri::command]
pub async fn resolve_browser_card_fill(
    app: AppHandle,
    approval_id: String,
    card_id: Option<String>,
) -> VaultResult<ApprovalAnswer> {
    off_window_thread(app, move |app| {
        resolve_browser_card_fill_in_state(
            &app.state::<browser_fill::BrowserFillState>(),
            &DesktopHostEffects::new(app),
            &approval_id,
            card_id,
        )
    })
    .await
}

#[tauri::command]
pub fn get_pending_browser_card_fill(
    state: State<'_, browser_fill::BrowserFillState>,
) -> Option<browser_fill::BrowserCardRequestEvent> {
    browser_fill::pending_card(state)
}

#[tauri::command]
pub async fn resolve_browser_totp_fill(
    app: AppHandle,
    approval_id: String,
    login_id: Option<String>,
) -> VaultResult<ApprovalAnswer> {
    off_window_thread(app, move |app| {
        resolve_browser_totp_fill_in_state(
            &app.state::<browser_fill::BrowserFillState>(),
            &DesktopHostEffects::new(app),
            &approval_id,
            login_id,
        )
    })
    .await
}

#[tauri::command]
pub fn get_pending_browser_totp_fill(
    state: State<'_, browser_fill::BrowserFillState>,
) -> Option<browser_fill::BrowserTotpRequestEvent> {
    browser_fill::pending_totp(state)
}

#[tauri::command]
pub async fn resolve_browser_change(
    app: AppHandle,
    approval_id: String,
    login_id: Option<String>,
) -> VaultResult<ApprovalAnswer> {
    off_window_thread(app, move |app| {
        resolve_browser_change_in_state(
            &app.state::<browser_fill::BrowserFillState>(),
            &DesktopHostEffects::new(app),
            &approval_id,
            login_id,
        )
    })
    .await
}

#[tauri::command]
pub fn get_pending_browser_change(
    state: State<'_, browser_fill::BrowserFillState>,
) -> Option<browser_fill::BrowserChangeRequestEvent> {
    browser_fill::pending_change(state)
}

#[tauri::command]
pub async fn resolve_browser_create(
    app: AppHandle,
    approval_id: String,
    approved: bool,
    username: Option<String>,
) -> VaultResult<ApprovalAnswer> {
    off_window_thread(app, move |app| {
        resolve_browser_create_in_state(
            &app.state::<browser_fill::BrowserFillState>(),
            &DesktopHostEffects::new(app),
            &approval_id,
            approved,
            username,
        )
    })
    .await
}

#[tauri::command]
pub fn get_pending_browser_unlock(
    state: State<'_, browser_fill::BrowserFillState>,
) -> Option<String> {
    browser_fill::pending_unlock(state)
}

#[tauri::command]
pub fn get_pending_browser_create(
    state: State<'_, browser_fill::BrowserFillState>,
) -> Option<browser_fill::BrowserCreateRequestEvent> {
    browser_fill::pending_create(state)
}

#[tauri::command]
pub fn list_pending_changes(state: State<'_, VaultState>) -> VaultResult<PendingChangeList> {
    list_pending_changes_in_state(&state)
}

#[tauri::command]
pub fn keep_pending_change(
    state: State<'_, VaultState>,
    id: String,
) -> VaultResult<PendingChangeList> {
    keep_pending_change_in_state(&state, &id)
}

#[tauri::command]
pub fn go_back_pending_change(
    state: State<'_, VaultState>,
    id: String,
) -> VaultResult<PendingChangeList> {
    go_back_pending_change_in_state(&state, &id)
}

#[tauri::command]
pub fn discard_pending_login(
    state: State<'_, VaultState>,
    id: String,
) -> VaultResult<PendingChangeList> {
    discard_pending_login_in_state(&state, &id)
}

#[cfg(test)]
#[path = "support_report_flow_tests.rs"]
mod report_flow_tests;
