use std::{sync::atomic::Ordering, time::Instant};

use mypikpak_domain::{
    error::DomainError,
    playback::{EntryId, PlaybackId, SessionKey, ViewerHostAction, WindowLabel},
};
use tauri::{Runtime, State, WebviewWindow, ipc::Channel};

use crate::{
    ipc::{
        access,
        dto::{
            HostActionRouteDto, MediaOpenDefaultAppInputDto, MediaOpenDefaultAppResultDto,
            OpenedPlaybackDto, PlaybackBootstrapResultDto, PlaybackCloseResultDto,
            PlaybackControlInputDto, PlaybackEventDto, PlaybackFitWindowInputDto,
            PlaybackFitWindowResultDto, PlaybackHostActionInputDto, PlaybackHostActionResultDto,
            PlaybackOpenInputDto, PlaybackSessionKeyInputDto, PlaybackViewerReadyInputDto,
            WorkspaceFeedbackDto, WorkspaceFeedbackSubscribeInputDto,
            playback::{PlaybackControlActionDto, ViewerHostActionNameDto},
        },
        error::IpcError,
    },
    wiring::{AppState, StreamKind},
};

pub use super::playback_media::{
    insert_fenced_media_handle, playback_read_image, playback_read_text, playback_read_thumbnail,
    playback_release_media,
};

#[tauri::command]
#[specta::specta]
pub async fn playback_open<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: PlaybackOpenInputDto,
) -> Result<OpenedPlaybackDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    crate::wiring::playback_timeline_open_start();
    let started = Instant::now();
    if state.playback.active_window_count() >= crate::windows::viewer::VIEWER_MAX_WINDOWS {
        let res = Err(IpcError::too_many_viewers());
        state.diag_report("playback_open", started, &res);
        return res;
    }
    // VWR-B02: a later workspace click owns presentation. The completed
    // session from an older request is closed before it can create a viewer.
    let request_token = state.workspace_open_seq.fetch_add(1, Ordering::AcqRel) + 1;
    let entry_id = input.entry_id.clone();
    let viewer_windows = state.viewer_windows.clone();
    let seq = &state.viewer_window_seq;
    let mut armed_label: Option<String> = None;
    let mut armed_player = false;
    let mut armed_attempt = 0u64;
    let opened = state
        .playback
        .open_for_kind(
            &input.expected_session_id,
            EntryId(entry_id.clone()),
            |category| {
                let kind = crate::windows::viewer::ViewerKind::from_category(category);
                armed_player = matches!(kind, crate::windows::viewer::ViewerKind::Player);
                let label = viewer_windows
                    .take_warm(kind)
                    .unwrap_or_else(|| crate::windows::viewer::allocate_viewer_label(seq));
                // A warm window's `start` builds the player immediately, so
                // this attempt's reveal token must exist before this callback
                // returns, and `create` hands it to the page (PV2-P02).
                armed_attempt = viewer_windows.arm_reveal_for_open(
                    &label,
                    matches!(kind, crate::windows::viewer::ViewerKind::Player),
                );
                armed_label = Some(label.clone());
                label
            },
        )
        .await
        .map_err(|error| IpcError::playback(error, "playback_open"));
    let outcome_failed = |label: &str, timed_out: bool| {
        // M8-R98b-2: the host reports a failed/timed-out player open so the
        // clicked list row can clear its spinner even without the promise.
        if armed_player {
            state.feedback_hub.emit_open_outcome(
                &state.session,
                label,
                Some(&entry_id),
                if timed_out { "timeout" } else { "failed" },
            );
        }
    };
    let result = match opened {
        Ok(opened) => {
            let viewer_label = opened.key.window_label.0.clone();
            if state.workspace_open_seq.load(Ordering::Acquire) != request_token {
                state.playback.close_window(&viewer_label).await;
                state.viewer_windows.cancel_reveal(&viewer_label);
                let result = Err(IpcError::stale_request());
                state.diag_report("playback_open", started, &result);
                return result;
            }
            let current = &opened.film.items[opened.film.index as usize];
            let transparent = matches!(
                current.category,
                mypikpak_domain::playback::MediaCategory::Video
                    | mypikpak_domain::playback::MediaCategory::Audio
            );
            if let Err(err) = state.viewer_windows.create(
                &viewer_label,
                &current.entry_name,
                transparent,
                armed_attempt,
            ) {
                outcome_failed(&viewer_label, false);
                state.playback.close_window(&viewer_label).await;
                state.media_handles.remove_window(&viewer_label);
                Err(err)
            } else {
                // M8-R98b-4: window creation and the mpv start happen after
                // core returned, outside its deadline; they share the same
                // 15 s open budget. A step that outlives it is closed down
                // and reported as a timeout, never left hanging the IPC.
                let budget = mypikpak_core::playback::PLAYBACK_OPEN_TIMEOUT
                    .saturating_sub(started.elapsed());
                if let (Some(mpv), Some(wid)) = (
                    state.mpv_controller.as_ref(),
                    state.viewer_windows.hwnd(&viewer_label),
                ) {
                    let attached =
                        tokio::time::timeout(budget, mpv.attach_window(&viewer_label, wid)).await;
                    match attached {
                        Err(_elapsed) => {
                            outcome_failed(&viewer_label, true);
                            state.playback.close_window(&viewer_label).await;
                            state.media_handles.remove_window(&viewer_label);
                            state.viewer_windows.close(&viewer_label);
                            return Err(IpcError::playback(
                                mypikpak_domain::error::DomainError::PlaybackOpenTimeout,
                                "playback_open",
                            ));
                        }
                        Ok(Err(err)) => {
                            outcome_failed(&viewer_label, false);
                            state.playback.close_window(&viewer_label).await;
                            state.media_handles.remove_window(&viewer_label);
                            state.viewer_windows.close(&viewer_label);
                            return Err(IpcError::playback(err, "playback_open"));
                        }
                        Ok(Ok(())) => {}
                    }
                }
                Ok(OpenedPlaybackDto::from(opened))
            }
        }
        Err(err) => {
            // The open failed after arming (or never reached `create`): no
            // window may show for it later.
            if let Some(label) = &armed_label {
                outcome_failed(label, err.code == "playback_open_timeout");
                state.viewer_windows.cancel_reveal(label);
            }
            Err(err)
        }
    };
    state.diag_report("playback_open", started, &result);
    result
}

