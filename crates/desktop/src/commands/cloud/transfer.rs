use super::*;

#[tauri::command]
#[specta::specta]
pub async fn cloud_list_tasks<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CloudListInput,
) -> Result<CloudListingDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let started = Instant::now();
    let first_page = input.cursor.is_none();
    let expected = input.expected_session_id.clone();
    let result = async {
        require_session(&state, &input.expected_session_id).await?;
        let listing = state
            .cloud
            .list_tasks(&input.expected_session_id, input.cursor.as_deref())
            .await?;
        CloudListingDto::try_from(listing)
    }
    .await
    .map_err(|error| IpcError::cloud(error, LIST_OPERATION));
    if first_page
        && let Ok(page) = &result
        && let Ok(payload) = serde_json::to_string(&page.clone().into_snapshot())
    {
        save_page_snapshot(state.inner(), &expected, PAGE_SNAPSHOT_KEY, payload).await;
    }
    state.diag_report(LIST_OPERATION, started, &result);
    result
}

#[tauri::command]
#[specta::specta]
pub async fn cloud_tasks_snapshot<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CloudTasksSnapshotInput,
) -> Result<Option<CloudListingDto>, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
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
    access::require_window(window.label(), &["workspace"])?;
    let started = Instant::now();
    let result = async {
        let mut events = state.cloud.subscribe(&input.expected_session_id).await?;
        let generation = state.streams.next_generation();
        let ready = state.streams.replace_ready(
            window.label(),
            StreamKind::Cloud,
            generation,
            move |ready| async move {
                let Some(event) = events.recv().await else {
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
                while let Some(event) = events.recv().await {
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
    }
    .await
    .map_err(|error| IpcError::cloud(error, LIST_OPERATION));
    state.diag_report(LIST_OPERATION, started, &result);
    result
}

#[tauri::command]
#[specta::specta]
pub async fn cloud_set_polling<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CloudPollingInput,
) -> Result<CloudPollingDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let started = Instant::now();
    let result = async {
        require_session(&state, &input.expected_session_id).await?;
        let enabled = state
            .cloud
            .set_polling(&input.expected_session_id, input.enabled)
            .await?;
        Ok(CloudPollingDto { enabled })
    }
    .await
    .map_err(|error| IpcError::cloud(error, LIST_OPERATION));
    state.diag_report(LIST_OPERATION, started, &result);
    result
}

#[tauri::command]
#[specta::specta]
pub async fn cloud_remove_task<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CloudRemoveInput,
) -> Result<CloudRemoveResultDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let started = Instant::now();
    let result = async {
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
    }
    .await
    .map_err(|error| IpcError::cloud(error, REMOVE_OPERATION));
    state.diag_report(REMOVE_OPERATION, started, &result);
    result
}

/// BUB-2d: CLD-07 bulk clear, workspace-only and `cloud.task.remove`-gated.
#[tauri::command]
#[specta::specta]
pub async fn cloud_clear_tasks<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CloudClearInput,
) -> Result<CloudClearResultDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let started = Instant::now();
    let result = async {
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
    }
    .await
    .map_err(|error| IpcError::cloud(error, REMOVE_OPERATION));
    state.diag_report(REMOVE_OPERATION, started, &result);
    result
}
