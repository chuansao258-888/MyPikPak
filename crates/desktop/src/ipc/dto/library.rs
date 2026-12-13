use mypikpak_domain::library::{FacetFilter, FacetValue, LibraryRoot, LibraryWork};
use serde::{Deserialize, Serialize};
use specta::Type;
use specta_typescript::Number;
#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LibrarySessionInput {
    pub expected_session_id: String,
}
#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LibraryRootsImportInput {
    pub expected_session_id: String,
    pub folder_ids: Vec<String>,
    pub content_kind: String,
}
#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LibraryRootRemoveInput {
    pub expected_session_id: String,
    pub root_id: String,
}
#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LibraryRootsContainsInput {
    pub expected_session_id: String,
    pub entry_ids: Vec<String>,
}
#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LibraryWorksPageInput {
    pub expected_session_id: String,
    pub filter: LibraryFacetFilterDto,
    pub sort: String,
    pub cursor: Option<String>,
    pub limit: u32,
}
#[derive(Deserialize, Type, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LibraryFacetFilterDto {
    #[specta(type=Vec<Number>)]
    pub actor_ids: Vec<i64>,
    #[specta(type=Vec<Number>)]
    pub tag_ids: Vec<i64>,
    #[specta(type=Option<Number>)]
    pub series_id: Option<i64>,
    #[specta(type=Option<Number>)]
    pub studio_id: Option<i64>,
    #[specta(type=Option<Number>)]
    pub label_id: Option<i64>,
    pub state: Option<String>,
}
impl From<LibraryFacetFilterDto> for FacetFilter {
    fn from(v: LibraryFacetFilterDto) -> Self {
        Self {
            actor_ids: v.actor_ids,
            tag_ids: v.tag_ids,
            series_id: v.series_id,
            studio_id: v.studio_id,
            label_id: v.label_id,
            state: v.state.and_then(|s| match s.as_str() {
                "unscraped" => Some(mypikpak_domain::library::WorkState::Unscraped),
                "failed" => Some(mypikpak_domain::library::WorkState::Failed),
                _ => None,
            }),
        }
    }
}
#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LibraryFacetsInput {
    pub expected_session_id: String,
    pub filter: LibraryFacetFilterDto,
    pub kind: String,
    pub query: Option<String>,
    pub limit: u32,
}
#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LibrarySetManualCodeInput {
    pub expected_session_id: String,
    pub folder_id: String,
    pub code: Option<String>,
}
#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryRootDto {
    pub root_id: String,
    pub content_kind: String,
    #[specta(type=Number)]
    pub added_at_ms: i64,
}
impl From<LibraryRoot> for LibraryRootDto {
    fn from(v: LibraryRoot) -> Self {
        Self {
            root_id: v.root_id,
            content_kind: "jav".into(),
            added_at_ms: v.added_at_ms,
        }
    }
}
#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryRootsImportDto {
    #[specta(type=Number)]
    pub added: usize,
    #[specta(type=Number)]
    pub merged: usize,
    #[specta(type=Number)]
    pub already_in: usize,
}
#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryWorkDto {
    pub folder_id: String,
    pub root_id: String,
    pub state: String,
    pub visible: bool,
    pub code: Option<String>,
    pub manual_code: Option<String>,
    pub title: Option<String>,
    pub release_date: Option<String>,
    #[specta(type=Number)]
    pub discovered_at_ms: i64,
}
impl From<LibraryWork> for LibraryWorkDto {
    fn from(v: LibraryWork) -> Self {
        Self {
            folder_id: v.folder_id,
            root_id: v.root_id,
            state: format!("{:?}", v.state).to_ascii_lowercase(),
            visible: v.visible,
            code: v.code,
            manual_code: v.manual_code,
            title: v.title,
            release_date: v.release_date,
            discovered_at_ms: v.discovered_at_ms,
        }
    }
}
#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryWorksPageDto {
    pub works: Vec<LibraryWorkDto>,
    pub next_cursor: Option<String>,
    #[specta(type=Number)]
    pub total: u64,
}
#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryFacetValueDto {
    #[specta(type=Number)]
    pub entity_id: i64,
    pub name: String,
    #[specta(type=Number)]
    pub count: u64,
    pub avatar_entry_id: Option<String>,
}
impl From<FacetValue> for LibraryFacetValueDto {
    fn from(v: FacetValue) -> Self {
        Self {
            entity_id: v.entity_id,
            name: v.name,
            count: v.count,
            avatar_entry_id: v.avatar_entry_id,
        }
    }
}

