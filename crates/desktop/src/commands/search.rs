use tauri::{Runtime, State};

use crate::{
    ipc::{
        access,
        dto::{
            SearchIndexStatusDto, SearchKeywordsDto, SearchPageDto, SearchQueryInputDto,
            SearchSessionInputDto, SearchSiblingNamesDto, SearchSiblingNamesInputDto,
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

#[tauri::command]
#[specta::specta]
pub async fn search_query<R: Runtime>(
    window: tauri::WebviewWindow<R>,
    state: State<'_, AppState>,
    input: SearchQueryInputDto,
) -> Result<SearchPageDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let context = if input.cursor.is_some() {
        SearchContext::Append
    } else {
        SearchContext::Initial
    };
    let started = std::time::Instant::now();
    let result = state
        .search
        .query(
            &input.expected_session_id,
            &input.keyword,
            input.filter,
            input.cursor.as_deref(),
        )
        .await
        .and_then(SearchPageDto::try_from)
        .map_err(|error| IpcError::search(error, context, QUERY_OPERATION));
    state.diag_report(QUERY_OPERATION, started, &result);
    result
}

#[tauri::command]
#[specta::specta]
pub async fn search_history_list<R: Runtime>(
    window: tauri::WebviewWindow<R>,
    state: State<'_, AppState>,
    input: SearchSessionInputDto,
) -> Result<SearchKeywordsDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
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
    window: tauri::WebviewWindow<R>,
    state: State<'_, AppState>,
    input: crate::ipc::dto::SearchHistoryRemoveInputDto,
) -> Result<SearchKeywordsDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    state
        .search
        .history_remove(&input.expected_session_id, &input.keyword)
        .map(|keywords| SearchKeywordsDto { keywords })
        .map_err(|error| IpcError::search(error, SearchContext::History, HISTORY_REMOVE_OPERATION))
}

#[tauri::command]
#[specta::specta]
pub async fn search_history_clear<R: Runtime>(
    window: tauri::WebviewWindow<R>,
    state: State<'_, AppState>,
    input: SearchSessionInputDto,
) -> Result<SearchKeywordsDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    state
        .search
        .history_clear(&input.expected_session_id)
        .map(|()| SearchKeywordsDto {
            keywords: Vec::new(),
        })
        .map_err(|error| IpcError::search(error, SearchContext::History, HISTORY_CLEAR_OPERATION))
}

#[tauri::command]
#[specta::specta]
pub async fn search_index_status<R: Runtime>(
    window: tauri::WebviewWindow<R>,
    state: State<'_, AppState>,
    input: SearchSessionInputDto,
) -> Result<SearchIndexStatusDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let expected = input.expected_session_id;
    state
        .search
        .status(&expected)
        .map(SearchIndexStatusDto::from)
        .map_err(|error| IpcError::search(error, SearchContext::Index, STATUS_OPERATION))
}

#[tauri::command]
#[specta::specta]
pub async fn search_rebuild<R: Runtime>(
    window: tauri::WebviewWindow<R>,
    state: State<'_, AppState>,
    input: SearchSessionInputDto,
) -> Result<SearchIndexStatusDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let expected = input.expected_session_id;
    state
        .search
        .rebuild(&expected)
        .map(SearchIndexStatusDto::from)
        .map_err(|error| IpcError::search(error, SearchContext::Index, REBUILD_OPERATION))
}

#[tauri::command]
#[specta::specta]
pub async fn search_cancel_rebuild<R: Runtime>(
    window: tauri::WebviewWindow<R>,
    state: State<'_, AppState>,
    input: SearchSessionInputDto,
) -> Result<SearchIndexStatusDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let expected = input.expected_session_id;
    state
        .search
        .cancel_rebuild(&expected)
        .map(SearchIndexStatusDto::from)
        .map_err(|error| IpcError::search(error, SearchContext::Index, CANCEL_OPERATION))
}

/// BRN-05: read-only sibling names from the local index for batch rename
/// conflict checks. Fenced on `expectedSessionId`; never calls the provider.
#[tauri::command]
#[specta::specta]
pub async fn search_sibling_names<R: Runtime>(
    window: tauri::WebviewWindow<R>,
    state: State<'_, AppState>,
    input: SearchSiblingNamesInputDto,
) -> Result<Vec<SearchSiblingNamesDto>, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    state
        .search
        .sibling_names(&input.expected_session_id, &input.entry_ids)
        .map(|rows| rows.into_iter().map(SearchSiblingNamesDto::from).collect())
        .map_err(|error| IpcError::search(error, SearchContext::Index, SIBLING_NAMES_OPERATION))
}
