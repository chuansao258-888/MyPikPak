use tauri::{Runtime, State, WebviewWindow};

use crate::{
    ipc::{
        command::{WindowScope, require_scope},
        dto::{
            DuplicateVerificationDto, DuplicatesFindDto, DuplicatesFindInputDto,
            DuplicatesVerifyInputDto,
        },
        error::{IpcError, SearchContext},
    },
    wiring::AppState,
};

const FIND_OPERATION: &str = "duplicates_find";
const VERIFY_OPERATION: &str = "duplicates_verify";

#[tauri::command]
#[specta::specta]
pub fn duplicates_find<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: DuplicatesFindInputDto,
) -> Result<DuplicatesFindDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    let service = state.duplicates.as_ref().ok_or_else(|| {
        IpcError::search(
            mypikpak_domain::error::DomainError::UnsupportedCapability,
            SearchContext::Initial,
            FIND_OPERATION,
        )
    })?;
    let expected = input.expected_session_id.clone();
    service
        .find(&expected, &input.into())
        .and_then(DuplicatesFindDto::try_from)
        .map_err(|error| IpcError::search(error, SearchContext::Initial, FIND_OPERATION))
}

#[tauri::command]
#[specta::specta]
pub async fn duplicates_verify<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: DuplicatesVerifyInputDto,
) -> Result<Vec<DuplicateVerificationDto>, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    let service = state.duplicates.as_ref().ok_or_else(|| {
        IpcError::search(
            mypikpak_domain::error::DomainError::UnsupportedCapability,
            SearchContext::Initial,
            VERIFY_OPERATION,
        )
    })?;
    service
        .verify(
            &input.expected_session_id,
            input
                .entry_ids
                .into_iter()
                .map(mypikpak_domain::drive::EntryId)
                .collect(),
        )
        .await
        .and_then(|rows| {
            rows.into_iter()
                .map(DuplicateVerificationDto::try_from)
                .collect()
        })
        .map_err(|error| IpcError::search(error, SearchContext::Initial, VERIFY_OPERATION))
}
