use super::*;

#[tauri::command]
#[specta::specta]
pub async fn drive_display_list<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: DriveDisplayListInputDto,
) -> Result<DriveDisplayListOutputDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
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
    require_scope(&window, WindowScope::Workspace)?;
    timed_command(&state, DISPLAY_SET_OPERATION, |error| error, async {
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
        let updated_at_ms = i64::try_from(state.clock.unix_ms()).unwrap_or(0);
        let display_store = std::sync::Arc::clone(&state.display_store);
        let update = mypikpak_domain::drive::FolderDisplayModeUpdate {
            folder_key: input.folder_key,
            sort_field: input.sort_field,
            sort_direction: input.sort_direction,
            pin_folders_top: input.pin_folders_top,
            view_type: input.view_type,
            order_setting_global: input.order_setting_global,
            view_setting_global: input.view_setting_global,
            updated_at_ms,
        };
        let saved = crate::ipc::command::run_blocking(move || display_store.set(&account, &update))
            .await
            .map_err(|error| IpcError::drive(error, DriveContext::Initial, LIST_OPERATION))?;
        FolderDisplayModeDto::try_from(saved)
            .map_err(|error| IpcError::drive(error, DriveContext::Initial, LIST_OPERATION))
    })
    .await
}
