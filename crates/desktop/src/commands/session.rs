use mypikpak_core::session::LOGIN_OPERATION;
use mypikpak_domain::error::DomainError;
use mypikpak_domain::session::AttemptId;
use tauri::{Runtime, State, WebviewWindow, ipc::Channel};

use crate::{
    ipc::{
        command::{WindowScope, require_scope, timed_command},
        dto::{
            LoginAttemptEvent, LoginResultDto, SessionCancelInput, SessionEventDto,
            SessionLogoutInput, SessionProjectionDto, SessionStartInput,
            SessionSubmitLoginCodeInput, StartedLoginDto,
        },
        error::IpcError,
    },
    wiring::{AppState, StreamKind},
};

const SUBMIT_LOGIN_CODE_OPERATION: &str = "session_submit_login_code";
const CANCEL_LOGIN_OPERATION: &str = "session_cancel_login";
const LOGOUT_OPERATION: &str = "session_logout";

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
    let state_ref: &AppState = &state;
    timed_command(
        &state,
        LOGIN_OPERATION,
        |error: DomainError| IpcError::from(error),
        async move {
            let started = state_ref
                .session
                .start_login_with_method(input.method.into())
                .await?;
            let attempt_id = started.attempt_id;
            let mut events = started.events;
            let session = state_ref.session.clone();
            let tasks = state_ref.tasks.clone();
            state_ref.streams.replace(
                window.label(),
                StreamKind::Login(attempt_id.0.clone()),
                state_ref.streams.next_generation(),
                async move {
                    while let Some(event) = events.recv().await {
                        let seq = event.seq;
                        let attempt = event.attempt_id.0.clone();
                        let dto = match LoginAttemptEvent::from_login(event, crate::wiring::qr_svg)
                        {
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
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn session_submit_login_code<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: SessionSubmitLoginCodeInput,
) -> Result<(), IpcError> {
    require_scope(&window, WindowScope::Login)?;
    let state_ref: &AppState = &state;
    timed_command(
        &state,
        SUBMIT_LOGIN_CODE_OPERATION,
        |error: DomainError| IpcError::from(error),
        async move {
            state_ref
                .session
                .submit_login_code(&AttemptId(input.attempt_id), &input.code)
                .await
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn session_cancel_login<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: SessionCancelInput,
) -> Result<(), IpcError> {
    require_scope(&window, WindowScope::Login)?;
    let state_ref: &AppState = &state;
    timed_command(
        &state,
        CANCEL_LOGIN_OPERATION,
        |error: DomainError| IpcError::from(error),
        async move {
            state_ref
                .session
                .cancel_login(&AttemptId(input.attempt_id))
                .await
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn session_logout<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: SessionLogoutInput,
) -> Result<(), IpcError> {
    require_scope(&window, WindowScope::LoginOrWorkspace)?;
    let state_ref: &AppState = &state;
    timed_command(
        &state,
        LOGOUT_OPERATION,
        |error: DomainError| IpcError::from(error),
        async move {
            let logout_input: mypikpak_core::session::LogoutInput = input.into();
            let logout_account = logout_input
                .expected_session_id
                .as_deref()
                .and_then(|sid| state_ref.session.committed_account(sid).ok());
            state_ref.session.logout(logout_input).await?;
            if let Some(account) = logout_account {
                let display_store = std::sync::Arc::clone(&state_ref.display_store);
                let clear_account = account.clone();
                let _ = crate::ipc::command::run_blocking(move || {
                    display_store.clear_account(&clear_account)
                })
                .await;
                // THC-B12 (TL-R2): logout must leave zero persisted links; this also
                // retires the account's prepare tickets and the provider's links.
                state_ref.thumbnails.clear_links_async(&account).await;
            }
            // Server-side revoke (AUTH-05) is the real provider's concern; never
            // delays the local logout result.
            if let Some(revoke) = state_ref.take_post_logout() {
                state_ref.tasks.spawn(
                    "session.post_logout",
                    mypikpak_core::tasks::TaskScope::Global,
                    async move {
                        revoke.await;
                    },
                );
            }
            state_ref.sync_playback_login_session(None).await;
            Ok(())
        },
    )
    .await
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
