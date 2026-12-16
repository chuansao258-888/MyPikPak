use super::*;

#[tauri::command]
#[specta::specta]
pub async fn collection_list_items<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CollectionListItemsInput,
) -> Result<Vec<CollectionItemDto>, IpcError> {
    let svc = service(&window, &state, &input.expected_session_id)?;
    run_blocking(move || {
        svc.list_items(
            &input.expected_session_id,
            &input.collection_id,
            input.include_descendants,
        )?
        .into_iter()
        .map(TryInto::try_into)
        .collect::<Result<_, DomainError>>()
    })
    .await
    .map_err(error)
}

#[tauri::command]
#[specta::specta]
pub async fn collection_set_memberships<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CollectionSetInput,
) -> Result<(), IpcError> {
    let svc = service(&window, &state, &input.expected_session_id)?;
    let clock = state.clock.clone();
    run_blocking(move || {
        svc.set_memberships(
            &input.expected_session_id,
            &input.entry_ids,
            &input.add_collection_ids,
            &input.remove_collection_ids,
            clock_now_ms(&clock)?,
        )
    })
    .await
    .map_err(error)
}

#[tauri::command]
#[specta::specta]
pub async fn collection_remove_items<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CollectionRemoveInput,
) -> Result<(), IpcError> {
    let svc = service(&window, &state, &input.expected_session_id)?;
    run_blocking(move || {
        svc.remove_items(
            &input.expected_session_id,
            &input.collection_id,
            &input.entry_ids,
        )
    })
    .await
    .map_err(error)
}

#[tauri::command]
#[specta::specta]
pub async fn collection_entry_memberships<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CollectionEntriesInput,
) -> Result<Vec<CollectionMembershipDto>, IpcError> {
    let svc = service(&window, &state, &input.expected_session_id)?;
    run_blocking(move || {
        Ok(svc
            .entry_memberships(&input.expected_session_id, &input.entry_ids)?
            .into_iter()
            .map(Into::into)
            .collect::<Vec<_>>())
    })
    .await
    .map_err(error)
}
