use mypikpak_core::transfers::{ControlAction, UploadInput, ports::UploadResult};
use mypikpak_domain::{
    drive::EntryId,
    transfers::{SourceGrantId, TransferId},
};
use tauri::{Runtime, State, WebviewWindow, ipc::Channel};

use super::cloud::require_session;
use crate::{
    ipc::{
        command::{WindowScope, require_scope, timed_command},
        dto::{
            ControlResultDto, EnqueueResultDto, PickDirectoryResultDto, RemoveResultDto,
            RevealResultDto, TransferControlInput, TransferEnqueueInput, TransferEventDto,
            TransferPickDirectoryInput, TransferRemoveInput, TransferRevealInput,
            TransferSnapshotDto, TransferSnapshotInput, UploadAdmissionDto, UploadCandidateDto,
            UploadEnqueueInput, UploadFolderControlInput, UploadFolderFailuresDto,
            UploadFolderFailuresInput, UploadFolderFilesDto, UploadFolderFilesInput,
            UploadFoldersDto, UploadFoldersInput, UploadPickInput, UploadPickMode,
            UploadPickResultDto, UploadReconcileInput, UploadReconcileOutcomeDto,
            UploadReconcileResultDto, UploadTakeDroppedInput,
        },
        error::IpcError,
    },
    wiring::{AppState, StreamKind},
};

const PICK_OPERATION: &str = "transfer.pick_directory";
const ENQUEUE_OPERATION: &str = "transfer.enqueue_download";
const SNAPSHOT_OPERATION: &str = "transfer.get_snapshot";
const SUBSCRIBE_OPERATION: &str = "transfer.subscribe";
const REMOVE_OPERATION: &str = "transfer.remove";
const REVEAL_OPERATION: &str = "transfer.reveal";

fn upload_candidate_dtos(
    state: &AppState,
    session: &str,
    candidates: Vec<(mypikpak_domain::transfers::UploadCandidate, u32)>,
) -> Result<Vec<UploadCandidateDto>, mypikpak_domain::error::DomainError> {
    candidates
        .into_iter()
        .map(|(candidate, empty)| {
            let progress = state.upload_scan_progress(session, &candidate.source_grant_id);
            UploadCandidateDto::with_scan_progress(candidate, empty, progress)
        })
        .collect()
}

#[tauri::command]
#[specta::specta]
pub async fn transfer_pick_upload_sources<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: UploadPickInput,
) -> Result<UploadPickResultDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    const OPERATION: &str = "transfer.pick_upload_sources";
    timed_command(
        &state,
        OPERATION,
        |error| IpcError::transfer(error, OPERATION),
        async {
            require_session(&state, &input.expected_session_id).await?;
            let candidates = state
                .pick_upload_sources(
                    &input.expected_session_id,
                    matches!(input.mode, UploadPickMode::Folder),
                )
                .await?;
            let cancelled = candidates.is_empty();
            Ok(UploadPickResultDto {
                cancelled,
                candidates: upload_candidate_dtos(&state, &input.expected_session_id, candidates)?,
            })
        },
    )
    .await
}

/// TRF-DD02: one-shot claim of the candidates parked by a native drop on this
/// window for this session; the same DTO shape as `transfer_pick_upload_sources`.
#[tauri::command]
#[specta::specta]
pub async fn transfer_take_dropped_sources<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: UploadTakeDroppedInput,
) -> Result<UploadPickResultDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    const OPERATION: &str = "transfer.take_dropped_sources";
    timed_command(
        &state,
        OPERATION,
        |error| IpcError::transfer(error, OPERATION),
        async {
            require_session(&state, &input.expected_session_id).await?;
            let candidates = state.take_dropped_sources(
                window.label(),
                &input.expected_session_id,
                &input.drop_id,
            )?;
            Ok(UploadPickResultDto {
                cancelled: false,
                candidates: upload_candidate_dtos(&state, &input.expected_session_id, candidates)?,
            })
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn transfer_enqueue_upload<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: UploadEnqueueInput,
) -> Result<UploadAdmissionDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    const OPERATION: &str = "transfer.enqueue_upload";
    timed_command(
        &state,
        OPERATION,
        |error| IpcError::transfer(error, OPERATION),
        async {
            require_session(&state, &input.expected_session_id).await?;
            let outcome = state
                .transfer
                .enqueue_upload_with_folders(
                    &input.expected_session_id,
                    UploadInput {
                        request_id: input.request_id,
                        grants: input
                            .source_grant_ids
                            .into_iter()
                            .map(SourceGrantId)
                            .collect(),
                        target: input.target_folder_id.map(EntryId),
                    },
                )
                .await?;
            let folders = outcome.folders.into_iter().map(Into::into).collect();
            Ok(UploadAdmissionDto::try_from(outcome.admission)?.with_folders(folders))
        },
    )
    .await
}

