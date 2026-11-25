use std::time::Instant;

use mypikpak_domain::playback::HistoryClearToken;
use tauri::{Runtime, State, WebviewWindow};

use crate::{
    ipc::{
        access,
        dto::{
            HistoryEntryDto, PlayHistoryClearInputDto, PlayHistoryClearResultDto,
            PlayHistoryClearTokenDto, PlayHistoryIssueClearTokenInputDto, PlayHistoryListInputDto,
            PlayHistoryListResultDto,
        },
        error::IpcError,
    },
    wiring::AppState,
};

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
        .list(&input.expected_session_id, input.filter)
        .map(|entries| PlayHistoryListResultDto {
            entries: entries.into_iter().map(HistoryEntryDto::from).collect(),
        })
        .map_err(|error| IpcError::playback(error, "play_history_list"));
    state.diag_report("play_history_list", started, &result);
    result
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
        Ok((_, history_clear_epoch)) => state
            .play_history
            .list(
                &input.expected_session_id,
                mypikpak_domain::playback::HistoryFilter::All,
            )
            .map(|entries| PlayHistoryClearResultDto {
                entries: entries.into_iter().map(HistoryEntryDto::from).collect(),
                history_clear_epoch,
            })
            .map_err(|error| IpcError::playback(error, "play_history_clear")),
        Err(error) => Err(IpcError::playback(error, "play_history_clear")),
    };
    state.diag_report("play_history_clear", started, &result);
    result
}
