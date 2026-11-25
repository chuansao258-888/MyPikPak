use std::time::Instant;

use tauri::{Runtime, State, WebviewWindow};

use crate::{
    ipc::{
        access,
        dto::{AccountSecuritySummaryDto, AccountSummaryInputDto},
        error::IpcError,
    },
    wiring::AppState,
};

const ACCOUNT_SUMMARY_OPERATION: &str = "account_get_security_summary";

#[tauri::command]
#[specta::specta]
pub async fn account_get_security_summary<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: AccountSummaryInputDto,
) -> Result<AccountSecuritySummaryDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let started = Instant::now();
    let result = state
        .account
        .get_security_summary(&input.expected_session_id)
        .await
        .map(AccountSecuritySummaryDto::from)
        .map_err(IpcError::from);
    state.diag_report(ACCOUNT_SUMMARY_OPERATION, started, &result);
    result
}