#[tauri::command]
#[specta::specta]
pub async fn playback_bootstrap<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
) -> Result<PlaybackBootstrapResultDto, IpcError> {
    access::require_viewer_window(window.label())?;
    let started = Instant::now();
    let host_actions = available_host_actions(&state);
    let result = state
        .playback
        .bootstrap(window.label())
        .map(|boot| PlaybackBootstrapResultDto::from_bootstrapped(boot, host_actions))
        .map_err(|error| IpcError::playback(error, "playback_bootstrap"));
    state.diag_report("playback_bootstrap", started, &result);
    result
}

#[tauri::command]
#[specta::specta]
pub async fn playback_viewer_ready<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: PlaybackViewerReadyInputDto,
) -> Result<(), IpcError> {
    access::require_viewer_window(window.label())?;
    // PV2-P02: reveal only for the window's current attempt token; any other
    // token (an older open) is ignored.
    state
        .viewer_windows
        .show_when_ready_attempt(window.label(), input.attempt);
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub async fn playback_control<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: PlaybackControlInputDto,
) -> Result<OpenedPlaybackDto, IpcError> {
    access::require_viewer_window(window.label())?;
    let started = Instant::now();
    if input.window_id != window.label() {
        let err = IpcError::playback(DomainError::StaleSession, "playback_control");
        let res: Result<OpenedPlaybackDto, IpcError> = Err(err);
        state.diag_report("playback_control", started, &res);
        return res;
    }
    let switching = matches!(
        input.action,
        PlaybackControlActionDto::StepPrev
            | PlaybackControlActionDto::StepNext
            | PlaybackControlActionDto::Select { .. }
    );
    // VWR-B13: a step/select IPC is one switch attempt, from ingress to return.
    let switch_id = if switching {
        crate::wiring::playback_switch_start(window.label())
    } else {
        0
    };
    let key = SessionKey {
        playback_id: PlaybackId(input.playback_id),
        window_label: WindowLabel(input.window_id),
        generation: input.generation,
    };
    let result = state
        .playback
        .control(&key, &input.expected_session_id, input.action.into())
        .await
        .map(OpenedPlaybackDto::from)
        .map_err(|error| IpcError::playback(error, "playback_control"));
    state.diag_report("playback_control", started, &result);
    if switching {
        crate::wiring::playback_switch_return(window.label(), switch_id);
    }
    result
}

