use mypikpak_core::{
    drive::{
        COPY_OPERATION, CREATE_FOLDER_OPERATION, FACET_OPERATION, GET_OPERATION, LIST_OPERATION,
        MOVE_OPERATION, RENAME_OPERATION, STAR_OPERATION,
    },
    thumbnails::ThumbnailCancelToken,
};
use mypikpak_domain::drive::{EntryId, EntryKind, MutationReceiptId};
use tauri::{Runtime, State, WebviewWindow, ipc::Channel};

use crate::{
    ipc::{
        access,
        dto::{
            CreateFolderResultDto, DriveBatchInputDto, DriveBatchResultDto,
            DriveCancelThumbnailsInputDto, DriveChangeDto, DriveCreateFolderInputDto,
            DriveDisplayListInputDto, DriveDisplayListOutputDto, DriveDisplaySetInputDto,
            DriveEntryDetailDto, DriveFolderPreviewsInputDto, DriveFoldersDto,
            DriveForceSyncInputDto, DriveGetInputDto, DriveListFacetInputDto,
            DriveListFoldersInputDto, DriveListInputDto, DrivePageDto, DrivePreviewChildDto,
            DriveRenameInputDto, DriveSetStarredInputDto, DriveSubscribeChangesInputDto,
            DriveThumbnailHandleDto, DriveThumbnailHandlesInputDto, FolderDisplayModeDto,
            ReconcileInputDto, ReconcileResultDto, RenameResultDto,
        },
        error::{DriveContext, IpcError},
    },
    wiring::{AppState, StreamKind, thumb_handle_url},
};

const ROOT_LABEL: &str = "全部文件";
const INITIAL_PREVIEW_FOLDERS: usize = 48;

#[tauri::command]
#[specta::specta]
pub async fn drive_subscribe_changes<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: DriveSubscribeChangesInputDto,
    on_event: Channel<DriveChangeDto>,
) -> Result<(), IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let expected_session_id = input.expected_session_id;
    state
        .session
        .committed_account(&expected_session_id)
        .map_err(|error| IpcError::drive(error, DriveContext::Initial, LIST_OPERATION))?;
    let label = window.label().to_owned();
    state.streams.abort(&label, StreamKind::DriveChanges);
    let search = state.search.clone();
    let session = state.session.clone();
    let mut events = search.subscribe_drive_changes();
    let generation = state.streams.next_generation();
    state
        .streams
        .replace(&label, StreamKind::DriveChanges, generation, async move {
            while let Some(change) = events.recv().await {
                let Ok(account) = session.committed_account(&expected_session_id) else {
                    break;
                };
                if account != change.account_scope {
                    continue;
                }
                if on_event.send(change.into()).is_err() {
                    break;
                }
            }
        });
    Ok(())
}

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

#[tauri::command]
#[specta::specta]
pub async fn drive_display_list<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: DriveDisplayListInputDto,
) -> Result<DriveDisplayListOutputDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    if input.expected_session_id.trim().is_empty() {
        return Err(IpcError::drive(
            mypikpak_domain::error::DomainError::InvalidInput,
            DriveContext::Initial,
            LIST_OPERATION,
        ));
    }
    let account = state
        .session
        .committed_account(&input.expected_session_id)
        .map_err(|error| IpcError::drive(error, DriveContext::Initial, LIST_OPERATION))?;
    let rows = state
        .display_store
        .list(&account)
        .map_err(|error| IpcError::drive(error, DriveContext::Initial, LIST_OPERATION))?;
    let entries = rows
        .into_iter()
        .map(FolderDisplayModeDto::try_from)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| IpcError::drive(error, DriveContext::Initial, LIST_OPERATION))?;
    Ok(DriveDisplayListOutputDto { entries })
}

