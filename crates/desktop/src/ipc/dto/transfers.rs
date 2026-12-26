use super::super::error::IpcError;
use super::common::{rfc3339_utc, safe_integer};
use mypikpak_core::transfers::{
    ControlOutcome, EnqueueOutcome, RemoveOutcome, RevealResult, RevealStatus, TransferEvent,
    TransferSnapshot, TransferTaskView, TransferUpdate,
};
use mypikpak_domain::drive::EntryCategory;
use mypikpak_domain::error::DomainError;
use mypikpak_domain::transfers::{TransferKind, TransferState};
use serde::{Deserialize, Serialize};
use specta::Type;
use specta_typescript::Number;

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TransferPickDirectoryInput {
    pub expected_session_id: String,
    pub pick: bool,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TransferEnqueueInput {
    pub entry_ids: Vec<String>,
    pub destination_grant: String,
    pub expected_session_id: String,
    pub request_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TransferSnapshotInput {
    pub expected_session_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TransferControlInput {
    pub transfer_ids: Vec<String>,
    pub expected_session_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TransferRemoveInput {
    pub transfer_ids: Vec<String>,
    pub delete_local_files: bool,
    pub expected_session_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TransferRevealInput {
    pub transfer_id: String,
    pub expected_session_id: String,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DestinationDescriptorDto {
    pub destination_grant: String,
    pub destination_label: String,
}

#[derive(Serialize, Type)]
#[serde(untagged)]
pub enum PickDirectoryResultDto {
    Cancelled {
        cancelled: bool,
    },
    Picked {
        cancelled: bool,
        destination: DestinationDescriptorDto,
        #[serde(rename = "fellBack")]
        fell_back: bool,
    },
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TransferTaskDto {
    transfer_id: String,
    queue_kind: TransferKind,
    target_folder_id: Option<String>,
    source_reverify_required: bool,
    hashing: bool,
    source_entry_id: String,
    name: String,
    category: EntryCategory,
    #[specta(type = Number)]
    transferred_bytes: u64,
    #[specta(type = Option<Number>)]
    total_bytes: Option<u64>,
    #[specta(type = Option<Number>)]
    speed_bytes_per_sec: Option<u64>,
    state: TransferState,
    destination_label: String,
    completed_at: Option<String>,
    can_delete_local_file: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<IpcError>,
}

impl TryFrom<TransferTaskView> for TransferTaskDto {
    type Error = DomainError;

    fn try_from(view: TransferTaskView) -> Result<Self, Self::Error> {
        let queue_kind = if view.upload.is_some() {
            TransferKind::Upload
        } else {
            TransferKind::Download
        };
        Ok(Self {
            transfer_id: view.transfer_id.0,
            queue_kind,
            target_folder_id: view
                .upload
                .as_ref()
                .and_then(|upload| upload.target_folder_id.as_ref().map(|id| id.0.clone())),
            source_reverify_required: view
                .upload
                .as_ref()
                .is_some_and(|upload| upload.source_reverify_required),
            hashing: view.upload.as_ref().is_some_and(|upload| upload.hashing),
            source_entry_id: view.source_entry_id.0,
            name: view.name,
            category: view.category,
            transferred_bytes: safe_integer(view.transferred_bytes)?,
            total_bytes: view.total_bytes.map(safe_integer).transpose()?,
            speed_bytes_per_sec: view.speed_bytes_per_sec.map(safe_integer).transpose()?,
            state: view.state,
            destination_label: view.destination_label,
            completed_at: view.completed_at_ms.map(rfc3339_utc).transpose()?,
            can_delete_local_file: view.can_delete_local_file,
            error: view.error_code.as_deref().map(|code| {
                let mut error = IpcError::from_stable_code(code);
                if queue_kind == TransferKind::Upload {
                    error.message_key = match code {
                        "restarted" => "upload.restarted",
                        "network_failed" => "upload.network_failed",
                        _ => error.message_key,
                    };
                    if code == "file_failed" {
                        error.retry = mypikpak_domain::error::RetryPolicy::None;
                    }
                }
                if code == "outcome_unknown" {
                    error.operation_id = view.upload.map(|upload| upload.operation_id.0);
                }
                error
            }),
        })
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TransferSnapshotDto {
    pub session_id: String,
    #[specta(type = Number)]
    pub revision: u64,
    pub tasks: Vec<TransferTaskDto>,
}

impl TryFrom<TransferSnapshot> for TransferSnapshotDto {
    type Error = DomainError;

    fn try_from(snapshot: TransferSnapshot) -> Result<Self, Self::Error> {
        Ok(Self {
            session_id: snapshot.session_id,
            revision: safe_integer(snapshot.revision)?,
            tasks: snapshot
                .tasks
                .into_iter()
                .map(TransferTaskDto::try_from)
                .collect::<Result<_, _>>()?,
        })
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PartialFailureDto {
    entry_id: String,
    name: String,
    code: String,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct EnqueueResultDto {
    accepted_transfer_ids: Vec<String>,
    snapshot: TransferSnapshotDto,
    partial_failures: Vec<PartialFailureDto>,
    #[specta(type = Number)]
    skipped_existing_count: u64,
}

impl TryFrom<EnqueueOutcome> for EnqueueResultDto {
    type Error = DomainError;

    fn try_from(outcome: EnqueueOutcome) -> Result<Self, Self::Error> {
        Ok(Self {
            accepted_transfer_ids: outcome
                .accepted_transfer_ids
                .into_iter()
                .map(|id| id.0)
                .collect(),
            snapshot: outcome.snapshot.try_into()?,
            partial_failures: outcome
                .partial_failures
                .into_iter()
                .map(|failure| PartialFailureDto {
                    entry_id: failure.entry_id.0,
                    name: failure.name,
                    code: failure.code,
                })
                .collect(),
            skipped_existing_count: safe_integer(outcome.skipped_existing_count)?,
        })
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ControlResultDto {
    snapshot: TransferSnapshotDto,
    #[specta(type = Number)]
    skipped_count: u64,
}

impl TryFrom<ControlOutcome> for ControlResultDto {
    type Error = DomainError;

    fn try_from(outcome: ControlOutcome) -> Result<Self, Self::Error> {
        Ok(Self {
            snapshot: outcome.snapshot.try_into()?,
            skipped_count: safe_integer(outcome.skipped_count)?,
        })
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct FailedFileDeleteDto {
    transfer_id: String,
    name: String,
    code: String,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct RemoveResultDto {
    snapshot: TransferSnapshotDto,
    missing_local_file_names: Vec<String>,
    failed_file_deletes: Vec<FailedFileDeleteDto>,
}

impl TryFrom<RemoveOutcome> for RemoveResultDto {
    type Error = DomainError;

    fn try_from(outcome: RemoveOutcome) -> Result<Self, Self::Error> {
        Ok(Self {
            snapshot: outcome.snapshot.try_into()?,
            missing_local_file_names: outcome.missing_local_file_names,
            failed_file_deletes: outcome
                .failed_file_deletes
                .into_iter()
                .map(|failure| FailedFileDeleteDto {
                    transfer_id: failure.transfer_id.0,
                    name: failure.name,
                    code: failure.code,
                })
                .collect(),
        })
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum RevealStatusDto {
    Revealed,
    MissingOrReplaced,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct RevealResultDto {
    status: RevealStatusDto,
    target_name: String,
}

impl From<RevealResult> for RevealResultDto {
    fn from(result: RevealResult) -> Self {
        Self {
            status: match result.status {
                RevealStatus::Revealed => RevealStatusDto::Revealed,
                RevealStatus::MissingOrReplaced => RevealStatusDto::MissingOrReplaced,
            },
            target_name: result.target_name,
        }
    }
}

#[derive(Serialize, Type)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum TransferUpdateDto {
    Task { task: Box<TransferTaskDto> },
    Removed { transfer_id: String },
}

#[derive(Serialize, Type)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum TransferEventDto {
    Snapshot {
        session_id: String,
        #[specta(type = Number)]
        revision: u64,
        tasks: Vec<TransferTaskDto>,
    },
    Delta {
        session_id: String,
        #[specta(type = Number)]
        revision: u64,
        update: TransferUpdateDto,
    },
    ResyncRequired {
        session_id: String,
        #[specta(type = Number)]
        revision: u64,
    },
    /// LUP-B17: job files send no task event; the page gets `folders` only.
    Folders {
        session_id: String,
        #[specta(type = Number)]
        revision: u64,
        changed: Vec<super::upload_folders::UploadFolderJobDto>,
        removed: Vec<String>,
        total: super::upload_folders::UploadFolderTotalDto,
    },
    /// LUP L2: the one pace; lane U1 always answers `open`.
    Pace {
        session_id: String,
        #[specta(type = Number)]
        revision: u64,
        pace: super::upload_folders::UploadPaceDto,
    },
    /// LUP-B10: count progress while the confirm dialog of a large drop is open.
    FolderScan {
        session_id: String,
        // Unused on the wire; carries the current task revision without advancing it.
        #[specta(type = Number)]
        revision: u64,
        grant_id: String,
        #[specta(type = Number)]
        files: u64,
        #[specta(type = Number)]
        bytes: u64,
        done: bool,
    },
}

impl TryFrom<TransferEvent> for TransferEventDto {
    type Error = DomainError;

    fn try_from(event: TransferEvent) -> Result<Self, Self::Error> {
        Ok(match event {
            TransferEvent::Snapshot(snapshot) => Self::Snapshot {
                session_id: snapshot.session_id,
                revision: safe_integer(snapshot.revision)?,
                tasks: snapshot
                    .tasks
                    .into_iter()
                    .map(TransferTaskDto::try_from)
                    .collect::<Result<_, _>>()?,
            },
            TransferEvent::Delta {
                session_id,
                revision,
                update,
            } => Self::Delta {
                session_id,
                revision: safe_integer(revision)?,
                update: match update {
                    TransferUpdate::Task(view) => TransferUpdateDto::Task {
                        task: Box::new(view.try_into()?),
                    },
                    TransferUpdate::Removed(id) => TransferUpdateDto::Removed { transfer_id: id.0 },
                },
            },
            TransferEvent::ResyncRequired {
                session_id,
                revision,
            } => Self::ResyncRequired {
                session_id,
                revision: safe_integer(revision)?,
            },
            TransferEvent::Folders {
                session_id,
                revision,
                changed,
                removed,
                total,
            } => Self::Folders {
                session_id,
                revision: safe_integer(revision)?,
                changed: changed.into_iter().map(Into::into).collect(),
                removed,
                total: total.into(),
            },
            TransferEvent::Pace {
                session_id,
                revision,
                pace,
            } => Self::Pace {
                session_id,
                revision: safe_integer(revision)?,
                pace: pace.into(),
            },
            TransferEvent::FolderScan {
                session_id,
                revision,
                grant_id,
                files,
                bytes,
                done,
            } => Self::FolderScan {
                session_id,
                revision: safe_integer(revision)?,
                grant_id,
                files: safe_integer(files)?,
                bytes: safe_integer(bytes)?,
                done,
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::TransferTaskDto;
    use mypikpak_core::transfers::{TransferTaskView, UploadTaskView};
    use mypikpak_domain::{
        drive::{EntryCategory, EntryId},
        transfers::{OperationId, TransferId, TransferState},
    };

    #[test]
    fn transfer_task_dto_projects_upload_hashing_flag() {
        let mut view = TransferTaskView {
            transfer_id: TransferId("t-1".into()),
            upload: Some(Box::new(UploadTaskView {
                operation_id: OperationId("op-1".into()),
                target_folder_id: None,
                source_reverify_required: false,
                hashing: true,
            })),
            source_entry_id: EntryId(String::new()),
            name: "video.mp4".into(),
            category: EntryCategory::Video,
            transferred_bytes: 43,
            total_bytes: Some(100),
            speed_bytes_per_sec: None,
            state: TransferState::Running,
            destination_label: "全部文件".into(),
            completed_at_ms: None,
            can_delete_local_file: false,
            error_code: None,
        };
        let hashing =
            serde_json::to_value(TransferTaskDto::try_from(view.clone()).unwrap()).unwrap();
        assert_eq!(hashing["hashing"], serde_json::json!(true));

        view.upload.as_mut().unwrap().hashing = false;
        let uploading = serde_json::to_value(TransferTaskDto::try_from(view).unwrap()).unwrap();
        assert_eq!(uploading["hashing"], serde_json::json!(false));
    }
}
