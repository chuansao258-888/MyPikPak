use super::*;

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
    // TL-PR-9: one call registers at most 500 tickets; the excess is ignored.
    const HANDLES_MAX_ENTRIES: usize = 500;
    let dropped = input.entries.len().saturating_sub(HANDLES_MAX_ENTRIES);
    let items: Vec<(EntryId, Option<String>)> = input
        .entries
        .iter()
        .take(HANDLES_MAX_ENTRIES)
        .map(|item| (EntryId(item.entry_id.clone()), item.modified_at.clone()))
        .collect();
    if dropped > 0 {
        crate::wiring::diag_log(
            crate::wiring::DiagLogLevel::Warn,
            "thumb",
            &format!("handles_capped dropped={dropped} max={HANDLES_MAX_ENTRIES}"),
        );
    }
    let requested = items.len();
    let size = match input.size {
        Some(crate::ipc::dto::drive::DriveThumbnailSizeDto::Large) => {
            mypikpak_core::thumbnails::ThumbnailSize::Large
        }
        None => mypikpak_core::thumbnails::ThumbnailSize::Grid,
    };
    let account = state
        .thumbnails
        .prepare_batch_sized(&input.expected_session_id, &items, size)
        .await
        .map_err(|error| {
            crate::wiring::diag_log(
                crate::wiring::DiagLogLevel::Warn,
                "thumb",
                &format!("prepare_batch_err count={requested} err={error:?}"),
            );
            IpcError::drive(error, DriveContext::Initial, LIST_OPERATION)
        })?;
    let mut out = Vec::with_capacity(items.len());
    for (entry_id, modified_at) in items {
        let cancel_token = ThumbnailCancelToken::default();
        if let Some(handle) = state.thumbnail_handles.insert_sized(
            window.label(),
            &input.expected_session_id,
            account.clone(),
            entry_id.clone(),
            modified_at,
            size,
            cancel_token,
        ) {
            out.push(DriveThumbnailHandleDto {
                entry_id: entry_id.0,
                url: thumb_handle_url(&handle),
            });
        }
    }
    crate::wiring::diag_log(
        crate::wiring::DiagLogLevel::Debug,
        "thumb",
        &format!("handles_issued requested={requested} issued={}", out.len()),
    );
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
    let count = input.entry_ids.len();
    let ids: Vec<EntryId> = input.entry_ids.into_iter().map(EntryId).collect();
    state.thumbnail_handles.cancel_entries(window.label(), &ids);
    crate::wiring::diag_log(
        crate::wiring::DiagLogLevel::Debug,
        "thumb",
        &format!("handles_cancelled count={count}"),
    );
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