#[tauri::command]
#[specta::specta]
pub async fn playback_fit_window<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: PlaybackFitWindowInputDto,
) -> Result<PlaybackFitWindowResultDto, IpcError> {
    access::require_viewer_window(window.label())?;
    let started = Instant::now();
    let result = if input.window_id != window.label() {
        Err(IpcError::playback(
            DomainError::StaleSession,
            "playback_fit_window",
        ))
    } else if input.width == 0 || input.height == 0 {
        Err(IpcError::playback(
            DomainError::InvalidInput,
            "playback_fit_window",
        ))
    } else {
        let key = SessionKey {
            playback_id: PlaybackId(input.playback_id),
            window_label: WindowLabel(input.window_id),
            generation: input.generation,
        };
        match state
            .playback
            .verify_session_active(&key, &input.expected_session_id)
        {
            Ok(()) => state
                .viewer_windows
                .resize(window.label(), input.width, input.height)
                .map(|(w, h)| PlaybackFitWindowResultDto {
                    width: w.round() as u32,
                    height: h.round() as u32,
                })
                .ok_or_else(|| {
                    IpcError::playback(DomainError::InvalidInput, "playback_fit_window")
                }),
            Err(error) => Err(IpcError::playback(error, "playback_fit_window")),
        }
    };
    state.diag_report("playback_fit_window", started, &result);
    result
}

#[tauri::command]
#[specta::specta]
pub async fn playback_request_host_action<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: PlaybackHostActionInputDto,
) -> Result<PlaybackHostActionResultDto, IpcError> {
    access::require_viewer_window(window.label())?;
    let started = Instant::now();
    if input.window_id != window.label() {
        let res: Result<PlaybackHostActionResultDto, IpcError> = Err(IpcError::playback(
            DomainError::StaleSession,
            "playback_request_host_action",
        ));
        state.diag_report("playback_request_host_action", started, &res);
        return res;
    }
    if let Err(err) = require_host_action_capability(&state, &input.action) {
        let res = Err(IpcError::playback(err, "playback_request_host_action"));
        state.diag_report("playback_request_host_action", started, &res);
        return res;
    }
    let is_viewer_route = matches!(input.action, ViewerHostAction::KeepLongEdge(_));
    let should_focus_workspace = match &input.action {
        ViewerHostAction::KeepLongEdge(_) | ViewerHostAction::Star => false,
        ViewerHostAction::DownloadToDevice => state
            .settings
            .get(&input.expected_session_id)
            .await
            .ok()
            .and_then(|snapshot| {
                snapshot.entries.into_iter().find_map(|entry| {
                    (entry.key
                        == mypikpak_domain::settings::PreferenceKey::TransferAskBeforeDownload)
                        .then_some(matches!(
                            entry.value,
                            mypikpak_domain::settings::PreferenceValue::Bool(true)
                        ))
                })
            })
            .unwrap_or(true),
        _ => true,
    };
    let key = SessionKey {
        playback_id: PlaybackId(input.playback_id),
        window_label: WindowLabel(input.window_id),
        generation: input.generation,
    };
    let result = state
        .playback
        .request_host_action(&key, &input.expected_session_id, input.action)
        .await
        .map(|accepted| {
            if accepted && should_focus_workspace {
                state.viewer_windows.focus_workspace();
            }
            PlaybackHostActionResultDto {
                accepted,
                route: if is_viewer_route {
                    HostActionRouteDto::Viewer
                } else {
                    HostActionRouteDto::Workspace
                },
            }
        })
        .map_err(|error| IpcError::playback(error, "playback_request_host_action"));
    state.diag_report("playback_request_host_action", started, &result);
    result
}

