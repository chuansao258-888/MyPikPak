#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TagGroup {
    Theme,
    Character,
    Costume,
    Body,
    Act,
    Play,
    Kind,
    Medium,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntityKind {
    Actor,
    Series,
    Studio,
    Label,
    Director,
    Tag,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entity {
    pub entity_id: i64,
    pub kind: EntityKind,
    pub name: String,
    pub count: u64,
    pub avatar_entry_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FacetValue {
    pub entity_id: i64,
    pub name: String,
    pub count: u64,
    pub avatar_entry_id: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntitySort {
    Count,
    Name,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntityPageItem {
    pub entity_id: i64,
    pub kind: EntityKind,
    pub name: String,
    pub count: u64,
    pub avatar_entry_id: Option<String>,
    /// APH-R1: `checked_at` of a stored `ok` actor photo (actors only).
    pub photo_at: Option<i64>,
    /// Up to three most recently added works (series, studio and label cards).
    pub recent_folder_ids: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntityPage {
    pub items: Vec<EntityPageItem>,
    pub next_cursor: Option<String>,
    /// L28: only the first page (`cursor` absent) counts; later pages carry `None`.
    pub total: Option<u64>,
    /// APH-R3: missing-photo actor count on the first actor page without a query.
    pub missing_photos: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntityRef {
    pub entity_id: i64,
    pub name: String,
    pub avatar_entry_id: Option<String>,
    /// APH-R1: `checked_at` of a stored `ok` actor photo (actors only).
    pub photo_at: Option<i64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorkDetail {
    pub folder_id: String,
    pub code: Option<String>,
    pub manual_code: Option<String>,
    pub title: Option<String>,
    pub original_title: Option<String>,
    pub release_date: Option<String>,
    pub runtime_min: Option<u32>,
    pub rating: Option<f64>,
    pub plot: Option<String>,
    pub source: Option<String>,
    pub state: super::WorkState,
    pub actors: Vec<EntityRef>,
    pub directors: Vec<EntityRef>,
    pub tags: Vec<EntityRef>,
    pub series: Option<EntityRef>,
    pub studio: Option<EntityRef>,
    pub label: Option<EntityRef>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TagCount {
    pub entity_id: i64,
    pub name: String,
    pub work_count: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TagEditResult {
    pub tags: Vec<TagCount>,
    pub op_ids: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TagMergeRequired {
    pub target_entity_id: i64,
    pub target_name: String,
    pub target_work_count: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TagRenameResult {
    Renamed {
        affected_works: u64,
        op_ids: Vec<String>,
    },
    Merged {
        target_entity_id: i64,
        target_name: String,
        affected_works: u64,
        op_ids: Vec<String>,
    },
    MergeRequired(TagMergeRequired),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TagDeleteResult {
    pub affected_works: u64,
    pub op_ids: Vec<String>,
}
