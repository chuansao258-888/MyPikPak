use super::*;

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
