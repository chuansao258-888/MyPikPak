use mypikpak_domain::{
    error::DomainError,
    playback::{EntryId, PlaybackId, SessionKey, WindowLabel},
};
use tauri::{Runtime, State, WebviewWindow};

use crate::{
    ipc::{
        command::{WindowScope, require_scope, timed_command},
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
    require_scope(&window, WindowScope::Viewer)?;
    timed_command(&state, "playback_read_image", |error| error, async {
        if input.window_id != window.label() {
            return Err(IpcError::playback(
                DomainError::StaleSession,
                "playback_read_image",
            ));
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
        match media_res {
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
        }
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn playback_read_text<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: PlaybackSessionKeyInputDto,
) -> Result<TextReadDto, IpcError> {
    require_scope(&window, WindowScope::Viewer)?;
    timed_command(
        &state,
        "playback_read_text",
        |error| IpcError::playback(error, "playback_read_text"),
        async {
            if input.window_id != window.label() {
                return Err(DomainError::StaleSession);
            }
            let expected_session_id = input.expected_session_id.clone();
            let key = input.into_key();
            state
                .playback
                .read_text(&key, &expected_session_id)
                .await
                .map(|read| TextReadDto {
                    text: read.text,
                    truncated: read.truncated,
                    encoding: read.encoding,
                })
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn playback_read_thumbnail<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: PlaybackReadThumbnailInputDto,
) -> Result<MediaHandleUrlDto, IpcError> {
    require_scope(&window, WindowScope::Viewer)?;
    timed_command(&state, "playback_read_thumbnail", |error| error, async {
        if input.window_id != window.label() {
            return Err(IpcError::playback(
                DomainError::StaleSession,
                "playback_read_thumbnail",
            ));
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
        match media_res {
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
        }
    })
    .await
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
    require_scope(&window, WindowScope::Viewer)?;
    timed_command(
        &state,
        "playback_release_media",
        |error| IpcError::playback(error, "playback_release_media"),
        async {
            state
                .session
                .committed_account(&input.expected_session_id)
                .map(|_| {
                    let released = state
                        .media_handles
                        .release_by_url(&input.url, window.label());
                    PlaybackReleaseMediaResultDto { released }
                })
        },
    )
    .await
}
