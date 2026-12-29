use super::common::{rfc3339_utc, safe_integer};
use mypikpak_domain::error::DomainError;
use serde::{Deserialize, Serialize};
use specta::Type;
use specta_typescript::Number;

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ArchiveListInputDto {
    pub expected_session_id: String,
    pub archive_file_id: String,
    #[serde(default)]
    pub inner_path: Option<String>,
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default)]
    pub cursor: Option<String>,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveEntryDto {
    pub path: String,
    pub is_directory: bool,
    #[specta(type = Number)]
    pub size_bytes: u64,
    pub modified_at: Option<String>,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveListingDto {
    pub archive_name: String,
    pub encrypted: bool,
    pub password_required: bool,
    pub uses_default_destination: bool,
    pub entries: Vec<ArchiveEntryDto>,
    pub next_cursor: Option<String>,
}

impl TryFrom<mypikpak_core::cloud::ArchiveListing> for ArchiveListingDto {
    type Error = DomainError;

    fn try_from(listing: mypikpak_core::cloud::ArchiveListing) -> Result<Self, Self::Error> {
        Ok(Self {
            archive_name: listing.archive_name,
            encrypted: listing.encrypted,
            password_required: listing.encrypted,
            uses_default_destination: listing.uses_default_destination,
            entries: listing
                .entries
                .into_iter()
                .map(|entry| {
                    Ok(ArchiveEntryDto {
                        path: entry.path,
                        is_directory: entry.is_directory,
                        size_bytes: safe_integer(entry.size_bytes)?,
                        modified_at: entry
                            .modified_at_unix_ms
                            .filter(|ms| *ms >= 0)
                            .map(|ms| rfc3339_utc(ms as u64))
                            .transpose()?,
                    })
                })
                .collect::<Result<_, DomainError>>()?,
            next_cursor: listing.next_cursor,
        })
    }
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ArchiveIssueInputDto {
    pub expected_session_id: String,
    pub archive_file_id: String,
    pub target_folder_id: Option<String>,
    pub selected_paths: Vec<String>,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveIssueDto {
    pub operation_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ArchiveStartInputDto {
    pub expected_session_id: String,
    pub operation_id: String,
    pub archive_file_id: String,
    pub target_folder_id: Option<String>,
    pub selected_paths: Vec<String>,
    #[serde(default)]
    pub password: Option<String>,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum ArchiveExtractStateDto {
    Extracting,
    Completed,
    Failed,
    FailedWrongPassword,
    FailedCorrupted,
    OutcomeUnknown,
}

impl From<mypikpak_domain::cloud::ArchiveExtractState> for ArchiveExtractStateDto {
    fn from(state: mypikpak_domain::cloud::ArchiveExtractState) -> Self {
        use mypikpak_domain::cloud::ArchiveExtractState;
        match state {
            ArchiveExtractState::Extracting => Self::Extracting,
            ArchiveExtractState::Completed => Self::Completed,
            ArchiveExtractState::Failed => Self::Failed,
            ArchiveExtractState::FailedWrongPassword => Self::FailedWrongPassword,
            ArchiveExtractState::FailedCorrupted => Self::FailedCorrupted,
            ArchiveExtractState::OutcomeUnknown => Self::OutcomeUnknown,
        }
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveExtractStartDto {
    pub operation_id: String,
    pub extract_id: Option<String>,
    pub state: ArchiveExtractStateDto,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ArchiveStatusInputDto {
    pub expected_session_id: String,
    pub operation_id: String,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveExtractStatusDto {
    pub state: ArchiveExtractStateDto,
    pub completed_count: u32,
    pub total_count: u32,
    pub extract_id: Option<String>,
    pub result_folder_id: Option<String>,
    /// SPC-B02: the stable code of the quota refusal that ended the task.
    pub error_code: Option<String>,
    /// LC-131: ARC-03 wire progress (0..=100); `None` on the chain route.
    pub progress: Option<u8>,
}