use mypikpak_domain::library::{
    CoverSource, ScrapeCandidate, ScrapeOutcome, ScrapeProgressEvent, WriteOp, WriteOpStep,
    WriteProgressEvent,
};
#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LibraryScrapePreviewInput {
    pub expected_session_id: String,
    pub request_id: String,
    pub folder_ids: Vec<String>,
}
#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LibraryScrapeChooseInput {
    pub expected_session_id: String,
    pub job_id: String,
    pub folder_id: String,
    pub candidate_id: String,
}
#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LibraryScrapeCancelInput {
    pub expected_session_id: String,
    pub job_id: String,
}
#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LibraryScrapeCommitInput {
    pub expected_session_id: String,
    pub job_id: String,
    pub folder_ids: Vec<String>,
    pub overwrite_cover: bool,
}
#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LibraryWriteOpInput {
    pub expected_session_id: String,
    pub op_id: String,
}
#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryPreviewDto {
    pub job_id: String,
}
#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryCommitDto {
    pub op_ids: Vec<String>,
}

// THC-B08: allow-list the preview projection. Metadata, asset locations
// and the resumable write payload never cross the window boundary.
#[derive(Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryCandidateDto {
    candidate_id: String,
    title: String,
    cover: CoverSource,
    tags: u32,
    actors: u32,
    directors: u32,
    fields: Vec<String>,
}
impl From<ScrapeCandidate> for LibraryCandidateDto {
    fn from(c: ScrapeCandidate) -> Self {
        let m = c.diff.additions;
        let fields = [
            ("title", !m.title.is_empty()),
            ("originalTitle", !m.original_title.is_empty()),
            ("releaseDate", !m.release_date.is_empty()),
            ("runtime", m.runtime_min.is_some()),
            ("rating", m.rating.is_some()),
            ("plot", !m.plot.is_empty()),
            ("studio", !m.studio.is_empty()),
            ("label", !m.label.is_empty()),
            ("series", !m.series.is_empty()),
        ]
        .into_iter()
        .filter(|(_, added)| *added)
        .map(|(field, _)| field.to_owned())
        .collect();
        Self {
            candidate_id: c.candidate_id,
            title: c.metadata.title,
            cover: c.cover,
            tags: m.tags.len() as u32,
            actors: m.actors.len() as u32,
            directors: m.directors.len() as u32,
            fields,
        }
    }
}
#[derive(Clone, Serialize, Type)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum LibraryOutcomeDto {
    Matched(LibraryCandidateDto),
    Ambiguous(Vec<LibraryCandidateDto>),
    NotFound,
    Failed(String),
}
#[derive(Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryScrapeProgressDto {
    session_id: String,
    job_id: String,
    folder_id: String,
    outcome: LibraryOutcomeDto,
}
impl From<ScrapeProgressEvent> for LibraryScrapeProgressDto {
    fn from(e: ScrapeProgressEvent) -> Self {
        let outcome = match e.outcome {
            ScrapeOutcome::Matched(c) => LibraryOutcomeDto::Matched((*c).into()),
            ScrapeOutcome::Ambiguous(options) => {
                LibraryOutcomeDto::Ambiguous(options.into_iter().map(Into::into).collect())
            }
            ScrapeOutcome::NotFound => LibraryOutcomeDto::NotFound,
            ScrapeOutcome::Failed(code) => LibraryOutcomeDto::Failed(code),
        };
        Self {
            session_id: e.session_id,
            job_id: e.job_id,
            folder_id: e.folder_id,
            outcome,
        }
    }
}
#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryWriteOpDto {
    op_id: String,
    folder_id: String,
    step: WriteOpStep,
    error: Option<String>,
}
impl From<WriteOp> for LibraryWriteOpDto {
    fn from(o: WriteOp) -> Self {
        Self {
            op_id: o.op_id,
            folder_id: o.folder_id,
            step: o.step,
            error: o.error_code,
        }
    }
}
#[derive(Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryWriteProgressDto {
    session_id: String,
    job_id: String,
    op_id: String,
    folder_id: String,
    step: WriteOpStep,
    error: Option<String>,
}
impl From<WriteProgressEvent> for LibraryWriteProgressDto {
    fn from(e: WriteProgressEvent) -> Self {
        Self {
            session_id: e.session_id,
            job_id: e.job_id,
            op_id: e.op_id,
            folder_id: e.folder_id,
            step: e.step,
            error: e.error_code,
        }
    }
}

#[cfg(test)]
mod scrape_tests {
    use super::*;
    use mypikpak_domain::library::{NfoMetadata, ScrapeDiff, ScrapeSourceKind};

    #[test]
    fn lib_b08_candidate_projection_excludes_asset_urls_and_existing_values() {
        let url = "https://example.invalid/cover";
        let dto = LibraryCandidateDto::from(ScrapeCandidate {
            candidate_id: "one".into(),
            source: ScrapeSourceKind::Dmm,
            cover: CoverSource::DmmOfficialHd,
            metadata: NfoMetadata {
                fanart: url.into(),
                website: url.into(),
                actors: vec!["existing".into()],
                ..Default::default()
            },
            diff: ScrapeDiff {
                additions: NfoMetadata {
                    landscape: url.into(),
                    tags: vec!["new".into()],
                    ..Default::default()
                },
            },
        });
        let json = serde_json::to_value(dto).unwrap();
        assert_eq!(json["tags"], 1);
        assert_eq!(json["actors"], 0);
        assert!(!json.to_string().contains(url));
        assert!(!json.to_string().contains("existing"));
    }
}
