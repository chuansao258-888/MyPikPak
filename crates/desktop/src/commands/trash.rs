use mypikpak_core::trash::{
    TRASH_EMPTY_OPERATION, TRASH_LIST_OPERATION, TRASH_PURGE_OPERATION, TRASH_REMOVE_OPERATION,
    TRASH_RESTORE_OPERATION, TrashListOutcome,
};
use mypikpak_domain::drive::{EntryId, FilterCategory, SortDirection};
use mypikpak_domain::error::DomainError;
use mypikpak_domain::trash::{ConfirmationScope, RestoreOutcome, TrashListQuery};
use tauri::{Runtime, State, WebviewWindow, ipc::Channel};

use crate::{
    commands::page_snapshot::{load_page_snapshot, save_page_snapshot},
    ipc::{
        command::{
            WindowScope, reconcile_mutation_command, require_scope, run_blocking, timed_command,
        },
        dto::{
            BatchResultsDto, ConfirmationTicketDto, ReconcileInputDto, ReconcileResultDto,
            TrashChangeDto, TrashDeleteResultDto, TrashEmptyResultDto,
            TrashIssueConfirmationInputDto, TrashListInputDto, TrashMoveInputDto, TrashPageDto,
            TrashRestoreInputDto, TrashRestoreResultDto, TrashSnapshotInputDto,
            TrashSubscribeChangesInputDto, TrashTokenInputDto, batch_results,
        },
        error::{DriveContext, IpcError},
    },
    wiring::{AppState, StreamKind},
};

const ROOT_LABEL: &str = "全部文件";
const TRASH_ISSUE_CONFIRMATION_OPERATION: &str = "trash.issue_confirmation";
const TRASH_RECONCILE_MUTATION_OPERATION: &str = "trash.reconcile_mutation";

fn ids(input: Vec<String>) -> Vec<EntryId> {
    input.into_iter().map(EntryId).collect()
}

fn snapshot_key(filter: FilterCategory, sort: SortDirection) -> String {
    let filter = match filter {
        FilterCategory::All => "all",
        FilterCategory::Folder => "folder",
        FilterCategory::Video => "video",
        FilterCategory::File => "file",
    };
    let sort = match sort {
        SortDirection::Asc => "asc",
        SortDirection::Desc => "desc",
    };
    format!("trash:first:{filter}:{sort}")
}

async fn trash_unknown(
    state: &State<'_, AppState>,
    expected_session_id: &str,
    key: &str,
    operation: &'static str,
) -> IpcError {
    let receipt = state
        .trash
        .pending_receipt(expected_session_id, key)
        .ok()
        .map(|receipt| receipt.0);
    IpcError::unknown(operation, receipt, "trash.mutation_unknown")
}

async fn target_label(
    state: &State<'_, AppState>,
    expected_session_id: &str,
    target: Option<&EntryId>,
) -> String {
    match target {
        Some(target_id) => state
            .drive
            .get_entry(expected_session_id, target_id)
            .await
            .map(|detail| detail.entry.name)
            .unwrap_or_else(|_| target_id.0.clone()),
        None => ROOT_LABEL.into(),
    }
}

#[tauri::command]
#[specta::specta]
pub async fn trash_subscribe_changes<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: TrashSubscribeChangesInputDto,
    on_event: Channel<TrashChangeDto>,
) -> Result<(), IpcError> {
    let events = state.trash.subscribe_changes();
    crate::commands::subscribe_account_changes(
        &window,
        &state,
        input.expected_session_id,
        StreamKind::TrashChanges,
        TRASH_LIST_OPERATION,
        events,
        on_event,
        |change| &change.account_scope,
    )
}

#[tauri::command]
#[specta::specta]
pub async fn trash_move<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: TrashMoveInputDto,
) -> Result<BatchResultsDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    timed_command(&state, TRASH_REMOVE_OPERATION, |error| error, async {
        let expected = input.expected_session_id.clone();
        let request_id = input.request_id.clone();
        match state
            .drive
            .observe_user_write(state.trash.move_to_trash(
                &expected,
                &request_id,
                ids(input.entry_ids),
            ))
            .await
        {
            Ok(results) => {
                if let Some(collections) = state.collections.clone() {
                    let session = expected.clone();
                    let succeeded: Vec<_> = results
                        .iter()
                        .filter(|item| {
                            item.outcome == mypikpak_domain::drive::MutationOutcome::Succeeded
                        })
                        .map(|item| item.entry_id.0.clone())
                        .collect();
                    let _ =
                        run_blocking(move || collections.purge_entries(&session, &succeeded)).await;
                }
                if let Some(pins) = state.pins.clone() {
                    let session = expected.clone();
                    let succeeded: Vec<_> = results
                        .iter()
                        .filter(|item| {
                            item.outcome == mypikpak_domain::drive::MutationOutcome::Succeeded
                        })
                        .map(|item| item.entry_id.0.clone())
                        .collect();
                    let _ = run_blocking(move || {
                        for id in succeeded {
                            let _ = pins.unpin(&session, &id);
                        }
                        Ok(())
                    })
                    .await;
                }
                Ok(BatchResultsDto {
                    results: batch_results(results),
                })
            }
            Err(DomainError::MutationUnknown) => {
                Err(trash_unknown(&state, &expected, &request_id, TRASH_REMOVE_OPERATION).await)
            }
            Err(error) => Err(IpcError::write(
                error,
                TRASH_REMOVE_OPERATION,
                "trash.mutation_failed",
            )),
        }
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn trash_list<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: TrashListInputDto,
) -> Result<TrashPageDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    let context = DriveContext::from_cursor(input.cursor.is_some());
    let expected = input.expected_session_id.clone();
    let first_page = input.cursor.is_none();
    let filter = input.filter_category.unwrap_or_default();
    let sort = input.sort_direction.unwrap_or_default();
    let query: TrashListQuery = input.into();
    let result: Result<TrashPageDto, DomainError> = state
        .trash
        .list_trash(&expected, query)
        .await
        .and_then(|outcome: TrashListOutcome| outcome.try_into());
    if first_page
        && let Ok(page) = &result
        && let Ok(payload) = serde_json::to_string(&page.clone().into_snapshot())
    {
        save_page_snapshot(
            state.inner(),
            &expected,
            &snapshot_key(filter, sort),
            payload,
        )
        .await;
    }
    result.map_err(|error| IpcError::trash(error, context, TRASH_LIST_OPERATION))
}

