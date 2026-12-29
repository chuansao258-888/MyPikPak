use super::common::{BatchItemResultDto, required_nullable, safe_integer};
use super::drive::DriveEntryDto;
use mypikpak_core::share::ResolvedShare;
use mypikpak_domain::drive::EntryKind;
use mypikpak_domain::error::DomainError;
use mypikpak_domain::share::{
    CreatedShare, ExternalUnavailableReason, ResolveOutcome, ShareExpiration, ShareListPage,
    ShareRecord, ShareSort, ShareStatus, ShareStatusFilter,
};
use serde::{Deserialize, Serialize};
use specta::Type;
use specta_typescript::Number;

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ShareCreateInputDto {
    pub entry_ids: Vec<String>,
    pub expiration: ShareExpiration,
    pub require_password: bool,
    pub request_id: String,
    pub expected_session_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ShareCopyInputDto {
    pub share_url: String,
    #[serde(default)]
    pub passcode: Option<String>,
    pub expected_session_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ShareListInputDto {
    #[serde(default)]
    pub status_filter: ShareStatusFilter,
    #[serde(default)]
    pub sort_key: Option<ShareSort>,
    #[serde(default)]
    pub cursor: Option<String>,
    pub expected_session_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ShareSnapshotInputDto {
    #[serde(default)]
    pub status_filter: ShareStatusFilter,
    #[serde(default)]
    pub sort_key: Option<ShareSort>,
    pub expected_session_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ShareGetInputDto {
    pub share_id: String,
    pub expected_session_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ShareUpdateInputDto {
    pub share_id: String,
    pub expiration: ShareExpiration,
    pub request_id: String,
    pub expected_session_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ShareIssueInputDto {
    pub share_ids: Vec<String>,
    pub expected_session_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ShareRevokeInputDto {
    pub confirmation_token: String,
    pub expected_session_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ShareResolveInputDto {
    pub share_code: String,
    #[serde(default)]
    pub passcode: Option<String>,
    pub expected_session_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ShareBrowseInputDto {
    pub handle: String,
    #[serde(default)]
    pub parent_id: Option<String>,
    #[serde(default)]
    pub cursor: Option<String>,
    pub expected_session_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ShareSaveInputDto {
    pub share_code: String,
    #[serde(default)]
    pub passcode: Option<String>,
    pub item_ids: Vec<String>,
    #[serde(default)]
    pub item_names: Option<Vec<String>>,
    #[serde(deserialize_with = "required_nullable")]
    #[specta(type = Option<String>)]
    pub target_folder_id: Option<String>,
    #[serde(default)]
    pub stay_in_shared: bool,
    pub request_id: String,
    pub expected_session_id: String,
}

#[derive(Clone, Deserialize, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ShareRecordDto {
    id: String,
    name: String,
    status: ShareStatus,
    expiration_display_label: Option<String>,
    /// FB-13 sanitized server `share_status_text`; snapshots written before it
    /// lack this key.
    #[serde(default)]
    status_label: Option<String>,
    created_at: Option<String>,
    modified_at: Option<String>,
    #[specta(type = Option<Number>)]
    size_bytes: Option<u64>,
    #[specta(type = Option<Number>)]
    view_count: Option<u64>,
    #[specta(type = Option<Number>)]
    save_count: Option<u64>,
    #[specta(type = Option<Number>)]
    follower_count: Option<u64>,
    #[specta(type = Option<Number>)]
    file_count: Option<u64>,
    /// STU-B04: snapshots written before SHR-03 `file_kind` lack this key.
    #[serde(default)]
    entry_kind: Option<EntryKind>,
}

impl TryFrom<ShareRecord> for ShareRecordDto {
    type Error = DomainError;

    fn try_from(record: ShareRecord) -> Result<Self, Self::Error> {
        Ok(Self {
            id: record.id.0,
            name: record.name,
            status: record.status,
            expiration_display_label: record.expiration_display_label,
            status_label: record.status_label,
            created_at: record.created_at,
            modified_at: record.modified_at,
            size_bytes: record.size_bytes.map(safe_integer).transpose()?,
            view_count: record.view_count.map(safe_integer).transpose()?,
            save_count: record.save_count.map(safe_integer).transpose()?,
            follower_count: record.follower_count.map(safe_integer).transpose()?,
            file_count: record.file_count.map(safe_integer).transpose()?,
            entry_kind: record.entry_kind,
        })
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ShareDetailDto {
    pub record: ShareRecordDto,
    pub share_url: String,
    pub passcode: Option<String>,
}
impl TryFrom<CreatedShare> for ShareDetailDto {
    type Error = DomainError;
    fn try_from(detail: CreatedShare) -> Result<Self, Self::Error> {
        Ok(Self {
            record: detail.record.try_into()?,
            share_url: detail.share_url,
            passcode: detail.passcode,
        })
    }
}
#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ShareCreatedDto {
    #[serde(flatten)]
    pub detail: ShareDetailDto,
    pub clipboard_copied: bool,
}
#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ShareUpdatedDto {
    pub record: ShareRecordDto,
}

#[derive(Serialize, Type)]
pub struct ShareCopiedDto {
    pub copied: bool,
}

#[derive(Clone, Deserialize, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ShareListPageDto {
    items: Vec<ShareRecordDto>,
    next_cursor: Option<String>,
    counts: Option<ShareListCountsDto>,
}
impl ShareListPageDto {
    /// STU-B04: snapshot cursors are session-local; the silent refresh sets
    /// the live continuation.
    pub(crate) fn into_snapshot(mut self) -> Self {
        self.next_cursor = None;
        self
    }
}
#[derive(Clone, Deserialize, Serialize, Type)]
struct ShareListCountsDto {
    #[specta(type = Number)]
    all: u64,
    #[specta(type = Number)]
    active: u64,
    #[specta(type = Number)]
    expired: u64,
}
impl TryFrom<ShareListPage> for ShareListPageDto {
    type Error = DomainError;
    fn try_from(value: ShareListPage) -> Result<Self, Self::Error> {
        let counts = value
            .counts
            .map(|counts| -> Result<_, DomainError> {
                Ok(ShareListCountsDto {
                    all: safe_integer(counts.all)?,
                    active: safe_integer(counts.active)?,
                    expired: safe_integer(counts.expired)?,
                })
            })
            .transpose()?;
        Ok(Self {
            items: value
                .items
                .into_iter()
                .map(ShareRecordDto::try_from)
                .collect::<Result<_, _>>()?,
            next_cursor: value.next_cursor,
            counts,
        })
    }
}
#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ShareTicketDto {
    pub confirmation_token: String,
    pub share_ids: Vec<String>,
}
#[derive(Serialize, Type)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ShareResolveDto {
    #[serde(rename_all = "camelCase")]
    Ok {
        share_code: String,
        snapshot: ExternalShareSnapshotDto,
    },
    #[serde(rename_all = "camelCase")]
    PasscodeRequired { share_code: String },
    #[serde(rename_all = "camelCase")]
    Unavailable {
        share_code: String,
        reason: ExternalUnavailableReason,
    },
}
#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ExternalShareSnapshotDto {
    pub handle: Option<String>,
    title_label: Option<String>,
    pub items: Vec<DriveEntryDto>,
}
impl TryFrom<ResolvedShare> for ShareResolveDto {
    type Error = DomainError;
    fn try_from(resolved: ResolvedShare) -> Result<Self, Self::Error> {
        let share_code = resolved.share_code;
        Ok(match resolved.outcome {
            ResolveOutcome::Ok(snapshot) => Self::Ok {
                share_code,
                snapshot: ExternalShareSnapshotDto {
                    handle: snapshot.handle,
                    title_label: snapshot.title_label,
                    items: snapshot
                        .items
                        .into_iter()
                        .map(|item| {
                            DriveEntryDto::from_shared_item(
                                item.id,
                                item.name,
                                &item.kind,
                                item.size_bytes,
                            )
                        })
                        .collect::<Result<_, _>>()?,
                },
            },
            ResolveOutcome::PasscodeRequired => Self::PasscodeRequired { share_code },
            ResolveOutcome::Unavailable { reason } => Self::Unavailable { share_code, reason },
        })
    }
}
#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LandedFolderDto {
    pub id: Option<String>,
    pub name: String,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ShareSavedDto {
    pub results: Vec<BatchItemResultDto>,
    pub saved_count: u32,
    pub target_path_label: String,
    pub created_ids: Vec<String>,
    pub landed_folder: Option<LandedFolderDto>,
    pub move_failed: bool,
}

impl From<mypikpak_core::share::SavedShare> for ShareSavedDto {
    // reuse-ignore: IPC form of the finished result; place_saved moves the files and builds that result
    fn from(saved: mypikpak_core::share::SavedShare) -> Self {
        let saved_count = saved
            .results
            .iter()
            .filter(|item| item.outcome == mypikpak_domain::drive::MutationOutcome::Succeeded)
            .count() as u32;
        Self {
            results: super::common::batch_results(saved.results),
            saved_count,
            target_path_label: saved.target_label,
            created_ids: saved.created_ids.into_iter().map(|id| id.0).collect(),
            landed_folder: saved.landed.map(|folder| LandedFolderDto {
                id: folder.id.map(|id| id.0),
                name: folder.name,
            }),
            move_failed: saved.move_failed,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ShareListPageDto, ShareRecordDto};
    use mypikpak_domain::share::{ShareId, ShareListLink, ShareListPage, ShareRecord, ShareStatus};
    use std::collections::HashMap;

    #[test]
    fn lc117_the_command_answers_where_the_files_are() {
        let input: super::ShareSaveInputDto = serde_json::from_str(
            r#"{"shareCode":"demo","itemIds":[],"targetFolderId":null,"requestId":"r","expectedSessionId":"s"}"#,
        )
        .unwrap();
        assert!(!input.stay_in_shared);
        let input: super::ShareSaveInputDto = serde_json::from_str(
            r#"{"shareCode":"demo","itemIds":[],"targetFolderId":null,"stayInShared":true,"requestId":"r","expectedSessionId":"s"}"#,
        )
        .unwrap();
        assert!(input.stay_in_shared);
        let dto = super::ShareSavedDto::from(mypikpak_core::share::SavedShare {
            results: vec![],
            created_ids: vec![mypikpak_domain::drive::EntryId("new".into())],
            landed: Some(mypikpak_core::share::LandedFolder {
                id: Some(mypikpak_domain::drive::EntryId("folder".into())),
                name: "Pack From Shared".into(),
            }),
            move_failed: true,
            target_label: "target".into(),
        });
        let json = serde_json::to_value(dto).unwrap();
        assert_eq!(json["createdIds"][0], "new");
        assert_eq!(json["landedFolder"]["id"], "folder");
        assert_eq!(json["landedFolder"]["name"], "Pack From Shared");
        assert_eq!(json["moveFailed"], true);
    }

    #[test]
    fn share_snapshot_dto_never_serializes_list_links() {
        let mut links = HashMap::new();
        links.insert(
            ShareId("SH1".into()),
            ShareListLink {
                share_url: "https://example.invalid/SH1".into(),
                pass_code: Some("secret-code".into()),
            },
        );
        let page = ShareListPage {
            items: vec![ShareRecord {
                id: ShareId("SH1".into()),
                name: "样例".into(),
                status: ShareStatus::Active,
                expiration_display_label: Some("永久有效".into()),
                status_label: None,
                created_at: None,
                modified_at: None,
                size_bytes: None,
                view_count: None,
                save_count: None,
                follower_count: None,
                file_count: None,
                entry_kind: None,
            }],
            next_cursor: None,
            counts: None,
            links,
        };
        let dto = ShareListPageDto::try_from(page).unwrap();
        let json = serde_json::to_string(&dto).unwrap();
        assert!(!json.contains("share_url"), "{json}");
        assert!(!json.contains("pass_code"), "{json}");
        assert!(!json.contains("secret-code"), "{json}");
        let record = serde_json::to_string(
            &ShareRecordDto::try_from(ShareRecord {
                id: ShareId("SH2".into()),
                name: "样例".into(),
                status: ShareStatus::Deleted,
                expiration_display_label: None,
                status_label: Some("文件已被删除".into()),
                created_at: None,
                modified_at: None,
                size_bytes: None,
                view_count: None,
                save_count: None,
                follower_count: None,
                file_count: None,
                entry_kind: None,
            })
            .unwrap(),
        )
        .unwrap();
        assert!(
            record.contains("\"statusLabel\":\"文件已被删除\""),
            "{record}"
        );
        assert!(
            !record.contains("shareUrl") && !record.contains("passCode"),
            "{record}"
        );
    }
}
