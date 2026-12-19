use mypikpak_domain::error::DomainError;
use tauri::{Runtime, State, WebviewWindow};

use crate::{
    ipc::{
        command::{WindowScope, require_scope, run_blocking_or, timed_command},
        dto::{
            DiagnosticsExportResultDto, DiagnosticsLogLevelDto, DiagnosticsLogUiInputDto,
            DiagnosticsSetDebugInputDto, DiagnosticsStatusDto,
        },
        error::IpcError,
    },
    wiring::{
        self, AppState, DiagEvent, DiagLogLevel, diag_export_bundle, diag_is_debug_enabled,
        diag_logs_dir_label, diag_open_logs_dir, diag_set_debug_enabled, log_event,
    },
};

const SET_DEBUG_OPERATION: &str = "diagnostics_set_debug_logging";
const OPEN_LOGS_DIR_OPERATION: &str = "diagnostics_open_logs_dir";
const EXPORT_BUNDLE_OPERATION: &str = "diagnostics_export_bundle";

fn allow_any_app_window<R: Runtime>(window: &WebviewWindow<R>) -> Result<(), IpcError> {
    require_scope(window, WindowScope::AnyApp)
}

#[tauri::command]
#[specta::specta]
pub async fn diagnostics_log_ui<R: Runtime>(
    window: WebviewWindow<R>,
    input: DiagnosticsLogUiInputDto,
) -> Result<(), IpcError> {
    allow_any_app_window(&window)?;
    let level = match input.level {
        DiagnosticsLogLevelDto::Debug => DiagLogLevel::Debug,
        DiagnosticsLogLevelDto::Info => DiagLogLevel::Info,
        DiagnosticsLogLevelDto::Warn => DiagLogLevel::Warn,
        DiagnosticsLogLevelDto::Error => DiagLogLevel::Error,
    };
    let target = format!("ui:{}", input.source);
    log_event(
        level,
        &target,
        &DiagEvent {
            op: "legacy",
            code: "-",
            elapsed_ms: None,
            fields: &[("msg", &input.message)],
        },
    );
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub async fn diagnostics_get_status<R: Runtime>(
    window: WebviewWindow<R>,
) -> Result<DiagnosticsStatusDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    Ok(DiagnosticsStatusDto {
        debug_enabled: diag_is_debug_enabled(),
        log_dir_label: diag_logs_dir_label(),
    })
}

#[tauri::command]
#[specta::specta]
pub async fn diagnostics_set_debug_logging<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: DiagnosticsSetDebugInputDto,
) -> Result<DiagnosticsStatusDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    timed_command(
        &state,
        SET_DEBUG_OPERATION,
        |error: DomainError| IpcError::from(error),
        async {
            let enabled = run_blocking_or(
                move || Ok(diag_set_debug_enabled(input.enabled)),
                DomainError::FileFailed,
            )
            .await?;
            Ok(DiagnosticsStatusDto {
                debug_enabled: enabled,
                log_dir_label: diag_logs_dir_label(),
            })
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn diagnostics_open_logs_dir<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
) -> Result<(), IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    timed_command(
        &state,
        OPEN_LOGS_DIR_OPERATION,
        |error: DomainError| IpcError::from(error),
        async {
            run_blocking_or(diag_open_logs_dir, DomainError::FileFailed).await?;
            wiring::log_event(
                DiagLogLevel::Info,
                "diag",
                &wiring::DiagEvent {
                    op: "legacy",
                    code: "-",
                    elapsed_ms: None,
                    fields: &[("msg", "opened logs directory")],
                },
            );
            Ok(())
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn diagnostics_export_bundle<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
) -> Result<DiagnosticsExportResultDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    timed_command(
        &state,
        EXPORT_BUNDLE_OPERATION,
        |error: DomainError| IpcError::from(error),
        async {
            let folder_label = run_blocking_or(diag_export_bundle, DomainError::FileFailed).await?;
            wiring::log_event(
                DiagLogLevel::Info,
                "diag",
                &wiring::DiagEvent {
                    op: "legacy",
                    code: "-",
                    elapsed_ms: None,
                    fields: &[("msg", "exported diagnostics bundle")],
                },
            );
            Ok(DiagnosticsExportResultDto { folder_label })
        },
    )
    .await
}