#[tauri::command]
#[specta::specta]
pub async fn drive_display_set<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: DriveDisplaySetInputDto,
) -> Result<FolderDisplayModeDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    if input.expected_session_id.trim().is_empty() {
        return Err(IpcError::drive(
            mypikpak_domain::error::DomainError::InvalidInput,
            DriveContext::Initial,
            LIST_OPERATION,
        ));
    }
    let account = state
        .session
        .committed_account(&input.expected_session_id)
        .map_err(|error| IpcError::drive(error, DriveContext::Initial, LIST_OPERATION))?;
    let updated_at_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_millis()).ok())
        .unwrap_or(0);
    let saved = state
        .display_store
        .set(
            &account,
            &mypikpak_domain::drive::FolderDisplayModeUpdate {
                folder_key: input.folder_key,
                sort_field: input.sort_field,
                sort_direction: input.sort_direction,
                pin_folders_top: input.pin_folders_top,
                view_type: input.view_type,
                order_setting_global: input.order_setting_global,
                view_setting_global: input.view_setting_global,
                updated_at_ms,
            },
        )
        .map_err(|error| IpcError::drive(error, DriveContext::Initial, LIST_OPERATION))?;
    FolderDisplayModeDto::try_from(saved)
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
    let local_only = input.local_only;
    let query = input.into();
    let mut page = (if local_only {
        let search = state.search.clone();
        let session = expected.clone();
        tokio::task::spawn_blocking(move || search.local_folder_page_for_session(&session, &query))
            .await
            .map_err(|_| {
                IpcError::drive(
                    mypikpak_domain::error::DomainError::StorageFailed,
                    context,
                    LIST_OPERATION,
                )
            })?
    } else {
        state.drive.list_directory(&expected, query).await
    })
    .and_then(DrivePageDto::try_from)
    .map_err(|error| IpcError::drive(error, context, LIST_OPERATION))?;
    let search = state.search.clone();
    page = tokio::task::spawn_blocking(move || {
        attach_folder_previews(&search, &expected, &mut page);
        page
    })
    .await
    .map_err(|_| {
        IpcError::drive(
            mypikpak_domain::error::DomainError::StorageFailed,
            context,
            LIST_OPERATION,
        )
    })?;
    Ok(page)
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
    let local_only = input.local_only;
    let query = input.into();
    let mut page = (if local_only {
        let search = state.search.clone();
        let session = expected.clone();
        tokio::task::spawn_blocking(move || search.local_facet_page_for_session(&session, &query))
            .await
            .map_err(|_| {
                IpcError::drive(
                    mypikpak_domain::error::DomainError::StorageFailed,
                    context,
                    FACET_OPERATION,
                )
            })?
    } else {
        state.drive.list_facet(&expected, query).await
    })
    .and_then(DrivePageDto::try_from)
    .map_err(|error| IpcError::drive(error, context, FACET_OPERATION))?;
    let search = state.search.clone();
    page = tokio::task::spawn_blocking(move || {
        attach_folder_previews(&search, &expected, &mut page);
        page
    })
    .await
    .map_err(|_| {
        IpcError::drive(
            mypikpak_domain::error::DomainError::StorageFailed,
            context,
            FACET_OPERATION,
        )
    })?;
    Ok(page)
}

/// STU-B01: the persisted first page of a facet for this account and query,
/// read from the WAL pool with no network call. `null` when none exists.
#[tauri::command]
#[specta::specta]
pub async fn drive_facet_snapshot<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: DriveListFacetInputDto,
) -> Result<Option<DrivePageDto>, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let expected = input.expected_session_id.clone();
    let query = input.into();
    let search = state.search.clone();
    let read_expected = expected.clone();
    let page = tokio::task::spawn_blocking(move || {
        search.persisted_facet_page_for_session(&read_expected, &query)
    })
    .await
    .map_err(|_| {
        IpcError::drive(
            mypikpak_domain::error::DomainError::StorageFailed,
            DriveContext::Initial,
            FACET_OPERATION,
        )
    })?
    .map_err(|error| IpcError::drive(error, DriveContext::Initial, FACET_OPERATION))?;
    let Some(page) = page else {
        return Ok(None);
    };
    let mut page = DrivePageDto::try_from(page)
        .map_err(|error| IpcError::drive(error, DriveContext::Initial, FACET_OPERATION))?;
    let search = state.search.clone();
    page = tokio::task::spawn_blocking(move || {
        attach_folder_previews(&search, &expected, &mut page);
        page
    })
    .await
    .map_err(|_| {
        IpcError::drive(
            mypikpak_domain::error::DomainError::StorageFailed,
            DriveContext::Initial,
            FACET_OPERATION,
        )
    })?;
    Ok(Some(page))
}

fn attach_folder_previews(
    search: &mypikpak_core::search::SearchService,
    expected_session_id: &str,
    page: &mut DrivePageDto,
) {
    let folder_ids = inline_preview_folder_ids(page);
    if folder_ids.is_empty() {
        return;
    }
    let previews = search.folder_previews(expected_session_id, &folder_ids);
    page.apply_folder_previews(&previews);
}

fn inline_preview_folder_ids(page: &DrivePageDto) -> Vec<EntryId> {
    page.items
        .iter()
        .filter(|item| item.kind == EntryKind::Folder)
        .take(INITIAL_PREVIEW_FOLDERS)
        .map(|item| EntryId(item.id.clone()))
        .collect()
}

