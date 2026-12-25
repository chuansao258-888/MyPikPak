use super::*;

#[tauri::command]
#[specta::specta]
pub async fn cloud_list_tasks<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CloudListInput,
) -> Result<CloudListingDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    let first_page = input.cursor.is_none();
    let expected = input.expected_session_id.clone();
    timed_command(
        &state,
        LIST_OPERATION,
        |error| IpcError::cloud(error, LIST_OPERATION),
        async {
            require_session(&state, &input.expected_session_id).await?;
            let listing = state
                .cloud
                .list_tasks(&input.expected_session_id, input.cursor.as_deref())
                .await?;
            let page = CloudListingDto::try_from(listing)?;
            if first_page && let Ok(payload) = serde_json::to_string(&page.clone().into_snapshot())
            {
                save_page_snapshot(state.inner(), &expected, PAGE_SNAPSHOT_KEY, payload).await;
            }
            Ok(page)
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn cloud_tasks_snapshot<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CloudTasksSnapshotInput,
) -> Result<Option<CloudListingDto>, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    let payload =
        load_page_snapshot(state.inner(), &input.expected_session_id, PAGE_SNAPSHOT_KEY).await;
    Ok(payload.and_then(|json| serde_json::from_str::<CloudListingDto>(&json).ok()))
}

#[tauri::command]
#[specta::specta]
pub async fn cloud_subscribe<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CloudSubscribeInput,
    on_event: Channel<CloudSnapshotDto>,
) -> Result<(), IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    timed_command(
        &state,
        LIST_OPERATION,
        |error| IpcError::cloud(error, LIST_OPERATION),
        async {
            let mut events = state.cloud.subscribe(&input.expected_session_id).await?;
            let generation = state.streams.next_generation();
            let ready = state.streams.replace_ready(
                window.label(),
                StreamKind::Cloud,
                generation,
                move |ready| async move {
                    let Some(event) = events.next_event().await else {
                        return;
                    };
                    let CloudEvent::Snapshot(snapshot) = event;
                    let Ok(dto) = CloudSnapshotDto::try_from(snapshot) else {
                        return;
                    };
                    if on_event.send(dto).is_err() {
                        return;
                    }
                    let _ = ready.send(());
                    while let Some(event) = events.next_event().await {
                        let CloudEvent::Snapshot(snapshot) = event;
                        let Ok(dto) = CloudSnapshotDto::try_from(snapshot) else {
                            break;
                        };
                        if on_event.send(dto).is_err() {
                            break;
                        }
                    }
                },
            );
            ready.await.map_err(|_| DomainError::OutcomeUnknown)?;
            state.cloud.start_recovery(&input.expected_session_id);
            Ok(())
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn cloud_set_polling<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CloudPollingInput,
) -> Result<CloudPollingDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    timed_command(
        &state,
        LIST_OPERATION,
        |error| IpcError::cloud(error, LIST_OPERATION),
        async {
            require_session(&state, &input.expected_session_id).await?;
            let enabled = state
                .cloud
                .set_polling(&input.expected_session_id, input.enabled)
                .await?;
            Ok(CloudPollingDto { enabled })
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn cloud_remove_task<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CloudRemoveInput,
) -> Result<CloudRemoveResultDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    timed_command(
        &state,
        REMOVE_OPERATION,
        |error| IpcError::cloud(error, REMOVE_OPERATION),
        async {
            require_session(&state, &input.expected_session_id).await?;
            state
                .cloud
                .remove_task(
                    &input.expected_session_id,
                    &mypikpak_domain::cloud::CloudTaskId(input.task_id),
                    input.delete_files,
                )
                .await?;
            Ok(CloudRemoveResultDto { removed: true })
        },
    )
    .await
}

/// BUB-2d: CLD-07 bulk clear, workspace-only and `cloud.task.remove`-gated.
#[tauri::command]
#[specta::specta]
pub async fn cloud_clear_tasks<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CloudClearInput,
) -> Result<CloudClearResultDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    timed_command(
        &state,
        REMOVE_OPERATION,
        |error| IpcError::cloud(error, REMOVE_OPERATION),
        async {
            require_session(&state, &input.expected_session_id).await?;
            let cleared = state
                .cloud
                .clear_tasks(
                    &input.expected_session_id,
                    input.scope.into(),
                    input.delete_files,
                )
                .await?;
            Ok(CloudClearResultDto { cleared })
        },
    )
    .await
}
