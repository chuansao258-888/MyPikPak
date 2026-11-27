#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(transparent)]
pub struct EntryId(pub String);

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum EntryKind {
    Folder,
    File,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, specta::Type)]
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum FilterCategory {
    #[default]
    All,
    Folder,
    Video,
    File,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum SortField {
    Name,
    #[default]
    ModifiedAt,
    SizeBytes,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum SortDirection {
    Asc,
    #[default]
    Desc,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DriveEntry {
    pub id: EntryId,
    pub name: String,
    pub kind: EntryKind,
    pub category: EntryCategory,
    pub size_bytes: Option<u64>,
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
}
