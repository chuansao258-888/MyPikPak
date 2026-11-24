use std::{collections::HashMap, time::Instant};

use mypikpak_core::cloud::{
    ArchiveIssueInput, ArchiveListInput, CloudCreateInput as CoreCloudCreateInput, CloudCreateLine,
    CloudEvent, ExtractInput, ReconcileOutcome, TarCreateInput,
    precheck::{LinkInput, MAX_PRECHECK_LINES, TorrentInput, precheck_lines},
    state::MAX_CLOUD_LINES,
};
use mypikpak_domain::{
    cloud::{CloudTaskKind, SecretPassword},
    error::DomainError,
    transfers::OperationId,
};
use tauri::{Runtime, State, WebviewWindow, ipc::Channel};

use crate::{
    ipc::{
        access,
        dto::{
            ArchiveExtractStartDto, ArchiveExtractStatusDto, ArchiveIssueDto, ArchiveIssueInputDto,
            ArchiveListInputDto, ArchiveListingDto, ArchiveStartInputDto, ArchiveStatusInputDto,
            ClipboardMagnetDto, CloudAdmissionDto, CloudClipboardInput, CloudCreateInput,
            CloudListInput, CloudListingDto, CloudPickTorrentInput, CloudPollingDto,
            CloudPollingInput, CloudPrecheckInput, CloudReconcileInput, CloudReconcileOutcomeDto,
            CloudReconcileResultDto, CloudRemoveInput, CloudRemoveResultDto, CloudSnapshotDto,
            CloudSubscribeInput, LineCheckDto, TarCreateInputDto, TarCreateResultDto,
            TarStatusInputDto, TarTaskSnapshotDto, TorrentPickDto,
        },
        error::IpcError,
    },
    wiring::{AppState, StreamKind},
};

const PICK_TORRENT_OPERATION: &str = "cloud.pick_torrent";
const PRECHECK_OPERATION: &str = "cloud.precheck_links";
const CREATE_OPERATION: &str = "cloud.task.create";
const RECONCILE_OPERATION: &str = "cloud.task.status";
const LIST_OPERATION: &str = "cloud.task.list";
const REMOVE_OPERATION: &str = "cloud.task.remove";
const CLIPBOARD_OPERATION: &str = "cloud.read_clipboard_magnet";
const ARCHIVE_LIST_OPERATION: &str = "archive.list";
const ARCHIVE_ISSUE_OPERATION: &str = "archive.extract";
const ARCHIVE_START_OPERATION: &str = "archive.extract";
const ARCHIVE_STATUS_OPERATION: &str = "archive.status";
const TAR_CREATE_OPERATION: &str = "cloud.tar.create";
const TAR_STATUS_OPERATION: &str = "cloud.tar.status";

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

async fn require_session(state: &AppState, expected: &str) -> Result<(), DomainError> {
    if expected.trim().is_empty() {
        return Err(DomainError::InvalidInput);
    }
    let projection = state.session.restore_or_get_session().await?;
    match projection.session {
        Some(session) if session.session_id == expected => Ok(()),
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
        let Some(grant_id) =
            state.clipboard_magnet_grant(window.label(), &input.expected_session_id)
        else {
            return Ok(ClipboardMagnetDto {
                found: false,
                grant_id: None,
                display_hint: None,
            });
        };
        Ok(ClipboardMagnetDto {
            found: true,
            grant_id: Some(grant_id),
            display_hint: Some("磁力链接".into()),
        })
    }
    .await
    .map_err(|error| IpcError::cloud(error, CLIPBOARD_OPERATION));
    state.diag_report(CLIPBOARD_OPERATION, started, &result);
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
        admissions
            .into_iter()
            .map(|admission| {
                let index = indexes
                    .get(&admission.operation_id.0)
                    .copied()
                    .ok_or(DomainError::InvalidInput)?;
                Ok(CloudAdmissionDto::new(index, admission))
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
    state.diag_report(LIST_OPERATION, started, &result);
    result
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
            )
            .await?;
        Ok(CloudRemoveResultDto { removed: true })
    }
    .await
    .map_err(|error| IpcError::cloud(error, REMOVE_OPERATION));
    state.diag_report(REMOVE_OPERATION, started, &result);
    result
}

