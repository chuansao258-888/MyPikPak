//! Wire types of the player page. Names follow `docs/plans/subtitle-translate.md`
//! 「Fields」; the page already reads them in camelCase.

use serde::{Deserialize, Serialize};
use specta::Type;
use specta_typescript::Number;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum SubtitleAiRunStatusDto {
    Queued,
    Listening,
    Translating,
    Waiting,
    Uploading,
    Done,
    Stopped,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum SubtitleAiRunErrorDto {
    Sound,
    Engine,
    Upload,
    Space,
    Battery,
    Network,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum SubtitleAiPartsStatusDto {
    Checking,
    Ready,
    Missing,
    Downloading,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum SubtitleAiPartsErrorDto {
    Network,
    Space,
    Hash,
    Folder,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum SubtitleAiPartIdDto {
    Listen,
    Translate,
    Engine,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleAiRunDto {
    pub run_id: String,
    pub status: SubtitleAiRunStatusDto,
    pub source_lang: Option<String>,
    pub target_lang: String,
    #[specta(type = Number)]
    pub done_until_ms: u64,
    pub percent: u8,
    /// A part of the work runs on the processor.
    pub slow: bool,
    pub file_name: Option<String>,
    pub error: Option<SubtitleAiRunErrorDto>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleAiPartDto {
    pub id: SubtitleAiPartIdDto,
    #[specta(type = Number)]
    pub bytes: u64,
    pub present: bool,
    /// A file the user picked that is not in the list of the app.
    pub custom: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleAiPartsDto {
    pub status: SubtitleAiPartsStatusDto,
    pub items: Vec<SubtitleAiPartDto>,
    #[specta(type = Number)]
    pub total_bytes: u64,
    #[specta(type = Number)]
    pub missing_bytes: u64,
    #[specta(type = Number)]
    pub done_bytes: u64,
    #[specta(type = Number)]
    pub free_bytes: u64,
    pub folder: String,
    pub nvidia: bool,
    pub error: Option<SubtitleAiPartsErrorDto>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleAiStateDto {
    /// The language of the last start; the backend remembers it.
    pub target: String,
    pub run: Option<SubtitleAiRunDto>,
    pub parts: SubtitleAiPartsDto,
}

#[derive(Clone, Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SubtitleAiSessionInputDto {
    pub playback_id: String,
    pub window_id: String,
    #[specta(type = Number)]
    pub generation: u64,
    pub expected_session_id: String,
    #[serde(default)]
    pub entry_id: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SubtitleAiStartInputDto {
    pub playback_id: String,
    pub window_id: String,
    #[specta(type = Number)]
    pub generation: u64,
    pub expected_session_id: String,
    #[serde(default)]
    pub entry_id: Option<String>,
    /// Null lets the engine find the language.
    pub source_lang: Option<String>,
    pub target_lang: String,
    pub ignore_battery: bool,
}

#[derive(Clone, Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SubtitleAiDownloadInputDto {
    pub playback_id: String,
    pub window_id: String,
    #[specta(type = Number)]
    pub generation: u64,
    pub expected_session_id: String,
    #[serde(default)]
    pub entry_id: Option<String>,
    pub folder_grant: Option<String>,
    pub then_start: Option<SubtitleAiThenStartDto>,
}

#[derive(Clone, Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SubtitleAiRunStopInputDto {
    pub run_id: String,
    pub expected_session_id: String,
}

#[derive(Clone, Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SubtitleAiSessionOnlyInputDto {
    pub expected_session_id: String,
}

#[derive(Clone, Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SubtitleAiThenStartDto {
    pub source_lang: Option<String>,
    pub target_lang: String,
    pub ignore_battery: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleAiPickedFileDto {
    pub picked: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleAiFolderDto {
    pub folder_grant: String,
    pub folder: String,
    #[specta(type = Number)]
    pub free_bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleAiStorageDto {
    #[specta(type = Number)]
    pub installed_bytes: u64,
    pub folder: String,
    pub busy: bool,
}
