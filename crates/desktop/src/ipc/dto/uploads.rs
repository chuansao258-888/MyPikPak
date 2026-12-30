use super::common::{required_nullable, safe_integer};
use crate::ipc::error::IpcError;
use mypikpak_domain::error::DomainError;
use mypikpak_domain::transfers::{
    TransferState, UploadAdmission, UploadCandidate, UploadCandidateKind,
};
use serde::{Deserialize, Serialize};
use specta::Type;
use specta_typescript::Number;

#[derive(Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum UploadPickMode {
    Files,
    Folder,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UploadPickInput {
    pub expected_session_id: String,
    pub mode: UploadPickMode,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UploadEnqueueInput {
    pub expected_session_id: String,
    pub request_id: String,
    pub source_grant_ids: Vec<String>,
    #[serde(deserialize_with = "required_nullable")]
    #[specta(type = Option<String>)]
    pub target_folder_id: Option<String>,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UploadReconcileInput {
    pub expected_session_id: String,
    pub upload_id: String,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum UploadCandidateKindDto {
    File,
    Directory,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct UploadCandidateDto {
    source_grant_id: String,
    kind: UploadCandidateKindDto,
    display_name: String,
    relative_dir: String,
    file_count: u32,
    empty_directory_count: u32,
    #[specta(type = Number)]
    total_bytes: u64,
    scanning: bool,
}

impl UploadCandidateDto {
    pub fn new(
        candidate: UploadCandidate,
        empty_directory_count: u32,
    ) -> Result<Self, DomainError> {
        Self::with_scan_progress(candidate, empty_directory_count, None)
    }

    // reuse-ignore: DTO builder projecting deferred scan progress onto UploadCandidateDto; distinct from platform filesystem scan
    pub fn with_scan_progress(
        candidate: UploadCandidate,
        empty_directory_count: u32,
        progress: Option<(u64, u64, bool)>,
    ) -> Result<Self, DomainError> {
        let (file_count, total_bytes, scanning) = match progress {
            Some((files, bytes, done)) => (u32::try_from(files).unwrap_or(u32::MAX), bytes, !done),
            None => (candidate.file_count, candidate.total_bytes, false),
        };
        Ok(Self {
            source_grant_id: candidate.source_grant_id.0,
            kind: match candidate.kind {
                UploadCandidateKind::File => UploadCandidateKindDto::File,
                UploadCandidateKind::Directory => UploadCandidateKindDto::Directory,
            },
            display_name: candidate.display_name,
            relative_dir: candidate.relative_dir,
            file_count,
            empty_directory_count,
            total_bytes: safe_integer(total_bytes)?,
            scanning,
        })
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct UploadPickResultDto {
    pub cancelled: bool,
    pub candidates: Vec<UploadCandidateDto>,
}

/// TRF-DD02: claim input for a native drop; the UI never sees the paths.
#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UploadTakeDroppedInput {
    pub expected_session_id: String,
    pub drop_id: String,
}

/// TRF-DD01 / LC-134: `upload_drag` payload; phase is "over", "leave" or "drop".
/// Only "drop" carries `drop_token` so the UI can bind the target folder before
/// the scan completes.
#[derive(Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct UploadDragEventDto {
    pub phase: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drop_token: Option<String>,
}

/// TRF-DD02 / LC-134: `upload_dropped` payload; always emitted once per drop
/// with the same `drop_token` as phase "drop". `error` carries the stable mapped
/// failure when scan/issue failed, in which case `drop_id` is empty.
#[derive(Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct UploadDroppedEventDto {
    pub drop_id: String,
    pub drop_token: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<IpcError>,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct UploadAdmissionItemDto {
    candidate: UploadCandidateDto,
    upload_id: Option<String>,
    error_code: Option<String>,
    empty_directory: bool,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct UploadAdmissionDto {
    request_id: String,
    items: Vec<UploadAdmissionItemDto>,
    accepted_count: u32,
    rejected_count: u32,
    expanded_file_count: u32,
    empty_directory_count: u32,
    /// LUP wire §9: `folders` next to `items`; empty for normal uploads.
    folders: Vec<super::upload_folders::UploadFolderJobDto>,
}

impl UploadAdmissionDto {
    pub fn with_folders(mut self, folders: Vec<super::upload_folders::UploadFolderJobDto>) -> Self {
        self.folders = folders;
        self
    }
}

impl TryFrom<UploadAdmission> for UploadAdmissionDto {
    type Error = DomainError;

    fn try_from(value: UploadAdmission) -> Result<Self, Self::Error> {
        let accepted_count = value
            .items
            .iter()
            .filter(|item| item.upload_id.is_some())
            .count() as u32;
        let rejected_count = value
            .items
            .iter()
            .filter(|item| item.error_code.is_some())
            .count() as u32;
        let items = value
            .items
            .into_iter()
            .map(|item| {
                Ok(UploadAdmissionItemDto {
                    candidate: UploadCandidateDto::new(
                        item.candidate,
                        u32::from(item.empty_directory),
                    )?,
                    upload_id: item.upload_id.map(|id| id.0),
                    error_code: item.error_code,
                    empty_directory: item.empty_directory,
                })
            })
            .collect::<Result<_, DomainError>>()?;
        Ok(Self {
            request_id: value.request_id,
            items,
            accepted_count,
            rejected_count,
            expanded_file_count: value.expanded_file_count,
            empty_directory_count: value.empty_directory_count,
            folders: Vec::new(),
        })
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum UploadReconcileOutcomeDto {
    Confirmed,
    Unknown,
    Failed,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct UploadReconcileResultDto {
    pub upload_id: String,
    pub state: TransferState,
    pub remote_entry_id: Option<String>,
    pub outcome: UploadReconcileOutcomeDto,
}

#[cfg(test)]
mod tests {
    use super::UploadCandidateDto;
    use mypikpak_domain::transfers::{SourceGrantId, UploadCandidate, UploadCandidateKind};

    fn folder_candidate() -> UploadCandidate {
        UploadCandidate {
            source_grant_id: SourceGrantId("grant-1".into()),
            kind: UploadCandidateKind::Directory,
            display_name: "photos".into(),
            relative_dir: String::new(),
            file_count: 0,
            total_bytes: 0,
        }
    }

    #[test]
    fn lupui2_1_candidate_dto_sets_scanning_from_deferred_progress() {
        let non_deferred = serde_json::to_value(
            UploadCandidateDto::new(
                UploadCandidate {
                    file_count: 3,
                    total_bytes: 99,
                    ..folder_candidate()
                },
                0,
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(non_deferred["scanning"], serde_json::json!(false));
        assert_eq!(non_deferred["fileCount"], serde_json::json!(3));
        assert_eq!(non_deferred["totalBytes"], serde_json::json!(99));

        let pending = serde_json::to_value(
            UploadCandidateDto::with_scan_progress(folder_candidate(), 0, Some((0, 0, false)))
                .unwrap(),
        )
        .unwrap();
        assert_eq!(pending["scanning"], serde_json::json!(true));
        assert_eq!(pending["fileCount"], serde_json::json!(0));
        assert_eq!(pending["totalBytes"], serde_json::json!(0));

        let counting = serde_json::to_value(
            UploadCandidateDto::with_scan_progress(folder_candidate(), 0, Some((42, 4096, false)))
                .unwrap(),
        )
        .unwrap();
        assert_eq!(counting["scanning"], serde_json::json!(true));
        assert_eq!(counting["fileCount"], serde_json::json!(42));
        assert_eq!(counting["totalBytes"], serde_json::json!(4096));

        let finished = serde_json::to_value(
            UploadCandidateDto::with_scan_progress(folder_candidate(), 0, Some((800, 65536, true)))
                .unwrap(),
        )
        .unwrap();
        assert_eq!(finished["scanning"], serde_json::json!(false));
        assert_eq!(finished["fileCount"], serde_json::json!(800));
        assert_eq!(finished["totalBytes"], serde_json::json!(65536));
    }
}
