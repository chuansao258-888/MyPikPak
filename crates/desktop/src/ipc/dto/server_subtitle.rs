use mypikpak_domain::playback::ServerSubtitleInfo;
use serde::{Deserialize, Serialize};
use specta::Type;
use specta_typescript::Number;

/// A server match as the viewer sees it: no link, GCID or language list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ServerSubtitleDto {
    pub match_id: String,
    pub name: String,
    pub ext: String,
}

impl From<ServerSubtitleInfo> for ServerSubtitleDto {
    fn from(value: ServerSubtitleInfo) -> Self {
        Self {
            match_id: value.match_id,
            name: value.name,
            ext: value.ext,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackServerSubtitlesResultDto {
    pub matches: Vec<ServerSubtitleDto>,
}

#[derive(Clone, Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlaybackLoadServerSubtitleInputDto {
    pub playback_id: String,
    pub window_id: String,
    #[specta(type = Number)]
    pub generation: u64,
    pub match_id: String,
    pub expected_session_id: String,
}
