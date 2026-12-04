use std::{
    collections::HashMap,
    time::{Instant, SystemTime, UNIX_EPOCH},
};

use mypikpak_core::cloud::{
    CloudCreateInput as CoreCloudCreateInput, CloudCreateLine, CloudEvent, ReconcileOutcome,
    TarCreateInput,
    precheck::{LinkInput, MAX_PRECHECK_LINES, TorrentInput, precheck_lines},
    state::MAX_CLOUD_LINES,
};
use mypikpak_core::share::SHARE_RESOLVE_OPERATION;
use mypikpak_core::thumbnails::ThumbnailCancelToken;
use mypikpak_domain::{cloud::CloudTaskKind, error::DomainError, transfers::OperationId};
use tauri::{Runtime, State, WebviewWindow, ipc::Channel};

use crate::{
    commands::page_snapshot::{load_page_snapshot, save_page_snapshot},
    ipc::{
        access,
        dto::{
            ClipboardMagnetDto, ClipboardMagnetHitDto, ClipboardShareDto, CloudAdmissionDto,
            CloudClearInput, CloudClearResultDto, CloudClipboardInput, CloudCreateInput,
            CloudListInput, CloudListingDto, CloudPickTorrentInput, CloudPollingDto,
            CloudPollingInput, CloudPrecheckInput, CloudReconcileInput, CloudReconcileOutcomeDto,
            CloudReconcileResultDto, CloudRemoveInput, CloudRemoveResultDto, CloudSnapshotDto,
            CloudSubscribeInput, CloudTasksSnapshotInput, LineCheckDto, TarCreateInputDto,
            TarCreateResultDto, TarStatusInputDto, TarTaskSnapshotDto, TorrentPickDto,
        },
        error::IpcError,
    },
    wiring::{AppState, StreamKind, thumb_handle_url},
};

const PAGE_SNAPSHOT_KEY: &str = "cloud:first";

const PICK_TORRENT_OPERATION: &str = "cloud.pick_torrent";
const PRECHECK_OPERATION: &str = "cloud.precheck_links";
const CREATE_OPERATION: &str = "cloud.task.create";
const RECONCILE_OPERATION: &str = "cloud.task.status";
const LIST_OPERATION: &str = "cloud.task.list";
const REMOVE_OPERATION: &str = "cloud.task.remove";
const CLIPBOARD_OPERATION: &str = "cloud.read_clipboard_magnet";
const CLIPBOARD_SHARE_OPERATION: &str = "cloud.read_clipboard_share";
const CLIPBOARD_DETECT_OPERATION: &str = "cloud.detect_clipboard_magnet";
const TAKE_PENDING_OPERATION: &str = "cloud.take_pending_magnet";
const TAR_CREATE_OPERATION: &str = "cloud.tar.create";
const TAR_STATUS_OPERATION: &str = "cloud.tar.status";

/// Focus-triggered commands throttle on wall-clock milliseconds.
fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| i64::try_from(elapsed.as_millis()).ok())
        .unwrap_or(0)
}

#[tauri::command]
#[specta::specta]
pub async fn cloud_create_tar_pack<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: TarCreateInputDto,
) -> Result<TarCreateResultDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let result = async {
        require_session(&state, &input.expected_session_id).await?;
        let result = state
            .cloud
            .create_tar_pack(
                &input.expected_session_id,
                TarCreateInput {
                    request_id: input.request_id,
                    request: mypikpak_domain::cloud::TarPackRequest {
                        entry_ids: input.entry_ids,
                        origin_folder_id: input.origin_folder_id,
                        file_name: input.file_name,
                    },
                },
            )
            .await?;
        TarCreateResultDto::try_from(result)
    }
    .await;
    result.map_err(|error| IpcError::cloud(error, TAR_CREATE_OPERATION))
}

#[tauri::command]
#[specta::specta]
pub async fn cloud_get_tar_status<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: TarStatusInputDto,
) -> Result<TarTaskSnapshotDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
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

pub(super) async fn require_session(state: &AppState, expected: &str) -> Result<(), DomainError> {
    if expected.trim().is_empty() {
        return Err(DomainError::InvalidInput);
    }
    let projection = state.session.restore_or_get_session().await?;
    match projection.session {
        Some(session) if session.session_id == expected => Ok(()),
        _ => Err(DomainError::SessionChanged),
    }
}

