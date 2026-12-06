use std::time::Instant;

use mypikpak_core::playback::SUBTITLE_FETCH_OPERATION;
use mypikpak_domain::playback::SubtitleCandidates;
use tauri::{Runtime, State, WebviewWindow};

use super::player::require_matching_viewer;
use crate::{
    ipc::{
        dto::{
            PickedSubtitleDto, PlaybackLoadServerSubtitleInputDto,
            PlaybackServerSubtitlesResultDto, PlaybackSessionKeyInputDto, player::session_key,
        },
        error::IpcError,
    },
    wiring::AppState,
};

#[tauri::command]
#[specta::specta]
pub async fn playback_subtitle_candidates<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: PlaybackSessionKeyInputDto,
) -> Result<SubtitleCandidates, IpcError> {
    const OPERATION: &str = "playback_subtitle_candidates";
    require_matching_viewer(&window, &input.window_id, OPERATION)?;
    let key = input.clone().into_key();
    state
        .playback
        .subtitle_candidates(&key, &input.expected_session_id)
        .await
        .map_err(|error| IpcError::playback(error, OPERATION))
}

#[tauri::command]
#[specta::specta]
pub async fn playback_select_subtitle_candidate<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: PlaybackSessionKeyInputDto,
    candidate_id: Option<String>,
) -> Result<(), IpcError> {
    const OPERATION: &str = "playback_select_subtitle_candidate";
    require_matching_viewer(&window, &input.window_id, OPERATION)?;
    let key = input.clone().into_key();
    state
        .playback
        .select_subtitle_candidate(&key, &input.expected_session_id, candidate_id)
        .await
        .map_err(|error| IpcError::playback(error, OPERATION))
}

#[tauri::command]
#[specta::specta]
pub async fn playback_list_server_subtitles<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: PlaybackSessionKeyInputDto,
) -> Result<PlaybackServerSubtitlesResultDto, IpcError> {
    const OPERATION: &str = "playback_list_server_subtitles";
    let started = Instant::now();
    require_matching_viewer(&window, &input.window_id, OPERATION)?;
    state
        .require_capability(SUBTITLE_FETCH_OPERATION)
        .map_err(|error| IpcError::playback(error, OPERATION))?;
    let key = input.clone().into_key();
    let result = state
        .playback
        .list_server_subtitles(&key, &input.expected_session_id)
        .await
        .map(|matches| PlaybackServerSubtitlesResultDto {
            matches: matches.into_iter().map(Into::into).collect(),
        })
        .map_err(|error| IpcError::playback(error, OPERATION));
    state.diag_report(OPERATION, started, &result);
    result
}

#[tauri::command]
#[specta::specta]
pub async fn playback_load_server_subtitle<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: PlaybackLoadServerSubtitleInputDto,
) -> Result<PickedSubtitleDto, IpcError> {
    const OPERATION: &str = "playback_load_server_subtitle";
    let started = Instant::now();
    require_matching_viewer(&window, &input.window_id, OPERATION)?;
    state
        .require_capability(SUBTITLE_FETCH_OPERATION)
        .map_err(|error| IpcError::playback(error, OPERATION))?;
    let key = session_key(input.playback_id, input.window_id, input.generation);
    let result = state
        .playback
        .load_server_subtitle(&key, &input.expected_session_id, &input.match_id)
        .await
        .map(PickedSubtitleDto::from)
        .map_err(|error| IpcError::playback(error, OPERATION));
    state.diag_report(OPERATION, started, &result);
    result
}
