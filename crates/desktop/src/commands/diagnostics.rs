use tauri::{Runtime, WebviewWindow};

use crate::{
    ipc::{
        access,
        dto::{
            DiagnosticsExportResultDto, DiagnosticsLogLevelDto, DiagnosticsLogUiInputDto,
            DiagnosticsSetDebugInputDto, DiagnosticsStatusDto,
        },
        error::IpcError,
    },
    wiring::{
        self, DiagLogLevel, diag_export_bundle, diag_is_debug_enabled, diag_log,
        diag_logs_dir_label, diag_open_logs_dir, diag_set_debug_enabled,
    },
};

fn allow_any_app_window(label: &str) -> Result<(), IpcError> {
    if label == "workspace" || label == "login" || access::is_valid_viewer_label(label) {
        Ok(())
    } else {
        access::require_window(label, &["workspace", "login"])
    }
}

#[tauri::command]
#[specta::specta]
pub async fn diagnostics_log_ui<R: Runtime>(
    window: WebviewWindow<R>,
    input: DiagnosticsLogUiInputDto,
) -> Result<(), IpcError> {
    allow_any_app_window(window.label())?;
    let level = match input.level {
        DiagnosticsLogLevelDto::Debug => DiagLogLevel::Debug,
        DiagnosticsLogLevelDto::Info => DiagLogLevel::Info,
        DiagnosticsLogLevelDto::Warn => DiagLogLevel::Warn,
        DiagnosticsLogLevelDto::Error => DiagLogLevel::Error,
    };
    let target = format!("ui:{}", input.source);
    diag_log(level, &target, &input.message);
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub async fn diagnostics_get_status<R: Runtime>(
    window: WebviewWindow<R>,
) -> Result<DiagnosticsStatusDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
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
    access::require_window(window.label(), &["workspace"])?;
    let enabled = tokio::task::spawn_blocking(move || diag_set_debug_enabled(input.enabled))
        .await
        .map_err(|_| IpcError::from(mypikpak_domain::error::DomainError::FileFailed))?;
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
    access::require_window(window.label(), &["workspace"])?;
    tokio::task::spawn_blocking(diag_open_logs_dir)
        .await
        .map_err(|_| IpcError::from(mypikpak_domain::error::DomainError::FileFailed))?
        .map_err(IpcError::from)?;
    wiring::diag_log(DiagLogLevel::Info, "diag", "opened logs directory");
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub async fn diagnostics_export_bundle<R: Runtime>(
    window: WebviewWindow<R>,
) -> Result<DiagnosticsExportResultDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let folder_label = tokio::task::spawn_blocking(diag_export_bundle)
        .await
        .map_err(|_| IpcError::from(mypikpak_domain::error::DomainError::FileFailed))?
        .map_err(IpcError::from)?;
    wiring::diag_log(DiagLogLevel::Info, "diag", "exported diagnostics bundle");
    Ok(DiagnosticsExportResultDto { folder_label })
}