/// LUP wire §9: the folder-job snapshot and the state of the one pace.
#[tauri::command]
#[specta::specta]
pub async fn transfer_upload_folders<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: UploadFoldersInput,
) -> Result<UploadFoldersDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    const OPERATION: &str = "transfer.upload_folders";
    timed_command(
        &state,
        OPERATION,
        |error| IpcError::transfer(error, OPERATION),
        async {
            require_session(&state, &input.expected_session_id).await?;
            state
                .transfer
                .upload_folders(&input.expected_session_id)
                .await
                .map(Into::into)
        },
    )
    .await
}

/// LUP-B16: pause/resume/cancel/retry_failed/remove on jobs; empty ids = all.
#[tauri::command]
#[specta::specta]
// reuse-ignore: IPC command shell for job control; delegates to the service facade (different layers)
pub async fn transfer_upload_folder_control<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: UploadFolderControlInput,
) -> Result<UploadFoldersDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    const OPERATION: &str = "transfer.upload_folder_control";
    timed_command(
        &state,
        OPERATION,
        |error| IpcError::transfer(error, OPERATION),
        async {
            require_session(&state, &input.expected_session_id).await?;
            state
                .transfer
                .control_upload_folders(
                    &input.expected_session_id,
                    input.action.into(),
                    input.job_ids,
                )
                .await
                .map(Into::into)
        },
    )
    .await
}

/// LUP wire §9: one page of 100 failed files of a job.
#[tauri::command]
#[specta::specta]
pub async fn transfer_upload_folder_failures<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: UploadFolderFailuresInput,
) -> Result<UploadFolderFailuresDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    const OPERATION: &str = "transfer.upload_folder_failures";
    timed_command(
        &state,
        OPERATION,
        |error| IpcError::transfer(error, OPERATION),
        async {
            require_session(&state, &input.expected_session_id).await?;
            let (items, next_cursor) = state
                .transfer
                .upload_folder_failures(&input.expected_session_id, &input.job_id, input.cursor)
                .await?;
            Ok(UploadFolderFailuresDto {
                items: items.into_iter().map(Into::into).collect(),
                next_cursor,
            })
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn transfer_upload_folder_files<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: UploadFolderFilesInput,
) -> Result<UploadFolderFilesDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    const OPERATION: &str = "transfer.upload_folder_files";
    timed_command(
        &state,
        OPERATION,
        |error| IpcError::transfer(error, OPERATION),
        async {
            require_session(&state, &input.expected_session_id).await?;
            state
                .transfer
                .folder_files(
                    &input.expected_session_id,
                    mypikpak_core::transfers::FolderFilesQuery {
                        job_id: input.job_id,
                        filter: input.filter.into(),
                        offset: input.offset,
                        limit: input.limit,
                        fresh: input.fresh,
                    },
                )
                .await
                .map(Into::into)
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn transfer_reconcile_upload<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: UploadReconcileInput,
) -> Result<UploadReconcileResultDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    const OPERATION: &str = "transfer.reconcile_upload";
    timed_command(
        &state,
        OPERATION,
        |error| IpcError::transfer(error, OPERATION),
        async {
            require_session(&state, &input.expected_session_id).await?;
            let (task, result) = state
                .transfer
                .reconcile_upload(&input.expected_session_id, TransferId(input.upload_id))
                .await?;
            let (outcome, remote_entry_id) = match result {
                UploadResult::Confirmed(receipt) => (
                    UploadReconcileOutcomeDto::Confirmed,
                    Some(receipt.remote_entry_id.0),
                ),
                UploadResult::Failed { .. } | UploadResult::Absent => {
                    (UploadReconcileOutcomeDto::Failed, None)
                }
                UploadResult::Unknown => (UploadReconcileOutcomeDto::Unknown, None),
            };
            Ok(UploadReconcileResultDto {
                upload_id: task.transfer_id.0,
                state: task.state,
                remote_entry_id,
                outcome,
            })
        },
    )
    .await
}

fn ids(raw: Vec<String>) -> Vec<TransferId> {
    raw.into_iter().map(TransferId).collect()
}

#[tauri::command]
#[specta::specta]
pub async fn transfer_pick_directory<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: TransferPickDirectoryInput,
) -> Result<PickDirectoryResultDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    timed_command(
        &state,
        PICK_OPERATION,
        |error| IpcError::transfer(error, PICK_OPERATION),
        async {
            require_session(&state, &input.expected_session_id).await?;
            let (path, label, fell_back) = if input.pick {
                let Some(path) = state.pick_directory().await? else {
                    return Ok(PickDirectoryResultDto::Cancelled { cancelled: true });
                };
                let label = path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "下载".into());
                (path, label, false)
            } else {
                state
                    .default_destination(&input.expected_session_id)
                    .await?
            };
            require_session(&state, &input.expected_session_id).await?;
            let grant = state.issue_destination(
                window.label(),
                &input.expected_session_id,
                path,
                label.clone(),
            );
            Ok(PickDirectoryResultDto::Picked {
                cancelled: false,
                destination: crate::ipc::dto::DestinationDescriptorDto {
                    destination_grant: grant,
                    destination_label: label,
                },
                fell_back,
            })
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn transfer_enqueue_download<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: TransferEnqueueInput,
) -> Result<EnqueueResultDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    timed_command(
        &state,
        ENQUEUE_OPERATION,
        |error| IpcError::transfer(error, ENQUEUE_OPERATION),
        async {
            let destination = state.resolve_destination(
                &input.destination_grant,
                window.label(),
                &input.expected_session_id,
            )?;
            let outcome = state
                .transfer
                .enqueue_download(
                    &input.expected_session_id,
                    &input.request_id,
                    input.entry_ids.into_iter().map(EntryId).collect(),
                    destination,
                )
                .await?;
            EnqueueResultDto::try_from(outcome)
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn transfer_get_snapshot<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: TransferSnapshotInput,
) -> Result<TransferSnapshotDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    timed_command(
        &state,
        SNAPSHOT_OPERATION,
        |error| IpcError::transfer(error, SNAPSHOT_OPERATION),
        async {
            state
                .transfer
                .snapshot(&input.expected_session_id)
                .await
                .and_then(TransferSnapshotDto::try_from)
        },
    )
    .await
}

