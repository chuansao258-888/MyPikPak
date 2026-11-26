use std::time::Instant;

use mypikpak_core::playback::{STREAM_REFRESH_OPERATION, STREAM_RESOLVE_OPERATION};
use mypikpak_domain::error::DomainError;
use tauri::{Runtime, State, WebviewWindow};

use crate::{
    ipc::{
        access,
        dto::{
            OpenedPlaybackDto, PickedSubtitleDto, PlaybackExternalPlayersResultDto,
            PlaybackLaunchExternalInputDto, PlaybackLaunchExternalResultDto, PlaybackSeekInputDto,
            PlaybackSelectTrackInputDto, PlaybackSessionKeyInputDto, PlaybackSetFullscreenInputDto,
            PlaybackSetFullscreenResultDto, PlaybackSetRateInputDto, PlaybackSetVolumeInputDto,
            PlaybackSwitchVariantInputDto, PlaybackSwitchVariantResultDto, player::session_key,
        },
        error::IpcError,
    },
    wiring::AppState,
};

pub(super) fn require_matching_viewer<R: Runtime>(
    window: &WebviewWindow<R>,
    input_window_id: &str,
    operation: &'static str,
) -> Result<(), IpcError> {
    access::require_viewer_window(window.label())?;
    if input_window_id != window.label() {
        return Err(IpcError::playback(DomainError::StaleSession, operation));
    }
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub async fn playback_seek<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: PlaybackSeekInputDto,
) -> Result<OpenedPlaybackDto, IpcError> {
    let started = Instant::now();
    require_matching_viewer(&window, &input.window_id, "playback_seek")?;
    let key = session_key(input.playback_id, input.window_id, input.generation);
    let result = state
        .playback
        .seek(&key, &input.expected_session_id, input.target_position_ms)
        .await
        .map(OpenedPlaybackDto::from)
        .map_err(|error| IpcError::playback(error, "playback_seek"));
    state.diag_report("playback_seek", started, &result);
    result
}

#[tauri::command]
#[specta::specta]
pub async fn playback_set_rate<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: PlaybackSetRateInputDto,
) -> Result<OpenedPlaybackDto, IpcError> {
    let started = Instant::now();
    require_matching_viewer(&window, &input.window_id, "playback_set_rate")?;
    let key = session_key(input.playback_id, input.window_id, input.generation);
    let result = state
        .playback
        .set_rate(&key, &input.expected_session_id, input.rate)
        .await
        .map(OpenedPlaybackDto::from)
        .map_err(|error| IpcError::playback(error, "playback_set_rate"));
    state.diag_report("playback_set_rate", started, &result);
    result
}

#[tauri::command]
#[specta::specta]
pub async fn playback_set_volume<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: PlaybackSetVolumeInputDto,
) -> Result<OpenedPlaybackDto, IpcError> {
    let started = Instant::now();
    require_matching_viewer(&window, &input.window_id, "playback_set_volume")?;
    let key = session_key(input.playback_id, input.window_id, input.generation);
    let result = state
        .playback
        .set_volume(&key, &input.expected_session_id, input.volume, input.muted)
        .await
        .map(OpenedPlaybackDto::from)
        .map_err(|error| IpcError::playback(error, "playback_set_volume"));
    state.diag_report("playback_set_volume", started, &result);
    result
}

#[tauri::command]
#[specta::specta]
pub async fn playback_switch_variant<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: PlaybackSwitchVariantInputDto,
) -> Result<PlaybackSwitchVariantResultDto, IpcError> {
    let started = Instant::now();
    require_matching_viewer(&window, &input.window_id, "playback_switch_variant")?;
    state
        .require_capability(STREAM_RESOLVE_OPERATION)
        .map_err(|error| IpcError::playback(error, "playback_switch_variant"))?;
    let key = session_key(input.playback_id, input.window_id, input.generation);
    let result = state
        .playback
        .switch_variant(&key, &input.expected_session_id, &input.variant_id)
        .await
        .map(PlaybackSwitchVariantResultDto::from)
        .map_err(|error| IpcError::playback(error, "playback_switch_variant"));
    state.diag_report("playback_switch_variant", started, &result);
    result
}

