use super::*;

#[tauri::command]
#[specta::specta]
pub async fn drive_list_folders<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: DriveListFoldersInputDto,
) -> Result<DriveFoldersDto, IpcError> {
    require_scope(&window, WindowScope::WorkspaceOrClipPopup)?;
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
    require_scope(&window, WindowScope::Workspace)?;
    timed_command(&state, MOVE_OPERATION, |error| error, async {
        drive_batch(state.inner(), input, MOVE_OPERATION, true).await
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn drive_copy<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: DriveBatchInputDto,
) -> Result<DriveBatchResultDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    timed_command(&state, COPY_OPERATION, |error| error, async {
        drive_batch(state.inner(), input, COPY_OPERATION, false).await
    })
    .await
}

async fn drive_batch(
    state: &AppState,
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
        let _ = run_blocking(move || {
            for id in succeeded {
                let _ = pins.move_to(&session, &id, parent.as_deref());
            }
            Ok(())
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
    let drive = state.drive.clone();
    reconcile_mutation_command(
        &window,
        &state,
        RECONCILE_MUTATION_OPERATION,
        input,
        move |expected_session_id, receipt| async move {
            drive
                .reconcile_mutation(&expected_session_id, &receipt)
                .await
        },
        |error| IpcError::write(error, RECONCILE_MUTATION_OPERATION, "drive.mutation_failed"),
    )
    .await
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
