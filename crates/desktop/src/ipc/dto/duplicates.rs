use mypikpak_domain::{
    drive::{EntryCategory, EntryId},
    duplicates::{DuplicateQuery, DuplicateScope, KeepRule, KeepRuleFolder, KeepRuleKind},
    error::DomainError,
};
use serde::{Deserialize, Serialize};
use specta::Type;
use specta_typescript::Number;

use super::common::safe_integer;

#[derive(Deserialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum DuplicateScopeDto {
    All,
    Folder { id: String, recursive: bool },
    Entries { ids: Vec<String> },
}

impl From<DuplicateScopeDto> for DuplicateScope {
    fn from(value: DuplicateScopeDto) -> Self {
        match value {
            DuplicateScopeDto::All => Self::All,
            DuplicateScopeDto::Folder { id, recursive } => Self::Folder {
                id: EntryId(id),
                recursive,
            },
            DuplicateScopeDto::Entries { ids } => {
                Self::Entries(ids.into_iter().map(EntryId).collect())
            }
        }
    }
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DuplicatesFindInputDto {
    pub expected_session_id: String,
    #[serde(default)]
    pub search_id: String,
    pub scope: DuplicateScopeDto,
    #[serde(default)]
    pub categories: Vec<EntryCategory>,
    #[serde(default = "default_min_size")]
    #[specta(type = Number)]
    pub min_size_bytes: u64,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DuplicatesCancelInputDto {
    pub expected_session_id: String,
    pub search_id: String,
}

fn default_min_size() -> u64 {
    DuplicateQuery::DEFAULT_MIN_SIZE_BYTES
}

impl From<DuplicatesFindInputDto> for DuplicateQuery {
    fn from(value: DuplicatesFindInputDto) -> Self {
        Self {
            scope: value.scope.into(),
            categories: value.categories,
            min_size_bytes: value.min_size_bytes,
        }
    }
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DuplicatesVerifyInputDto {
    pub expected_session_id: String,
    pub entry_ids: Vec<String>,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateCoverageDto {
    #[specta(type = Number)]
    pub files: u64,
    #[specta(type = Number)]
    pub files_with_hash: u64,
    pub building: bool,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateEntryDto {
    pub id: String,
    pub parent_id: Option<String>,
    pub name: String,
    pub parent_path: String,
    pub modified_at: Option<String>,
    pub created_at: Option<String>,
    pub starred: bool,
    #[specta(type = Number)]
    pub in_collections: u32,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateGroupDto {
    pub content_hash: String,
    #[specta(type = Number)]
    pub size_bytes: u64,
    pub entries: Vec<DuplicateEntryDto>,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateFolderDto {
    pub id: String,
    pub parent_id: Option<String>,
    pub is_work: bool,
    pub single_file: bool,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DuplicatesFindDto {
    #[specta(type = Number)]
    pub generation: Option<i64>,
    pub coverage: DuplicateCoverageDto,
    pub groups: Vec<DuplicateGroupDto>,
    pub folders: Vec<DuplicateFolderDto>,
}

impl TryFrom<mypikpak_domain::duplicates::DuplicateResult> for DuplicatesFindDto {
    type Error = DomainError;

    fn try_from(value: mypikpak_domain::duplicates::DuplicateResult) -> Result<Self, Self::Error> {
        Ok(Self {
            generation: value.generation,
            coverage: DuplicateCoverageDto {
                files: safe_integer(value.coverage.files)?,
                files_with_hash: safe_integer(value.coverage.files_with_hash)?,
                building: value.coverage.building,
            },
            groups: value
                .groups
                .into_iter()
                .map(|group| {
                    Ok(DuplicateGroupDto {
                        content_hash: group.content_hash,
                        size_bytes: safe_integer(group.size_bytes)?,
                        entries: group
                            .entries
                            .into_iter()
                            .map(|entry| {
                                Ok(DuplicateEntryDto {
                                    id: entry.id.0,
                                    parent_id: entry.parent_id.map(|id| id.0),
                                    name: entry.name,
                                    parent_path: entry.parent_path,
                                    modified_at: entry
                                        .modified_at_ms
                                        .map(mypikpak_domain::time::format_rfc3339_utc_ms),
                                    created_at: entry
                                        .created_at_ms
                                        .map(mypikpak_domain::time::format_rfc3339_utc_ms),
                                    starred: entry.starred,
                                    in_collections: entry.in_collections,
                                })
                            })
                            .collect::<Result<Vec<_>, DomainError>>()?,
                    })
                })
                .collect::<Result<Vec<_>, DomainError>>()?,
            folders: value
                .folders
                .into_iter()
                .map(|folder| DuplicateFolderDto {
                    id: folder.id.0,
                    parent_id: folder.parent_id.map(|id| id.0),
                    is_work: folder.is_work,
                    single_file: folder.single_file,
                })
                .collect(),
        })
    }
}

#[derive(Deserialize, Serialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct KeepRuleFolderDto {
    pub id: String,
    pub name: String,
}

#[derive(Deserialize, Serialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct KeepRuleDto {
    pub kind: KeepRuleKind,
    #[serde(default)]
    pub folder: Option<KeepRuleFolderDto>,
}

impl From<KeepRuleDto> for KeepRule {
    fn from(value: KeepRuleDto) -> Self {
        Self {
            kind: value.kind,
            folder: value.folder.map(|folder| KeepRuleFolder {
                id: EntryId(folder.id),
                name: folder.name,
            }),
        }
    }
}

impl From<KeepRule> for KeepRuleDto {
    fn from(value: KeepRule) -> Self {
        Self {
            kind: value.kind,
            folder: value.folder.map(|folder| KeepRuleFolderDto {
                id: folder.id.0,
                name: folder.name,
            }),
        }
    }
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DuplicatesKeepRulesGetInputDto {
    pub expected_session_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DuplicatesKeepRulesSetInputDto {
    pub expected_session_id: String,
    pub rules: Vec<KeepRuleDto>,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateVerificationDto {
    pub entry_id: String,
    pub exists: bool,
    pub trashed: bool,
    pub unverified: bool,
    pub content_hash: Option<String>,
    #[specta(type = Option<Number>)]
    pub size_bytes: Option<u64>,
}

impl TryFrom<mypikpak_core::duplicates::DuplicateVerification> for DuplicateVerificationDto {
    type Error = DomainError;

    fn try_from(
        value: mypikpak_core::duplicates::DuplicateVerification,
    ) -> Result<Self, Self::Error> {
        Ok(Self {
            entry_id: value.entry_id.0,
            exists: value.exists,
            trashed: value.trashed,
            unverified: value.unverified,
            content_hash: value.content_hash,
            size_bytes: value.size_bytes.map(safe_integer).transpose()?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duplicate_verification_dto_carries_unverified() {
        let row = mypikpak_core::duplicates::DuplicateVerification {
            entry_id: mypikpak_domain::drive::EntryId("flaky".into()),
            exists: false,
            trashed: false,
            unverified: true,
            content_hash: None,
            size_bytes: None,
        };
        let dto = DuplicateVerificationDto::try_from(row).unwrap();
        assert_eq!(dto.entry_id, "flaky");
        assert!(dto.unverified);
        assert!(!dto.exists && !dto.trashed);
        assert_eq!(dto.content_hash, None);
        assert_eq!(dto.size_bytes, None);
    }
}
