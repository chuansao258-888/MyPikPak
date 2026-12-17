use mypikpak_domain::session::AttemptId;
use tauri::{Runtime, State, WebviewWindow, ipc::Channel};

use crate::{
    ipc::{
        command::{WindowScope, require_scope},
        dto::{
            LoginAttemptEvent, LoginResultDto, SessionCancelInput, SessionEventDto,
            SessionLogoutInput, SessionProjectionDto, SessionStartInput,
            SessionSubmitLoginCodeInput, StartedLoginDto,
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
    // CLD-POP-4: the popup reads the committed session for its own narrow
    // commands; every other session command stays closed to it.
    require_scope(&window, WindowScope::LoginOrWorkspaceOrClipPopup)?;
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
    require_scope(&window, WindowScope::Login)?;
    let started = state
        .session
        .start_login_with_method(input.method.into())
        .await?;
    let attempt_id = started.attempt_id;
    let mut events = started.events;
    let session = state.session.clone();
    let tasks = state.tasks.clone();
    state.streams.replace(
        window.label(),
        StreamKind::Login(attempt_id.0.clone()),
        state.streams.next_generation(),
        async move {
            while let Some(event) = events.recv().await {
                let seq = event.seq;
                let attempt = event.attempt_id.0.clone();
                let dto = match LoginAttemptEvent::from_login(event, crate::wiring::qr_svg) {
                    Ok(dto) => dto,
                    // LGN-05 degradation: the attempt is dead (e.g. the QR
                    // cannot be rendered); report the clear error, then cancel
                    // so no provider-side polling or window outlives it.
                    Err(error) => {
                        let _ = on_event.send(LoginAttemptEvent::Settled {
                            attempt_id: attempt.clone(),
                            seq,
                            result: LoginResultDto::Failure { ok: false, error },
                        });
                        tasks.spawn(
                            "session.cancel_login",
                            mypikpak_core::tasks::TaskScope::Global,
                            async move {
                                let _ = session.cancel_login(&AttemptId(attempt)).await;
                            },
                        );
                        break;
                    }
                };
                if on_event.send(dto).is_err() {
                    break;
                }
            }
        },
    );
    Ok(StartedLoginDto {
        attempt_id: attempt_id.0,
    })
}

#[tauri::command]
#[specta::specta]
pub async fn session_submit_login_code<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: SessionSubmitLoginCodeInput,
) -> Result<(), IpcError> {
    require_scope(&window, WindowScope::Login)?;
    Ok(state
        .session
        .submit_login_code(&AttemptId(input.attempt_id), &input.code)
        .await?)
}

#[tauri::command]
#[specta::specta]
pub async fn session_cancel_login<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: SessionCancelInput,
) -> Result<(), IpcError> {
    require_scope(&window, WindowScope::Login)?;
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
    require_scope(&window, WindowScope::LoginOrWorkspace)?;
    let logout_input: mypikpak_core::session::LogoutInput = input.into();
    let logout_account = logout_input
        .expected_session_id
        .as_deref()
        .and_then(|sid| state.session.committed_account(sid).ok());
    state.session.logout(logout_input).await?;
    if let Some(account) = logout_account {
        let _ = state.display_store.clear_account(&account);
        // THC-B12 (TL-R2): logout must leave zero persisted links; this also
        // retires the account's prepare tickets and the provider's links.
        state.thumbnails.clear_links_async(&account).await;
    }
    // Server-side revoke (AUTH-05) is the real provider's concern; never
    // delays the local logout result.
    if let Some(revoke) = state.take_post_logout() {
        state.tasks.spawn(
            "session.post_logout",
            mypikpak_core::tasks::TaskScope::Global,
            async move {
                revoke.await;
            },
        );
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
    require_scope(&window, WindowScope::LoginOrWorkspace)?;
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
