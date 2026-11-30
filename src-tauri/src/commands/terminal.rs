use tauri::{AppHandle, Manager, State};

use crate::adapters::platform::native_confirm;
use crate::application::browser_fill::{
    APPROVAL_BUSY_MESSAGE, APPROVAL_TOO_SOON, APPROVAL_TOO_SOON_MESSAGE,
};
use crate::application::browser_fill_broker::APPROVAL_BUSY;
use crate::application::cli_broker::{
    CliApprovalRequestEvent, CliDecisionInput, CliDecisionKind, PRESENCE_NEEDED,
};
use crate::application::terminal_allowances::TerminalAllowanceList;
use crate::commands::lifecycle::off_window_thread;
use crate::release::ReleasePresence;
use crate::terminal::{CliApprovalState, TerminalAllowances, TerminalListener, TerminalToolStatus};
use crate::vault::{VaultResult, VaultState};

const PRESENCE_NEEDED_MESSAGE: &str = "Enter your master password to send a hidden value.";

#[tauri::command]
pub fn get_pending_terminal_request(
    approvals: State<'_, CliApprovalState>,
) -> Option<CliApprovalRequestEvent> {
    approvals.pending_request()
}

#[tauri::command]
pub fn get_terminal_approval_wait(approvals: State<'_, CliApprovalState>) -> u64 {
    approvals.approval_wait().as_millis() as u64
}

fn terminal_refusal(error: &'static str) -> String {
    match error {
        APPROVAL_TOO_SOON => APPROVAL_TOO_SOON_MESSAGE.to_string(),
        PRESENCE_NEEDED => PRESENCE_NEEDED_MESSAGE.to_string(),
        APPROVAL_BUSY => APPROVAL_BUSY_MESSAGE.to_string(),
        "selectionNotOffered" => "Choose one of the items Sesame offered.".to_string(),
        _ => "This terminal request is no longer waiting in Sesame.".to_string(),
    }
}

#[tauri::command]
pub async fn resolve_terminal_request(
    app: AppHandle,
    decision: CliDecisionInput,
) -> VaultResult<()> {
    off_window_thread(app, move |app| {
        let approvals = app.state::<CliApprovalState>();
        let allowances = app.state::<TerminalAllowances>();
        let vault = app.state::<VaultState>();
        let presence = app.state::<ReleasePresence>();
        let mut decision = decision;
        let presence_ready = presence.require(vault.session_epoch()).is_ok();
        if let Some((claim, prompt)) = approvals
            .begin_native_confirmation(&decision, presence_ready)
            .map_err(terminal_refusal)?
        {
            let approval_id = decision.approval_id.clone();
            let still_waiting = || approvals.is_waiting_for_confirmation(&approval_id);
            if !(native_confirm::confirm(app, &prompt, &still_waiting) && claim.confirm()) {
                decision.decision = CliDecisionKind::Deny;
            }
        }
        let presence_ready = presence.require(vault.session_epoch()).is_ok();
        approvals
            .decide(decision, allowances.revision(), presence_ready)
            .map_err(terminal_refusal)
    })
    .await
}

#[tauri::command]
pub fn set_terminal_clipboard_clear_seconds(
    seconds: u64,
    approvals: State<'_, CliApprovalState>,
) -> VaultResult<()> {
    if approvals.set_clear_after_seconds(seconds) {
        Ok(())
    } else {
        Err("Choose 10, 30 or 60 seconds.".to_string())
    }
}

#[tauri::command]
pub fn list_terminal_permissions(
    allowances: State<'_, TerminalAllowances>,
    vault: State<'_, VaultState>,
) -> TerminalAllowanceList {
    allowances.list(vault.session_epoch())
}

#[tauri::command]
pub fn forget_terminal_permissions(app: AppHandle) {
    crate::terminal::forget_permissions(&app);
}

#[tauri::command]
pub fn get_terminal_status(listener: State<'_, TerminalListener>) -> TerminalToolStatus {
    listener.status()
}