#[tauri::command]
#[specta::specta]
pub async fn drive_folder_previews<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: DriveFolderPreviewsInputDto,
) -> Result<std::collections::HashMap<String, Vec<DrivePreviewChildDto>>, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    if input.folder_ids.len() > 100 {
        return Err(IpcError::drive(
            mypikpak_domain::error::DomainError::InvalidInput,
            DriveContext::Initial,
            LIST_OPERATION,
        ));
    }
    state
        .session
        .committed_account(&input.expected_session_id)
        .map_err(|error| IpcError::drive(error, DriveContext::Initial, LIST_OPERATION))?;
    let search = state.search.clone();
    tokio::task::spawn_blocking(move || {
        let ids = input
            .folder_ids
            .into_iter()
            .map(EntryId)
            .collect::<Vec<_>>();
        search
            .folder_previews(&input.expected_session_id, &ids)
            .into_iter()
            .map(|(id, children)| {
                (
                    id,
                    children
                        .into_iter()
                        .map(|child| DrivePreviewChildDto {
                            id: child.entry_id,
                            category: child.category,
                            modified_at: child.modified_at,
                        })
                        .collect(),
                )
            })
            .collect()
    })
    .await
    .map_err(|_| {
        IpcError::drive(
            mypikpak_domain::error::DomainError::StorageFailed,
            DriveContext::Initial,
            LIST_OPERATION,
        )
    })
}

#[tauri::command]
#[specta::specta]
pub async fn drive_thumbnail_handles<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: DriveThumbnailHandlesInputDto,
) -> Result<Vec<DriveThumbnailHandleDto>, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    if !state.thumbnails.has_remote() {
        return Ok(Vec::new());
    }
    let items: Vec<(EntryId, Option<String>)> = input
        .entries
        .iter()
        .map(|item| (EntryId(item.entry_id.clone()), item.modified_at.clone()))
        .collect();
    let account = state
        .thumbnails
        .prepare_batch(&input.expected_session_id, &items)
        .await
        .map_err(|error| IpcError::drive(error, DriveContext::Initial, LIST_OPERATION))?;
    let mut out = Vec::with_capacity(items.len());
    for (entry_id, modified_at) in items {
        let cancel_token = ThumbnailCancelToken::default();
        if let Some(handle) = state.thumbnail_handles.insert(
            window.label(),
            &input.expected_session_id,
            account.clone(),
            entry_id.clone(),
            modified_at,
            cancel_token,
        ) {
            out.push(DriveThumbnailHandleDto {
                entry_id: entry_id.0,
                url: thumb_handle_url(&handle),
            });
        }
    }
    Ok(out)
}

#[tauri::command]
#[specta::specta]
pub async fn drive_cancel_thumbnails<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: DriveCancelThumbnailsInputDto,
) -> Result<(), IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let ids: Vec<EntryId> = input.entry_ids.into_iter().map(EntryId).collect();
    state.thumbnail_handles.cancel_entries(window.label(), &ids);
    state
        .thumbnails
        .cancel_entries(&input.expected_session_id, &ids)
        .map_err(|error| IpcError::drive(error, DriveContext::Initial, LIST_OPERATION))
}

#[tauri::command]
#[specta::specta]
pub async fn drive_get<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: DriveGetInputDto,
) -> Result<DriveEntryDetailDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    if input.local_only {
        return state
            .search
            .local_detail_for_session(&input.expected_session_id, &input.entry_id)
            .and_then(DriveEntryDetailDto::try_from)
            .map_err(|error| IpcError::drive(error, DriveContext::Details, GET_OPERATION));
    }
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
    if let (Some(pins), mypikpak_domain::drive::RenameOutcome::Renamed(entry)) =
        (state.pins.clone(), &outcome)
    {
        let session = expected.clone();
        let id = entry.id.0.clone();
        let name = entry.name.clone();
        let _ = tokio::task::spawn_blocking(move || pins.rename(&session, &id, &name)).await;
    }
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
    if is_move && let Some(pins) = state.pins.clone() {
        let session = expected.clone();
        let parent = target.as_ref().map(|id| id.0.clone());
        let succeeded: Vec<_> = results
            .iter()
            .filter(|item| item.outcome == mypikpak_domain::drive::MutationOutcome::Succeeded)
            .map(|item| item.entry_id.0.clone())
            .collect();
        let _ = tokio::task::spawn_blocking(move || {
            for id in succeeded {
                let _ = pins.move_to(&session, &id, parent.as_deref());
            }
        })
        .await;
    }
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

#[cfg(test)]
mod perf_r7_tests {
    use super::*;
    use mypikpak_domain::drive::{DriveEntry, DrivePage, EntryCategory};

    #[test]
    fn perf_l03_initial_page_caps_inline_previews_at_48() {
        let items = (0..60)
            .map(|i| DriveEntry {
                width: None,
                height: None,
                id: EntryId(format!("folder-{i}")),
                name: format!("folder-{i}"),
                kind: EntryKind::Folder,
                category: EntryCategory::Folder,
                size_bytes: None,
                content_hash: None,
                modified_at: None,
                created_at: None,
                starred: false,
            })
            .collect();
        let page = DrivePageDto::try_from(DrivePage {
            items,
            next_cursor: None,
        })
        .unwrap();
        let ids = inline_preview_folder_ids(&page);
        assert_eq!(ids.len(), 48);
        assert_eq!(ids[0].0, "folder-0");
        assert_eq!(ids[47].0, "folder-47");
    }
}
