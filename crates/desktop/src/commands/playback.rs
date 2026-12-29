use std::sync::atomic::Ordering;

use mypikpak_core::thumbnails::ThumbnailCancelToken;
use mypikpak_domain::{
    drive::{DriveEntry, EntryCategory},
    error::DomainError,
    playback::{EntryId, PlaybackId, SessionKey, ViewerHostAction, WindowLabel},
};
use tauri::{Runtime, State, WebviewWindow, ipc::Channel};

use crate::{
    ipc::{
        command::{WindowScope, require_scope, run_blocking, timed_command},
        dto::{
            HostActionRouteDto, MediaOpenDefaultAppInputDto, MediaOpenDefaultAppResultDto,
            OpenedPlaybackDto, PlaybackBootstrapResultDto, PlaybackCloseResultDto,
            PlaybackControlInputDto, PlaybackEventDto, PlaybackFitWindowInputDto,
            PlaybackFitWindowResultDto, PlaybackHostActionInputDto, PlaybackHostActionResultDto,
            PlaybackOpenInputDto, PlaybackSessionKeyInputDto, PlaybackViewerReadyInputDto,
            WorkspaceFeedbackDto, WorkspaceFeedbackSubscribeInputDto,
            playback::{PlaybackControlActionDto, PlaybackOrderDto, ViewerHostActionNameDto},
        },
        error::IpcError,
    },
    windows::viewer::{PendingOpenFailure, ViewerKind, allocate_viewer_label},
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
    require_scope(&window, WindowScope::Workspace)?;
    crate::wiring::playback_timeline_open_start();
    let started = crate::wiring::monotonic_now();
    let state_ref: &AppState = &state;
    timed_command(&state, "playback_open", |error| error, async move {
        playback_open_inner(state_ref, input, started).await
    })
    .await
}