/// CLIP-3b: the committed account scope, for a preview handle's ownership.
async fn session_account(state: &AppState, expected: &str) -> Result<String, DomainError> {
    let projection = state.session.restore_or_get_session().await?;
    match projection.session {
        Some(session) if session.session_id == expected => Ok(session.account_scope),
        _ => Err(DomainError::SessionChanged),
    }
}

#[tauri::command]
#[specta::specta]
pub async fn cloud_pick_torrent<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CloudPickTorrentInput,
) -> Result<TorrentPickDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let started = Instant::now();
    let result = async {
        require_session(&state, &input.expected_session_id).await?;
        state.require_capability(CREATE_OPERATION)?;
        let Some(display_name) = state.pick_torrent_display(&window).await? else {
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
        );
        Ok(TorrentPickDto {
            cancelled: false,
            grant_id: Some(grant_id),
            display_name: Some(display_name),
        })
    }
    .await
    .map_err(|error| IpcError::cloud(error, PICK_TORRENT_OPERATION));
    state.diag_report(PICK_TORRENT_OPERATION, started, &result);
    result
}

#[tauri::command]
#[specta::specta]
pub async fn cloud_read_clipboard_magnet<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CloudClipboardInput,
) -> Result<ClipboardMagnetDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let started = Instant::now();
    let result = async {
        require_session(&state, &input.expected_session_id).await?;
        state.require_capability(CREATE_OPERATION)?;
        let Some(hit) = state.clipboard_magnet_grant(window.label(), &input.expected_session_id)
        else {
            return Ok(ClipboardMagnetDto {
                found: false,
                grant_id: None,
                display_hint: None,
            });
        };
        Ok(ClipboardMagnetDto {
            found: true,
            grant_id: Some(hit.grant_id),
            display_hint: Some(hit.display_name),
        })
    }
    .await
    .map_err(|error| IpcError::cloud(error, CLIPBOARD_OPERATION));
    state.diag_report(CLIPBOARD_OPERATION, started, &result);
    result
}

/// CLIP-1: focus-triggered share-link detection. Reads clipboard text only
/// while the `general.clipboard_share` preference is on and the focus throttle
/// has elapsed; unmatched clipboard content never leaves this call and is
/// never logged or persisted.
#[tauri::command]
#[specta::specta]
pub async fn cloud_read_clipboard_share<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CloudClipboardInput,
) -> Result<Option<ClipboardShareDto>, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let started = Instant::now();
    let result = async {
        require_session(&state, &input.expected_session_id).await?;
        state.require_capability(SHARE_RESOLVE_OPERATION)?;
        Ok(state
            .clipboard_share_hit(now_ms())
            .map(ClipboardShareDto::from))
    }
    .await
    .map_err(|error| IpcError::cloud(error, CLIPBOARD_SHARE_OPERATION));
    state.diag_report(CLIPBOARD_SHARE_OPERATION, started, &result);
    result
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
    access::require_window(window.label(), &["workspace"])?;
    let started = Instant::now();
    let result = async {
        require_session(&state, &input.expected_session_id).await?;
        state.require_capability(CREATE_OPERATION)?;
        Ok(state
            .clipboard_magnet_hit(window.label(), &input.expected_session_id, now_ms())
            .map(ClipboardMagnetHitDto::from))
    }
    .await
    .map_err(|error| IpcError::cloud(error, CLIPBOARD_DETECT_OPERATION));
    state.diag_report(CLIPBOARD_DETECT_OPERATION, started, &result);
    result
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
    access::require_window(window.label(), &["workspace"])?;
    let started = Instant::now();
    let result = async {
        require_session(&state, &input.expected_session_id).await?;
        state.require_capability(CREATE_OPERATION)?;
        Ok(state
            .take_pending_magnet(window.label(), &input.expected_session_id)
            .map(ClipboardMagnetHitDto::from))
    }
    .await
    .map_err(|error| IpcError::cloud(error, TAKE_PENDING_OPERATION));
    state.diag_report(TAKE_PENDING_OPERATION, started, &result);
    result
}

#[tauri::command]
#[specta::specta]
pub async fn cloud_precheck_links<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CloudPrecheckInput,
) -> Result<Vec<LineCheckDto>, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let started = Instant::now();
    let result = async {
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
            let display_name = state.resolve_torrent_grant(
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
    }
    .await
    .map_err(|error| IpcError::cloud(error, PRECHECK_OPERATION));
    state.diag_report(PRECHECK_OPERATION, started, &result);
    result
}

