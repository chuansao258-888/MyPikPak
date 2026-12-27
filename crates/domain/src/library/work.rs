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
    /// Encoded `CodeKind` for `code` (SCRX R6); recomputed by discovery for
    /// rows that predate the column. `None` on display projections.
    pub code_kind: Option<String>,
    pub manual_code: Option<String>,
    pub title: Option<String>,
    /// Name of the work folder in the active search-index generation (LC-14),
    /// never stored; `None` outside page reads and while the index lacks it.
    pub folder_name: Option<String>,
    pub release_date: Option<String>,
    pub discovered_at_ms: i64,
    /// Parent folder recorded at the last discovery/sync (LIB-B02 missing rule).
    pub last_parent_id: Option<String>,
    /// `nfo_entry_id` is set on the stored row (return-from-missing derivation).
    pub has_nfo: bool,
    /// `scraped_at` or `source` is set on the stored row (return-from-missing derivation).
    pub has_scraped_metadata: bool,
    /// Derived live from the active search-index generation (LIB2-5), never stored.
    pub has_subtitle: bool,
    /// Subtitle files in the work folder for `has_subtitle`; 0 outside page reads.
    pub subtitle_count: u32,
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
    pub query: Option<String>,
    pub actor_ids: Vec<i64>,
    pub tag_ids: Vec<i64>,
    pub director_ids: Vec<i64>,
    pub series_id: Option<i64>,
    pub studio_id: Option<i64>,
    pub label_id: Option<i64>,
    pub state: Option<WorkState>,
    /// LIB2-5: `Some(true)` keeps works whose folder holds a subtitle file,
    /// `Some(false)` keeps the rest; `None` does not filter.
    pub subtitle: Option<bool>,
}
