use mypikpak_core::drive::{
    COPY_OPERATION, CREATE_FOLDER_OPERATION, FACET_OPERATION, GET_OPERATION, LIST_OPERATION,
    MOVE_OPERATION, RENAME_OPERATION, STAR_OPERATION,
};
use mypikpak_domain::drive::{EntryId, MutationReceiptId};
use tauri::{Runtime, State, WebviewWindow};

use crate::{
    ipc::{
        access,
        dto::{
            CreateFolderResultDto, DriveBatchInputDto, DriveBatchResultDto,
            DriveCreateFolderInputDto, DriveEntryDetailDto, DriveFoldersDto,
            DriveForceSyncInputDto, DriveGetInputDto, DriveListFacetInputDto,
            DriveListFoldersInputDto, DriveListInputDto, DrivePageDto, DriveRenameInputDto,
            DriveSetStarredInputDto, ReconcileInputDto, ReconcileResultDto, RenameResultDto,
        },
        error::{DriveContext, IpcError},
    },
    wiring::AppState,
};

const ROOT_LABEL: &str = "全部文件";

#[tauri::command]
#[specta::specta]
pub async fn drive_force_sync<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: DriveForceSyncInputDto,
) -> Result<(), IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    state
        .search
        .force_l3_for_session(&input.expected_session_id)
        .map_err(|error| IpcError::drive(error, DriveContext::Initial, LIST_OPERATION))
}

async fn target_label(
    drive: &mypikpak_core::drive::DriveService,
    expected_session_id: &str,
    target: Option<&EntryId>,
) -> String {
    match target {
        Some(target_id) => drive
            .get_entry(expected_session_id, target_id)
            .await
            .map(|detail| detail.entry.name)
            .unwrap_or_else(|_| target_id.0.clone()),
        None => ROOT_LABEL.into(),
    }
}

async fn unknown_receipt(
    drive: &mypikpak_core::drive::DriveService,
    expected_session_id: &str,
    request_id: &str,
) -> Option<String> {
    drive
        .pending_receipt(expected_session_id, request_id)
        .await
        .ok()
        .map(|receipt| receipt.0)
}

async fn mutation_unknown_error(
    drive: &mypikpak_core::drive::DriveService,
    expected_session_id: &str,
    request_id: &str,
    operation: &'static str,
) -> IpcError {
    let receipt = unknown_receipt(drive, expected_session_id, request_id).await;
    IpcError::unknown(operation, receipt, "drive.mutation_unknown")
}

#[tauri::command]
#[specta::specta]
pub async fn drive_list<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: DriveListInputDto,
) -> Result<DrivePageDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let context = if input.cursor.is_some() {
        DriveContext::Append
    } else {
        DriveContext::Initial
    };
    let expected = input.expected_session_id.clone();
    state
        .drive
        .list_directory(&expected, input.into())
        .await
        .and_then(DrivePageDto::try_from)
        .map_err(|error| IpcError::drive(error, context, LIST_OPERATION))
}

#[tauri::command]
#[specta::specta]
pub async fn drive_list_facet<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: DriveListFacetInputDto,
) -> Result<DrivePageDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let context = if input.cursor.is_some() {
        DriveContext::Append
    } else {
        DriveContext::Initial
    };
    let expected = input.expected_session_id.clone();
    state
        .drive
        .list_facet(&expected, input.into())
        .await
        .and_then(DrivePageDto::try_from)
        .map_err(|error| IpcError::drive(error, context, FACET_OPERATION))
}

#[tauri::command]
#[specta::specta]
pub async fn drive_get<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: DriveGetInputDto,
) -> Result<DriveEntryDetailDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    state
        .drive
        .get_entry(&input.expected_session_id, &EntryId(input.entry_id))
        .await
        .and_then(DriveEntryDetailDto::try_from)
        .map_err(|error| IpcError::drive(error, DriveContext::Details, GET_OPERATION))
}

#[tauri::command]
#[specta::specta]
pub async fn drive_create_folder<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: DriveCreateFolderInputDto,
) -> Result<CreateFolderResultDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let expected = input.expected_session_id.clone();
    let request_id = input.request_id.clone();
    let outcome = state
        .drive
        .create_folder(
            &expected,
            &request_id,
            input.parent_id.map(EntryId),
            input.name,
        )
        .await;
    let outcome = match outcome {
        Ok(outcome) => outcome,
        Err(mypikpak_domain::error::DomainError::MutationUnknown) => {
            return Err(mutation_unknown_error(
                state.drive.as_ref(),
                &expected,
                &request_id,
                CREATE_FOLDER_OPERATION,
            )
            .await);
        }
        Err(error) => {
            return Err(IpcError::write(
                error,
                CREATE_FOLDER_OPERATION,
                "drive.mutation_failed",
            ));
        }
    };
    outcome.try_into().map_err(IpcError::from)
}

