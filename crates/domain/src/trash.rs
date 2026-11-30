use crate::drive::{
    BatchItemResult, EntryCategory, EntryId, EntryKind, FilterCategory, SortDirection,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrashEntry {
    pub id: EntryId,
    pub name: String,
    pub kind: EntryKind,
    pub category: EntryCategory,
    pub size_bytes: Option<u64>,
    pub deleted_at: Option<String>,
    pub original_parent_id: Option<EntryId>,
    pub original_path_label: String,
    pub retention_label: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrashListQuery {
    pub cursor: Option<String>,
    pub filter_category: FilterCategory,
    pub sort_direction: SortDirection,
    /// TRH-B02: page-1 reads triggered by the TRH-B01 activation refresh or the
    /// refresh button rediscover the count instead of trusting the cached one.
    /// Never bound into cursor chains.
    pub rediscover: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrashPage {
    pub items: Vec<TrashEntry>,
    pub next_cursor: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RestoreOutcome {
    Restored(Vec<BatchItemResult>),
    OriginalParentMissing {
        missing_ids: Vec<EntryId>,
        original_path_label: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmptyOutcome {
    /// PV-13: providers whose empty response carries no count report `None`;
    /// core fills the just-verified scope count for the user-visible result.
    pub deleted_total_count: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrashScope {
    pub discovered_total_count: u64,
    pub scope_epoch: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConfirmationScope {
    DeleteSelected {
        target_ids: Vec<EntryId>,
    },
    EmptyAll {
        discovered_total_count: u64,
        scope_epoch: u64,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfirmationTicket {
    pub token: String,
    pub scope_binding: ConfirmationScope,
}
