use std::time::Instant;

use mypikpak_domain::playback::HistoryClearToken;
use tauri::{Runtime, State, WebviewWindow};

use crate::{
    commands::page_snapshot::{load_page_snapshot, save_page_snapshot},
    ipc::{
        access,
        dto::{
            HistoryEntryDto, PlayHistoryClearInputDto, PlayHistoryClearResultDto,
            PlayHistoryClearTokenDto, PlayHistoryIssueClearTokenInputDto, PlayHistoryListInputDto,
            PlayHistoryListResultDto, PlayHistorySnapshotInputDto,
        },
        error::IpcError,
    },
    wiring::AppState,
};

fn snapshot_key(filter: mypikpak_domain::playback::HistoryFilter) -> &'static str {
    use mypikpak_domain::playback::HistoryFilter;
    match filter {
        HistoryFilter::All => "history:all",
        HistoryFilter::Resumable => "history:resumable",
        HistoryFilter::Unavailable => "history:unavailable",
    }
}

fn page_dto(page: mypikpak_domain::playback::HistoryPage) -> PlayHistoryListResultDto {
    PlayHistoryListResultDto {
        entries: page
            .entries
            .into_iter()
            .map(HistoryEntryDto::from)
            .collect(),
        next_cursor: page.next_cursor.map(Into::into),
    }
}

#[tauri::command]
#[specta::specta]
pub async fn play_history_list<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: PlayHistoryListInputDto,
) -> Result<PlayHistoryListResultDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let started = Instant::now();
    let result = state
        .play_history
        .list_page(
            &input.expected_session_id,
            input.filter,
            input.after.clone().map(Into::into),
        )
        .map(page_dto)
        .map_err(|error| IpcError::playback(error, "play_history_list"));
    state.diag_report("play_history_list", started, &result);
    if input.after.is_none()
        && let Ok(page) = &result
        && let Ok(payload) = serde_json::to_string(page)
    {
        save_page_snapshot(
            state.inner(),
            &input.expected_session_id,
            snapshot_key(input.filter),
            payload,
        )
        .await;
    }
    result
}

#[tauri::command]
#[specta::specta]
pub async fn play_history_snapshot<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: PlayHistorySnapshotInputDto,
) -> Result<Option<PlayHistoryListResultDto>, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let payload = load_page_snapshot(
        state.inner(),
        &input.expected_session_id,
        snapshot_key(input.filter),
    )
    .await;
    Ok(payload.and_then(|json| serde_json::from_str(&json).ok()))
}

#[tauri::command]
#[specta::specta]
pub async fn play_history_issue_clear_token<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: PlayHistoryIssueClearTokenInputDto,
) -> Result<PlayHistoryClearTokenDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let started = Instant::now();
    let result = state
        .play_history
        .issue_clear_token(&input.expected_session_id, input.scope.clone())
        .map(|(token, affected_count)| PlayHistoryClearTokenDto {
            token: token.expose().to_owned(),
            scope: input.scope,
            affected_count,
        })
        .map_err(|error| IpcError::playback(error, "play_history_issue_clear_token"));
    state.diag_report("play_history_issue_clear_token", started, &result);
    result
}

#[tauri::command]
#[specta::specta]
pub async fn play_history_clear<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: PlayHistoryClearInputDto,
) -> Result<PlayHistoryClearResultDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let started = Instant::now();
    let token = HistoryClearToken::new(input.token);
    let result = match state
        .play_history
        .clear(&input.expected_session_id, input.scope, &token)
    {
        Ok((_, history_clear_epoch)) => {
            let mut refreshed = None;
            for filter in [
                mypikpak_domain::playback::HistoryFilter::All,
                mypikpak_domain::playback::HistoryFilter::Resumable,
                mypikpak_domain::playback::HistoryFilter::Unavailable,
            ] {
                match state
                    .play_history
                    .list_page(&input.expected_session_id, filter, None)
                {
                    Ok(page) => {
                        let dto = page_dto(page);
                        if filter == mypikpak_domain::playback::HistoryFilter::All {
                            refreshed = Some(dto.clone());
                        }
                        if let Ok(payload) = serde_json::to_string(&dto) {
                            save_page_snapshot(
                                state.inner(),
                                &input.expected_session_id,
                                snapshot_key(filter),
                                payload,
                            )
                            .await;
                        }
                    }
                    Err(error) => return Err(IpcError::playback(error, "play_history_clear")),
                }
            }
            refreshed
                .map(|page| PlayHistoryClearResultDto {
                    entries: page.entries,
                    history_clear_epoch,
                })
                .ok_or_else(|| {
                    IpcError::playback(
                        mypikpak_domain::error::DomainError::StorageFailed,
                        "play_history_clear",
                    )
                })
        }
        Err(error) => Err(IpcError::playback(error, "play_history_clear")),
    };
    state.diag_report("play_history_clear", started, &result);
    result
}
