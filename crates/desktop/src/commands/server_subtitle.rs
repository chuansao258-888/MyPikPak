use mypikpak_core::playback::SUBTITLE_FETCH_OPERATION;
use mypikpak_domain::playback::SubtitleCandidates;
use tauri::{Runtime, State, WebviewWindow};

use crate::{
    ipc::{
        command::{WindowScope, require_scope, timed_command},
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
    require_scope(
        &window,
        WindowScope::MatchingViewer {
            window_id: &input.window_id,
            operation: OPERATION,
        },
    )?;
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
    require_scope(
        &window,
        WindowScope::MatchingViewer {
            window_id: &input.window_id,
            operation: OPERATION,
        },
    )?;
    let key = input.clone().into_key();
    timed_command(
        &state,
        OPERATION,
        |error| IpcError::playback(error, OPERATION),
        async {
            state
                .playback
                .select_subtitle_candidate(&key, &input.expected_session_id, candidate_id)
                .await
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn playback_list_server_subtitles<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: PlaybackSessionKeyInputDto,
) -> Result<PlaybackServerSubtitlesResultDto, IpcError> {
    const OPERATION: &str = "playback_list_server_subtitles";
    require_scope(
        &window,
        WindowScope::MatchingViewer {
            window_id: &input.window_id,
            operation: OPERATION,
        },
    )?;
    state
        .require_capability(SUBTITLE_FETCH_OPERATION)
        .map_err(|error| IpcError::playback(error, OPERATION))?;
    let key = input.clone().into_key();
    timed_command(
        &state,
        OPERATION,
        |error| IpcError::playback(error, OPERATION),
        async {
            state
                .playback
                .list_server_subtitles(&key, &input.expected_session_id)
                .await
                .map(|matches| PlaybackServerSubtitlesResultDto {
                    matches: matches.into_iter().map(Into::into).collect(),
                })
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn playback_load_server_subtitle<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: PlaybackLoadServerSubtitleInputDto,
) -> Result<PickedSubtitleDto, IpcError> {
    const OPERATION: &str = "playback_load_server_subtitle";
    require_scope(
        &window,
        WindowScope::MatchingViewer {
            window_id: &input.window_id,
            operation: OPERATION,
        },
    )?;
    state
        .require_capability(SUBTITLE_FETCH_OPERATION)
        .map_err(|error| IpcError::playback(error, OPERATION))?;
    let key = session_key(input.playback_id, input.window_id, input.generation);
    timed_command(
        &state,
        OPERATION,
        |error| IpcError::playback(error, OPERATION),
        async {
            state
                .playback
                .load_server_subtitle(&key, &input.expected_session_id, &input.match_id)
                .await
                .map(PickedSubtitleDto::from)
        },
    )
    .await
}
