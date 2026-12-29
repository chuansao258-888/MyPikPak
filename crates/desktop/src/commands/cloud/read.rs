use super::*;

#[tauri::command]
#[specta::specta]
pub async fn cloud_get_tar_status<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: TarStatusInputDto,
) -> Result<TarTaskSnapshotDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    let result = async {
        require_session(&state, &input.expected_session_id).await?;
        let result = state
            .cloud
            .get_tar_status(&input.expected_session_id, &OperationId(input.operation_id))
            .await?;
        TarTaskSnapshotDto::try_from(result)
    }
    .await;
    result.map_err(|error| IpcError::cloud(error, TAR_STATUS_OPERATION))
}

#[tauri::command]
#[specta::specta]
pub async fn cloud_pick_torrent<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CloudPickTorrentInput,
) -> Result<TorrentPickDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    timed_command(
        &state,
        PICK_TORRENT_OPERATION,
        |error| IpcError::cloud(error, PICK_TORRENT_OPERATION),
        async {
            require_session(&state, &input.expected_session_id).await?;
            state.require_capability(CREATE_OPERATION)?;
            let Some((display_name, magnet)) = state.pick_torrent_display(&window).await? else {
                return Ok(TorrentPickDto {
                    cancelled: true,
                    grant_id: None,
                    display_name: None,
                });
            };
            require_session(&state, &input.expected_session_id).await?;
            let grant_id = state.issue_torrent_grant(
                window.label(),
                &input.expected_session_id,
                display_name.clone(),
                magnet,
            );
            Ok(TorrentPickDto {
                cancelled: false,
                grant_id: Some(grant_id),
                display_name: Some(display_name),
            })
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn cloud_read_clipboard_magnet<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CloudClipboardInput,
) -> Result<ClipboardMagnetDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    timed_command(
        &state,
        CLIPBOARD_OPERATION,
        |error| IpcError::cloud(error, CLIPBOARD_OPERATION),
        async {
            require_session(&state, &input.expected_session_id).await?;
            state.require_capability(CREATE_OPERATION)?;
            let Some(hit) = state
                .clipboard_magnet_grant_on_window(
                    &window,
                    window.label(),
                    &input.expected_session_id,
                )
                .await
            else {
                return Ok(ClipboardMagnetDto {
                    found: false,
                    grant_id: None,
                    display_hint: None,
                    kind: None,
                });
            };
            Ok(ClipboardMagnetDto {
                found: true,
                grant_id: Some(hit.grant_id),
                display_hint: Some(hit.display_name),
                kind: Some(ClipboardLinkKindDto::from(hit.kind.as_str())),
            })
        },
    )
    .await
}

/// CLIP-1 / LC-115: focus-triggered share-link detection fallback. Reads
/// clipboard text only while `general.clipboard_share` is on and the focus
/// throttle has elapsed. Returns a memory-only grant reference (`grantId`,
/// `hasPasscode`) so the raw code and passcode never cross IPC.
#[tauri::command]
#[specta::specta]
pub async fn cloud_read_clipboard_share<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CloudClipboardInput,
) -> Result<Option<ClipPopupShareDto>, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    timed_command(
        &state,
        CLIPBOARD_SHARE_OPERATION,
        |error| IpcError::cloud(error, CLIPBOARD_SHARE_OPERATION),
        async {
            require_session(&state, &input.expected_session_id).await?;
            state.require_capability(SHARE_RESOLVE_OPERATION)?;
            let now_ms = i64::try_from(state.clock.unix_ms()).unwrap_or(0);
            let Some(link) = state.clipboard_share_hit_on_window(&window, now_ms).await else {
                return Ok(None);
            };
            let Some(code) = mypikpak_core::clipboard::normalize_share_code(&link.url) else {
                return Ok(None);
            };
            let share = state.issue_clip_share(
                window.label(),
                &input.expected_session_id,
                code,
                link.passcode,
            );
            Ok(Some(ClipPopupShareDto::from(share)))
        },
    )
    .await
}

/// CLIP-2b: focus-triggered magnet detection. Reads clipboard text only while
/// the `general.clipboard_magnet` preference is on and this path's own focus
/// throttle has elapsed. A hit leaves this call as a one-shot grant id plus a
/// dedupe fingerprint and a display-safe name; the raw magnet text never
/// crosses this IPC and is never logged or persisted.
#[tauri::command]
#[specta::specta]
pub async fn cloud_detect_clipboard_magnet<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CloudClipboardInput,
) -> Result<Option<ClipboardMagnetHitDto>, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    timed_command(
        &state,
        CLIPBOARD_DETECT_OPERATION,
        |error| IpcError::cloud(error, CLIPBOARD_DETECT_OPERATION),
        async {
            require_session(&state, &input.expected_session_id).await?;
            state.require_capability(CREATE_OPERATION)?;
            let now_ms = i64::try_from(state.clock.unix_ms()).unwrap_or(0);
            Ok(state
                .clipboard_magnet_hit_on_window(
                    &window,
                    window.label(),
                    &input.expected_session_id,
                    now_ms,
                )
                .await
                .map(ClipboardMagnetHitDto::from))
        },
    )
    .await
}

/// MAG-1c: hand one OS-launched `magnet:` link to the workspace as a one-shot
/// grant. The queue is memory-only and the raw URI never crosses this IPC.
#[tauri::command]
#[specta::specta]
pub async fn cloud_take_pending_magnet<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CloudClipboardInput,
) -> Result<Option<ClipboardMagnetHitDto>, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    timed_command(
        &state,
        TAKE_PENDING_OPERATION,
        |error| IpcError::cloud(error, TAKE_PENDING_OPERATION),
        async {
            require_session(&state, &input.expected_session_id).await?;
            state.require_capability(CREATE_OPERATION)?;
            Ok(state
                .take_pending_magnet(window.label(), &input.expected_session_id)
                .map(ClipboardMagnetHitDto::from))
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn cloud_precheck_links<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CloudPrecheckInput,
) -> Result<Vec<LineCheckDto>, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    timed_command(
        &state,
        PRECHECK_OPERATION,
        |error| IpcError::cloud(error, PRECHECK_OPERATION),
        async {
            require_session(&state, &input.expected_session_id).await?;
            state.require_capability(CREATE_OPERATION)?;
            if input.lines.len() + input.torrents.len() > MAX_PRECHECK_LINES {
                return Err(DomainError::InvalidInput);
            }
            let lines: Vec<LinkInput> = input
                .lines
                .into_iter()
                .map(|line| LinkInput {
                    index: line.index,
                    text: line.text,
                })
                .collect();
            let mut torrents = Vec::with_capacity(input.torrents.len());
            for torrent in input.torrents {
                let (display_name, _magnet) = state.resolve_torrent_grant(
                    &torrent.grant_id,
                    window.label(),
                    &input.expected_session_id,
                )?;
                torrents.push(TorrentInput {
                    index: torrent.index,
                    display_name,
                });
            }
            let checks: Vec<LineCheckDto> = precheck_lines(&lines, &torrents)
                .into_iter()
                .map(LineCheckDto::from)
                .collect();
            Ok(checks)
        },
    )
    .await
}
