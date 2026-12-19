use super::*;

const CREATE_OPERATION: &str = "collection_create";
const RENAME_OPERATION: &str = "collection_rename";
const MOVE_OPERATION: &str = "collection_move";
const DELETE_OPERATION: &str = "collection_delete";
const RESTORE_OPERATION: &str = "collection_restore";

#[tauri::command]
#[specta::specta]
pub async fn collection_list_tree<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CollectionSessionInput,
) -> Result<Vec<CollectionNodeDto>, IpcError> {
    let svc = service(&window, &state, &input.expected_session_id)?;
    run_blocking(move || {
        svc.list_tree(&input.expected_session_id)?
            .into_iter()
            .map(TryInto::try_into)
            .collect::<Result<_, DomainError>>()
    })
    .await
    .map_err(error)
}

#[tauri::command]
#[specta::specta]
pub async fn collection_create<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CollectionCreateInput,
) -> Result<CollectionNodeDto, IpcError> {
    let svc = service(&window, &state, &input.expected_session_id)?;
    let state_ref: &AppState = &state;
    timed_command(&state, CREATE_OPERATION, error, async move {
        let clock = state_ref.clock.clone();
        run_blocking(move || {
            svc.create(
                &input.expected_session_id,
                input.parent_id.as_deref(),
                &input.name,
                clock_now_ms(&clock)?,
            )?
            .try_into()
        })
        .await
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn collection_rename<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CollectionRenameInput,
) -> Result<CollectionNodeDto, IpcError> {
    let svc = service(&window, &state, &input.expected_session_id)?;
    let state_ref: &AppState = &state;
    timed_command(&state, RENAME_OPERATION, error, async move {
        let clock = state_ref.clock.clone();
        run_blocking(move || {
            svc.rename(
                &input.expected_session_id,
                &input.collection_id,
                &input.name,
                clock_now_ms(&clock)?,
            )?
            .try_into()
        })
        .await
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn collection_move<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CollectionMoveInput,
) -> Result<(), IpcError> {
    let svc = service(&window, &state, &input.expected_session_id)?;
    timed_command(&state, MOVE_OPERATION, error, async move {
        run_blocking(move || {
            svc.move_collection(
                &input.expected_session_id,
                &input.collection_id,
                input.new_parent_id.as_deref(),
                input.before_id.as_deref(),
            )
        })
        .await
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn collection_delete<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CollectionIdInput,
) -> Result<DeletedCollectionSnapshotDto, IpcError> {
    let svc = service(&window, &state, &input.expected_session_id)?;
    timed_command(&state, DELETE_OPERATION, error, async move {
        run_blocking(move || {
            svc.delete(&input.expected_session_id, &input.collection_id)
                .map(Into::into)
        })
        .await
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn collection_restore<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CollectionRestoreInput,
) -> Result<(), IpcError> {
    let svc = service(&window, &state, &input.expected_session_id)?;
    let snapshot = input.snapshot.into();
    timed_command(&state, RESTORE_OPERATION, error, async move {
        run_blocking(move || svc.restore(&input.expected_session_id, snapshot)).await
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn collection_delete_preview<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CollectionIdInput,
) -> Result<CollectionDeletePreviewDto, IpcError> {
    let svc = service(&window, &state, &input.expected_session_id)?;
    run_blocking(move || {
        svc.delete_preview(&input.expected_session_id, &input.collection_id)
            .map(Into::into)
    })
    .await
    .map_err(error)
}
