mod organize;
use mypikpak_core::library::tag_names::tag_group;
use mypikpak_domain::library::{
    EntityPage, EntityRef, FacetFilter, FacetValue, LibraryRoot, LibraryWork, TagCount,
    TagDeleteResult, TagEditResult, TagGroup, TagRenameResult, WorkDetail,
};
pub use organize::*;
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
pub struct LibraryRootsMergeCountInput {
    pub expected_session_id: String,
    pub folder_ids: Vec<String>,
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
    #[serde(default)]
    pub query: String,
    #[specta(type=Vec<Number>)]
    pub actor_ids: Vec<i64>,
    #[specta(type=Vec<Number>)]
    pub tag_ids: Vec<i64>,
    #[serde(default)]
    #[specta(type=Vec<Number>)]
    pub director_ids: Vec<i64>,
    #[specta(type=Option<Number>)]
    pub series_id: Option<i64>,
    #[specta(type=Option<Number>)]
    pub studio_id: Option<i64>,
    #[specta(type=Option<Number>)]
    pub label_id: Option<i64>,
    pub state: Option<String>,
    /// LIB2-5: Some(true) keeps works with a subtitle file, Some(false) the rest.
    pub subtitle: Option<bool>,
}
impl From<LibraryFacetFilterDto> for FacetFilter {
    fn from(v: LibraryFacetFilterDto) -> Self {
        let query: String = v.query.trim().chars().take(100).collect();
        Self {
            query: (!query.is_empty()).then_some(query),
            actor_ids: v.actor_ids,
            tag_ids: v.tag_ids,
            director_ids: v.director_ids,
            series_id: v.series_id,
            studio_id: v.studio_id,
            label_id: v.label_id,
            state: v.state.and_then(|s| match s.as_str() {
                "unscraped" => Some(mypikpak_domain::library::WorkState::Unscraped),
                "failed" => Some(mypikpak_domain::library::WorkState::Failed),
                _ => None,
            }),
            subtitle: v.subtitle,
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
    /// LC-14: `null` while the local index has no row for the folder.
    pub folder_name: Option<String>,
    pub release_date: Option<String>,
    #[specta(type=Number)]
    pub discovered_at_ms: i64,
    pub has_subtitle: bool,
    pub subtitle_count: u32,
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
            folder_name: v.folder_name,
            release_date: v.release_date,
            discovered_at_ms: v.discovered_at_ms,
            has_subtitle: v.has_subtitle,
            subtitle_count: v.subtitle_count,
        }
    }
}
#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryWorksPageDto {
    pub works: Vec<LibraryWorkDto>,
    pub next_cursor: Option<String>,
    /// L09: counted on the first page only; later cursor pages send `null`.
    #[specta(type = Option<Number>)]
    pub total: Option<u64>,
}
#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LibraryEntitiesPageInput {
    pub expected_session_id: String,
    pub kind: String,
    pub sort: String,
    pub cursor: Option<String>,
    pub query: Option<String>,
    #[specta(type=Option<Number>)]
    pub limit: Option<u32>,
}

#[derive(Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryChangedDto {
    pub session_id: Option<String>,
    pub outcome: String,
    #[specta(type = Number)]
    pub discovered: u64,
    #[specta(type = Number)]
    pub added: u64,
    #[specta(type = Number)]
    pub rows_written: u64,
}

#[cfg(test)]
mod library_changed_tests {
    use super::LibraryChangedDto;

