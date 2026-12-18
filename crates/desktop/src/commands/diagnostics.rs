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
    wiring::{
        self, DiagEvent, DiagLogLevel, diag_export_bundle, diag_is_debug_enabled,
        diag_logs_dir_label, diag_open_logs_dir, diag_set_debug_enabled, log_event,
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
}
