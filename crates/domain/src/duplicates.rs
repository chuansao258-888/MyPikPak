use crate::drive::{EntryCategory, EntryId};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DuplicateScope {
    All,
    Folder { id: EntryId, recursive: bool },
    Entries(Vec<EntryId>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DuplicateQuery {
    pub scope: DuplicateScope,
    pub categories: Vec<EntryCategory>,
    pub min_size_bytes: u64,
}

impl DuplicateQuery {
    pub const DEFAULT_MIN_SIZE_BYTES: u64 = 1024 * 1024;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DuplicateEntry {
    pub id: EntryId,
    pub parent_id: Option<EntryId>,
    pub name: String,
    pub parent_path: String,
    pub modified_at_ms: Option<i64>,
    pub created_at_ms: Option<i64>,
    pub starred: bool,
    pub in_collections: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DuplicateGroup {
    pub content_hash: String,
    pub size_bytes: u64,
    pub entries: Vec<DuplicateEntry>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DuplicateCoverage {
    pub files: u64,
    pub files_with_hash: u64,
    pub building: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DuplicateResult {
    pub generation: Option<i64>,
    pub coverage: DuplicateCoverage,
    pub groups: Vec<DuplicateGroup>,
}
