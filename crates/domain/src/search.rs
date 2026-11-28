use serde::{Deserialize, Serialize};
use specta::Type;

use crate::drive::{EntryCategory, EntryKind, SortDirection, SortField};

/// Upper bound for a submitted keyword; registered here because the plan
/// leaves the exact value to implementation (M7-D01, `实施前核验`).
pub const SEARCH_KEYWORD_MAX_CHARS: usize = 128;

/// A submitted, already-trimmed non-empty search keyword.
#[derive(Clone, PartialEq, Eq)]
pub struct SearchKeyword(String);

impl SearchKeyword {
    pub fn parse(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        let length = trimmed.chars().count();
        (!trimmed.is_empty() && length <= SEARCH_KEYWORD_MAX_CHARS)
            .then(|| Self(trimmed.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

// Search keywords never enter logs (M7-D01 / OBS-01): Debug must not echo them.
impl std::fmt::Debug for SearchKeyword {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SearchKeyword([REDACTED])")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum SearchFilter {
    Starred,
    Audio,
    Image,
    Video,
    Folder,
    Shared,
    Uploaded,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum CoverageSource {
    None,
    Local,
    Server,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum CoverageCompleteness {
    None,
    Complete,
    Partial,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum CoverageReason {
    Limit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SearchCoverage {
    pub source: CoverageSource,
    pub completeness: CoverageCompleteness,
    pub reason: Option<CoverageReason>,
}

impl SearchCoverage {
    pub const NOT_BUILT: Self = Self {
        source: CoverageSource::None,
        completeness: CoverageCompleteness::None,
        reason: None,
    };
}

/// Character offsets into the hit's display name; empty when the folded and
/// display lengths diverge (never a misaligned highlight).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TextRange {
    pub start: u32,
    pub end: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DriveEntrySummary {
    pub id: String,
    pub name: String,
    pub kind: EntryKind,
    pub category: EntryCategory,
    pub size_bytes: Option<u64>,
    pub modified_at: Option<String>,
    pub starred: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchHit {
    pub entry: DriveEntrySummary,
    pub matched_ranges: Vec<TextRange>,
    pub location_label: String,
    pub parent_id: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SearchSortSpec {
    pub field: SortField,
    pub direction: SortDirection,
    pub folders_first: bool,
}

impl Default for SearchSortSpec {
    fn default() -> Self {
        Self {
            field: SortField::ModifiedAt,
            direction: SortDirection::Desc,
            folders_first: false,
        }
    }
}

impl SearchSortSpec {
    pub fn is_sql_default(self) -> bool {
        self.field == SortField::ModifiedAt
            && self.direction == SortDirection::Desc
            && !self.folders_first
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct SearchSortKey {
    pub kind: EntryKind,
    pub category: EntryCategory,
    pub name: String,
    pub size_bytes: Option<u64>,
    pub modified_at_ms: Option<i64>,
    pub entry_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchPage {
    pub hits: Vec<SearchHit>,
    pub next_cursor: Option<String>,
    pub coverage: SearchCoverage,
    pub sort_applied: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum SearchIndexPhase {
    NotBuilt,
    Building,
    Active,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchIndexState {
    pub phase: SearchIndexPhase,
    pub generation: Option<i64>,
    pub coverage: SearchCoverage,
    pub scanned_directories: u64,
    pub indexed_entries: u64,
    pub supported_filters: Vec<SearchFilter>,
    pub last_error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchHistoryEntry {
    pub keyword: String,
    pub last_used_at_ms: i64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyword_requires_trimmed_non_empty_input_within_bound() {
        assert_eq!(
            SearchKeyword::parse("  海边  ").map(|k| k.as_str().to_owned()),
            Some("海边".into())
        );
        assert_eq!(SearchKeyword::parse("   "), None);
        assert_eq!(
            SearchKeyword::parse(&"字".repeat(SEARCH_KEYWORD_MAX_CHARS + 1)),
            None
        );
        assert_eq!(
            SearchKeyword::parse(&"字".repeat(SEARCH_KEYWORD_MAX_CHARS))
                .map(|k| k.as_str().chars().count()),
            Some(SEARCH_KEYWORD_MAX_CHARS)
        );
    }

    #[test]
    fn keyword_debug_is_redacted() {
        let keyword = SearchKeyword::parse("secret").unwrap();
        assert_eq!(format!("{keyword:?}"), "SearchKeyword([REDACTED])");
    }

    #[test]
    fn filter_and_coverage_wire_shapes_are_stable() {
        assert_eq!(
            serde_json::to_string(&SearchFilter::Starred).unwrap(),
            "\"starred\""
        );
        assert_eq!(
            serde_json::to_string(&SearchFilter::Uploaded).unwrap(),
            "\"uploaded\""
        );
        assert_eq!(
            serde_json::from_str::<SearchFilter>("\"video\"").unwrap(),
            SearchFilter::Video
        );
        assert!(serde_json::from_str::<SearchFilter>("\"nope\"").is_err());
        let coverage = SearchCoverage {
            source: CoverageSource::Local,
            completeness: CoverageCompleteness::Partial,
            reason: Some(CoverageReason::Limit),
        };
        assert_eq!(
            serde_json::to_string(&coverage).unwrap(),
            "{\"source\":\"local\",\"completeness\":\"partial\",\"reason\":\"limit\"}"
        );
        assert_eq!(
            serde_json::to_string(&SearchCoverage::NOT_BUILT).unwrap(),
            "{\"source\":\"none\",\"completeness\":\"none\",\"reason\":null}"
        );
        assert_eq!(
            serde_json::to_string(&SearchIndexPhase::NotBuilt).unwrap(),
            "\"not_built\""
        );
        assert_eq!(
            serde_json::from_str::<SearchIndexPhase>("\"building\"").unwrap(),
            SearchIndexPhase::Building
        );
    }
}