// reuse-ignore: command shell extracted verbatim from playback_open to wrap the existing body in timed_command (BE-R3); it orchestrates host windows and delegates stream resolution to PlaybackService::open_for_kind, not a duplicate of the core resolver
async fn playback_open_inner(
    state: &AppState,
    input: PlaybackOpenInputDto,
    started: std::time::Instant,
) -> Result<OpenedPlaybackDto, IpcError> {
    if state.playback.active_window_count() >= crate::windows::viewer::VIEWER_MAX_WINDOWS {
        return Err(IpcError::too_many_viewers());
    }
    // VWR-B02: a later workspace click owns presentation. The completed
    // session from an older request is closed before it can create a viewer.
    let request_token = state.workspace_open_seq.fetch_add(1, Ordering::AcqRel) + 1;
    let entry_id = input.entry_id.clone();
    let parts_order = matches!(input.order, Some(PlaybackOrderDto::Parts));
    let viewer_windows = state.viewer_windows.clone();
    let seq = &state.viewer_window_seq;

    // VWR-B17a-1: probe the local index before the network stream resolve so a
    // video/audio player window can be created immediately. The probe is a
    // short WAL read (< 1 ms), kept off the async worker per STU-B02.
    let early_media = local_media_probe(state, &input).await;
    let mut armed_label: Option<String> = None;
    let mut armed_player = false;
    let mut armed_attempt = 0u64;
    let mut early_label: Option<String> = None;
    if let Some(entry) = early_media {
        let early = reserve_early_player_window(state, &input, entry, seq, viewer_windows.as_ref());
        if let Some((label, attempt)) = early {
            early_label = Some(label.clone());
            armed_label = Some(label);
            armed_player = true;
            armed_attempt = attempt;
        }
    }

    let early_for_select = early_label.clone();
    let opened = state
        .playback
        .open_for_kind_with_order(
            &input.expected_session_id,
            EntryId(entry_id.clone()),
            parts_order,
            |category| {
                let kind = ViewerKind::from_category(category);
                armed_player = matches!(kind, ViewerKind::Player);
                // The early window already carries this open's reveal token in
                // its URL/reopen event; reuse it and skip a second create.
                if armed_player && let Some(label) = early_for_select.clone() {
                    armed_label = Some(label.clone());
                    return label;
                }
                let label = viewer_windows
                    .take_warm(kind)
                    .unwrap_or_else(|| allocate_viewer_label(seq));
                // A warm window's `start` builds the player immediately, so
                // this attempt's reveal token must exist before this callback
                // returns, and `create` hands it to the page (PV2-P02).
                armed_attempt =
                    viewer_windows.arm_reveal_for_open(&label, matches!(kind, ViewerKind::Player));
                armed_label = Some(label.clone());
                label
            },
        )
        .await;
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
    match opened {
        Ok(opened) => {
            let viewer_label = opened.key.window_label.0.clone();
            let was_early = early_label.as_deref() == Some(viewer_label.as_str());
            if state.workspace_open_seq.load(Ordering::Acquire) != request_token {
                state.playback.close_window(&viewer_label).await;
                state.media_handles.remove_window(&viewer_label);
                state.viewer_windows.cancel_reveal(&viewer_label);
                state.thumbnail_handles.remove_window(&viewer_label);
                state.pending_viewer_opens.cancel(&viewer_label);
                if was_early {
                    state.viewer_windows.close(&viewer_label);
                }
                retire_unused_early_window(state, early_label.as_deref(), &viewer_label);
                return Err(IpcError::stale_request());
            }
            let current = &opened.film.items[opened.film.index as usize];
            let transparent = matches!(
                current.category,
                mypikpak_domain::playback::MediaCategory::Video
                    | mypikpak_domain::playback::MediaCategory::Audio
            );
            // The local probe and the network resolve disagreed (or a newer
            // open already replaced it): retire the mismatched early window.
            retire_unused_early_window(state, early_label.as_deref(), &viewer_label);
            // The early window was built for the player kind; a network
            // category of image/text means the local probe disagreed, so the
            // label is rebuilt with the resolved kind.
            let mut reuse_early = was_early && transparent;
            if was_early && !transparent {
                state.viewer_windows.close(&viewer_label);
                state.thumbnail_handles.remove_window(&viewer_label);
                state.pending_viewer_opens.cancel(&viewer_label);
                reuse_early = false;
            }
            if reuse_early && !state.viewer_windows.exists(&viewer_label) {
                // The user closed the early window before the resolve settled.
                state.playback.close_window(&viewer_label).await;
                state.media_handles.remove_window(&viewer_label);
                state.thumbnail_handles.remove_window(&viewer_label);
                state.pending_viewer_opens.cancel(&viewer_label);
                return Err(IpcError::stale_request());
            }
            if !reuse_early
                && let Err(err) = state.viewer_windows.create(
                    &viewer_label,
                    &current.entry_name,
                    transparent,
                    armed_attempt,
                    None,
                )
            {
                outcome_failed(&viewer_label, false);
                state.playback.close_window(&viewer_label).await;
                state.media_handles.remove_window(&viewer_label);
                state.thumbnail_handles.remove_window(&viewer_label);
                state.pending_viewer_opens.cancel(&viewer_label);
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
                            state.thumbnail_handles.remove_window(&viewer_label);
                            fail_attach(
                                state,
                                &viewer_label,
                                reuse_early,
                                PendingOpenFailure::Timeout,
                            );
                            return Err(IpcError::playback(
                                mypikpak_domain::error::DomainError::PlaybackOpenTimeout,
                                "playback_open",
                            ));
                        }
                        Ok(Err(err)) => {
                            outcome_failed(&viewer_label, false);
                            state.playback.close_window(&viewer_label).await;
                            state.media_handles.remove_window(&viewer_label);
                            state.thumbnail_handles.remove_window(&viewer_label);
                            fail_attach(
                                state,
                                &viewer_label,
                                reuse_early,
                                PendingOpenFailure::Open(err),
                            );
                            return Err(IpcError::playback(err, "playback_open"));
                        }
                        Ok(Ok(())) => {}
                    }
                }
                if reuse_early {
                    // VWR-B17a-4: the committed session and (when present) the
                    // native surface are live; release the waiting bootstrap.
                    state.pending_viewer_opens.resolve(&viewer_label, Ok(()));
                }
                Ok(OpenedPlaybackDto::from(opened))
            }
        }
        Err(err) => {
            let ipc = IpcError::playback(err, "playback_open");
            // The open failed after arming (or never reached `create`): no
            // window may show for it later. An early player window is the
            // exception: reveal it so the page paints the error card (VWR-B17).
            if let Some(label) = &armed_label {
                outcome_failed(label, err == DomainError::PlaybackOpenTimeout);
                if early_label.as_deref() == Some(label.as_str()) {
                    state.viewer_windows.reveal_on_open_error(label);
                    state.pending_viewer_opens.resolve(
                        label,
                        Err(if err == DomainError::PlaybackOpenTimeout {
                            PendingOpenFailure::Timeout
                        } else {
                            PendingOpenFailure::Open(err)
                        }),
                    );
                } else {
                    state.viewer_windows.cancel_reveal(label);
                    state.pending_viewer_opens.cancel(label);
                }
            }
            // A kind mismatch may have allocated a different label; the early
            // player window is retired with its barrier and poster handle.
            retire_unused_early_window(
                state,
                early_label.as_deref(),
                armed_label.as_deref().unwrap_or_default(),
            );
            Err(ipc)
        }
    }
}

