use std::time::Instant;

use mypikpak_core::transfers::{ControlAction, UploadInput, ports::UploadResult};
use mypikpak_domain::{
    drive::EntryId,
    error::DomainError,
    transfers::{SourceGrantId, TransferId},
};
use tauri::{Runtime, State, WebviewWindow, ipc::Channel};

use crate::{
    ipc::{
        access,
        dto::{
            ControlResultDto, EnqueueResultDto, PickDirectoryResultDto, RemoveResultDto,
            RevealResultDto, TransferControlInput, TransferEnqueueInput, TransferEventDto,
            TransferPickDirectoryInput, TransferRemoveInput, TransferRevealInput,
            TransferSnapshotDto, TransferSnapshotInput, UploadAdmissionDto, UploadCandidateDto,
            UploadEnqueueInput, UploadPickInput, UploadPickMode, UploadPickResultDto,
            UploadReconcileInput, UploadReconcileOutcomeDto, UploadReconcileResultDto,
            UploadTakeDroppedInput,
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

#[tauri::command]
#[specta::specta]
pub async fn transfer_pick_upload_sources<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: UploadPickInput,
) -> Result<UploadPickResultDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    const OPERATION: &str = "transfer.pick_upload_sources";
    let started = Instant::now();
    let result = async {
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
            candidates: candidates
                .into_iter()
                .map(|(candidate, empty)| UploadCandidateDto::new(candidate, empty))
                .collect::<Result<_, _>>()?,
        })
    }
    .await
    .map_err(|error| IpcError::transfer(error, OPERATION));
    state.diag_report(OPERATION, started, &result);
    result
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
    access::require_window(window.label(), &["workspace"])?;
    const OPERATION: &str = "transfer.take_dropped_sources";
    let started = Instant::now();
    let result = async {
        require_session(&state, &input.expected_session_id).await?;
        let candidates = state.take_dropped_sources(
            window.label(),
            &input.expected_session_id,
            &input.drop_id,
        )?;
        Ok(UploadPickResultDto {
            cancelled: false,
            candidates: candidates
                .into_iter()
                .map(|(candidate, empty)| UploadCandidateDto::new(candidate, empty))
                .collect::<Result<_, _>>()?,
        })
    }
    .await
    .map_err(|error| IpcError::transfer(error, OPERATION));
    state.diag_report(OPERATION, started, &result);
    result
}

#[tauri::command]
#[specta::specta]
pub async fn transfer_enqueue_upload<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: UploadEnqueueInput,
) -> Result<UploadAdmissionDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    const OPERATION: &str = "transfer.enqueue_upload";
    let started = Instant::now();
    let result = async {
        require_session(&state, &input.expected_session_id).await?;
        state
            .transfer
            .enqueue_upload(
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
            .await?
            .try_into()
    }
    .await
    .map_err(|error| IpcError::transfer(error, OPERATION));
    state.diag_report(OPERATION, started, &result);
    result
}

#[tauri::command]
#[specta::specta]
pub async fn transfer_reconcile_upload<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: UploadReconcileInput,
) -> Result<UploadReconcileResultDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    const OPERATION: &str = "transfer.reconcile_upload";
    let started = Instant::now();
    let result = async {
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
    }
    .await
    .map_err(|error| IpcError::transfer(error, OPERATION));
    state.diag_report(OPERATION, started, &result);
    result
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
    access::require_window(window.label(), &["workspace"])?;
    let started = Instant::now();
    let result = async {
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
    }
    .await
    .map_err(|error| IpcError::transfer(error, PICK_OPERATION));
    state.diag_report(PICK_OPERATION, started, &result);
    result
}

#[tauri::command]
#[specta::specta]
pub async fn transfer_enqueue_download<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: TransferEnqueueInput,
) -> Result<EnqueueResultDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let started = Instant::now();
    let result = async {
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
    }
    .await
    .map_err(|error| IpcError::transfer(error, ENQUEUE_OPERATION));
    state.diag_report(ENQUEUE_OPERATION, started, &result);
    result
}

#[tauri::command]
#[specta::specta]
pub async fn transfer_get_snapshot<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: TransferSnapshotInput,
) -> Result<TransferSnapshotDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let started = Instant::now();
    let result = state
        .transfer
        .snapshot(&input.expected_session_id)
        .await
        .and_then(TransferSnapshotDto::try_from)
        .map_err(|error| IpcError::transfer(error, SNAPSHOT_OPERATION));
    state.diag_report(SNAPSHOT_OPERATION, started, &result);
    result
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
    access::require_window(window.label(), &["workspace"])?;
    let started = Instant::now();
    let result = state
        .transfer
        .subscribe(&input.expected_session_id)
        .await
        .map(|mut events| {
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
        })
        .map_err(|error| IpcError::transfer(error, SUBSCRIBE_OPERATION));
    state.diag_report(SUBSCRIBE_OPERATION, started, &result);
    result
}

async fn control<R: Runtime>(
    window: &WebviewWindow<R>,
    state: &State<'_, AppState>,
    input: TransferControlInput,
    action: ControlAction,
    operation: &'static str,
) -> Result<ControlResultDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let started = Instant::now();
    let result = state
        .transfer
        .control(&input.expected_session_id, action, ids(input.transfer_ids))
        .await
        .and_then(ControlResultDto::try_from)
        .map_err(|error| IpcError::transfer(error, operation));
    state.diag_report(operation, started, &result);
    result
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
    access::require_window(window.label(), &["workspace"])?;
    let started = Instant::now();
    let result = state
        .transfer
        .remove(
            &input.expected_session_id,
            ids(input.transfer_ids),
            input.delete_local_files,
        )
        .await
        .and_then(RemoveResultDto::try_from)
        .map_err(|error| IpcError::transfer(error, REMOVE_OPERATION));
    state.diag_report(REMOVE_OPERATION, started, &result);
    result
}

#[tauri::command]
#[specta::specta]
pub async fn transfer_reveal<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    input: TransferRevealInput,
) -> Result<RevealResultDto, IpcError> {
    access::require_window(window.label(), &["workspace"])?;
    let started = Instant::now();
    let result = state
        .transfer
        .reveal(&input.expected_session_id, &TransferId(input.transfer_id))
        .await
        .map(RevealResultDto::from)
        .map_err(|error| IpcError::transfer(error, REVEAL_OPERATION));
    state.diag_report(REVEAL_OPERATION, started, &result);
    result
}
