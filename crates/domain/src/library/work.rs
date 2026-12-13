#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContentKind {
    Jav,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkState {
    Unscraped,
    NoCode,
    Scraped,
    Nfo,
    NfoInvalid,
    Failed,
    Missing,
    Outside,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibraryRoot {
    pub root_id: String,
    pub content_kind: ContentKind,
    pub added_at_ms: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LibraryWork {
    pub folder_id: String,
    pub root_id: String,
    pub state: WorkState,
    pub visible: bool,
    pub code: Option<String>,
    pub manual_code: Option<String>,
    pub title: Option<String>,
    pub release_date: Option<String>,
    pub discovered_at_ms: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkSort {
    Added,
    ReleaseDate,
    Code,
    Title,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FacetFilter {
    pub actor_ids: Vec<i64>,
    pub tag_ids: Vec<i64>,
    pub series_id: Option<i64>,
    pub studio_id: Option<i64>,
    pub label_id: Option<i64>,
    pub state: Option<WorkState>,
}
