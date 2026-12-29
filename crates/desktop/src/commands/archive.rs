use mypikpak_core::cloud::{
    ARCHIVE_EXTRACT_OPERATION, ARCHIVE_LIST_OPERATION, ARCHIVE_STATUS_OPERATION, ArchiveIssueInput,
    ArchiveListInput, ExtractInput,
};
use mypikpak_domain::{cloud::SecretPassword, transfers::OperationId};
use tauri::{Runtime, State, WebviewWindow};

use super::cloud::{require_session, session_account};
use crate::{
    ipc::{
        command::{WindowScope, require_scope, timed_command},
        dto::{
            ArchiveExtractStartDto, ArchiveExtractStatusDto, ArchiveIssueDto, ArchiveIssueInputDto,
            ArchiveListInputDto, ArchiveListingDto, ArchiveStartInputDto, ArchiveStatusInputDto,
        },
        error::IpcError,
    },
    wiring::AppState,
};

#[tauri::command]
#[specta::specta]
pub async fn archive_list_entries<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: ArchiveListInputDto,
) -> Result<ArchiveListingDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    timed_command(
        &state,
        ARCHIVE_LIST_OPERATION,
        |error| IpcError::cloud(error, ARCHIVE_LIST_OPERATION),
        async {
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
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn archive_issue_operation_id<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: ArchiveIssueInputDto,
) -> Result<ArchiveIssueDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    timed_command(
        &state,
        ARCHIVE_EXTRACT_OPERATION,
        |error| IpcError::cloud(error, ARCHIVE_EXTRACT_OPERATION),
        async {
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
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn archive_start_extract<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: ArchiveStartInputDto,
) -> Result<ArchiveExtractStartDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    timed_command(
        &state,
        ARCHIVE_EXTRACT_OPERATION,
        |error| IpcError::cloud(error, ARCHIVE_EXTRACT_OPERATION),
        async {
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
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn archive_get_status<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: ArchiveStatusInputDto,
) -> Result<ArchiveExtractStatusDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    timed_command(
        &state,
        ARCHIVE_STATUS_OPERATION,
        |error| IpcError::cloud(error, ARCHIVE_STATUS_OPERATION),
        async {
            require_session(&state, &input.expected_session_id).await?;
            let status = state
                .cloud
                .get_extract_status(&input.expected_session_id, &OperationId(input.operation_id))
                .await?;
            if let Some(archive_id) = status.refresh_archive_id
                && let Some(observed) = &state.upload_observer
                && let Ok(account) = session_account(&state, &input.expected_session_id).await
            {
                observed
                    .entries_converted(&account, None, &[archive_id])
                    .await;
            }
            Ok(ArchiveExtractStatusDto {
                state: status.state.into(),
                completed_count: status.completed_count,
                total_count: status.total_count,
                extract_id: status.extract_id,
                result_folder_id: status.result_folder_id,
                error_code: status.error_code,
                progress: status.progress,
            })
        },
    )
    .await
}
