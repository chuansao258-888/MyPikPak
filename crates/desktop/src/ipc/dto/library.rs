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
