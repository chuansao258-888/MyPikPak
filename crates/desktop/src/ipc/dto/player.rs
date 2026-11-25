use mypikpak_core::playback::SwitchVariantResult;
use mypikpak_domain::playback::{
    ExternalPlayer, PickedSubtitleInfo, PlaybackId, PlaybackRate, SessionKey, SubtitleFormat,
    TrackKind, WindowLabel,
};
use serde::{Deserialize, Serialize};
use specta::Type;
use specta_typescript::Number;

use super::playback::OpenedPlaybackDto;

#[derive(Clone, Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlaybackSeekInputDto {
    pub playback_id: String,
    pub window_id: String,
    #[specta(type = Number)]
    pub generation: u64,
    #[specta(type = Number)]
    pub target_position_ms: u64,
    pub expected_session_id: String,
}

#[derive(Clone, Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlaybackSetRateInputDto {
    pub playback_id: String,
    pub window_id: String,
    #[specta(type = Number)]
    pub generation: u64,
    pub rate: PlaybackRate,
    pub expected_session_id: String,
}

#[derive(Clone, Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlaybackSetVolumeInputDto {
    pub playback_id: String,
    pub window_id: String,
    #[specta(type = Number)]
    pub generation: u64,
    pub volume: u8,
    pub muted: bool,
    pub expected_session_id: String,
}

#[derive(Clone, Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlaybackSwitchVariantInputDto {
    pub playback_id: String,
    pub window_id: String,
    #[specta(type = Number)]
    pub generation: u64,
    pub variant_id: String,
    pub expected_session_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SwitchVariantFellBackDto {
    pub occurred: bool,
    pub to_variant_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackSwitchVariantResultDto {
    pub opened: OpenedPlaybackDto,
    pub fell_back: SwitchVariantFellBackDto,
}

impl From<SwitchVariantResult> for PlaybackSwitchVariantResultDto {
    fn from(value: SwitchVariantResult) -> Self {
        Self {
            opened: OpenedPlaybackDto::from(value.opened),
            fell_back: SwitchVariantFellBackDto {
                occurred: value.fell_back,
                to_variant_id: value.to_variant_id,
            },
        }
    }
}

#[derive(Clone, Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlaybackSelectTrackInputDto {
    pub playback_id: String,
    pub window_id: String,
    #[specta(type = Number)]
    pub generation: u64,
    pub kind: TrackKind,
    pub track_id: Option<String>,
    pub expected_session_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PickedSubtitleDto {
    pub grant_id: String,
    pub file_name: String,
    pub format: SubtitleFormat,
}

impl From<PickedSubtitleInfo> for PickedSubtitleDto {
    fn from(value: PickedSubtitleInfo) -> Self {
        Self {
            grant_id: value.grant_id,
            file_name: value.file_name,
            format: value.format,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ExternalPlayerDto {
    pub app_id: String,
    pub display_name: String,
}

impl From<ExternalPlayer> for ExternalPlayerDto {
    fn from(value: ExternalPlayer) -> Self {
        Self {
            app_id: value.app_id,
            display_name: value.display_name,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackExternalPlayersResultDto {
    pub candidates: Vec<ExternalPlayerDto>,
}

#[derive(Clone, Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlaybackLaunchExternalInputDto {
    pub playback_id: String,
    pub window_id: String,
    #[specta(type = Number)]
    pub generation: u64,
    pub app_id: String,
    pub expected_session_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackLaunchExternalResultDto {
    pub launched: bool,
}

#[derive(Clone, Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlaybackSetFullscreenInputDto {
    pub playback_id: String,
    pub window_id: String,
    #[specta(type = Number)]
    pub generation: u64,
    pub fullscreen: bool,
    pub expected_session_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackSetFullscreenResultDto {
    pub fullscreen: bool,
}

pub(crate) fn session_key(playback_id: String, window_id: String, generation: u64) -> SessionKey {
    SessionKey {
        playback_id: PlaybackId(playback_id),
        window_label: WindowLabel(window_id),
        generation,
    }
}
