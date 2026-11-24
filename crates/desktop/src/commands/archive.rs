use std::time::Instant;

use mypikpak_core::cloud::{ArchiveIssueInput, ArchiveListInput, ExtractInput};
use mypikpak_domain::{cloud::SecretPassword, transfers::OperationId};
use tauri::{Runtime, State, WebviewWindow};

use super::cloud::require_session;
use crate::{
    ipc::{
        access,
        dto::{
            ArchiveExtractStartDto, ArchiveExtractStatusDto, ArchiveIssueDto, ArchiveIssueInputDto,
            ArchiveListInputDto, ArchiveListingDto, ArchiveStartInputDto, ArchiveStatusInputDto,
        },
        error::IpcError,
    },
    wiring::AppState,
};

const ARCHIVE_LIST_OPERATION: &str = "archive.list";
const ARCHIVE_ISSUE_OPERATION: &str = "archive.extract";
const ARCHIVE_START_OPERATION: &str = "archive.extract";
const ARCHIVE_STATUS_OPERATION: &str = "archive.status";

#[tauri::command]
#[specta::specta]
pub async fn archive_list_entries<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: ArchiveListInputDto,
) -> Result<ArchiveListingDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let started = Instant::now();
    let result = async {
        require_session(&state, &input.expected_session_id).await?;
        let listing = state
            .cloud
            .list_entries(
                &input.expected_session_id,
                ArchiveListInput {
                    archive_file_id: input.archive_file_id,
                    inner_path: input.inner_path.unwrap_or_default(),
                    cursor: input.cursor,
                    password: input.password.map(SecretPassword::new),
                },
            )
            .await?;
        ArchiveListingDto::try_from(listing)
    }
    .await
    .map_err(|error| IpcError::cloud(error, ARCHIVE_LIST_OPERATION));
    state.diag_report(ARCHIVE_LIST_OPERATION, started, &result);
    result
}

#[tauri::command]
#[specta::specta]
pub async fn archive_issue_operation_id<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: ArchiveIssueInputDto,
) -> Result<ArchiveIssueDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let started = Instant::now();
    let result = async {
        require_session(&state, &input.expected_session_id).await?;
        let operation = state
            .cloud
            .issue_operation_id(
                &input.expected_session_id,
                ArchiveIssueInput {
                    archive_file_id: input.archive_file_id,
                    target_folder_id: input.target_folder_id,
                    selected_paths: input.selected_paths,
                },
            )
            .await?;
        Ok(ArchiveIssueDto {
            operation_id: operation.0,
        })
    }
    .await
    .map_err(|error| IpcError::cloud(error, ARCHIVE_ISSUE_OPERATION));
    state.diag_report(ARCHIVE_ISSUE_OPERATION, started, &result);
    result
}

#[tauri::command]
#[specta::specta]
pub async fn archive_start_extract<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: ArchiveStartInputDto,
) -> Result<ArchiveExtractStartDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let started = Instant::now();
    let result = async {
        require_session(&state, &input.expected_session_id).await?;
        let started_extract = state
            .cloud
            .start_extract(
                &input.expected_session_id,
                ExtractInput {
                    operation_id: OperationId(input.operation_id),
                    archive_file_id: input.archive_file_id,
                    target_folder_id: input.target_folder_id,
                    selected_paths: input.selected_paths,
                    password: input.password.map(SecretPassword::new),
                },
            )
            .await?;
        Ok(ArchiveExtractStartDto {
            operation_id: started_extract.operation_id.0,
            extract_id: started_extract.extract_id,
            state: started_extract.state.into(),
        })
    }
    .await
    .map_err(|error| IpcError::cloud(error, ARCHIVE_START_OPERATION));
    state.diag_report(ARCHIVE_START_OPERATION, started, &result);
    result
}

#[tauri::command]
#[specta::specta]
pub async fn archive_get_status<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: ArchiveStatusInputDto,
) -> Result<ArchiveExtractStatusDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let started = Instant::now();
    let result = async {
        require_session(&state, &input.expected_session_id).await?;
        let status = state
            .cloud
            .get_extract_status(&input.expected_session_id, &OperationId(input.operation_id))
            .await?;
        Ok(ArchiveExtractStatusDto {
            state: status.state.into(),
            completed_count: status.completed_count,
            total_count: status.total_count,
            extract_id: status.extract_id,
        })
    }
    .await
    .map_err(|error| IpcError::cloud(error, ARCHIVE_STATUS_OPERATION));
    state.diag_report(ARCHIVE_STATUS_OPERATION, started, &result);
    result
}
