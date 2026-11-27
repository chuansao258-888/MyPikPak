use std::time::Instant;

use mypikpak_domain::{
    error::DomainError,
    playback::{EntryId, PlaybackId, SessionKey, WindowLabel},
};
use tauri::{Runtime, State, WebviewWindow};

use crate::{
    ipc::{
        access,
        dto::{
            MediaHandleUrlDto, PlaybackReadThumbnailInputDto, PlaybackReleaseMediaInputDto,
            PlaybackReleaseMediaResultDto, PlaybackSessionKeyInputDto, TextReadDto,
        },
        error::IpcError,
    },
    wiring::AppState,
};

#[tauri::command]
#[specta::specta]
pub async fn playback_read_image<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: PlaybackSessionKeyInputDto,
) -> Result<MediaHandleUrlDto, IpcError> {
    access::require_viewer_window(window.label())?;
    let started = Instant::now();
    if input.window_id != window.label() {
        let res: Result<MediaHandleUrlDto, IpcError> = Err(IpcError::playback(
            DomainError::StaleSession,
            "playback_read_image",
        ));
        state.diag_report("playback_read_image", started, &res);
        return res;
    }
    let target_entry = input.entry_id.clone().map(EntryId);
    let expected_session_id = input.expected_session_id.clone();
    let key = input.into_key();
    let media_res = match target_entry {
        Some(ref entry_id) => {
            state
                .playback
                .read_image_entry(&key, &expected_session_id, entry_id)
                .await
        }
        None => state.playback.read_image(&key, &expected_session_id).await,
    };
    let result = match media_res {
        Ok(media) => insert_fenced_media_handle(
            &state,
            window.label(),
            &key,
            &expected_session_id,
            media.bytes,
            media.mime,
            "playback_read_image",
        ),
        Err(error) => Err(IpcError::playback(error, "playback_read_image")),
    };
    state.diag_report("playback_read_image", started, &result);
    result
}

#[tauri::command]
#[specta::specta]
pub async fn playback_read_text<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: PlaybackSessionKeyInputDto,
) -> Result<TextReadDto, IpcError> {
    access::require_viewer_window(window.label())?;
    let started = Instant::now();
    if input.window_id != window.label() {
        let result = Err(IpcError::playback(
            DomainError::StaleSession,
            "playback_read_text",
        ));
        state.diag_report("playback_read_text", started, &result);
        return result;
    }
    let expected_session_id = input.expected_session_id.clone();
    let key = input.into_key();
    let result = state
        .playback
        .read_text(&key, &expected_session_id)
        .await
        .map(|read| TextReadDto {
            text: read.text,
            truncated: read.truncated,
            encoding: read.encoding,
        })
        .map_err(|error| IpcError::playback(error, "playback_read_text"));
    state.diag_report("playback_read_text", started, &result);
    result
}

#[tauri::command]
#[specta::specta]
pub async fn playback_read_thumbnail<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: PlaybackReadThumbnailInputDto,
) -> Result<MediaHandleUrlDto, IpcError> {
    access::require_viewer_window(window.label())?;
    let started = Instant::now();
    if input.window_id != window.label() {
        let res: Result<MediaHandleUrlDto, IpcError> = Err(IpcError::playback(
            DomainError::StaleSession,
            "playback_read_thumbnail",
        ));
        state.diag_report("playback_read_thumbnail", started, &res);
        return res;
    }
    let key = SessionKey {
        playback_id: PlaybackId(input.playback_id),
        window_label: WindowLabel(input.window_id),
        generation: input.generation,
    };
    let entry_id = EntryId(input.entry_id);
    let media_res = if input.large.unwrap_or(false) {
        state
            .playback
            .read_large_thumbnail(&key, &input.expected_session_id, &entry_id)
            .await
    } else {
        state
            .playback
            .read_thumbnail(&key, &input.expected_session_id, &entry_id)
            .await
    };
    let result = match media_res {
        Ok(media) => insert_fenced_media_handle(
            &state,
            window.label(),
            &key,
            &input.expected_session_id,
            media.bytes,
            media.mime,
            "playback_read_thumbnail",
        ),
        Err(error) => Err(IpcError::playback(error, "playback_read_thumbnail")),
    };
    state.diag_report("playback_read_thumbnail", started, &result);
    result
}

pub fn insert_fenced_media_handle(
    state: &AppState,
    window_label: &str,
    key: &SessionKey,
    expected_session_id: &str,
    bytes: Vec<u8>,
    mime: String,
    operation: &'static str,
) -> Result<MediaHandleUrlDto, IpcError> {
    let byte_size = bytes.len() as u64;
    let Some(handle) = state
        .media_handles
        .insert(window_label, key.clone(), bytes, mime)
    else {
        return Err(IpcError::playback(DomainError::InvalidInput, operation));
    };
    if let Err(error) = state
        .playback
        .verify_session_active(key, expected_session_id)
    {
        state.media_handles.remove_handle(&handle);
        return Err(IpcError::playback(error, operation));
    }
    Ok(MediaHandleUrlDto {
        url: crate::wiring::media_handle_url(&handle),
        byte_size: Some(byte_size),
    })
}

#[tauri::command]
#[specta::specta]
pub async fn playback_release_media<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: PlaybackReleaseMediaInputDto,
) -> Result<PlaybackReleaseMediaResultDto, IpcError> {
    access::require_viewer_window(window.label())?;
    let started = Instant::now();
    let result = state
        .session
        .committed_account(&input.expected_session_id)
        .map(|_| {
            let released = state
                .media_handles
                .release_by_url(&input.url, window.label());
            PlaybackReleaseMediaResultDto { released }
        })
        .map_err(|error| IpcError::playback(error, "playback_release_media"));
    state.diag_report("playback_release_media", started, &result);
    result
}
