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
        next_page_token: None,
    }
}

fn snapshot_payload(page: &PlayHistoryListResultDto) -> Option<String> {
    let mut safe = page.clone();
    for entry in &mut safe.entries {
        entry.thumbnail = None;
    }
    serde_json::to_string(&safe).ok()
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
    let result = if state.play_history.has_remote() {
        state
            .play_history
            .list_server_page(&input.expected_session_id, input.page_token.as_deref())
            .await
            .map(|page| {
                let entries = page
                    .events
                    .into_iter()
                    .map(HistoryEntryDto::from_server)
                    .filter(|entry| {
                        use mypikpak_domain::playback::HistoryFilter;
                        match input.filter {
                            HistoryFilter::All => true,
                            HistoryFilter::Resumable => {
                                entry.available
                                    && entry.play_seconds > 0
                                    && (entry.play_seconds as u128 * 100)
                                        < (entry.play_duration as u128 * 99)
                            }
                            HistoryFilter::Unavailable => !entry.available,
                        }
                    })
                    .collect();
                PlayHistoryListResultDto {
                    entries,
                    next_cursor: None,
                    next_page_token: page.next_page_token,
                }
            })
            .map_err(|error| IpcError::playback(error, "play_history_list"))
    } else {
        state
            .play_history
            .list_page(
                &input.expected_session_id,
                input.filter,
                input.after.clone().map(Into::into),
            )
            .map(page_dto)
            .map_err(|error| IpcError::playback(error, "play_history_list"))
    };
    state.diag_report("play_history_list", started, &result);
    if input.after.is_none()
        && input.page_token.is_none()
        && let Ok(page) = &result
        && let Some(payload) = snapshot_payload(page)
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
    let result = if state.play_history.has_remote() {
        state
            .play_history
            .issue_server_clear_token(&input.expected_session_id, input.scope.clone())
            .await
    } else {
        state
            .play_history
            .issue_clear_token(&input.expected_session_id, input.scope.clone())
    }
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
    let result = if state.play_history.has_remote() {
        match state
            .play_history
            .clear_server(&input.expected_session_id, input.scope.clone(), &token)
            .await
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
                        .list_server_page(&input.expected_session_id, None)
                        .await
                    {
                        Ok(page) => {
                            let entries = page
                                .events
                                .into_iter()
                                .map(HistoryEntryDto::from_server)
                                .filter(|entry| match filter {
                                    mypikpak_domain::playback::HistoryFilter::All => true,
                                    mypikpak_domain::playback::HistoryFilter::Resumable => {
                                        entry.available
                                            && entry.play_seconds > 0
                                            && (entry.play_seconds as u128 * 100)
                                                < (entry.play_duration as u128 * 99)
                                    }
                                    mypikpak_domain::playback::HistoryFilter::Unavailable => {
                                        !entry.available
                                    }
                                })
                                .collect::<Vec<_>>();
                            let dto = PlayHistoryListResultDto {
                                entries,
                                next_cursor: None,
                                next_page_token: page.next_page_token,
                            };
                            if filter == mypikpak_domain::playback::HistoryFilter::All {
                                refreshed = Some(dto.clone());
                            }
                            if let Some(payload) = snapshot_payload(&dto) {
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
                        next_page_token: page.next_page_token,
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
        }
    } else {
        match state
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
                        next_page_token: page.next_page_token,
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
        }
    };
    state.diag_report("play_history_clear", started, &result);
    result
}
