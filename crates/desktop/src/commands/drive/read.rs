use std::sync::Arc;

use super::*;

#[tauri::command]
#[specta::specta]
pub async fn drive_list<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: DriveListInputDto,
) -> Result<DrivePageDto, IpcError> {
    // A hung list request was previously invisible in the logs (no drive_list
    // instrumentation): absence of lines could not be told apart from "never
    // requested". Report timing and error code on every call.
    let started = std::time::Instant::now();
    let result = drive_list_inner(window, &state, input).await;
    state.diag_report("drive.list.children", started, &result);
    result
}

async fn drive_list_inner<R: Runtime>(
    window: WebviewWindow<R>,
    state: &AppState,
    input: DriveListInputDto,
) -> Result<DrivePageDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let context = if input.cursor.is_some() {
        DriveContext::Append
    } else {
        DriveContext::Initial
    };
    let expected = input.expected_session_id.clone();
    let local_only = input.local_only;
    let query: mypikpak_domain::drive::DriveListQuery = input.into();
    // THC-S7: the warm trigger needs these after the list call consumes them.
    let warm_parent = query.parent_id.clone();
    let warm_session = expected.clone();
    let mut page = (if local_only {
        let search = state.search.clone();
        let session = expected.clone();
        tokio::task::spawn_blocking(move || search.local_folder_page_for_session(&session, &query))
            .await
            .map_err(|_| {
                IpcError::drive(
                    mypikpak_domain::error::DomainError::StorageFailed,
                    context,
                    LIST_OPERATION,
                )
            })?
    } else {
        state.drive.list_directory(&expected, query).await
    })
    .and_then(DrivePageDto::try_from)
    .map_err(|error| IpcError::drive(error, context, LIST_OPERATION))?;
    let search = state.search.clone();
    page = tokio::task::spawn_blocking(move || {
        attach_folder_previews(&search, &expected, &mut page);
        page
    })
    .await
    .map_err(|_| {
        IpcError::drive(
            mypikpak_domain::error::DomainError::StorageFailed,
            context,
            LIST_OPERATION,
        )
    })?;
    // THC-S7: opening a folder (Initial, non-local-only) starts a fire-and-
    // forget deep-page link warm so a fast drag hits the persisted store
    // instead of per-tile batchGets. Deduped per (session, parent); never
    // blocks this list response.
    if matches!(context, DriveContext::Initial) && !local_only {
        // The link store is partitioned by the committed account scope,
        // NOT the session id; resolve it the same way the fetch path does.
        if let Some(parent) = warm_parent
            && let Ok(account) = state.session.committed_account(&warm_session)
        {
            let service = Arc::clone(&state.thumbnails);
            service.spawn_folder_link_warm(
                mypikpak_domain::session::AccountScope::from(account),
                parent,
                ThumbnailCancelToken::default(),
            );
        }
    }
    Ok(page)
}

#[tauri::command]
#[specta::specta]
pub async fn drive_list_facet<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: DriveListFacetInputDto,
) -> Result<DrivePageDto, IpcError> {
    let started = std::time::Instant::now();
    let result = drive_list_facet_inner(window, &state, input).await;
    state.diag_report("drive.list.facet", started, &result);
    result
}

async fn drive_list_facet_inner<R: Runtime>(
    window: WebviewWindow<R>,
    state: &AppState,
    input: DriveListFacetInputDto,
) -> Result<DrivePageDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let context = if input.cursor.is_some() {
        DriveContext::Append
    } else {
        DriveContext::Initial
    };
    let expected = input.expected_session_id.clone();
    let local_only = input.local_only;
    let query = input.into();
    let mut page = (if local_only {
        let search = state.search.clone();
        let session = expected.clone();
        tokio::task::spawn_blocking(move || search.local_facet_page_for_session(&session, &query))
            .await
            .map_err(|_| {
                IpcError::drive(
                    mypikpak_domain::error::DomainError::StorageFailed,
                    context,
                    FACET_OPERATION,
                )
            })?
    } else {
        state.drive.list_facet(&expected, query).await
    })
    .and_then(DrivePageDto::try_from)
    .map_err(|error| IpcError::drive(error, context, FACET_OPERATION))?;
    let search = state.search.clone();
    page = tokio::task::spawn_blocking(move || {
        attach_folder_previews(&search, &expected, &mut page);
        page
    })
    .await
    .map_err(|_| {
        IpcError::drive(
            mypikpak_domain::error::DomainError::StorageFailed,
            context,
            FACET_OPERATION,
        )
    })?;
    Ok(page)
}

/// STU-B01: the persisted first page of a facet for this account and query,
/// read from the WAL pool with no network call. `null` when none exists.
#[tauri::command]
#[specta::specta]
pub async fn drive_facet_snapshot<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: DriveListFacetInputDto,
) -> Result<Option<DrivePageDto>, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let expected = input.expected_session_id.clone();
    let query = input.into();
    let search = state.search.clone();
    let read_expected = expected.clone();
    let page = tokio::task::spawn_blocking(move || {
        search.persisted_facet_page_for_session(&read_expected, &query)
    })
    .await
    .map_err(|_| {
        IpcError::drive(
            mypikpak_domain::error::DomainError::StorageFailed,
            DriveContext::Initial,
            FACET_OPERATION,
        )
    })?
    .map_err(|error| IpcError::drive(error, DriveContext::Initial, FACET_OPERATION))?;
    let Some(page) = page else {
        return Ok(None);
    };
    let mut page = DrivePageDto::try_from(page)
        .map_err(|error| IpcError::drive(error, DriveContext::Initial, FACET_OPERATION))?;
    let search = state.search.clone();
    page = tokio::task::spawn_blocking(move || {
        attach_folder_previews(&search, &expected, &mut page);
        page
    })
    .await
    .map_err(|_| {
        IpcError::drive(
            mypikpak_domain::error::DomainError::StorageFailed,
            DriveContext::Initial,
            FACET_OPERATION,
        )
    })?;
    Ok(Some(page))
}

fn attach_folder_previews(
    search: &mypikpak_core::search::SearchService,
    expected_session_id: &str,
    page: &mut DrivePageDto,
) {
    let folder_ids = inline_preview_folder_ids(page);
    if folder_ids.is_empty() {
        return;
    }
    let previews = search.folder_previews(expected_session_id, &folder_ids);
    page.apply_folder_previews(&previews);
}

pub(super) fn inline_preview_folder_ids(page: &DrivePageDto) -> Vec<EntryId> {
    page.items
        .iter()
        .filter(|item| item.kind == EntryKind::Folder)
        .take(INITIAL_PREVIEW_FOLDERS)
        .map(|item| EntryId(item.id.clone()))
        .collect()
}
