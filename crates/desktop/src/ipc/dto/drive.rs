use std::collections::HashMap;

use super::common::{BatchItemResultDto, required_nullable, safe_integer};
use mypikpak_core::search::FolderPreviewItem;
use mypikpak_domain::drive::{
    DriveAncestor, DriveEntry, DriveEntryDetail, DriveFacet, DriveFacetQuery, DriveListQuery,
    DrivePage, EntryCategory, EntryId, EntryKind, FilterCategory, FolderCreateOutcome,
    FolderDisplayMode, FolderStats, RenameOutcome, SortDirection, SortField, ViewType,
};
use mypikpak_domain::error::DomainError;
use serde::{Deserialize, Serialize};
use specta::Type;

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DriveForceSyncInputDto {
    pub expected_session_id: String,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DriveApplyDefaultPinsDto {
    pub changed: bool,
    pub pending: bool,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DriveSubscribeChangesInputDto {
    pub expected_session_id: String,
}

#[derive(Clone, Copy, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum DriveFacetChangeDto {
    Recent,
    Starred,
}

impl From<DriveFacet> for DriveFacetChangeDto {
    fn from(value: DriveFacet) -> Self {
        match value {
            DriveFacet::Recent => Self::Recent,
            DriveFacet::Starred => Self::Starred,
        }
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DriveChangeDto {
    pub account_scope: String,
    pub parents: Vec<Option<String>>,
    pub facets: Vec<DriveFacetChangeDto>,
}

impl From<mypikpak_core::search::DriveChange> for DriveChangeDto {
    fn from(value: mypikpak_core::search::DriveChange) -> Self {
        Self {
            account_scope: value.account_scope,
            parents: value
                .parents
                .into_iter()
                .map(|parent| parent.map(|id| id.0))
                .collect(),
            facets: value
                .facets
                .into_iter()
                .map(DriveFacetChangeDto::from)
                .collect(),
        }
    }
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DriveDisplayListInputDto {
    pub expected_session_id: String,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct FolderDisplayModeDto {
    pub folder_key: String,
    pub sort_field: Option<SortField>,
    pub sort_direction: Option<SortDirection>,
    pub pin_folders_top: Option<bool>,
    pub view_type: Option<ViewType>,
    pub order_setting_global: bool,
    pub view_setting_global: bool,
    #[specta(type = Number)]
    pub updated_at_ms: u64,
}

impl TryFrom<FolderDisplayMode> for FolderDisplayModeDto {
    type Error = DomainError;

    fn try_from(value: FolderDisplayMode) -> Result<Self, Self::Error> {
        Ok(Self {
            folder_key: value.folder_key,
            sort_field: value.sort_field,
            sort_direction: value.sort_direction,
            pin_folders_top: value.pin_folders_top,
            view_type: value.view_type,
            order_setting_global: value.order_setting_global,
            view_setting_global: value.view_setting_global,
            updated_at_ms: safe_integer(u64::try_from(value.updated_at_ms.max(0)).unwrap_or(0))?,
        })
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DriveDisplayListOutputDto {
    pub entries: Vec<FolderDisplayModeDto>,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DriveDisplaySetInputDto {
    pub expected_session_id: String,
    pub folder_key: String,
    #[serde(default)]
    pub sort_field: Option<SortField>,
    #[serde(default)]
    pub sort_direction: Option<SortDirection>,
    #[serde(default)]
    pub pin_folders_top: Option<bool>,
    #[serde(default)]
    pub view_type: Option<ViewType>,
    #[serde(default)]
    pub order_setting_global: Option<bool>,
    #[serde(default)]
    pub view_setting_global: Option<bool>,
}
use specta_typescript::Number;

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DriveListInputDto {
    #[serde(deserialize_with = "required_nullable")]
    #[specta(type = Option<String>)]
    parent_id: Option<String>,
    #[serde(default)]
    pub cursor: Option<String>,
    #[serde(default)]
    filter_category: Option<FilterCategory>,
    #[serde(default)]
    sort_field: Option<SortField>,
    #[serde(default)]
    sort_direction: Option<SortDirection>,
    #[serde(default)]
    folders_first: Option<bool>,
    pub expected_session_id: String,
    #[serde(default)]
    pub local_only: bool,
}

impl From<DriveListInputDto> for DriveListQuery {
    fn from(value: DriveListInputDto) -> Self {
        Self {
            parent_id: value.parent_id.map(EntryId),
            cursor: value.cursor,
            filter_category: value.filter_category.unwrap_or_default(),
            sort_field: value.sort_field.unwrap_or_default(),
            sort_direction: value.sort_direction.unwrap_or_default(),
            folders_first: value.folders_first.unwrap_or(true),
        }
    }
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DriveGetInputDto {
    pub entry_id: String,
    pub expected_session_id: String,
    /// Local-mirror read for folder-open breadcrumbs; skips the remote detail fill.
    #[serde(default)]
    pub local_only: bool,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DriveFolderPreviewsInputDto {
    pub expected_session_id: String,
    pub folder_ids: Vec<String>,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DrivePreviewChildDto {
    pub id: String,
    pub category: EntryCategory,
    pub modified_at: Option<String>,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DriveThumbnailRequestItemDto {
    pub entry_id: String,
    #[serde(default)]
    pub modified_at: Option<String>,
    /// THC-S14 (PR-8): the renderer's single retry after an `img.onerror`.
    /// The entry skips the direct path and the host reports the link it
    /// issued for it as dead.
    #[serde(default)]
    pub retry: Option<bool>,
    /// THC-S16: a late second ask for a grid tile still on a handle that has
    /// not loaded. Only a Direct answer gets a DTO entry; a non-Direct answer
    /// gets no entry, no new handle and no prepare (the UI treats a missing
    /// entry as "keep"). Never feeds the breaker, never reports a dead link.
    #[serde(default)]
    pub upgrade: Option<bool>,
}

/// COL-3g-4: an explicit non-grid rendition for `drive_thumbnail_handles`.
#[derive(Deserialize, Type)]
#[serde(rename_all = "lowercase")]
pub enum DriveThumbnailSizeDto {
    Large,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DriveThumbnailHandlesInputDto {
    pub expected_session_id: String,
    pub entries: Vec<DriveThumbnailRequestItemDto>,
    /// Omitted means the grid rendition. Size is part of every cache key.
    #[serde(default)]
    pub size: Option<DriveThumbnailSizeDto>,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DriveThumbnailHandleDto {
    pub entry_id: String,
    pub url: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DriveCancelThumbnailsInputDto {
    pub expected_session_id: String,
    pub entry_ids: Vec<String>,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DriveEntryDto {
    width: Option<u32>,
    height: Option<u32>,
    pub id: String,
    name: String,
    pub kind: EntryKind,
    category: EntryCategory,
    #[specta(type = Option<Number>)]
    size_bytes: Option<u64>,
    modified_at: Option<String>,
    starred: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub preview_children: Vec<DrivePreviewChildDto>,
}

impl DriveEntryDto {
    /// LC-116: maps a first-level shared snapshot item into the same row shape
    /// returned by `share_browse` and `drive_list`, so the page and thumbnails
    /// share one contract.
    pub fn from_shared_item(
        id: String,
        name: String,
        kind: &str,
        size_bytes: Option<u64>,
    ) -> Result<Self, DomainError> {
        let entry_kind = if kind == "folder" || kind == "drive#folder" {
            EntryKind::Folder
        } else {
            EntryKind::File
        };
        let category = if entry_kind == EntryKind::Folder {
            EntryCategory::Folder
        } else {
            shared_item_category(&name)
        };
        Ok(Self {
            width: None,
            height: None,
            id,
            name,
            kind: entry_kind,
            category,
            size_bytes: size_bytes.map(safe_integer).transpose()?,
            modified_at: None,
            starred: false,
            preview_children: Vec::new(),
        })
    }
}

// reuse-ignore: maps shared file extension to EntryCategory; uses_large_thumbnail_for_view decides thumbnail size
fn shared_item_category(name: &str) -> EntryCategory {
    let Some((_, ext)) = name.rsplit_once('.') else {
        return EntryCategory::Other;
    };
    match ext.to_ascii_lowercase().as_str() {
        "mp4" | "mkv" | "avi" | "mov" | "wmv" | "flv" | "webm" | "m4v" | "ts" | "m2ts" | "mpg"
        | "mpeg" | "3gp" => EntryCategory::Video,
        "jpg" | "jpeg" | "png" | "gif" | "webp" | "bmp" | "svg" | "heic" | "heif" | "avif"
        | "tif" | "tiff" => EntryCategory::Image,
        "mp3" | "flac" | "wav" | "aac" | "ogg" | "opus" | "m4a" | "wma" => EntryCategory::Audio,
        "zip" | "rar" | "7z" | "tar" | "gz" | "bz2" | "xz" | "zst" => EntryCategory::Archive,
        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "txt" | "md" | "csv"
        | "json" | "xml" | "html" | "srt" | "ass" | "vtt" | "nfo" | "log" | "epub" => {
            EntryCategory::Doc
        }
        _ => EntryCategory::Other,
    }
}

impl TryFrom<DriveEntry> for DriveEntryDto {
    type Error = DomainError;

    fn try_from(entry: DriveEntry) -> Result<Self, Self::Error> {
        Ok(Self {
            width: entry.width,
            height: entry.height,
            id: entry.id.0,
            name: entry.name,
            kind: entry.kind,
            category: entry.category,
            size_bytes: entry.size_bytes.map(safe_integer).transpose()?,
            modified_at: entry.modified_at,
            starred: entry.starred,
            preview_children: Vec::new(),
        })
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DrivePageDto {
    pub items: Vec<DriveEntryDto>,
    next_cursor: Option<String>,
}

impl DrivePageDto {
    pub fn apply_folder_previews(&mut self, previews: &HashMap<String, Vec<FolderPreviewItem>>) {
        for item in &mut self.items {
            if item.kind == EntryKind::Folder
                && let Some(children) = previews.get(&item.id)
            {
                item.preview_children = children
                    .iter()
                    .map(|child| DrivePreviewChildDto {
                        id: child.entry_id.clone(),
                        category: child.category,
                        modified_at: child.modified_at.clone(),
                    })
                    .collect();
            }
        }
    }
}

impl TryFrom<DrivePage> for DrivePageDto {
    type Error = DomainError;

    fn try_from(page: DrivePage) -> Result<Self, Self::Error> {
        Ok(Self {
            items: page
                .items
                .into_iter()
                .map(DriveEntryDto::try_from)
                .collect::<Result<_, _>>()?,
            next_cursor: page.next_cursor,
        })
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
struct DriveAncestorDto {
    id: Option<String>,
    name: String,
}

impl From<DriveAncestor> for DriveAncestorDto {
    fn from(value: DriveAncestor) -> Self {
        Self {
            id: value.id.map(|id| id.0),
            name: value.name,
        }
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
struct FolderStatsDto {
    #[specta(type = Number)]
    folder_count: u64,
    #[specta(type = Number)]
    file_count: u64,
    #[specta(type = Number)]
    total_size_bytes: u64,
    partial: bool,
}

impl TryFrom<FolderStats> for FolderStatsDto {
    type Error = DomainError;

    fn try_from(stats: FolderStats) -> Result<Self, Self::Error> {
        Ok(Self {
            folder_count: safe_integer(stats.folder_count)?,
            file_count: safe_integer(stats.file_count)?,
            total_size_bytes: safe_integer(stats.total_size_bytes)?,
            partial: stats.partial,
        })
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DriveEntryDetailDto {
    #[serde(flatten)]
    entry: DriveEntryDto,
    location_path: Vec<DriveAncestorDto>,
    created_at: Option<String>,
    folder_stats: Option<FolderStatsDto>,
    add_source: Option<String>,
    source_link: Option<String>,
}

impl TryFrom<DriveEntryDetail> for DriveEntryDetailDto {
    type Error = DomainError;

    fn try_from(detail: DriveEntryDetail) -> Result<Self, Self::Error> {
        Ok(Self {
            entry: detail.entry.try_into()?,
            location_path: detail
                .location_path
                .into_iter()
                .map(DriveAncestorDto::from)
                .collect(),
            created_at: detail.created_at,
            folder_stats: detail
                .folder_stats
                .map(FolderStatsDto::try_from)
                .transpose()?,
            add_source: detail.add_source,
            source_link: detail.source_link,
        })
    }
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DriveCreateFolderInputDto {
    #[serde(deserialize_with = "required_nullable")]
    #[specta(type = Option<String>)]
    pub(crate) parent_id: Option<String>,
    pub name: String,
    pub expected_session_id: String,
    pub request_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DriveRenameInputDto {
    pub entry_id: String,
    pub new_name: String,
    pub expected_session_id: String,
    pub request_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DriveSetStarredInputDto {
    pub entry_ids: Vec<String>,
    pub starred: bool,
    pub expected_session_id: String,
    pub request_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DriveListFoldersInputDto {
    #[serde(deserialize_with = "required_nullable")]
    #[specta(type = Option<String>)]
    pub(crate) parent_id: Option<String>,
    #[serde(default)]
    pub cursor: Option<String>,
    pub expected_session_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DriveBatchInputDto {
    pub entry_ids: Vec<String>,
    #[serde(deserialize_with = "required_nullable")]
    #[specta(type = Option<String>)]
    pub(crate) target_folder_id: Option<String>,
    pub expected_session_id: String,
    pub request_id: String,
}

#[derive(Serialize, Type)]
#[serde(
    tag = "status",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum CreateFolderResultDto {
    Created { entry: DriveEntryDto },
    NameConflict { suggested_name: String },
}

impl TryFrom<FolderCreateOutcome> for CreateFolderResultDto {
    type Error = DomainError;

    fn try_from(value: FolderCreateOutcome) -> Result<Self, Self::Error> {
        Ok(match value {
            FolderCreateOutcome::Created(entry) => Self::Created {
                entry: entry.try_into()?,
            },
            FolderCreateOutcome::NameConflict { suggested_name } => {
                Self::NameConflict { suggested_name }
            }
        })
    }
}

#[derive(Serialize, Type)]
#[serde(
    tag = "status",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum RenameResultDto {
    Renamed { entry: DriveEntryDto },
    NameConflict { suggested_name: String },
}

impl TryFrom<RenameOutcome> for RenameResultDto {
    type Error = DomainError;

    fn try_from(value: RenameOutcome) -> Result<Self, Self::Error> {
        Ok(match value {
            RenameOutcome::Renamed(entry) => Self::Renamed {
                entry: entry.try_into()?,
            },
            RenameOutcome::NameConflict { suggested_name } => Self::NameConflict { suggested_name },
        })
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DriveFoldersDto {
    items: Vec<DriveEntryDto>,
    next_cursor: Option<String>,
}

impl TryFrom<DrivePage> for DriveFoldersDto {
    type Error = DomainError;

    fn try_from(page: DrivePage) -> Result<Self, Self::Error> {
        Ok(Self {
            items: page
                .items
                .into_iter()
                .map(DriveEntryDto::try_from)
                .collect::<Result<_, _>>()?,
            next_cursor: page.next_cursor,
        })
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DriveBatchResultDto {
    pub results: Vec<BatchItemResultDto>,
    pub target_label: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DriveListFacetInputDto {
    pub facet: DriveFacet,
    #[serde(default)]
    filter_category: Option<FilterCategory>,
    #[serde(default)]
    sort_field: Option<SortField>,
    #[serde(default)]
    sort_direction: Option<SortDirection>,
    #[serde(default)]
    pub cursor: Option<String>,
    pub expected_session_id: String,
    #[serde(default)]
    pub local_only: bool,
}

impl From<DriveListFacetInputDto> for DriveFacetQuery {
    fn from(value: DriveListFacetInputDto) -> Self {
        Self {
            facet: value.facet,
            filter_category: value.filter_category.unwrap_or_default(),
            sort_field: value.sort_field.unwrap_or_default(),
            sort_direction: value.sort_direction.unwrap_or_default(),
            cursor: value.cursor,
        }
    }
}
