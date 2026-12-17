use mypikpak_domain::error::DomainError;
use tauri::{Runtime, WebviewWindow};

use crate::{
    ipc::{
        command::{WindowScope, require_scope, run_blocking_or},
        dto::{
            DiagnosticsExportResultDto, DiagnosticsLogLevelDto, DiagnosticsLogUiInputDto,
            DiagnosticsSetDebugInputDto, DiagnosticsStatusDto,
        },
        error::IpcError,
    },
    platform::diag::{DiagEvent, log_event},
    wiring::{
        self, DiagLogLevel, diag_export_bundle, diag_is_debug_enabled, diag_logs_dir_label,
        diag_open_logs_dir, diag_set_debug_enabled,
    },
};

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
    let (level, code) = match input.level {
        DiagnosticsLogLevelDto::Debug => (DiagLogLevel::Debug, "debug"),
        DiagnosticsLogLevelDto::Info => (DiagLogLevel::Info, "info"),
        DiagnosticsLogLevelDto::Warn => (DiagLogLevel::Warn, "warn"),
        DiagnosticsLogLevelDto::Error => (DiagLogLevel::Error, "error"),
    };
    let target = format!("ui:{}", input.source);
    log_event(
        level,
        &target,
        &DiagEvent {
            op: "ui.log",
            code,
            elapsed_ms: None,
            fields: &[("msg", input.message.as_str())],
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
    input: DiagnosticsSetDebugInputDto,
) -> Result<DiagnosticsStatusDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    let enabled = run_blocking_or(
        move || Ok(diag_set_debug_enabled(input.enabled)),
        DomainError::FileFailed,
    )
    .await
    .map_err(IpcError::from)?;
    Ok(DiagnosticsStatusDto {
        debug_enabled: enabled,
        log_dir_label: diag_logs_dir_label(),
    })
}

#[tauri::command]
#[specta::specta]
pub async fn diagnostics_open_logs_dir<R: Runtime>(
    window: WebviewWindow<R>,
) -> Result<(), IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    run_blocking_or(diag_open_logs_dir, DomainError::FileFailed)
        .await
        .map_err(IpcError::from)?;
    log_event(
        DiagLogLevel::Info,
        "diag",
        &DiagEvent {
            op: "diagnostics.open_logs_dir",
            code: "ok",
            elapsed_ms: None,
            fields: &[],
        },
    );
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub async fn diagnostics_export_bundle<R: Runtime>(
    window: WebviewWindow<R>,
) -> Result<DiagnosticsExportResultDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    let folder_label = run_blocking_or(diag_export_bundle, DomainError::FileFailed)
        .await
        .map_err(IpcError::from)?;
    log_event(
        DiagLogLevel::Info,
        "diag",
        &DiagEvent {
            op: "diagnostics.export_bundle",
            code: "ok",
            elapsed_ms: None,
            fields: &[],
        },
    );
    Ok(DiagnosticsExportResultDto { folder_label })
}