/// VWR-B17a-1: local index probe that decides whether a player window may be
/// created before the network resolve. Returns the entry only for an indexed
/// `Video`/`Audio` row owned by the committed session; anything else (image,
/// text, unindexed, stale session) keeps the existing post-resolve path.
async fn local_media_probe(state: &AppState, input: &PlaybackOpenInputDto) -> Option<DriveEntry> {
    state
        .session
        .committed_account(&input.expected_session_id)
        .ok()?;
    let search = state.search.clone();
    let session_id = input.expected_session_id.clone();
    let entry_id = input.entry_id.clone();
    let detail = run_blocking(move || search.local_detail_for_session(&session_id, &entry_id))
        .await
        .ok()?;
    matches!(
        detail.entry.category,
        EntryCategory::Video | EntryCategory::Audio
    )
    .then_some(detail.entry)
}

/// Reserves a warm player slot (or allocates a label), arms the reveal attempt,
/// registers the window-scoped thumbnail poster and the pending-open barrier,
/// then creates the window before any network await. Returns `None` when the
/// window could not be built, so the caller falls back to the normal path.
fn reserve_early_player_window(
    state: &AppState,
    input: &PlaybackOpenInputDto,
    entry: DriveEntry,
    seq: &std::sync::atomic::AtomicU64,
    viewer_windows: &dyn crate::windows::viewer::ViewerWindows,
) -> Option<(String, u64)> {
    let account = state
        .session
        .committed_account(&input.expected_session_id)
        .ok()?;
    let label = viewer_windows
        .take_warm(ViewerKind::Player)
        .unwrap_or_else(|| allocate_viewer_label(seq));
    let attempt = viewer_windows.arm_reveal_for_open(&label, true);
    let poster = if state.thumbnails.has_remote() {
        state.thumbnail_handles.insert(
            &label,
            &input.expected_session_id,
            account,
            EntryId(input.entry_id.clone()),
            entry.modified_at.clone(),
            ThumbnailCancelToken::default(),
        )
    } else {
        None
    };
    state.pending_viewer_opens.register(&label);
    match viewer_windows.create(&label, &entry.name, true, attempt, poster.as_deref()) {
        Ok(()) => Some((label, attempt)),
        Err(_) => {
            viewer_windows.cancel_reveal(&label);
            state.pending_viewer_opens.cancel(&label);
            state.thumbnail_handles.remove_window(&label);
            None
        }
    }
}

