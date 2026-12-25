use super::common::safe_integer;
use mypikpak_domain::drive::{EntryCategory, EntryKind};
use mypikpak_domain::error::DomainError;
use mypikpak_domain::search::{
    CoverageCompleteness, CoverageReason, CoverageSource, SearchFilter, SearchHit,
    SearchIndexPhase, SearchIndexState,
};
use serde::{Deserialize, Serialize};
use specta::Type;
use specta_typescript::Number;

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SearchQueryInputDto {
    pub keyword: String,
    #[serde(default)]
    pub filter: Option<SearchFilter>,
    #[serde(default)]
    pub cursor: Option<String>,
    pub expected_session_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SearchHistoryRemoveInputDto {
    pub keyword: String,
    pub expected_session_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SearchSessionInputDto {
    pub expected_session_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SearchSiblingNamesInputDto {
    pub expected_session_id: String,
    pub entry_ids: Vec<String>,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SearchSiblingNamesDto {
    pub entry_id: String,
    pub parent_id: Option<String>,
    pub sibling_names: Vec<String>,
}

impl From<mypikpak_core::search::SiblingNames> for SearchSiblingNamesDto {
    fn from(value: mypikpak_core::search::SiblingNames) -> Self {
        Self {
            entry_id: value.entry_id,
            parent_id: value.parent_id,
            sibling_names: value.sibling_names,
        }
    }
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SearchNamesTakenInputDto {
    pub expected_session_id: String,
    #[serde(default)]
    pub parent_id: Option<String>,
    #[serde(default)]
    pub rename_entry_id: Option<String>,
    pub items: Vec<SearchNamesTakenItemDto>,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SearchNamesTakenItemDto {
    pub name: String,
    pub kind: EntryKind,
}

impl From<SearchNamesTakenItemDto> for mypikpak_core::search::NameCheckItem {
    fn from(value: SearchNamesTakenItemDto) -> Self {
        Self {
            name: value.name,
            kind: value.kind,
        }
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SearchNamesTakenEntryDto {
    pub taken: bool,
    pub taken_by: Option<String>,
    pub suggested_name: Option<String>,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SearchNamesTakenResultDto {
    pub parent_id: Option<String>,
    pub items: Vec<SearchNamesTakenEntryDto>,
}

impl From<mypikpak_core::search::NamesTakenResult> for SearchNamesTakenResultDto {
    fn from(value: mypikpak_core::search::NamesTakenResult) -> Self {
        Self {
            parent_id: value.parent_id,
            items: value
                .items
                .into_iter()
                .map(|item| SearchNamesTakenEntryDto {
                    taken: item.taken,
                    taken_by: item.taken_by,
                    suggested_name: item.suggested_name,
                })
                .collect(),
        }
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SearchCoverageDto {
    pub source: CoverageSource,
    pub completeness: CoverageCompleteness,
    pub reason: Option<CoverageReason>,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
struct TextRangeDto {
    #[specta(type = Number)]
    start: u32,
    #[specta(type = Number)]
    end: u32,
}

impl From<mypikpak_domain::search::TextRange> for TextRangeDto {
    fn from(value: mypikpak_domain::search::TextRange) -> Self {
        Self {
            start: value.start,
            end: value.end,
        }
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SearchHitDto {
    id: String,
    name: String,
    kind: EntryKind,
    category: EntryCategory,
    #[specta(type = Option<Number>)]
    size_bytes: Option<u64>,
    modified_at: Option<String>,
    starred: bool,
    parent_id: Option<String>,
    location_label: String,
    ancestor_ids: Vec<String>,
    matched_ranges: Vec<TextRangeDto>,
}

impl TryFrom<SearchHit> for SearchHitDto {
    type Error = DomainError;

    fn try_from(hit: SearchHit) -> Result<Self, Self::Error> {
        Ok(Self {
            id: hit.entry.id,
            name: hit.entry.name,
            kind: hit.entry.kind,
            category: hit.entry.category,
            size_bytes: hit.entry.size_bytes.map(safe_integer).transpose()?,
            modified_at: hit.entry.modified_at,
            starred: hit.entry.starred,
            parent_id: hit.parent_id,
            location_label: hit.location_label,
            ancestor_ids: hit.ancestor_ids,
            matched_ranges: hit
                .matched_ranges
                .into_iter()
                .map(TextRangeDto::from)
                .collect(),
        })
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SearchPageDto {
    items: Vec<SearchHitDto>,
    next_cursor: Option<String>,
    coverage: SearchCoverageDto,
    sort_applied: bool,
}

impl TryFrom<mypikpak_domain::search::SearchPage> for SearchPageDto {
    type Error = DomainError;

    fn try_from(page: mypikpak_domain::search::SearchPage) -> Result<Self, Self::Error> {
        Ok(Self {
            items: page
                .hits
                .into_iter()
                .map(SearchHitDto::try_from)
                .collect::<Result<_, _>>()?,
            next_cursor: page.next_cursor,
            coverage: SearchCoverageDto {
                source: page.coverage.source,
                completeness: page.coverage.completeness,
                reason: page.coverage.reason,
            },
            sort_applied: page.sort_applied,
        })
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SearchIndexStatusDto {
    phase: SearchIndexPhase,
    #[specta(type = Option<Number>)]
    generation: Option<i64>,
    coverage: SearchCoverageDto,
    #[specta(type = Number)]
    scanned_directories: u64,
    #[specta(type = Number)]
    indexed_entries: u64,
    supported_filters: Vec<SearchFilter>,
    last_error: Option<String>,
}

impl From<SearchIndexState> for SearchIndexStatusDto {
    fn from(state: SearchIndexState) -> Self {
        Self {
            phase: state.phase,
            generation: state.generation,
            coverage: SearchCoverageDto {
                source: state.coverage.source,
                completeness: state.coverage.completeness,
                reason: state.coverage.reason,
            },
            scanned_directories: state.scanned_directories,
            indexed_entries: state.indexed_entries,
            supported_filters: state.supported_filters,
            last_error: state.last_error,
        }
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SearchKeywordsDto {
    pub keywords: Vec<String>,
}