#[tauri::command]
#[specta::specta]
pub async fn archive_list_entries<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: ArchiveListInputDto,
) -> Result<ArchiveListingDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let started = Instant::now();
    let result = async {
        require_session(&state, &input.expected_session_id).await?;
        let listing = state
            .cloud
            .list_entries(
                &input.expected_session_id,
                ArchiveListInput {
                    archive_file_id: input.archive_file_id,
                    inner_path: input.inner_path.unwrap_or_default(),
                    cursor: input.cursor,
                    password: input.password.map(SecretPassword::new),
                },
            )
            .await?;
        ArchiveListingDto::try_from(listing)
    }
    .await
    .map_err(|error| IpcError::cloud(error, ARCHIVE_LIST_OPERATION));
    state.diag_report(ARCHIVE_LIST_OPERATION, started, &result);
    result
}

#[tauri::command]
#[specta::specta]
pub async fn archive_issue_operation_id<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: ArchiveIssueInputDto,
) -> Result<ArchiveIssueDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let started = Instant::now();
    let result = async {
        require_session(&state, &input.expected_session_id).await?;
        let operation = state
            .cloud
            .issue_operation_id(
                &input.expected_session_id,
                ArchiveIssueInput {
                    archive_file_id: input.archive_file_id,
                    target_folder_id: input.target_folder_id,
                    selected_paths: input.selected_paths,
                },
            )
            .await?;
        Ok(ArchiveIssueDto {
            operation_id: operation.0,
        })
    }
    .await
    .map_err(|error| IpcError::cloud(error, ARCHIVE_ISSUE_OPERATION));
    state.diag_report(ARCHIVE_ISSUE_OPERATION, started, &result);
    result
}

#[tauri::command]
#[specta::specta]
pub async fn archive_start_extract<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: ArchiveStartInputDto,
) -> Result<ArchiveExtractStartDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let started = Instant::now();
    let result = async {
        require_session(&state, &input.expected_session_id).await?;
        let started_extract = state
            .cloud
            .start_extract(
                &input.expected_session_id,
                ExtractInput {
                    operation_id: OperationId(input.operation_id),
                    archive_file_id: input.archive_file_id,
                    target_folder_id: input.target_folder_id,
                    selected_paths: input.selected_paths,
                    password: input.password.map(SecretPassword::new),
                },
            )
            .await?;
        Ok(ArchiveExtractStartDto {
            operation_id: started_extract.operation_id.0,
            extract_id: started_extract.extract_id,
            state: started_extract.state.into(),
        })
    }
    .await
    .map_err(|error| IpcError::cloud(error, ARCHIVE_START_OPERATION));
    state.diag_report(ARCHIVE_START_OPERATION, started, &result);
    result
}

#[tauri::command]
#[specta::specta]
pub async fn archive_get_status<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: ArchiveStatusInputDto,
) -> Result<ArchiveExtractStatusDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let started = Instant::now();
    let result = async {
        require_session(&state, &input.expected_session_id).await?;
        let status = state
            .cloud
            .get_extract_status(&input.expected_session_id, &OperationId(input.operation_id))
            .await?;
        Ok(ArchiveExtractStatusDto {
            state: status.state.into(),
            completed_count: status.completed_count,
            total_count: status.total_count,
            extract_id: status.extract_id,
        })
    }
    .await
    .map_err(|error| IpcError::cloud(error, ARCHIVE_STATUS_OPERATION));
    state.diag_report(ARCHIVE_STATUS_OPERATION, started, &result);
    result
}
