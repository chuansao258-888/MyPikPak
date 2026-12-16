use tauri::{Runtime, State, WebviewWindow};

use crate::{
    ipc::{
        command::{WindowScope, require_scope, timed_command},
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
    require_scope(&window, WindowScope::Workspace)?;
    timed_command(&state, ACCOUNT_SUMMARY_OPERATION, IpcError::from, async {
        state
            .account
            .get_security_summary(&input.expected_session_id)
            .await
            .map(AccountSecuritySummaryDto::from)
    })
    .await
}
