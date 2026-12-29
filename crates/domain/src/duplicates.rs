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
pub struct DuplicateFolder {
    pub id: EntryId,
    pub parent_id: Option<EntryId>,
    pub is_work: bool,
    pub single_file: bool,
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
    pub folders: Vec<DuplicateFolder>,
}

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize, specta::Type,
)]
#[serde(rename_all = "camelCase")]
pub enum KeepRuleKind {
    KeepWork,
    KeepFolder,
    KeepOldest,
    KeepNewest,
    KeepDeepest,
    DeleteRoot,
    DeleteSingle,
    DeleteFolder,
    DeleteCopyName,
}

impl KeepRuleKind {
    pub const fn needs_folder(self) -> bool {
        matches!(self, Self::KeepFolder | Self::DeleteFolder)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct KeepRuleFolder {
    pub id: EntryId,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct KeepRule {
    pub kind: KeepRuleKind,
    #[serde(default)]
    pub folder: Option<KeepRuleFolder>,
}

impl KeepRule {
    pub const fn plain(kind: KeepRuleKind) -> Self {
        Self { kind, folder: None }
    }

    pub fn in_folder(kind: KeepRuleKind, id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            kind,
            folder: Some(KeepRuleFolder {
                id: EntryId(id.into()),
                name: name.into(),
            }),
        }
    }
}

/// Default order when an account has no saved list (LC-110 R3).
pub fn default_keep_rules() -> Vec<KeepRule> {
    vec![
        KeepRule::plain(KeepRuleKind::KeepWork),
        KeepRule::plain(KeepRuleKind::DeleteRoot),
        KeepRule::plain(KeepRuleKind::DeleteSingle),
        KeepRule::plain(KeepRuleKind::DeleteCopyName),
    ]
}
