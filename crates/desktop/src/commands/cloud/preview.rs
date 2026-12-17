use std::time::Instant;

use mypikpak_core::cloud::ResourceStatus;
use tauri::{Runtime, State, WebviewWindow};

use crate::{
    ipc::{
        dto::{CloudLinkPreviewDto, CloudLinkPreviewInput, LinkPreviewDto, ResourceStatusDto},
        error::IpcError,
    },
    wiring::{AppState, DiagLogLevel, diag_log},
};

use super::*;

const LINK_PREVIEW_OPERATION: &str = "cloud.link.preview";

fn status_dto(status: ResourceStatus) -> ResourceStatusDto {
    match status {
        ResourceStatus::Ok => ResourceStatusDto::Ok,
        ResourceStatus::Limited => ResourceStatusDto::Limited,
        ResourceStatus::Error => ResourceStatusDto::Error,
        ResourceStatus::Other => ResourceStatusDto::Unknown,
    }
}

/// CLD-PV-2/3 (R6/R10): one call per single-link card. The raw link stays in
/// Rust; the DTO carries the sanitized preview and the CLD-09 verdict.
#[tauri::command]
#[specta::specta]
pub async fn cloud_link_preview<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CloudLinkPreviewInput,
) -> Result<CloudLinkPreviewDto, IpcError> {
    require_scope(&window, WindowScope::WorkspaceOrClipPopup)?;
    let started = Instant::now();
    let computed = async {
        require_session(&state, &input.expected_session_id).await?;
        state
            .link_preview(window.label(), &input.expected_session_id, &input.grant_id)
            .await
    }
    .await;
    match computed {
        Ok(result) => {
            diag_log(
                DiagLogLevel::Info,
                "link_preview",
                &format!(
                    "link_preview outcome={} elapsed_ms={}",
                    result.outcome,
                    started.elapsed().as_millis()
                ),
            );
            Ok(CloudLinkPreviewDto {
                preview: result.preview.map(LinkPreviewDto::from),
                resource_status: status_dto(result.status),
            })
        }
        Err(error) => {
            diag_log(
                DiagLogLevel::Warn,
                "link_preview",
                &format!(
                    "link_preview outcome=failed elapsed_ms={}",
                    started.elapsed().as_millis()
                ),
            );
            Err(IpcError::cloud(error, LINK_PREVIEW_OPERATION))
        }
    }
}
