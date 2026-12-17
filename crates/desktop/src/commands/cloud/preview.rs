use std::time::Instant;

use mypikpak_core::cloud::ResourceStatus;
use tauri::{Runtime, State, WebviewWindow};

use crate::{
    ipc::{
        dto::{CloudLinkPreviewDto, CloudLinkPreviewInput, LinkPreviewDto, ResourceStatusDto},
        error::IpcError,
    },
    platform::diag::{DiagEvent, log_event},
    wiring::{AppState, DiagLogLevel},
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
            let elapsed_ms = started.elapsed().as_millis() as u64;
            let message = format!(
                "link_preview outcome={} elapsed_ms={elapsed_ms}",
                result.outcome
            );
            log_event(
                DiagLogLevel::Info,
                "link_preview",
                &DiagEvent {
                    op: "cloud.link.preview",
                    code: result.outcome,
                    elapsed_ms: Some(elapsed_ms),
                    fields: &[("msg", message.as_str())],
                },
            );
            Ok(CloudLinkPreviewDto {
                preview: result.preview.map(LinkPreviewDto::from),
                resource_status: status_dto(result.status),
            })
        }
        Err(error) => {
            let elapsed_ms = started.elapsed().as_millis() as u64;
            let message = format!("link_preview outcome=failed elapsed_ms={elapsed_ms}");
            log_event(
                DiagLogLevel::Warn,
                "link_preview",
                &DiagEvent {
                    op: "cloud.link.preview",
                    code: "failed",
                    elapsed_ms: Some(elapsed_ms),
                    fields: &[("msg", message.as_str())],
                },
            );
            Err(IpcError::cloud(error, LINK_PREVIEW_OPERATION))
        }
    }
}
