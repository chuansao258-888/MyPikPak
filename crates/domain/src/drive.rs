#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(transparent)]
pub struct EntryId(pub String);

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum EntryKind {
    Folder,
    File,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum EntryCategory {
    Folder,
    Video,
    Image,
    Audio,
    Doc,
    Archive,
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LocalPin {
    pub entry_id: String,
    pub parent_id: Option<String>,
    pub name: String,
    pub entry_kind: EntryKind,
    pub category: EntryCategory,
    #[specta(type = f64)]
    pub pinned_at: i64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum FilterCategory {
    #[default]
    All,
    Folder,
    Video,
    File,
}

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type,
)]
#[serde(rename_all = "camelCase")]
pub enum SortField {
    Name,
    #[default]
    ModifiedAt,
    SizeBytes,
}

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type,
)]
#[serde(rename_all = "camelCase")]
pub enum SortDirection {
    Asc,
    #[default]
    Desc,
}

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type,
)]
#[serde(rename_all = "camelCase")]
pub enum ViewType {
    #[default]
    Grid,
    List,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderDisplayMode {
    pub folder_key: String,
    pub sort_field: Option<SortField>,
    pub sort_direction: Option<SortDirection>,
    pub pin_folders_top: Option<bool>,
    pub view_type: Option<ViewType>,
    pub order_setting_global: bool,
    pub view_setting_global: bool,
    pub updated_at_ms: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FolderDisplayModeUpdate {
    pub folder_key: String,
    pub sort_field: Option<SortField>,
    pub sort_direction: Option<SortDirection>,
    pub pin_folders_top: Option<bool>,
    pub view_type: Option<ViewType>,
    pub order_setting_global: Option<bool>,
    pub view_setting_global: Option<bool>,
    pub updated_at_ms: i64,
}

pub fn is_valid_folder_display_key(key: &str) -> bool {
    match key {
        "global" | "search" | "folder:root" | "facet:recent" | "facet:starred" => true,
        _ => key
            .strip_prefix("folder:")
            .is_some_and(|id| !id.trim().is_empty() && id != "root" && !id.contains('\0')),
    }
}

pub fn folder_display_key(parent_id: Option<&EntryId>) -> String {
    match parent_id {
        Some(id) if !id.0.trim().is_empty() => format!("folder:{}", id.0),
        _ => "folder:root".to_owned(),
    }
}

/// True for the scrape staging names written by library cloud-write steps:
/// `.{name}.mpk-{hash12}.tmp`.
// reuse-ignore: domain filename-shape predicate for local scrape staging names; cloud_sha1 resolves a staged file hash by prefix and GCID on disk, unrelated responsibility
pub fn is_internal_staging_name(name: &str) -> bool {
    let Some(body) = name
        .strip_prefix('.')
        .and_then(|rest| rest.strip_suffix(".tmp"))
    else {
        return false;
    };
    let Some((original, hash)) = body.rsplit_once(".mpk-") else {
        return false;
    };
    !original.is_empty() && hash.len() == 12 && hash.bytes().all(|byte| byte.is_ascii_hexdigit())
}

pub fn resolve_folder_sort(
    global: Option<&FolderDisplayMode>,
    folder: Option<&FolderDisplayMode>,
) -> (SortField, SortDirection, bool) {
    let order_global = global.is_some_and(|g| g.order_setting_global);
    let target = if order_global { None } else { folder };
    let sort_field = target
        .and_then(|f| f.sort_field)
        .or_else(|| global.and_then(|g| g.sort_field))
        .unwrap_or(SortField::ModifiedAt);
    let sort_direction = target
        .and_then(|f| f.sort_direction)
        .or_else(|| global.and_then(|g| g.sort_direction))
        .unwrap_or(SortDirection::Desc);
    let pin_folders_top = target
        .and_then(|f| f.pin_folders_top)
        .or_else(|| global.and_then(|g| g.pin_folders_top))
        .unwrap_or(true);
    (sort_field, sort_direction, pin_folders_top)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DriveEntry {
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub id: EntryId,
    pub name: String,
    pub kind: EntryKind,
    pub category: EntryCategory,
    pub size_bytes: Option<u64>,
    /// Provider content identity (GCID); absent on folders or incomplete rows.
    pub content_hash: Option<String>,
    pub modified_at: Option<String>,
    /// Provider `created_time`; retained internally so browse reconciliation
    /// can backfill the local index without an extra per-row request.
    pub created_at: Option<String>,
    pub starred: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum MutationOutcome {
    Succeeded,
    Failed,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct MutationReceiptId(pub String);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BatchItemResult {
    pub entry_id: EntryId,
    pub name: String,
    pub outcome: MutationOutcome,
    pub final_name: Option<String>,
    pub code: Option<String>,
    pub receipt: Option<MutationReceiptId>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FolderCreateOutcome {
    Created(DriveEntry),
    NameConflict { suggested_name: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RenameOutcome {
    Renamed(DriveEntry),
    NameConflict { suggested_name: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DriveListQuery {
    pub parent_id: Option<EntryId>,
    pub cursor: Option<String>,
    pub filter_category: FilterCategory,
    pub sort_field: SortField,
    pub sort_direction: SortDirection,
    pub folders_first: bool,
}

impl Default for DriveListQuery {
    fn default() -> Self {
        Self {
            parent_id: None,
            cursor: None,
            filter_category: FilterCategory::All,
            sort_field: SortField::ModifiedAt,
            sort_direction: SortDirection::Desc,
            folders_first: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DrivePage {
    pub items: Vec<DriveEntry>,
    pub next_cursor: Option<String>,
}

/// Read-only continuous-browse facets (M7-D02); share all file views and gates.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum DriveFacet {
    Recent,
    Starred,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DriveFacetQuery {
    pub facet: DriveFacet,
    pub filter_category: FilterCategory,
    pub sort_field: SortField,
    pub sort_direction: SortDirection,
    pub cursor: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DriveAncestor {
    pub id: Option<EntryId>,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderStats {
    pub folder_count: u64,
    pub file_count: u64,
    pub total_size_bytes: u64,
    pub partial: bool,
}

#[derive(Clone, PartialEq, Eq)]
pub struct DriveEntryDetail {
    pub entry: DriveEntry,
    pub location_path: Vec<DriveAncestor>,
    pub created_at: Option<String>,
    pub folder_stats: Option<FolderStats>,
    pub add_source: Option<String>,
    pub source_link: Option<String>,
}

impl std::fmt::Debug for DriveEntryDetail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DriveEntryDetail")
            .field("entry", &self.entry)
            .field("location_path", &self.location_path)
            .field("created_at", &self.created_at)
            .field("folder_stats", &self.folder_stats)
            .field("add_source", &self.add_source)
            .field(
                "source_link",
                &self.source_link.as_ref().map(|_| "[REDACTED]"),
            )
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn facet_wire_values_are_stable() {
        assert_eq!(
            serde_json::from_str::<DriveFacet>("\"recent\"").unwrap(),
            DriveFacet::Recent
        );
        assert_eq!(
            serde_json::from_str::<DriveFacet>("\"starred\"").unwrap(),
            DriveFacet::Starred
        );
        assert!(serde_json::from_str::<DriveFacet>("\"playback\"").is_err());
        assert!(serde_json::from_str::<DriveFacet>("\"Recent\"").is_err());
    }

    #[test]
    fn internal_staging_name_matches_produced_shape_only() {
        let cases = [
            (".movie.nfo.mpk-aaaaaaaaaaaa.tmp", true),
            (".fanart.jpg.mpk-0123456789ab.tmp", true),
            (".a.mpk-abcdefabcdef.tmp", true),
            (".x.mpk-y.mpk-1234567890ab.tmp", true),
            ("movie.nfo.mpk-aaaaaaaaaaaa.tmp", false),
            (".movie.nfo.mpk-aaaaaaaaaaaa.tmp.txt", false),
            ("a.mpk-x.tmp.txt", false),
            (".movie.nfo.mpk-aaaaaaaaaaa.tmp", false),
            (".movie.nfo.mpk-aaaaaaaaaaaaa.tmp", false),
            (".movie.nfo.mpk-aaaaaaaaaaag.tmp", false),
            (".movie.nfo.mpk-.tmp", false),
            ("..mpk-aaaaaaaaaaaa.tmp", false),
            (".movie.nfo.mpk-aaaaaaaaaaaa", false),
            (".movie.nfo.tmp", false),
            ("", false),
        ];
        for (name, expected) in cases {
            assert_eq!(
                is_internal_staging_name(name),
                expected,
                "is_internal_staging_name({name:?})"
            );
        }
    }
}
