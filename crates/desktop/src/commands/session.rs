use mypikpak_domain::session::AttemptId;
use tauri::{Runtime, State, WebviewWindow, ipc::Channel};

use crate::{
    ipc::{
        access,
        dto::{
            LoginAttemptEvent, SessionCancelInput, SessionEventDto, SessionLogoutInput,
            SessionProjectionDto, SessionStartInput, StartedLoginDto,
        },
        error::IpcError,
    },
    wiring::{AppState, StreamKind},
};

#[tauri::command]
#[specta::specta]
pub async fn session_get<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
) -> Result<SessionProjectionDto, IpcError> {
    access::session_window(window.label(), false)?;
    Ok(state.session.restore_or_get_session().await?.into())
}

#[tauri::command]
#[specta::specta]
pub async fn session_start_login<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: SessionStartInput,
    on_event: Channel<LoginAttemptEvent>,
) -> Result<StartedLoginDto, IpcError> {
    access::session_window(window.label(), true)?;
    let _ = input;
    let started = state.session.start_login().await?;
    let attempt_id = started.attempt_id;
    let mut events = started.events;
    state.streams.replace(
        window.label(),
        StreamKind::Login(attempt_id.0.clone()),
        state.streams.next_generation(),
        async move {
            while let Some(event) = events.recv().await {
                if on_event.send(event.into()).is_err() {
                    break;
                }
            }
        },
    );
    let service = state.session.clone();
    let id = attempt_id.clone();
    tauri::async_runtime::spawn(async move {
        service.run_login(&id).await;
    });
    Ok(StartedLoginDto {
        attempt_id: attempt_id.0,
    })
}

#[tauri::command]
#[specta::specta]
pub async fn session_cancel_login<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: SessionCancelInput,
) -> Result<(), IpcError> {
    access::session_window(window.label(), true)?;
    Ok(state
        .session
        .cancel_login(&AttemptId(input.attempt_id))
        .await?)
}

#[tauri::command]
#[specta::specta]
pub async fn session_logout<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: SessionLogoutInput,
) -> Result<(), IpcError> {
    access::session_window(window.label(), false)?;
    let logout_input: mypikpak_core::session::LogoutInput = input.into();
    let logout_account = logout_input
        .expected_session_id
        .as_deref()
        .and_then(|sid| state.session.committed_account(sid).ok());
    state.session.logout(logout_input).await?;
    if let Some(account) = logout_account {
        let _ = state.display_store.clear_account(&account);
    }
    // Server-side revoke (AUTH-05) is the real provider's concern; never
    // delays the local logout result.
    if let Some(revoke) = state.take_post_logout() {
        tauri::async_runtime::spawn(async move {
            revoke.await;
        });
    }
    state.sync_playback_login_session(None).await;
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub async fn session_subscribe<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    on_event: Channel<SessionEventDto>,
) -> Result<(), IpcError> {
    access::session_window(window.label(), false)?;
    let generation = state.streams.next_generation();
    let mut subscription = state.session.subscribe().await;
    state.streams.replace(
        window.label(),
        StreamKind::Session,
        generation,
        async move {
            while let Some(event) = subscription.recv().await {
                if on_event.send(event.into()).is_err() {
                    break;
                }
            }
        },
    );
    Ok(())
}