fn event_dto(event: mypikpak_core::transfers::TransferEvent) -> TransferEventDto {
    use mypikpak_core::transfers::TransferEvent;
    let (session_id, revision) = match &event {
        TransferEvent::Snapshot(snapshot) => (snapshot.session_id.clone(), snapshot.revision),
        TransferEvent::Delta {
            session_id,
            revision,
            ..
        }
        | TransferEvent::ResyncRequired {
            session_id,
            revision,
        }
        | TransferEvent::Folders {
            session_id,
            revision,
            ..
        }
        | TransferEvent::Pace {
            session_id,
            revision,
            ..
        }
        | TransferEvent::FolderScan {
            session_id,
            revision,
            ..
        } => (session_id.clone(), *revision),
    };
    TransferEventDto::try_from(event).unwrap_or(TransferEventDto::ResyncRequired {
        session_id,
        revision,
    })
}

#[tauri::command]
#[specta::specta]
pub async fn transfer_subscribe<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: TransferSnapshotInput,
    on_event: Channel<TransferEventDto>,
) -> Result<(), IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    timed_command(
        &state,
        SUBSCRIBE_OPERATION,
        |error| IpcError::transfer(error, SUBSCRIBE_OPERATION),
        async {
            let mut events = state.transfer.subscribe(&input.expected_session_id).await?;
            let generation = state.streams.next_generation();
            state.streams.replace(
                window.label(),
                StreamKind::Transfer,
                generation,
                async move {
                    while let Some(event) = events.recv().await {
                        if on_event.send(event_dto(event)).is_err() {
                            break;
                        }
                    }
                },
            );
            Ok(())
        },
    )
    .await
}

async fn control<R: Runtime>(
    window: &WebviewWindow<R>,
    state: &State<'_, AppState>,
    input: TransferControlInput,
    action: ControlAction,
    operation: &'static str,
) -> Result<ControlResultDto, IpcError> {
    require_scope(window, WindowScope::Workspace)?;
    timed_command(
        state,
        operation,
        |error| IpcError::transfer(error, operation),
        async {
            state
                .transfer
                .control(&input.expected_session_id, action, ids(input.transfer_ids))
                .await
                .and_then(ControlResultDto::try_from)
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn transfer_pause<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: TransferControlInput,
) -> Result<ControlResultDto, IpcError> {
    control(
        &window,
        &state,
        input,
        ControlAction::Pause,
        "transfer.pause",
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn transfer_resume<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: TransferControlInput,
) -> Result<ControlResultDto, IpcError> {
    control(
        &window,
        &state,
        input,
        ControlAction::Resume,
        "transfer.resume",
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn transfer_retry<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: TransferControlInput,
) -> Result<ControlResultDto, IpcError> {
    control(
        &window,
        &state,
        input,
        ControlAction::Retry,
        "transfer.retry",
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn transfer_cancel<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: TransferControlInput,
) -> Result<ControlResultDto, IpcError> {
    control(
        &window,
        &state,
        input,
        ControlAction::Cancel,
        "transfer.cancel",
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn transfer_remove<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: TransferRemoveInput,
) -> Result<RemoveResultDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    timed_command(
        &state,
        REMOVE_OPERATION,
        |error| IpcError::transfer(error, REMOVE_OPERATION),
        async {
            state
                .transfer
                .remove(
                    &input.expected_session_id,
                    ids(input.transfer_ids),
                    input.delete_local_files,
                )
                .await
                .and_then(RemoveResultDto::try_from)
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn transfer_reveal<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: TransferRevealInput,
) -> Result<RevealResultDto, IpcError> {
    require_scope(&window, WindowScope::Workspace)?;
    timed_command(
        &state,
        REVEAL_OPERATION,
        |error| IpcError::transfer(error, REVEAL_OPERATION),
        async {
            state
                .transfer
                .reveal(&input.expected_session_id, &TransferId(input.transfer_id))
                .await
                .map(RevealResultDto::from)
        },
    )
    .await
}