#[tauri::command]
#[specta::specta]
pub async fn trash_snapshot<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: TrashSnapshotInputDto,
) -> Result<Option<TrashPageDto>, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    let key = snapshot_key(
        input.filter_category.unwrap_or_default(),
        input.sort_direction.unwrap_or_default(),
    );
    let payload = load_page_snapshot(state.inner(), &input.expected_session_id, &key).await;
    Ok(payload.and_then(|json| serde_json::from_str::<TrashPageDto>(&json).ok()))
}

#[tauri::command]
#[specta::specta]
pub async fn trash_restore<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: TrashRestoreInputDto,
) -> Result<TrashRestoreResultDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    timed_command(&state, TRASH_RESTORE_OPERATION, |error| error, async {
        let expected = input.expected_session_id.clone();
        let request_id = input.request_id.clone();
        let target = input.target_folder_id.map(EntryId);
        let outcome = match state
            .trash
            .restore_entries(&expected, &request_id, ids(input.entry_ids), target.clone())
            .await
        {
            Ok(outcome) => outcome,
            Err(DomainError::MutationUnknown) => {
                return Err(
                    trash_unknown(&state, &expected, &request_id, TRASH_RESTORE_OPERATION).await,
                );
            }
            Err(error) => {
                return Err(IpcError::write(
                    error,
                    TRASH_RESTORE_OPERATION,
                    "trash.mutation_failed",
                ));
            }
        };
        match outcome {
            RestoreOutcome::Restored(results) => Ok(TrashRestoreResultDto::Restored {
                results: batch_results(results),
                target_label: target_label(&state, &expected, target.as_ref()).await,
            }),
            RestoreOutcome::OriginalParentMissing {
                missing_ids,
                original_path_label,
            } => Ok(TrashRestoreResultDto::OriginalParentMissing {
                missing_entry_ids: missing_ids.into_iter().map(|id| id.0).collect(),
                original_path_label,
            }),
        }
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn trash_issue_confirmation<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: TrashIssueConfirmationInputDto,
) -> Result<ConfirmationTicketDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    timed_command(
        &state,
        TRASH_ISSUE_CONFIRMATION_OPERATION,
        |error| error,
        async {
            let (scope, operation) = match input.scope {
                crate::ipc::dto::ConfirmationScopeInputDto::DeleteSelected { target_ids } => (
                    ConfirmationScope::DeleteSelected {
                        target_ids: ids(target_ids),
                    },
                    TRASH_PURGE_OPERATION,
                ),
                crate::ipc::dto::ConfirmationScopeInputDto::EmptyAll => (
                    ConfirmationScope::EmptyAll {
                        discovered_total_count: 0,
                        scope_epoch: 0,
                    },
                    TRASH_EMPTY_OPERATION,
                ),
            };
            state
                .trash
                .issue_confirmation(&input.expected_session_id, scope)
                .await
                .map_err(|error| IpcError::trash(error, DriveContext::Initial, operation))?
                .try_into()
                .map_err(IpcError::from)
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn trash_delete_permanently<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: TrashTokenInputDto,
) -> Result<TrashDeleteResultDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    timed_command(&state, TRASH_PURGE_OPERATION, |error| error, async {
        let expected = input.expected_session_id.clone();
        match state
            .trash
            .delete_permanently(&expected, &input.confirmation_token)
            .await
        {
            Ok(outcome) => outcome.try_into().map_err(IpcError::from),
            Err(DomainError::MutationUnknown) => Err(trash_unknown(
                &state,
                &expected,
                &input.confirmation_token,
                TRASH_PURGE_OPERATION,
            )
            .await),
            Err(error) => Err(IpcError::write(
                error,
                TRASH_PURGE_OPERATION,
                "trash.mutation_failed",
            )),
        }
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn trash_empty<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: TrashTokenInputDto,
) -> Result<TrashEmptyResultDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    timed_command(&state, TRASH_EMPTY_OPERATION, |error| error, async {
        let expected = input.expected_session_id.clone();
        match state
            .trash
            .empty_trash(&expected, &input.confirmation_token)
            .await
        {
            Ok(outcome) => outcome.try_into().map_err(IpcError::from),
            Err(DomainError::MutationUnknown) => Err(trash_unknown(
                &state,
                &expected,
                &input.confirmation_token,
                TRASH_EMPTY_OPERATION,
            )
            .await),
            Err(error) => Err(IpcError::write(
                error,
                TRASH_EMPTY_OPERATION,
                "trash.mutation_failed",
            )),
        }
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn trash_reconcile_mutation<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: ReconcileInputDto,
) -> Result<ReconcileResultDto, IpcError> {
    let trash = state.trash.clone();
    reconcile_mutation_command(
        &window,
        &state,
        TRASH_RECONCILE_MUTATION_OPERATION,
        input,
        move |expected_session_id, receipt| async move {
            trash.reconcile(&expected_session_id, &receipt).await
        },
        |error| {
            IpcError::write(
                error,
                TRASH_RECONCILE_MUTATION_OPERATION,
                "trash.mutation_failed",
            )
        },
    )
    .await
}
