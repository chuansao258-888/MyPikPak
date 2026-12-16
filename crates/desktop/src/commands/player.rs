use mypikpak_core::playback::{STREAM_REFRESH_OPERATION, STREAM_RESOLVE_OPERATION};
use tauri::{Runtime, State, WebviewWindow};

use crate::{
    ipc::{
        command::{WindowScope, require_scope, timed_command},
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

#[tauri::command]
#[specta::specta]
pub async fn playback_seek<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: PlaybackSeekInputDto,
) -> Result<OpenedPlaybackDto, IpcError> {
    require_scope(
        &window,
        WindowScope::MatchingViewer {
            window_id: &input.window_id,
            operation: "playback_seek",
        },
    )?;
    let key = session_key(input.playback_id, input.window_id, input.generation);
    timed_command(
        &state,
        "playback_seek",
        |error| IpcError::playback(error, "playback_seek"),
        async {
            state
                .playback
                .seek(&key, &input.expected_session_id, input.target_position_ms)
                .await
                .map(OpenedPlaybackDto::from)
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn playback_set_rate<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: PlaybackSetRateInputDto,
) -> Result<OpenedPlaybackDto, IpcError> {
    require_scope(
        &window,
        WindowScope::MatchingViewer {
            window_id: &input.window_id,
            operation: "playback_set_rate",
        },
    )?;
    let key = session_key(input.playback_id, input.window_id, input.generation);
    timed_command(
        &state,
        "playback_set_rate",
        |error| IpcError::playback(error, "playback_set_rate"),
        async {
            state
                .playback
                .set_rate(&key, &input.expected_session_id, input.rate)
                .await
                .map(OpenedPlaybackDto::from)
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn playback_set_volume<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: PlaybackSetVolumeInputDto,
) -> Result<OpenedPlaybackDto, IpcError> {
    require_scope(
        &window,
        WindowScope::MatchingViewer {
            window_id: &input.window_id,
            operation: "playback_set_volume",
        },
    )?;
    let key = session_key(input.playback_id, input.window_id, input.generation);
    timed_command(
        &state,
        "playback_set_volume",
        |error| IpcError::playback(error, "playback_set_volume"),
        async {
            state
                .playback
                .set_volume(&key, &input.expected_session_id, input.volume, input.muted)
                .await
                .map(OpenedPlaybackDto::from)
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn playback_switch_variant<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: PlaybackSwitchVariantInputDto,
) -> Result<PlaybackSwitchVariantResultDto, IpcError> {
    require_scope(
        &window,
        WindowScope::MatchingViewer {
            window_id: &input.window_id,
            operation: "playback_switch_variant",
        },
    )?;
    state
        .require_capability(STREAM_RESOLVE_OPERATION)
        .map_err(|error| IpcError::playback(error, "playback_switch_variant"))?;
    let key = session_key(input.playback_id, input.window_id, input.generation);
    timed_command(
        &state,
        "playback_switch_variant",
        |error| IpcError::playback(error, "playback_switch_variant"),
        async {
            state
                .playback
                .switch_variant(&key, &input.expected_session_id, &input.variant_id)
                .await
                .map(PlaybackSwitchVariantResultDto::from)
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn playback_select_track<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: PlaybackSelectTrackInputDto,
) -> Result<OpenedPlaybackDto, IpcError> {
    require_scope(
        &window,
        WindowScope::MatchingViewer {
            window_id: &input.window_id,
            operation: "playback_select_track",
        },
    )?;
    let key = session_key(input.playback_id, input.window_id, input.generation);
    timed_command(
        &state,
        "playback_select_track",
        |error| IpcError::playback(error, "playback_select_track"),
        async {
            state
                .playback
                .select_track(&key, &input.expected_session_id, input.kind, input.track_id)
                .await
                .map(OpenedPlaybackDto::from)
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn playback_pick_subtitle<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: PlaybackSessionKeyInputDto,
) -> Result<Option<PickedSubtitleDto>, IpcError> {
    require_scope(
        &window,
        WindowScope::MatchingViewer {
            window_id: &input.window_id,
            operation: "playback_pick_subtitle",
        },
    )?;
    let key = input.clone().into_key();
    timed_command(
        &state,
        "playback_pick_subtitle",
        |error| IpcError::playback(error, "playback_pick_subtitle"),
        async {
            state
                .playback
                .pick_subtitle(&key, &input.expected_session_id)
                .await
                .map(|opt| opt.map(PickedSubtitleDto::from))
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn playback_refresh_stream<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: PlaybackSessionKeyInputDto,
) -> Result<OpenedPlaybackDto, IpcError> {
    require_scope(
        &window,
        WindowScope::MatchingViewer {
            window_id: &input.window_id,
            operation: "playback_refresh_stream",
        },
    )?;
    state
        .require_capability(STREAM_REFRESH_OPERATION)
        .map_err(|error| IpcError::playback(error, "playback_refresh_stream"))?;
    let key = input.clone().into_key();
    timed_command(
        &state,
        "playback_refresh_stream",
        |error| IpcError::playback(error, "playback_refresh_stream"),
        async {
            state
                .playback
                .refresh_stream(&key, &input.expected_session_id)
                .await
                .map(OpenedPlaybackDto::from)
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn playback_list_external_players<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: PlaybackSessionKeyInputDto,
) -> Result<PlaybackExternalPlayersResultDto, IpcError> {
    require_scope(
        &window,
        WindowScope::MatchingViewer {
            window_id: &input.window_id,
            operation: "playback_list_external_players",
        },
    )?;
    let key = input.clone().into_key();
    timed_command(
        &state,
        "playback_list_external_players",
        |error| IpcError::playback(error, "playback_list_external_players"),
        async {
            state
                .playback
                .list_external_players(&key, &input.expected_session_id)
                .await
                .map(|items| PlaybackExternalPlayersResultDto {
                    candidates: items.into_iter().map(Into::into).collect(),
                })
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn playback_launch_external<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: PlaybackLaunchExternalInputDto,
) -> Result<PlaybackLaunchExternalResultDto, IpcError> {
    require_scope(
        &window,
        WindowScope::MatchingViewer {
            window_id: &input.window_id,
            operation: "playback_launch_external",
        },
    )?;
    let key = session_key(input.playback_id, input.window_id, input.generation);
    timed_command(
        &state,
        "playback_launch_external",
        |error| IpcError::playback(error, "playback_launch_external"),
        async {
            state
                .playback
                .launch_external_player(&key, &input.expected_session_id, &input.app_id)
                .await
                .map(|()| PlaybackLaunchExternalResultDto { launched: true })
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn playback_set_fullscreen<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: PlaybackSetFullscreenInputDto,
) -> Result<PlaybackSetFullscreenResultDto, IpcError> {
    require_scope(
        &window,
        WindowScope::MatchingViewer {
            window_id: &input.window_id,
            operation: "playback_set_fullscreen",
        },
    )?;
    let key = session_key(input.playback_id, input.window_id, input.generation);
    timed_command(&state, "playback_set_fullscreen", |error| error, async {
        match state
            .playback
            .verify_session_active(&key, &input.expected_session_id)
        {
            Ok(()) => state
                .viewer_windows
                .set_fullscreen(window.label(), input.fullscreen)
                .map(|fullscreen| PlaybackSetFullscreenResultDto { fullscreen }),
            Err(error) => Err(IpcError::playback(error, "playback_set_fullscreen")),
        }
    })
    .await
}
