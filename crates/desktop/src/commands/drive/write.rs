use super::*;

#[tauri::command]
#[specta::specta]
pub async fn drive_subscribe_changes<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: DriveSubscribeChangesInputDto,
    on_event: Channel<DriveChangeDto>,
) -> Result<(), IpcError> {
    let events = state.search.subscribe_drive_changes();
    crate::commands::subscribe_account_changes(
        &window,
        &state,
        input.expected_session_id,
        StreamKind::DriveChanges,
        LIST_OPERATION,
        events,
        on_event,
        |change| &change.account_scope,
    )
}

#[tauri::command]
#[specta::specta]
pub async fn drive_force_sync<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: DriveForceSyncInputDto,
) -> Result<(), IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    state
        .search
        .force_l3_for_session(&input.expected_session_id)
        .await
        .map_err(|error| IpcError::drive(error, DriveContext::Initial, LIST_OPERATION))
}

#[tauri::command]
#[specta::specta]
pub async fn drive_create_folder<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: DriveCreateFolderInputDto,
) -> Result<CreateFolderResultDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    timed_command(&state, CREATE_FOLDER_OPERATION, |error| error, async {
        let expected = input.expected_session_id.clone();
        let request_id = input.request_id.clone();
        let parent_id = input.parent_id.clone().map(EntryId);
        let outcome = state
            .drive
            .create_folder(&expected, &request_id, parent_id.clone(), input.name)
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
        // FB-03: the new folder is indexed on the foreground writer lane before
        // the command returns, so an immediate localOnly read already sees it.
        if let mypikpak_domain::drive::FolderCreateOutcome::Created(entry) = &outcome {
            let search = state.search.clone();
            let session = expected.clone();
            let parent = parent_id.clone();
            let entry = entry.clone();
            let _ = run_blocking(move || {
                search.upsert_local_entry_for_session(&session, parent.as_ref(), &entry)
            })
            .await;
        }
        outcome.try_into().map_err(IpcError::from)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn drive_rename<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: DriveRenameInputDto,
) -> Result<RenameResultDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    timed_command(&state, RENAME_OPERATION, |error| error, async {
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
            let _ = run_blocking(move || pins.rename(&session, &id, &name)).await;
        }
        // FB-03: renamed entries are patched on the foreground writer lane too.
        if let mypikpak_domain::drive::RenameOutcome::Renamed(entry) = &outcome {
            let search = state.search.clone();
            let session = expected.clone();
            let entry = entry.clone();
            let _ =
                run_blocking(move || search.rename_local_entry_for_session(&session, &entry)).await;
        }
        outcome.try_into().map_err(IpcError::from)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn drive_set_starred<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: DriveSetStarredInputDto,
) -> Result<crate::ipc::dto::BatchResultsDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    timed_command(&state, STAR_OPERATION, |error| error, async {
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
            Err(mypikpak_domain::error::DomainError::MutationUnknown) => {
                Err(mutation_unknown_error(
                    state.drive.as_ref(),
                    &expected,
                    &request_id,
                    STAR_OPERATION,
                )
                .await)
            }
            Err(error) => Err(IpcError::write(
                error,
                STAR_OPERATION,
                "drive.mutation_failed",
            )),
        }
    })
    .await
}

pub(super) async fn target_label(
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

pub(super) async fn unknown_receipt(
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

pub(super) async fn mutation_unknown_error(
    drive: &mypikpak_core::drive::DriveService,
    expected_session_id: &str,
    request_id: &str,
    operation: &'static str,
) -> IpcError {
    let receipt = unknown_receipt(drive, expected_session_id, request_id).await;
    IpcError::unknown(operation, receipt, "drive.mutation_unknown")
}