    #[test]
    fn library_changed_event_payload_shape() {
        let payload = serde_json::to_value(LibraryChangedDto {
            session_id: Some("session".into()),
            outcome: "ok".into(),
            discovered: 4,
            added: 2,
            rows_written: 5,
        })
        .unwrap();
        assert_eq!(
            payload,
            serde_json::json!({
                "sessionId": "session", "outcome": "ok", "discovered": 4,
                "added": 2, "rowsWritten": 5
            })
        );
    }
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LibraryWorkDetailInput {
    pub expected_session_id: String,
    pub folder_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LibraryWorkDetailsInput {
    pub expected_session_id: String,
    pub folder_ids: Vec<String>,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LibraryWorkLengthInput {
    pub expected_session_id: String,
    pub folder_id: String,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryWorkLengthDto {
    #[specta(type = Option<Number>)]
    pub minutes: Option<u64>,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LibraryTagsEditInput {
    pub expected_session_id: String,
    pub request_id: String,
    pub folder_ids: Vec<String>,
    pub add: Vec<String>,
    #[specta(type=Vec<Number>)]
    pub remove: Vec<i64>,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LibraryTagRenameInput {
    pub expected_session_id: String,
    #[specta(type=Number)]
    pub entity_id: i64,
    pub name: String,
    pub confirm_merge: bool,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LibraryTagDeleteInput {
    pub expected_session_id: String,
    #[specta(type=Number)]
    pub entity_id: i64,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryEntityDto {
    #[specta(type=Number)]
    pub entity_id: i64,
    pub kind: String,
    pub name: String,
    #[specta(type=Number)]
    pub count: u64,
    pub avatar_entry_id: Option<String>,
    #[specta(type = Option<Number>)]
    pub photo_at: Option<i64>,
    pub recent_folder_ids: Vec<String>,
    pub group: Option<LibraryTagGroupDto>,
}

#[derive(Clone, Copy, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum LibraryTagGroupDto {
    Theme,
    Character,
    Costume,
    Body,
    Act,
    Play,
    Kind,
    Medium,
}

impl From<TagGroup> for LibraryTagGroupDto {
    fn from(group: TagGroup) -> Self {
        match group {
            TagGroup::Theme => Self::Theme,
            TagGroup::Character => Self::Character,
            TagGroup::Costume => Self::Costume,
            TagGroup::Body => Self::Body,
            TagGroup::Act => Self::Act,
            TagGroup::Play => Self::Play,
            TagGroup::Kind => Self::Kind,
            TagGroup::Medium => Self::Medium,
        }
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryEntitiesPageDto {
    pub items: Vec<LibraryEntityDto>,
    pub next_cursor: Option<String>,
    /// L28: counted on the first page only; later cursor pages send `null`.
    #[specta(type = Option<Number>)]
    pub total: Option<u64>,
    /// APH-R3: missing-photo actor count on the first actor page without a query.
    #[specta(type = Option<Number>)]
    pub missing_photos: Option<u64>,
}

impl LibraryEntitiesPageDto {
    pub fn from_page(page: EntityPage, kind: &str) -> Self {
        let is_tag = kind == "tag";
        Self {
            items: page
                .items
                .into_iter()
                .map(|item| {
                    let group = if is_tag {
                        tag_group(&item.name).map(Into::into)
                    } else {
                        None
                    };
                    LibraryEntityDto {
                        entity_id: item.entity_id,
                        kind: format!("{:?}", item.kind).to_ascii_lowercase(),
                        name: item.name,
                        count: item.count,
                        avatar_entry_id: item.avatar_entry_id,
                        photo_at: item.photo_at,
                        recent_folder_ids: item.recent_folder_ids,
                        group,
                    }
                })
                .collect(),
            next_cursor: page.next_cursor,
            total: page.total,
            missing_photos: page.missing_photos,
        }
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryEntityRefDto {
    #[specta(type=Number)]
    pub entity_id: i64,
    pub name: String,
    pub avatar_entry_id: Option<String>,
    #[specta(type = Option<Number>)]
    pub photo_at: Option<i64>,
}

impl From<EntityRef> for LibraryEntityRefDto {
    fn from(value: EntityRef) -> Self {
        Self {
            entity_id: value.entity_id,
            name: value.name,
            avatar_entry_id: value.avatar_entry_id,
            photo_at: value.photo_at,
        }
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryWorkDetailDto {
    pub folder_id: String,
    pub code: Option<String>,
    pub manual_code: Option<String>,
    pub title: Option<String>,
    pub original_title: Option<String>,
    pub release_date: Option<String>,
    #[specta(type=Option<Number>)]
    pub runtime_min: Option<u32>,
    pub rating: Option<f64>,
    pub plot: Option<String>,
    pub source: Option<String>,
    pub state: String,
    pub actors: Vec<LibraryEntityRefDto>,
    pub directors: Vec<LibraryEntityRefDto>,
    pub tags: Vec<LibraryEntityRefDto>,
    pub series: Option<LibraryEntityRefDto>,
    pub studio: Option<LibraryEntityRefDto>,
    pub label: Option<LibraryEntityRefDto>,
}

impl From<WorkDetail> for LibraryWorkDetailDto {
    fn from(value: WorkDetail) -> Self {
        Self {
            folder_id: value.folder_id,
            code: value.code,
            manual_code: value.manual_code,
            title: value.title,
            original_title: value.original_title,
            release_date: value.release_date,
            runtime_min: value.runtime_min,
            rating: value.rating,
            plot: value.plot,
            source: value.source,
            state: format!("{:?}", value.state).to_ascii_lowercase(),
            actors: value.actors.into_iter().map(Into::into).collect(),
            directors: value.directors.into_iter().map(Into::into).collect(),
            tags: value.tags.into_iter().map(Into::into).collect(),
            series: value.series.map(Into::into),
            studio: value.studio.map(Into::into),
            label: value.label.map(Into::into),
        }
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryTagCountDto {
    #[specta(type=Number)]
    pub entity_id: i64,
    pub name: String,
    #[specta(type=Number)]
    pub work_count: u64,
}

impl From<TagCount> for LibraryTagCountDto {
    fn from(value: TagCount) -> Self {
        Self {
            entity_id: value.entity_id,
            name: value.name,
            work_count: value.work_count,
        }
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryTagsEditDto {
    pub tags: Vec<LibraryTagCountDto>,
    pub op_ids: Vec<String>,
}

impl From<TagEditResult> for LibraryTagsEditDto {
    fn from(value: TagEditResult) -> Self {
        Self {
            tags: value.tags.into_iter().map(Into::into).collect(),
            op_ids: value.op_ids,
        }
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryTagMergeDto {
    #[specta(type=Number)]
    pub target_entity_id: i64,
    pub target_name: String,
    #[specta(type=Number)]
    pub target_work_count: u64,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryTagRenameDto {
    pub merge_required: Option<LibraryTagMergeDto>,
    #[specta(type=Number)]
    pub affected_works: u64,
    pub op_ids: Vec<String>,
}

impl From<TagRenameResult> for LibraryTagRenameDto {
    fn from(value: TagRenameResult) -> Self {
        match value {
            TagRenameResult::MergeRequired(merge) => Self {
                merge_required: Some(LibraryTagMergeDto {
                    target_entity_id: merge.target_entity_id,
                    target_name: merge.target_name,
                    target_work_count: merge.target_work_count,
                }),
                affected_works: 0,
                op_ids: vec![],
            },
            TagRenameResult::Renamed {
                affected_works,
                op_ids,
            }
            | TagRenameResult::Merged {
                affected_works,
                op_ids,
                ..
            } => Self {
                merge_required: None,
                affected_works,
                op_ids,
            },
        }
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryTagDeleteDto {
    #[specta(type=Number)]
    pub affected_works: u64,
    pub op_ids: Vec<String>,
}

impl From<TagDeleteResult> for LibraryTagDeleteDto {
    fn from(value: TagDeleteResult) -> Self {
        Self {
            affected_works: value.affected_works,
            op_ids: value.op_ids,
        }
    }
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
    pub group: Option<LibraryTagGroupDto>,
}
impl LibraryFacetValueDto {
    pub fn from_value(v: FacetValue, kind: &str) -> Self {
        let group = if kind == "tag" {
            tag_group(&v.name).map(Into::into)
        } else {
            None
        };
        Self {
            entity_id: v.entity_id,
            name: v.name,
            count: v.count,
            avatar_entry_id: v.avatar_entry_id,
            group,
        }
    }
}

use mypikpak_core::library::photos::{ActorPhotoChange, ActorPhotoProgress};
use mypikpak_domain::library::{
    CoverSource, ScrapeCandidate, ScrapeOutcome, ScrapeProgressEvent, ScrapeSourceKind, WriteOp,
    WriteOpStep, WriteProgressEvent,
};
#[derive(Clone, Copy, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum LibraryScrapePlacementDto {
    Front,
    Back,
}
#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LibraryScrapePreviewInput {
    pub expected_session_id: String,
    pub request_id: String,
    pub folder_ids: Vec<String>,
    pub placement: LibraryScrapePlacementDto,
}
#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LibraryScrapeRetryInput {
    pub expected_session_id: String,
    pub job_id: String,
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
pub struct LibraryCandidatePicturesInput {
    pub expected_session_id: String,
    pub job_id: String,
    pub folder_id: String,
}
#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryCandidatePictureDto {
    pub candidate_id: String,
    pub url: Option<String>,
}
#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryCandidatePicturesDto {
    pub pictures: Vec<LibraryCandidatePictureDto>,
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
    /// SCRX R12: absent JSON (old clients) means "no subtitles".
    #[serde(default)]
    pub with_subtitles: bool,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LibrarySubtitleEnqueueInput {
    pub expected_session_id: String,
    pub folder_ids: Vec<String>,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LibrarySubtitleStatusInput {
    pub expected_session_id: String,
    pub folder_ids: Vec<String>,
}

/// SCRX R14: the work page's subtitle row reads this per folder.
#[derive(Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LibrarySubtitleStatusDto {
    pub folder_id: String,
    pub state: String,
    pub source: Option<String>,
    pub lang: Option<String>,
    pub error: Option<String>,
}

impl From<mypikpak_core::library::ports::SubtitleJob> for LibrarySubtitleStatusDto {
    fn from(job: mypikpak_core::library::ports::SubtitleJob) -> Self {
        Self {
            folder_id: job.folder_id,
            state: job.state.as_str().into(),
            source: job.source,
            lang: job.lang,
            error: job.error_code,
        }
    }
}

#[derive(Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LibrarySubtitleChangedDto {
    pub session_id: String,
    pub status: LibrarySubtitleStatusDto,
}

impl LibrarySubtitleChangedDto {
    pub fn from_job(session_id: String, job: mypikpak_core::library::ports::SubtitleJob) -> Self {
        Self {
            session_id,
            status: job.into(),
        }
    }
}

#[cfg(test)]
mod subtitle_changed_tests {
    use super::LibrarySubtitleChangedDto;
    use mypikpak_core::library::ports::{SubtitleJob, SubtitleJobState};

    #[test]
    fn lc96_dto_of_the_subtitle_event() {
        let dto = LibrarySubtitleChangedDto::from_job(
            "session".into(),
            SubtitleJob {
                folder_id: "work".into(),
                state: SubtitleJobState::Running,
                source: Some("xunlei".into()),
                lang: Some("zh-Hans".into()),
                attempts: 1,
                error_code: None,
            },
        );
        assert_eq!(
            serde_json::to_value(dto).unwrap(),
            serde_json::json!({
                "sessionId": "session",
                "status": {
                    "folderId": "work",
                    "state": "running",
                    "source": "xunlei",
                    "lang": "zh-Hans",
                    "error": null
                }
            })
        );
    }
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LibraryActorPhotosStartInput {
    pub expected_session_id: String,
    pub request_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LibraryActorPhotosCancelInput {
    pub expected_session_id: String,
    pub job_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LibraryActorPhotoUrlsInput {
    pub expected_session_id: String,
    #[specta(type=Vec<Number>)]
    pub entity_ids: Vec<i64>,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryActorPhotosStartDto {
    pub job_id: String,
    #[specta(type = Number)]
    pub total: u64,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryActorPhotoUrlDto {
    #[specta(type = Number)]
    pub entity_id: i64,
    pub url: String,
}

#[derive(Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryActorPhotoChangeDto {
    #[specta(type = Number)]
    pub entity_id: i64,
    #[specta(type = Number)]
    pub photo_at: i64,
}

#[derive(Clone, Copy, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum LibraryActorPhotoStateDto {
    Running,
    Done,
    Stopped,
    Failed,
}

#[derive(Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryActorPhotoProgressDto {
    pub session_id: String,
    pub job_id: String,
    #[specta(type = Number)]
    pub done: u64,
    #[specta(type = Number)]
    pub total: u64,
    #[specta(type = Number)]
    pub found: u64,
    #[specta(type = Number)]
    pub later: u64,
    #[specta(type = Number)]
    pub remaining: u64,
    pub javdb_closed: bool,
    pub state: LibraryActorPhotoStateDto,
    pub changed: Vec<LibraryActorPhotoChangeDto>,
}

impl From<ActorPhotoChange> for LibraryActorPhotoChangeDto {
    fn from(change: ActorPhotoChange) -> Self {
        Self {
            entity_id: change.entity_id,
            photo_at: change.photo_at,
        }
    }
}

impl From<ActorPhotoProgress> for LibraryActorPhotoProgressDto {
    fn from(event: ActorPhotoProgress) -> Self {
        use mypikpak_core::library::photos::ActorPhotoRunState;
        let state = match event.state {
            ActorPhotoRunState::Running => LibraryActorPhotoStateDto::Running,
            ActorPhotoRunState::Done => LibraryActorPhotoStateDto::Done,
            ActorPhotoRunState::Stopped => LibraryActorPhotoStateDto::Stopped,
            ActorPhotoRunState::Failed => LibraryActorPhotoStateDto::Failed,
        };
        Self {
            session_id: event.session_id,
            job_id: event.job_id,
            done: event.done,
            total: event.total,
            found: event.found,
            later: event.later,
            remaining: event.remaining,
            javdb_closed: event.javdb_closed,
            state,
            changed: event.changed.into_iter().map(Into::into).collect(),
        }
    }
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LibraryWriteOpInput {
    pub expected_session_id: String,
    pub op_id: String,
}
use mypikpak_core::library::{
    ScrapeDetail, ScrapeResultsPage, ScrapeStage, ScrapeStageEvent, ScrapeStatus,
};

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LibraryScrapeStatusInput {
    pub expected_session_id: String,
    pub job_id: Option<String>,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LibraryScrapeResultsInput {
    pub expected_session_id: String,
    pub job_id: String,
    pub cursor: Option<String>,
    pub limit: u32,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryScrapeStatusDto {
    job_id: String,
    total: u32,
    done: u32,
    matched: u32,
    waiting: u32,
}

impl From<ScrapeStatus> for LibraryScrapeStatusDto {
    fn from(status: ScrapeStatus) -> Self {
        Self {
            job_id: status.job_id,
            total: status.total,
            done: status.done,
            matched: status.matched,
            waiting: status.waiting,
        }
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryScrapeResultsDto {
    rows: Vec<LibraryScrapeProgressDto>,
    next_cursor: Option<String>,
}

impl From<ScrapeResultsPage> for LibraryScrapeResultsDto {
    fn from(page: ScrapeResultsPage) -> Self {
        Self {
            rows: page.rows.into_iter().map(Into::into).collect(),
            next_cursor: page.next_cursor,
        }
    }
}

#[derive(Clone, Copy, Serialize, Type)]
#[serde(rename_all = "snake_case")]
enum LibraryScrapeStageDto {
    Metadata,
    Cover,
}

#[derive(Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
struct LibraryScrapeDetailDto {
    title: String,
    code: String,
    performers: Vec<String>,
    release_date: String,
}

impl From<ScrapeDetail> for LibraryScrapeDetailDto {
    fn from(detail: ScrapeDetail) -> Self {
        Self {
            title: detail.title,
            code: detail.code,
            performers: detail.performers,
            release_date: detail.release_date,
        }
    }
}

#[derive(Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryScrapeStageEventDto {
    session_id: String,
    job_id: String,
    folder_id: String,
    attempt: u32,
    stage: LibraryScrapeStageDto,
    detail: Option<LibraryScrapeDetailDto>,
}

impl From<ScrapeStageEvent> for LibraryScrapeStageEventDto {
    fn from(event: ScrapeStageEvent) -> Self {
        Self {
            session_id: event.session_id,
            job_id: event.job_id,
            folder_id: event.folder_id,
            attempt: event.attempt,
            stage: match event.stage {
                ScrapeStage::Metadata => LibraryScrapeStageDto::Metadata,
                ScrapeStage::Cover => LibraryScrapeStageDto::Cover,
            },
            detail: event.detail.map(Into::into),
        }
    }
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
    maker: String,
    release_date: String,
    runtime_min: Option<u32>,
    performers: Vec<String>,
    removed_actors: Vec<String>,
    cover: CoverSource,
    tags: u32,
    actors: u32,
    directors: u32,
    fields: Vec<String>,
}
impl From<ScrapeCandidate> for LibraryCandidateDto {
    fn from(c: ScrapeCandidate) -> Self {
        let maker = c.metadata.studio.clone();
        let release_date = c.metadata.release_date.clone();
        let runtime_min = c.metadata.runtime_min;
        let performers = c.metadata.actors.clone();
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
            // LC-63: a folder that has a cover already gets none added.
            ("cover", !m.fanart.is_empty()),
        ]
        .into_iter()
        .filter(|(_, added)| *added)
        .map(|(field, _)| field.to_owned())
        .collect();
        Self {
            candidate_id: c.candidate_id,
            title: c.metadata.title,
            maker,
            release_date,
            runtime_min,
            performers,
            removed_actors: c.diff.removed_actors,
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
    attempt: u32,
    session_id: String,
    job_id: String,
    folder_id: String,
    outcome: LibraryOutcomeDto,
    /// LC-60: the source that refused, when that is why the lookup failed.
    refused_by: Option<ScrapeSourceKind>,
    /// LC89-R4: until JavDB may be asked again, for a refusal of JavDB.
    #[specta(type=Option<Number>)]
    retry_after_ms: Option<u64>,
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
            attempt: e.attempt,
            outcome,
            refused_by: e.refused_by,
            retry_after_ms: e.retry_after_ms,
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
    use mypikpak_domain::library::{NfoMetadata, ScrapeDiff, WriteOpPayload};

    fn candidate() -> ScrapeCandidate {
        ScrapeCandidate {
            candidate_id: "one".into(),
            source: ScrapeSourceKind::Dmm,
            cover: CoverSource::DmmOfficialHd,
            metadata: NfoMetadata::default(),
            diff: ScrapeDiff {
                additions: NfoMetadata::default(),
                ..Default::default()
            },
        }
    }

    #[test]
    fn lib_b08_lc84_candidate_projection_has_its_facts_counts_additions_and_no_asset_url() {
        let url = "https://example.invalid/cover";
        let dto = LibraryCandidateDto::from(ScrapeCandidate {
            candidate_id: "one".into(),
            source: ScrapeSourceKind::Dmm,
            cover: CoverSource::DmmOfficialHd,
            metadata: NfoMetadata {
                fanart: url.into(),
                website: url.into(),
                actors: vec!["existing".into()],
                studio: "maker".into(),
                release_date: "2024-03-15".into(),
                runtime_min: Some(121),
                ..Default::default()
            },
            diff: ScrapeDiff {
                removed_actors: vec!["removed".into()],
                additions: NfoMetadata {
                    landscape: url.into(),
                    tags: vec!["new".into()],
                    ..Default::default()
                },
            },
        });
        let json = serde_json::to_value(dto).unwrap();
        assert_eq!(json["removedActors"], serde_json::json!(["removed"]));
        assert_eq!(json["tags"], 1);
        assert_eq!(json["actors"], 0);
        assert!(!json.to_string().contains(url));
        assert_eq!(json["maker"], "maker");
        assert_eq!(json["releaseDate"], "2024-03-15");
        assert_eq!(json["runtimeMin"], 121);
        assert_eq!(json["performers"], serde_json::json!(["existing"]));
    }

    #[test]
    fn lc63_a_new_cover_is_named_like_a_field_without_its_address() {
        let mut with_cover = candidate();
        with_cover.diff.additions.title = "title".into();
        with_cover.diff.additions.fanart = "https://example.invalid/cover".into();
        let json = serde_json::to_value(LibraryCandidateDto::from(with_cover)).unwrap();
        assert_eq!(json["fields"], serde_json::json!(["title", "cover"]));
        assert!(!json.to_string().contains("example.invalid"));
        let without = serde_json::to_value(LibraryCandidateDto::from(candidate())).unwrap();
        assert_eq!(without["fields"], serde_json::json!([]));
    }

    #[test]
    fn lc84_r6_the_dto_holds_no_address() {
        let dto = LibraryCandidatePicturesDto {
            pictures: vec![LibraryCandidatePictureDto {
                candidate_id: "one".into(),
                url: Some("mypikpak-thumb://localhost/opaque".into()),
            }],
        };
        let json = serde_json::to_value(dto).unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "pictures": [{
                    "candidateId": "one",
                    "url": "mypikpak-thumb://localhost/opaque"
                }]
            })
        );
        assert!(!json.to_string().contains("https://"));
    }

    #[test]
    fn lc89_r4_time_left_is_sent() {
        let event = ScrapeProgressEvent {
            attempt: 1,
            session_id: "session".into(),
            job_id: "job".into(),
            folder_id: "folder".into(),
            outcome: ScrapeOutcome::Failed("scrape_source_unavailable".into()),
            refused_by: Some(ScrapeSourceKind::JavDb),
            retry_after_ms: Some(42_000),
        };
        let json = serde_json::to_value(LibraryScrapeProgressDto::from(event)).unwrap();
        assert_eq!(json["retryAfterMs"], 42_000);
    }

    #[test]
    fn lc60_a_refusal_carries_the_source_to_the_page() {
        let event = |refused_by| ScrapeProgressEvent {
            attempt: 2,
            session_id: "session".into(),
            job_id: "job".into(),
            folder_id: "folder".into(),
            outcome: ScrapeOutcome::Failed("scrape_source_unavailable".into()),
            refused_by,
            retry_after_ms: None,
        };
        for (source, wire) in [
            (Some(ScrapeSourceKind::JavDb), serde_json::json!("jav_db")),
            (
                Some(ScrapeSourceKind::KnightsVisual),
                serde_json::json!("knights_visual"),
            ),
            (Some(ScrapeSourceKind::Fc2), serde_json::json!("fc2")),
            (
                Some(ScrapeSourceKind::CaribPr),
                serde_json::json!("carib_pr"),
            ),
            (Some(ScrapeSourceKind::H4610), serde_json::json!("h4610")),
            (None, serde_json::Value::Null),
        ] {
            let dto = LibraryScrapeProgressDto::from(event(source));
            let json = serde_json::to_value(dto).unwrap();
            assert_eq!(json["refusedBy"], wire);
            assert_eq!(json["attempt"], 2);
            assert_eq!(json["outcome"]["value"], "scrape_source_unavailable");
        }
    }

    /// LIB-R1-3: the storage error code reaches the wire on both the op list and
    /// the progress event, and the failing step (`upload`) is kept instead of
    /// being collapsed into `failed`, so the UI can explain the cause.
    #[test]
    fn write_op_error_code_reaches_dto() {
        let op = WriteOp {
            op_id: "op".into(),
            folder_id: "folder".into(),
            step: WriteOpStep::Upload,
            attempt: 1,
            payload: WriteOpPayload {
                root_id: "root".into(),
                video_id: None,
                candidate: candidate(),
                overwrite_cover: false,
                files: Vec::new(),
                prepared: false,
                nfo_only: false,
                failed_pictures: vec![],
                records_replaced: false,
                old_cover: None,
            },
            error_code: Some("invalid_input".into()),
            updated_at: 0,
        };
        let json = serde_json::to_value(LibraryWriteOpDto::from(op)).unwrap();
        assert_eq!(json["step"], "upload");
        assert_eq!(json["error"], "invalid_input");

        let event = WriteProgressEvent {
            folder_id: "folder".into(),
            session_id: "session".into(),
            job_id: "job".into(),
            op_id: "op".into(),
            step: WriteOpStep::Upload,
            error_code: Some("invalid_input".into()),
        };
        let json = serde_json::to_value(LibraryWriteProgressDto::from(event)).unwrap();
        assert_eq!(json["step"], "upload");
        assert_eq!(json["error"], "invalid_input");
    }
}

#[cfg(test)]
mod tag_group_tests {
    use super::*;
    use mypikpak_domain::library::{EntityKind, EntityPage, EntityPageItem};
    use serde_json::{Value, json};

    fn page(kind: EntityKind, name: &str) -> EntityPage {
        EntityPage {
            items: vec![EntityPageItem {
                entity_id: 1,
                kind,
                name: name.into(),
                count: 1,
                avatar_entry_id: None,
                photo_at: None,
                recent_folder_ids: vec![],
            }],
            next_cursor: None,
            total: Some(1),
            missing_photos: None,
        }
    }

    fn facet_value(name: &str) -> FacetValue {
        FacetValue {
            entity_id: 1,
            name: name.into(),
            count: 1,
            avatar_entry_id: None,
        }
    }

    #[test]
    fn lc92_r3_only_tags_carry_a_group() {
        for (group, wire) in [
            (TagGroup::Theme, "theme"),
            (TagGroup::Character, "character"),
            (TagGroup::Costume, "costume"),
            (TagGroup::Body, "body"),
            (TagGroup::Act, "act"),
            (TagGroup::Play, "play"),
            (TagGroup::Kind, "kind"),
            (TagGroup::Medium, "medium"),
        ] {
            assert_eq!(
                serde_json::to_value(LibraryTagGroupDto::from(group)).unwrap(),
                json!(wire)
            );
        }

        let tag_page = serde_json::to_value(LibraryEntitiesPageDto::from_page(
            page(EntityKind::Tag, "制服"),
            "tag",
        ))
        .unwrap();
        assert_eq!(tag_page["items"][0]["group"], json!("costume"));
        let own_tag = serde_json::to_value(LibraryEntitiesPageDto::from_page(
            page(EntityKind::Tag, "自分の分類"),
            "tag",
        ))
        .unwrap();
        assert_eq!(own_tag["items"][0]["group"], Value::Null);

        let tag_facet =
            serde_json::to_value(LibraryFacetValueDto::from_value(facet_value("制服"), "tag"))
                .unwrap();
        assert_eq!(tag_facet["group"], json!("costume"));
        let own_facet = serde_json::to_value(LibraryFacetValueDto::from_value(
            facet_value("自分の分類"),
            "tag",
        ))
        .unwrap();
        assert_eq!(own_facet["group"], Value::Null);

        for kind in ["actor", "series", "studio", "label", "director"] {
            let entity = serde_json::to_value(LibraryEntitiesPageDto::from_page(
                page(EntityKind::Actor, "制服"),
                kind,
            ))
            .unwrap();
            assert_eq!(entity["items"][0]["group"], Value::Null, "{kind}");
            let facet_dto =
                serde_json::to_value(LibraryFacetValueDto::from_value(facet_value("制服"), kind))
                    .unwrap();
            assert_eq!(facet_dto["group"], Value::Null, "{kind}");
        }
    }
}