#[tauri::command]
#[specta::specta]
pub async fn drive_rename<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: DriveRenameInputDto,
) -> Result<RenameResultDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let expected = input.expected_session_id.clone();
    let request_id = input.request_id.clone();
    let outcome = state
        .drive
        .rename_entry(
            &expected,
            &request_id,
            EntryId(input.entry_id),
            input.new_name,
        )
        .await;
    let outcome = match outcome {
        Ok(outcome) => outcome,
        Err(mypikpak_domain::error::DomainError::MutationUnknown) => {
            return Err(mutation_unknown_error(
                state.drive.as_ref(),
                &expected,
                &request_id,
                RENAME_OPERATION,
            )
            .await);
        }
        Err(error) => {
            return Err(IpcError::write(
                error,
                RENAME_OPERATION,
                "drive.mutation_failed",
            ));
        }
    };
    outcome.try_into().map_err(IpcError::from)
}

#[tauri::command]
#[specta::specta]
pub async fn drive_set_starred<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: DriveSetStarredInputDto,
) -> Result<crate::ipc::dto::BatchResultsDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let expected = input.expected_session_id.clone();
    let request_id = input.request_id.clone();
    let ids = input.entry_ids.into_iter().map(EntryId).collect::<Vec<_>>();
    match state
        .drive
        .set_starred(&expected, &request_id, ids, input.starred)
        .await
    {
        Ok(results) => Ok(crate::ipc::dto::BatchResultsDto {
            results: crate::ipc::dto::batch_results(results),
        }),
        Err(mypikpak_domain::error::DomainError::MutationUnknown) => Err(mutation_unknown_error(
            state.drive.as_ref(),
            &expected,
            &request_id,
            STAR_OPERATION,
        )
        .await),
        Err(error) => Err(IpcError::write(
            error,
            STAR_OPERATION,
            "drive.mutation_failed",
        )),
    }
}

#[tauri::command]
#[specta::specta]
pub async fn drive_list_folders<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: DriveListFoldersInputDto,
) -> Result<DriveFoldersDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let context = if input.cursor.is_some() {
        DriveContext::Append
    } else {
        DriveContext::Initial
    };
    state
        .drive
        .list_folders(
            &input.expected_session_id,
            input.parent_id.map(EntryId),
            input.cursor,
        )
        .await
        .and_then(DriveFoldersDto::try_from)
        .map_err(|error| IpcError::drive(error, context, LIST_OPERATION))
}

#[tauri::command]
#[specta::specta]
pub async fn drive_move<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: DriveBatchInputDto,
) -> Result<DriveBatchResultDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    drive_batch(state, input, MOVE_OPERATION, true).await
}

#[tauri::command]
#[specta::specta]
pub async fn drive_copy<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: DriveBatchInputDto,
) -> Result<DriveBatchResultDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    drive_batch(state, input, COPY_OPERATION, false).await
}

async fn drive_batch(
    state: State<'_, AppState>,
    input: DriveBatchInputDto,
    operation: &'static str,
    is_move: bool,
) -> Result<DriveBatchResultDto, IpcError> {
    let expected = input.expected_session_id.clone();
    let request_id = input.request_id.clone();
    let ids = input.entry_ids.into_iter().map(EntryId).collect::<Vec<_>>();
    let target = input.target_folder_id.map(EntryId);
    let results = if is_move {
        state
            .drive
            .move_entries(&expected, &request_id, ids, target.clone())
            .await
    } else {
        state
            .drive
            .copy_entries(&expected, &request_id, ids, target.clone())
            .await
    };
    let results = match results {
        Ok(results) => results,
        Err(mypikpak_domain::error::DomainError::MutationUnknown) => {
            return Err(mutation_unknown_error(
                state.drive.as_ref(),
                &expected,
                &request_id,
                operation,
            )
            .await);
        }
        Err(error) => return Err(IpcError::write(error, operation, "drive.mutation_failed")),
    };
    let target_label = target_label(state.drive.as_ref(), &expected, target.as_ref()).await;
    Ok(DriveBatchResultDto {
        results: crate::ipc::dto::batch_results(results),
        target_label,
    })
}

#[tauri::command]
#[specta::specta]
pub async fn drive_reconcile_mutation<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: ReconcileInputDto,
) -> Result<ReconcileResultDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    state
        .drive
        .reconcile_mutation(
            &input.expected_session_id,
            &MutationReceiptId(input.mutation_receipt_id),
        )
        .await
        .map(ReconcileResultDto::from)
        .map_err(|error| {
            IpcError::write(error, "drive.reconcile_mutation", "drive.mutation_failed")
        })
}