const CAPABILITY_HOST_ACTIONS: [(&str, ViewerHostActionNameDto); 9] = [
    (
        mypikpak_core::share::SHARE_CREATE_OPERATION,
        ViewerHostActionNameDto::Share,
    ),
    (
        mypikpak_core::drive::STAR_OPERATION,
        ViewerHostActionNameDto::Star,
    ),
    (
        mypikpak_core::drive::GET_OPERATION,
        ViewerHostActionNameDto::ShowDetails,
    ),
    (
        mypikpak_core::transfers::ENQUEUE_OPERATION,
        ViewerHostActionNameDto::DownloadToDevice,
    ),
    (
        mypikpak_core::drive::MOVE_OPERATION,
        ViewerHostActionNameDto::Move,
    ),
    (
        mypikpak_core::drive::COPY_OPERATION,
        ViewerHostActionNameDto::Copy,
    ),
    (
        mypikpak_core::drive::RENAME_OPERATION,
        ViewerHostActionNameDto::Rename,
    ),
    (
        mypikpak_core::trash::TRASH_REMOVE_OPERATION,
        ViewerHostActionNameDto::MoveToTrash,
    ),
    (
        mypikpak_core::playback::STREAM_RESOLVE_OPERATION,
        ViewerHostActionNameDto::OpenDefaultApp,
    ),
];

fn available_host_actions(state: &AppState) -> Vec<ViewerHostActionNameDto> {
    let mut actions: Vec<ViewerHostActionNameDto> = CAPABILITY_HOST_ACTIONS
        .iter()
        .filter_map(|(op, action)| state.require_capability(op).ok().map(|()| *action))
        .collect();
    actions.push(ViewerHostActionNameDto::KeepLongEdge);
    actions
}

fn require_host_action_capability(
    state: &AppState,
    action: &ViewerHostAction,
) -> Result<(), DomainError> {
    let op = match action {
        ViewerHostAction::Share => mypikpak_core::share::SHARE_CREATE_OPERATION,
        ViewerHostAction::Star => mypikpak_core::drive::STAR_OPERATION,
        ViewerHostAction::ShowDetails => mypikpak_core::drive::GET_OPERATION,
        ViewerHostAction::DownloadToDevice => mypikpak_core::transfers::ENQUEUE_OPERATION,
        ViewerHostAction::Move => mypikpak_core::drive::MOVE_OPERATION,
        ViewerHostAction::Copy => mypikpak_core::drive::COPY_OPERATION,
        ViewerHostAction::Rename => mypikpak_core::drive::RENAME_OPERATION,
        ViewerHostAction::MoveToTrash => mypikpak_core::trash::TRASH_REMOVE_OPERATION,
        ViewerHostAction::OpenDefaultApp => mypikpak_core::playback::STREAM_RESOLVE_OPERATION,
        ViewerHostAction::KeepLongEdge(_) => return Ok(()),
    };
    state.require_capability(op)
}

#[tauri::command]
#[specta::specta]
pub async fn media_open_default_app<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: MediaOpenDefaultAppInputDto,
) -> Result<MediaOpenDefaultAppResultDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let started = Instant::now();
    let result = match state.session.committed_account(&input.expected_session_id) {
        Ok(account) => state
            .playback
            .open_default_app(&input.expected_session_id, EntryId(input.entry_id))
            .await
            .map(|()| {
                state
                    .feedback_hub
                    .emit_default_app(&input.expected_session_id, &account);
                MediaOpenDefaultAppResultDto { opened: true }
            })
            .map_err(|error| IpcError::playback(error, "media_open_default_app")),
        Err(error) => Err(IpcError::playback(error, "media_open_default_app")),
    };
    state.diag_report("media_open_default_app", started, &result);
    result
}

