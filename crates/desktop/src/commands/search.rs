use tauri::{Runtime, State, WebviewWindow};

use crate::{
    ipc::{
        command::{WindowScope, require_scope, run_blocking, timed_command},
        dto::{
            SearchIndexStatusDto, SearchKeywordsDto, SearchNamesTakenInputDto,
            SearchNamesTakenResultDto, SearchPageDto, SearchQueryInputDto, SearchSessionInputDto,
            SearchSiblingNamesDto, SearchSiblingNamesInputDto,
        },
        error::{IpcError, SearchContext},
    },
    wiring::AppState,
};

const QUERY_OPERATION: &str = "search_query";
const HISTORY_LIST_OPERATION: &str = "search_history_list";
const HISTORY_REMOVE_OPERATION: &str = "search_history_remove";
const HISTORY_CLEAR_OPERATION: &str = "search_history_clear";
const STATUS_OPERATION: &str = "search_index_status";
const REBUILD_OPERATION: &str = "search_rebuild";
const CANCEL_OPERATION: &str = "search_cancel_rebuild";
const SIBLING_NAMES_OPERATION: &str = "search_sibling_names";
const NAMES_TAKEN_OPERATION: &str = "search_names_taken";

#[tauri::command]
#[specta::specta]
pub async fn search_query<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: SearchQueryInputDto,
) -> Result<SearchPageDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    let context = if input.cursor.is_some() {
        SearchContext::Append
    } else {
        SearchContext::Initial
    };
    timed_command(
        &state,
        QUERY_OPERATION,
        |error| IpcError::search(error, context, QUERY_OPERATION),
        async {
            state
                .search
                .query(
                    &input.expected_session_id,
                    &input.keyword,
                    input.filter,
                    input.cursor.as_deref(),
                )
                .await
                .and_then(SearchPageDto::try_from)
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn search_history_list<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: SearchSessionInputDto,
) -> Result<SearchKeywordsDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    state
        .search
        .history_list(&input.expected_session_id)
        .map(|entries| SearchKeywordsDto {
            keywords: entries.into_iter().map(|entry| entry.keyword).collect(),
        })
        .map_err(|error| IpcError::search(error, SearchContext::History, HISTORY_LIST_OPERATION))
}

#[tauri::command]
#[specta::specta]
pub async fn search_history_remove<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: crate::ipc::dto::SearchHistoryRemoveInputDto,
) -> Result<SearchKeywordsDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    let search = std::sync::Arc::clone(&state.search);
    let expected = input.expected_session_id;
    let keyword = input.keyword;
    timed_command(
        &state,
        HISTORY_REMOVE_OPERATION,
        |error| IpcError::search(error, SearchContext::History, HISTORY_REMOVE_OPERATION),
        async move {
            run_blocking(move || search.history_remove(&expected, &keyword))
                .await
                .map(|keywords| SearchKeywordsDto { keywords })
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn search_history_clear<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: SearchSessionInputDto,
) -> Result<SearchKeywordsDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    let search = std::sync::Arc::clone(&state.search);
    let expected = input.expected_session_id;
    timed_command(
        &state,
        HISTORY_CLEAR_OPERATION,
        |error| IpcError::search(error, SearchContext::History, HISTORY_CLEAR_OPERATION),
        async move {
            run_blocking(move || search.history_clear(&expected))
                .await
                .map(|()| SearchKeywordsDto {
                    keywords: Vec::new(),
                })
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn search_index_status<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: SearchSessionInputDto,
) -> Result<SearchIndexStatusDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    let expected = input.expected_session_id;
    let search = std::sync::Arc::clone(&state.search);
    run_blocking(move || search.status(&expected))
        .await
        .map(SearchIndexStatusDto::from)
        .map_err(|error| IpcError::search(error, SearchContext::Index, STATUS_OPERATION))
}

#[tauri::command]
#[specta::specta]
pub async fn search_rebuild<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: SearchSessionInputDto,
) -> Result<SearchIndexStatusDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    let expected = input.expected_session_id;
    timed_command(
        &state,
        REBUILD_OPERATION,
        |error| IpcError::search(error, SearchContext::Index, REBUILD_OPERATION),
        async {
            state
                .search
                .rebuild(&expected)
                .map(SearchIndexStatusDto::from)
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn search_cancel_rebuild<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: SearchSessionInputDto,
) -> Result<SearchIndexStatusDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    let expected = input.expected_session_id;
    timed_command(
        &state,
        CANCEL_OPERATION,
        |error| IpcError::search(error, SearchContext::Index, CANCEL_OPERATION),
        async {
            state
                .search
                .cancel_rebuild(&expected)
                .map(SearchIndexStatusDto::from)
        },
    )
    .await
}

/// BRN-05: read-only sibling names from the local index for batch rename
/// conflict checks. Fenced on `expectedSessionId`; never calls the provider.
#[tauri::command]
#[specta::specta]
pub async fn search_sibling_names<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: SearchSiblingNamesInputDto,
) -> Result<Vec<SearchSiblingNamesDto>, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    state
        .search
        .sibling_names(&input.expected_session_id, &input.entry_ids)
        .map(|rows| rows.into_iter().map(SearchSiblingNamesDto::from).collect())
        .map_err(|error| IpcError::search(error, SearchContext::Index, SIBLING_NAMES_OPERATION))
}

/// NAM-2: exact-name lookup in one folder of the local index for inline card
/// hints and upload checks. Fenced on `expectedSessionId`; never calls the provider.
#[tauri::command]
#[specta::specta]
// reuse-ignore: IPC command that calls SearchService::names_taken
pub async fn search_names_taken<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: SearchNamesTakenInputDto,
) -> Result<SearchNamesTakenResultDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    let items: Vec<mypikpak_core::search::NameCheckItem> =
        input.items.into_iter().map(Into::into).collect();
    let search = std::sync::Arc::clone(&state.search);
    run_blocking(move || {
        search.names_taken(
            &input.expected_session_id,
            input.parent_id.as_deref(),
            input.rename_entry_id.as_deref(),
            &items,
        )
    })
    .await
    .map(SearchNamesTakenResultDto::from)
    .map_err(|error| IpcError::search(error, SearchContext::Index, NAMES_TAKEN_OPERATION))
}