#[tauri::command]
#[specta::specta]
pub async fn cloud_create_tasks<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CloudCreateInput,
) -> Result<Vec<CloudAdmissionDto>, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let started = Instant::now();
    let result = async {
        require_session(&state, &input.expected_session_id).await?;
        if input.lines.len() > MAX_CLOUD_LINES {
            return Err(DomainError::InvalidInput);
        }
        let mut indexes = HashMap::with_capacity(input.lines.len());
        let mut lines = Vec::with_capacity(input.lines.len());
        for line in input.lines {
            let kind: CloudTaskKind = line.kind.into();
            let (text, torrent_display_name) = match kind {
                CloudTaskKind::Torrent => {
                    let grant = line.grant_id.ok_or(DomainError::InvalidInput)?;
                    if line.text.is_some() {
                        return Err(DomainError::InvalidInput);
                    }
                    let display_name = state.resolve_torrent_grant(
                        &grant,
                        window.label(),
                        &input.expected_session_id,
                    )?;
                    (None, Some(display_name))
                }
                CloudTaskKind::Magnet | CloudTaskKind::Url => {
                    let text = match (line.text, line.grant_id) {
                        (Some(text), None) => text,
                        (None, Some(grant)) => state.resolve_magnet_grant(
                            &grant,
                            window.label(),
                            &input.expected_session_id,
                        )?,
                        _ => return Err(DomainError::InvalidInput),
                    };
                    (Some(text), None)
                }
            };
            indexes.insert(line.operation_id.clone(), line.index);
            lines.push(CloudCreateLine {
                index: line.index,
                kind,
                text,
                torrent_display_name,
                operation_id: OperationId(line.operation_id),
            });
        }
        let admissions = state
            .cloud
            .create_tasks(
                &input.expected_session_id,
                CoreCloudCreateInput {
                    request_id: input.request_id,
                    target_folder_id: input.target_folder_id,
                    lines,
                },
            )
            .await?;
        let account = session_account(&state, &input.expected_session_id).await?;
        admissions
            .into_iter()
            .map(|admission| {
                let index = indexes
                    .get(&admission.operation_id.0)
                    .copied()
                    .ok_or(DomainError::InvalidInput)?;
                // CLIP-3b: the signed link is exchanged for this window's
                // `mypikpak-thumb://` handle before anything crosses IPC.
                let thumbnail_preview_url = match admission.preview.thumbnail_url.as_ref() {
                    Some(link) if !link.is_empty() => state
                        .thumbnail_handles
                        .insert_preview(
                            window.label(),
                            &input.expected_session_id,
                            account.clone(),
                            admission
                                .task_id
                                .as_ref()
                                .map(|task| task.0.as_str())
                                .unwrap_or_default(),
                            link.clone(),
                            ThumbnailCancelToken::default(),
                        )
                        .map(|handle| thumb_handle_url(&handle)),
                    _ => None,
                };
                Ok(CloudAdmissionDto::new(
                    index,
                    admission,
                    thumbnail_preview_url,
                ))
            })
            .collect::<Result<Vec<_>, DomainError>>()
    }
    .await
    .map_err(|error| IpcError::cloud(error, CREATE_OPERATION));
    state.diag_report(CREATE_OPERATION, started, &result);
    result
}

#[tauri::command]
#[specta::specta]
pub async fn cloud_reconcile_submission<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CloudReconcileInput,
) -> Result<CloudReconcileResultDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let started = Instant::now();
    let result = async {
        require_session(&state, &input.expected_session_id).await?;
        let operation = OperationId(input.operation_id);
        let reconciled = state
            .cloud
            .reconcile_submission(&input.expected_session_id, &operation)
            .await?;
        let (outcome, task_id) = match reconciled.outcome {
            ReconcileOutcome::Confirmed(task) => {
                (CloudReconcileOutcomeDto::Confirmed, Some(task.0))
            }
            ReconcileOutcome::Failed => (CloudReconcileOutcomeDto::Failed, None),
            ReconcileOutcome::Unknown => (CloudReconcileOutcomeDto::Unknown, None),
        };
        Ok(CloudReconcileResultDto {
            operation_id: reconciled.operation_id.0,
            outcome,
            task_id,
        })
    }
    .await
    .map_err(|error| IpcError::cloud(error, RECONCILE_OPERATION));
    state.diag_report(RECONCILE_OPERATION, started, &result);
    result
}

