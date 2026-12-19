use std::future::Future;

use mypikpak_core::drive::ReconcileOutcome;
use mypikpak_domain::{drive::MutationReceiptId, error::DomainError};
use tauri::{Runtime, State, WebviewWindow};

use crate::{
    ipc::{
        access,
        dto::{ReconcileInputDto, ReconcileResultDto},
        error::IpcError,
    },
    wiring::AppState,
};

/// A window label source accepted by [`require_scope`]: a live window or a
/// plain label (helpers that only carry the label).
pub trait WindowLabel {
    fn window_label(&self) -> &str;
}

impl<R: Runtime> WindowLabel for &WebviewWindow<R> {
    fn window_label(&self) -> &str {
        self.label()
    }
}

impl WindowLabel for &str {
    fn window_label(&self) -> &str {
        self
    }
}

/// BE-R3: the final form of the six window-access shapes (F6).
pub enum WindowScope<'a> {
    Workspace,
    Login,
    LoginOrWorkspace,
    LoginOrWorkspaceOrClipPopup,
    AnyApp,
    Viewer,
    ClipPopup,
    WorkspaceOrClipPopup,
    MatchingViewer {
        window_id: &'a str,
        operation: &'static str,
    },
}

#[track_caller]
pub fn require_scope(window: impl WindowLabel, scope: WindowScope<'_>) -> Result<(), IpcError> {
    let label = window.window_label();
    match scope {
        WindowScope::Workspace => access::require_window(label, &["workspace"]),
        WindowScope::Login => access::require_window(label, &["login"]),
        WindowScope::LoginOrWorkspace => access::require_window(label, &["login", "workspace"]),
        WindowScope::LoginOrWorkspaceOrClipPopup => {
            if access::is_clip_popup_label(label) {
                Ok(())
            } else {
                access::require_window(label, &["login", "workspace"])
            }
        }
        WindowScope::AnyApp => {
            if label == "workspace" || label == "login" || access::is_valid_viewer_label(label) {
                Ok(())
            } else {
                access::require_window(label, &["workspace", "login"])
            }
        }
        WindowScope::Viewer => access::require_viewer_window(label),
        WindowScope::ClipPopup => access::require_clip_popup_window(label),
        WindowScope::WorkspaceOrClipPopup => access::require_workspace_or_clip_popup(label),
        WindowScope::MatchingViewer {
            window_id,
            operation,
        } => {
            access::require_viewer_window(label)?;
            if window_id != label {
                return Err(IpcError::playback(DomainError::StaleSession, operation));
            }
            Ok(())
        }
    }
}

/// BE-R3: the one blocking shell; a cancelled/panicked blocking task maps to
/// the caller's join error.
pub async fn run_blocking_or<T, F>(f: F, join_error: DomainError) -> Result<T, DomainError>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, DomainError> + Send + 'static,
{
    match mypikpak_core::tasks::spawn_blocking(f).await {
        Ok(result) => result,
        Err(_) => Err(join_error),
    }
}

/// BE-R3: the blocking shell with the stock `StorageFailed` join-error mapping.
pub async fn run_blocking<T, F>(f: F) -> Result<T, DomainError>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, DomainError> + Send + 'static,
{
    run_blocking_or(f, DomainError::StorageFailed).await
}

/// BE-R3: the one timed-command shell; maps the error once and reports
/// `op= code= elapsed_ms=` through `diag_report` exactly once.
pub async fn timed_command<T, E, M, F>(
    state: &AppState,
    operation: &'static str,
    map: M,
    future: F,
) -> Result<T, IpcError>
where
    M: FnOnce(E) -> IpcError,
    F: Future<Output = Result<T, E>>,
{
    let started = crate::wiring::monotonic_now();
    let result = future.await.map_err(map);
    state.diag_report(operation, started, &result);
    result
}

/// BE-R3: the synchronous timed-command shell for commands whose `pub fn`
/// signature is IPC contract surface; maps once and reports through
/// `diag_report` exactly once, like `timed_command`.
pub fn timed_command_sync<T, E, M, F>(
    state: &AppState,
    operation: &'static str,
    map: M,
    body: F,
) -> Result<T, IpcError>
where
    M: FnOnce(E) -> IpcError,
    F: FnOnce() -> Result<T, E>,
{
    let started = crate::wiring::monotonic_now();
    let result = body().map_err(map);
    state.diag_report(operation, started, &result);
    result
}

/// BE-R3: the shared reconcile-mutation command shell; checks the workspace
/// scope, times the service call once and maps the outcome to the DTO.
pub async fn reconcile_mutation_command<R, F, Fut, M>(
    window: &WebviewWindow<R>,
    state: &State<'_, AppState>,
    operation: &'static str,
    input: ReconcileInputDto,
    reconcile: F,
    map_error: M,
) -> Result<ReconcileResultDto, IpcError>
where
    R: Runtime,
    F: FnOnce(String, MutationReceiptId) -> Fut,
    Fut: Future<Output = Result<ReconcileOutcome, DomainError>>,
    M: FnOnce(DomainError) -> IpcError,
{
    require_scope(window, WindowScope::Workspace)?;
    let expected_session_id = input.expected_session_id;
    let receipt = MutationReceiptId(input.mutation_receipt_id);
    timed_command(state, operation, |error| error, async {
        reconcile(expected_session_id, receipt)
            .await
            .map(ReconcileResultDto::from)
            .map_err(map_error)
    })
    .await
}