#[tauri::command]
#[specta::specta]
pub async fn playback_close<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: PlaybackSessionKeyInputDto,
) -> Result<PlaybackCloseResultDto, IpcError> {
    access::require_viewer_window(window.label())?;
    let started = Instant::now();
    if input.window_id != window.label() {
        let res: Result<PlaybackCloseResultDto, IpcError> = Err(IpcError::playback(
            DomainError::StaleSession,
            "playback_close",
        ));
        state.diag_report("playback_close", started, &res);
        return res;
    }
    let key = input.clone().into_key();
    let result = state
        .playback
        .close(&key, &input.expected_session_id)
        .await
        .map(|()| {
            state.media_handles.remove_session(&key);
            state.streams.remove_window(window.label());
            PlaybackCloseResultDto { closed: true }
        })
        .map_err(|error| IpcError::playback(error, "playback_close"));
    state.diag_report("playback_close", started, &result);
    result
}

#[tauri::command]
#[specta::specta]
pub async fn playback_close_window<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
) -> Result<PlaybackCloseResultDto, IpcError> {
    access::require_viewer_window(window.label())?;
    let started = Instant::now();
    let label = window.label().to_owned();
    state.playback.close_window(&label).await;
    state.media_handles.remove_window(&label);
    state.streams.remove_window(&label);
    state.viewer_windows.hide_or_close(&label);
    let result = Ok(PlaybackCloseResultDto { closed: true });
    state.diag_report("playback_close_window", started, &result);
    result
}

#[tauri::command]
#[specta::specta]
pub async fn playback_event<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: PlaybackSessionKeyInputDto,
    on_event: Channel<PlaybackEventDto>,
) -> Result<(), IpcError> {
    access::require_viewer_window(window.label())?;
    if input.window_id != window.label() {
        return Err(IpcError::playback(
            DomainError::StaleSession,
            "playback_event",
        ));
    }
    let key = input.clone().into_key();
    let mut rx = state
        .playback
        .subscribe_events(&key, &input.expected_session_id)
        .await
        .map_err(|error| IpcError::playback(error, "playback_event"))?;
    let generation = state.streams.next_generation();
    let label = window.label().to_owned();
    state.streams.replace(
        &label,
        StreamKind::Playback(label.clone()),
        generation,
        async move {
            while let Some(event) = rx.recv().await {
                if on_event.send(PlaybackEventDto::from(event)).is_err() {
                    break;
                }
            }
        },
    );
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub async fn workspace_feedback<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: WorkspaceFeedbackSubscribeInputDto,
    on_event: Channel<WorkspaceFeedbackDto>,
) -> Result<(), IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    if input.expected_session_id.trim().is_empty() {
        return Err(IpcError::playback(
            DomainError::InvalidInput,
            "workspace_feedback",
        ));
    }
    let account = state
        .session
        .committed_account(&input.expected_session_id)
        .map_err(|error| IpcError::playback(error, "workspace_feedback"))?;
    let generation = state.streams.next_generation();
    let label = window.label().to_owned();
    let mut rx =
        state
            .feedback_hub
            .subscribe(&label, &input.expected_session_id, &account, generation);
    let feedback_hub = state.feedback_hub.clone();
    let clear_label = label.clone();
    state.streams.replace(
        &label,
        StreamKind::WorkspaceFeedback(label.clone()),
        generation,
        async move {
            while let Some(event) = rx.recv().await {
                if on_event.send(event).is_err() {
                    break;
                }
            }
            feedback_hub.clear_generation(&clear_label, generation);
        },
    );
    Ok(())
}