/// Closes an early player window that the resolve did not select (local/remote
/// kind mismatch) and releases its window-scoped poster/barrier.
fn retire_unused_early_window(state: &AppState, early: Option<&str>, selected: &str) {
    let Some(label) = early.filter(|label| *label != selected) else {
        return;
    };
    state.viewer_windows.close(label);
    state.thumbnail_handles.remove_window(label);
    state.pending_viewer_opens.cancel(label);
}

/// VWR-B17a-4 / VWR-B17: on an attach failure the early player window stays
/// open and reveals its error card; a late window is closed as before.
fn fail_attach(state: &AppState, label: &str, early: bool, failure: PendingOpenFailure) {
    if early {
        state.viewer_windows.reveal_on_open_error(label);
        state.pending_viewer_opens.resolve(label, Err(failure));
    } else {
        state.viewer_windows.close(label);
        state.pending_viewer_opens.cancel(label);
    }
}

#[tauri::command]
#[specta::specta]
pub async fn playback_bootstrap<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
) -> Result<PlaybackBootstrapResultDto, IpcError> {
    require_scope(&window, WindowScope::Viewer)?;
    // VWR-B17a-4: the early player window may finish loading its page before
    // `playback_open` has committed the core session. Wait for this window's
    // pending open (bounded by the open deadline) instead of failing with
    // `stale_session`; an open error is surfaced as its original IPC error so
    // the page paints the error card (VWR-B17).
    timed_command(&state, "playback_bootstrap", |error| error, async {
        // LC-74: inside the shell, so an open that failed leaves its line in the log.
        state
            .pending_viewer_opens
            .await_open(
                window.label(),
                mypikpak_core::playback::PLAYBACK_OPEN_TIMEOUT,
            )
            .await?;
        let host_actions = available_host_actions(&state);
        state
            .playback
            .bootstrap(window.label())
            .map(|boot| PlaybackBootstrapResultDto::from_bootstrapped(boot, host_actions))
            .map_err(|error| IpcError::playback(error, "playback_bootstrap"))
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn playback_viewer_ready<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: PlaybackViewerReadyInputDto,
) -> Result<(), IpcError> {
    require_scope(&window, WindowScope::Viewer)?;
    timed_command(
        &state,
        "playback_viewer_ready",
        |error: IpcError| error,
        async {
            // PV2-P02: reveal only for the window's current attempt token; any other
            // token (an older open) is ignored.
            state
                .viewer_windows
                .show_when_ready_attempt(window.label(), input.attempt);
            Ok(())
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn playback_control<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: PlaybackControlInputDto,
) -> Result<OpenedPlaybackDto, IpcError> {
    require_scope(&window, WindowScope::Viewer)?;
    let switching = matches!(
        input.action,
        PlaybackControlActionDto::StepPrev
            | PlaybackControlActionDto::StepNext
            | PlaybackControlActionDto::Select { .. }
    );
    let mut switch_id = 0;
    let mut switch_started = false;
    let result = timed_command(&state, "playback_control", |error| error, async {
        if input.window_id != window.label() {
            return Err(IpcError::playback(
                DomainError::StaleSession,
                "playback_control",
            ));
        }
        // VWR-B13: a step/select IPC is one switch attempt, from ingress to return.
        if switching {
            switch_id = crate::wiring::playback_switch_start(window.label());
            switch_started = true;
        }
        let key = SessionKey {
            playback_id: PlaybackId(input.playback_id),
            window_label: WindowLabel(input.window_id),
            generation: input.generation,
        };
        state
            .playback
            .control(&key, &input.expected_session_id, input.action.into())
            .await
            .map(OpenedPlaybackDto::from)
            .map_err(|error| IpcError::playback(error, "playback_control"))
    })
    .await;
    if switch_started {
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
    require_scope(&window, WindowScope::Viewer)?;
    timed_command(&state, "playback_fit_window", |error| error, async {
        if input.window_id != window.label() {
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
        }
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn playback_request_host_action<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: PlaybackHostActionInputDto,
) -> Result<PlaybackHostActionResultDto, IpcError> {
    require_scope(&window, WindowScope::Viewer)?;
    timed_command(
        &state,
        "playback_request_host_action",
        |error| error,
        async {
            if input.window_id != window.label() {
                return Err(IpcError::playback(
                    DomainError::StaleSession,
                    "playback_request_host_action",
                ));
            }
            if let Err(err) = require_host_action_capability(&state, &input.action) {
                return Err(IpcError::playback(err, "playback_request_host_action"));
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
            state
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
                .map_err(|error| IpcError::playback(error, "playback_request_host_action"))
        },
    )
    .await
}

const CAPABILITY_HOST_ACTIONS: [(&str, ViewerHostActionNameDto); 11] = [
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
    (
        mypikpak_core::cloud::TAR_UNPACK_OPERATION,
        ViewerHostActionNameDto::UnpackTar,
    ),
    (
        mypikpak_core::share::SHARE_SAVE_OPERATION,
        ViewerHostActionNameDto::SaveShared,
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
        ViewerHostAction::UnpackTar => mypikpak_core::cloud::TAR_UNPACK_OPERATION,
        ViewerHostAction::SaveShared => mypikpak_core::share::SHARE_SAVE_OPERATION,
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
    require_scope(&window, WindowScope::Workspace)?;
    timed_command(&state, "media_open_default_app", |error| error, async {
        let account = state
            .session
            .committed_account(&input.expected_session_id)
            .map_err(|error| IpcError::playback(error, "media_open_default_app"))?;
        state
            .playback
            .open_default_app(&input.expected_session_id, EntryId(input.entry_id))
            .await
            .map(|()| {
                state
                    .feedback_hub
                    .emit_default_app(&input.expected_session_id, &account);
                MediaOpenDefaultAppResultDto { opened: true }
            })
            .map_err(|error| IpcError::playback(error, "media_open_default_app"))
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn playback_close<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: PlaybackSessionKeyInputDto,
) -> Result<PlaybackCloseResultDto, IpcError> {
    require_scope(&window, WindowScope::Viewer)?;
    timed_command(&state, "playback_close", |error| error, async {
        if input.window_id != window.label() {
            return Err(IpcError::playback(
                DomainError::StaleSession,
                "playback_close",
            ));
        }
        let key = input.clone().into_key();
        state
            .playback
            .close(&key, &input.expected_session_id)
            .await
            .map(|()| {
                state.media_handles.remove_session(&key);
                state.streams.remove_window(window.label());
                PlaybackCloseResultDto { closed: true }
            })
            .map_err(|error| IpcError::playback(error, "playback_close"))
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn playback_close_window<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
) -> Result<PlaybackCloseResultDto, IpcError> {
    require_scope(&window, WindowScope::Viewer)?;
    timed_command(
        &state,
        "playback_close_window",
        |error: DomainError| IpcError::from(error),
        async {
            let label = window.label().to_owned();
            state.playback.close_window(&label).await;
            state.media_handles.remove_window(&label);
            state.streams.remove_window(&label);
            // VWR-B17a-4: window-scoped early poster handle and barrier release.
            state.thumbnail_handles.remove_window(&label);
            // VWR-B22b: a close while this window's open is still pending must destroy
            // the window, never park it warm: the post-open guard then sees the label
            // gone, closes the late-committed core session, and the open answers
            // `stale_request` instead of Ok.
            if state.pending_viewer_opens.cancel(&label) {
                state.viewer_windows.close(&label);
            } else {
                state.viewer_windows.hide_or_close(&label);
            }
            Ok(PlaybackCloseResultDto { closed: true })
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn playback_event<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: PlaybackSessionKeyInputDto,
    on_event: Channel<PlaybackEventDto>,
) -> Result<(), IpcError> {
    require_scope(&window, WindowScope::Viewer)?;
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
    require_scope(&window, WindowScope::Workspace)?;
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