#[tauri::command]
#[specta::specta]
pub async fn cloud_list_tasks<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CloudListInput,
) -> Result<CloudListingDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let started = Instant::now();
    let first_page = input.cursor.is_none();
    let expected = input.expected_session_id.clone();
    let result = async {
        require_session(&state, &input.expected_session_id).await?;
        let listing = state
            .cloud
            .list_tasks(&input.expected_session_id, input.cursor.as_deref())
            .await?;
        CloudListingDto::try_from(listing)
    }
    .await
    .map_err(|error| IpcError::cloud(error, LIST_OPERATION));
    if first_page
        && let Ok(page) = &result
        && let Ok(payload) = serde_json::to_string(&page.clone().into_snapshot())
    {
        save_page_snapshot(state.inner(), &expected, PAGE_SNAPSHOT_KEY, payload).await;
    }
    state.diag_report(LIST_OPERATION, started, &result);
    result
}

#[tauri::command]
#[specta::specta]
pub async fn cloud_tasks_snapshot<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CloudTasksSnapshotInput,
) -> Result<Option<CloudListingDto>, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let payload =
        load_page_snapshot(state.inner(), &input.expected_session_id, PAGE_SNAPSHOT_KEY).await;
    Ok(payload.and_then(|json| serde_json::from_str::<CloudListingDto>(&json).ok()))
}

#[tauri::command]
#[specta::specta]
pub async fn cloud_subscribe<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CloudSubscribeInput,
    on_event: Channel<CloudSnapshotDto>,
) -> Result<(), IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let started = Instant::now();
    let result = async {
        let mut events = state.cloud.subscribe(&input.expected_session_id).await?;
        let generation = state.streams.next_generation();
        let ready = state.streams.replace_ready(
            window.label(),
            StreamKind::Cloud,
            generation,
            move |ready| async move {
                let Some(event) = events.recv().await else {
                    return;
                };
                let CloudEvent::Snapshot(snapshot) = event;
                let Ok(dto) = CloudSnapshotDto::try_from(snapshot) else {
                    return;
                };
                if on_event.send(dto).is_err() {
                    return;
                }
                let _ = ready.send(());
                while let Some(event) = events.recv().await {
                    let CloudEvent::Snapshot(snapshot) = event;
                    let Ok(dto) = CloudSnapshotDto::try_from(snapshot) else {
                        break;
                    };
                    if on_event.send(dto).is_err() {
                        break;
                    }
                }
            },
        );
        ready.await.map_err(|_| DomainError::OutcomeUnknown)?;
        state.cloud.start_recovery(&input.expected_session_id);
        Ok(())
    }
    .await
    .map_err(|error| IpcError::cloud(error, LIST_OPERATION));
    state.diag_report(LIST_OPERATION, started, &result);
    result
}

#[tauri::command]
#[specta::specta]
pub async fn cloud_set_polling<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CloudPollingInput,
) -> Result<CloudPollingDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let started = Instant::now();
    let result = async {
        require_session(&state, &input.expected_session_id).await?;
        let enabled = state
            .cloud
            .set_polling(&input.expected_session_id, input.enabled)
            .await?;
        Ok(CloudPollingDto { enabled })
    }
    .await
    .map_err(|error| IpcError::cloud(error, LIST_OPERATION));
    state.diag_report(LIST_OPERATION, started, &result);
    result
}

#[tauri::command]
#[specta::specta]
pub async fn cloud_remove_task<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CloudRemoveInput,
) -> Result<CloudRemoveResultDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let started = Instant::now();
    let result = async {
        require_session(&state, &input.expected_session_id).await?;
        state
            .cloud
            .remove_task(
                &input.expected_session_id,
                &mypikpak_domain::cloud::CloudTaskId(input.task_id),
                input.delete_files,
            )
            .await?;
        Ok(CloudRemoveResultDto { removed: true })
    }
    .await
    .map_err(|error| IpcError::cloud(error, REMOVE_OPERATION));
    state.diag_report(REMOVE_OPERATION, started, &result);
    result
}

/// BUB-2d: CLD-07 bulk clear, workspace-only and `cloud.task.remove`-gated.
#[tauri::command]
#[specta::specta]
pub async fn cloud_clear_tasks<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: CloudClearInput,
) -> Result<CloudClearResultDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let started = Instant::now();
    let result = async {
        require_session(&state, &input.expected_session_id).await?;
        let cleared = state
            .cloud
            .clear_tasks(
                &input.expected_session_id,
                input.scope.into(),
                input.delete_files,
            )
            .await?;
        Ok(CloudClearResultDto { cleared })
    }
    .await
    .map_err(|error| IpcError::cloud(error, REMOVE_OPERATION));
    state.diag_report(REMOVE_OPERATION, started, &result);
    result
}