#[tauri::command]
#[specta::specta]
pub async fn playback_select_track<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: PlaybackSelectTrackInputDto,
) -> Result<OpenedPlaybackDto, IpcError> {
    let started = Instant::now();
    require_matching_viewer(&window, &input.window_id, "playback_select_track")?;
    let key = session_key(input.playback_id, input.window_id, input.generation);
    let result = state
        .playback
        .select_track(&key, &input.expected_session_id, input.kind, input.track_id)
        .await
        .map(OpenedPlaybackDto::from)
        .map_err(|error| IpcError::playback(error, "playback_select_track"));
    state.diag_report("playback_select_track", started, &result);
    result
}

#[tauri::command]
#[specta::specta]
pub async fn playback_pick_subtitle<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: PlaybackSessionKeyInputDto,
) -> Result<Option<PickedSubtitleDto>, IpcError> {
    let started = Instant::now();
    require_matching_viewer(&window, &input.window_id, "playback_pick_subtitle")?;
    let key = input.clone().into_key();
    let result = state
        .playback
        .pick_subtitle(&key, &input.expected_session_id)
        .await
        .map(|opt| opt.map(PickedSubtitleDto::from))
        .map_err(|error| IpcError::playback(error, "playback_pick_subtitle"));
    state.diag_report("playback_pick_subtitle", started, &result);
    result
}

#[tauri::command]
#[specta::specta]
pub async fn playback_refresh_stream<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: PlaybackSessionKeyInputDto,
) -> Result<OpenedPlaybackDto, IpcError> {
    let started = Instant::now();
    require_matching_viewer(&window, &input.window_id, "playback_refresh_stream")?;
    state
        .require_capability(STREAM_REFRESH_OPERATION)
        .map_err(|error| IpcError::playback(error, "playback_refresh_stream"))?;
    let key = input.clone().into_key();
    let result = state
        .playback
        .refresh_stream(&key, &input.expected_session_id)
        .await
        .map(OpenedPlaybackDto::from)
        .map_err(|error| IpcError::playback(error, "playback_refresh_stream"));
    state.diag_report("playback_refresh_stream", started, &result);
    result
}

#[tauri::command]
#[specta::specta]
pub async fn playback_list_external_players<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: PlaybackSessionKeyInputDto,
) -> Result<PlaybackExternalPlayersResultDto, IpcError> {
    let started = Instant::now();
    require_matching_viewer(&window, &input.window_id, "playback_list_external_players")?;
    let key = input.clone().into_key();
    let result = state
        .playback
        .list_external_players(&key, &input.expected_session_id)
        .await
        .map(|items| PlaybackExternalPlayersResultDto {
            candidates: items.into_iter().map(Into::into).collect(),
        })
        .map_err(|error| IpcError::playback(error, "playback_list_external_players"));
    state.diag_report("playback_list_external_players", started, &result);
    result
}

#[tauri::command]
#[specta::specta]
pub async fn playback_launch_external<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: PlaybackLaunchExternalInputDto,
) -> Result<PlaybackLaunchExternalResultDto, IpcError> {
    let started = Instant::now();
    require_matching_viewer(&window, &input.window_id, "playback_launch_external")?;
    let key = session_key(input.playback_id, input.window_id, input.generation);
    let result = state
        .playback
        .launch_external_player(&key, &input.expected_session_id, &input.app_id)
        .await
        .map(|()| PlaybackLaunchExternalResultDto { launched: true })
        .map_err(|error| IpcError::playback(error, "playback_launch_external"));
    state.diag_report("playback_launch_external", started, &result);
    result
}

#[tauri::command]
#[specta::specta]
pub async fn playback_set_fullscreen<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: PlaybackSetFullscreenInputDto,
) -> Result<PlaybackSetFullscreenResultDto, IpcError> {
    let started = Instant::now();
    require_matching_viewer(&window, &input.window_id, "playback_set_fullscreen")?;
    let key = session_key(input.playback_id, input.window_id, input.generation);
    let result = match state
        .playback
        .verify_session_active(&key, &input.expected_session_id)
    {
        Ok(()) => state
            .viewer_windows
            .set_fullscreen(window.label(), input.fullscreen)
            .map(|fullscreen| PlaybackSetFullscreenResultDto { fullscreen }),
        Err(error) => Err(IpcError::playback(error, "playback_set_fullscreen")),
    };
    state.diag_report("playback_set_fullscreen", started, &result);
    result
}
