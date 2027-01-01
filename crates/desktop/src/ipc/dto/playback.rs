use mypikpak_core::playback::{BootstrappedPlayback, OpenedPlayback};
use mypikpak_domain::playback::{
    EntryId, FilmQueue, MediaTrack, MediaVariant, PlaybackAction, PlaybackEvent, PlaybackEventKind,
    PlaybackId, PlaybackPhase, PlaybackRate, PlaybackState, SessionKey, ViewerHostAction,
    WindowLabel,
};
use serde::{Deserialize, Serialize};
use specta::Type;
use specta_typescript::Number;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum PlaybackOrderDto {
    Parts,
}

#[derive(Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlaybackOpenInputDto {
    pub entry_id: String,
    pub expected_session_id: String,
    #[serde(default)]
    pub order: Option<PlaybackOrderDto>,
}

/// VWR-B17 / PV2-P02: the page echoes this open attempt's reveal token; the
/// host ignores a ready carrying any other token.
#[derive(Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlaybackViewerReadyInputDto {
    #[specta(type = Number)]
    pub attempt: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ViewerHostActionNameDto {
    Share,
    Star,
    ShowDetails,
    DownloadToDevice,
    Move,
    Copy,
    Rename,
    MoveToTrash,
    OpenDefaultApp,
    UnpackTar,
    SaveShared,
    KeepLongEdge,
}

#[derive(Debug, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackBootstrapResultDto {
    pub opened: OpenedPlaybackDto,
    pub expected_session_id: String,
    pub host_actions: Vec<ViewerHostActionNameDto>,
    pub shared: bool,
}

impl PlaybackBootstrapResultDto {
    pub fn from_bootstrapped(
        value: BootstrappedPlayback,
        host_actions: Vec<ViewerHostActionNameDto>,
    ) -> Self {
        let shared = value
            .opened
            .film
            .items
            .get(value.opened.film.index as usize)
            .is_some_and(|item| item.entry_id.is_shared());
        Self {
            opened: OpenedPlaybackDto::from(value.opened),
            expected_session_id: value.expected_session_id,
            host_actions,
            shared,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlaybackFitWindowInputDto {
    pub playback_id: String,
    pub window_id: String,
    #[specta(type = Number)]
    pub generation: u64,
    pub width: u32,
    pub height: u32,
    pub expected_session_id: String,
}

#[derive(Debug, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackFitWindowResultDto {
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlaybackSessionKeyInputDto {
    pub playback_id: String,
    pub window_id: String,
    #[specta(type = Number)]
    pub generation: u64,
    pub expected_session_id: String,
    #[serde(default)]
    pub entry_id: Option<String>,
}

impl PlaybackSessionKeyInputDto {
    pub fn into_key(self) -> SessionKey {
        SessionKey {
            playback_id: PlaybackId(self.playback_id),
            window_label: WindowLabel(self.window_id),
            generation: self.generation,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum PlaybackControlActionDto {
    Play,
    Pause,
    Toggle,
    StepPrev,
    StepNext,
    Select {
        #[serde(rename = "entryId")]
        entry_id: String,
    },
}

impl From<PlaybackControlActionDto> for PlaybackAction {
    fn from(value: PlaybackControlActionDto) -> Self {
        match value {
            PlaybackControlActionDto::Play => Self::Play,
            PlaybackControlActionDto::Pause => Self::Pause,
            PlaybackControlActionDto::Toggle => Self::Toggle,
            PlaybackControlActionDto::StepPrev => Self::StepPrev,
            PlaybackControlActionDto::StepNext => Self::StepNext,
            PlaybackControlActionDto::Select { entry_id } => Self::Select(EntryId(entry_id)),
        }
    }
}

#[derive(Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlaybackControlInputDto {
    pub playback_id: String,
    pub window_id: String,
    #[specta(type = Number)]
    pub generation: u64,
    pub action: PlaybackControlActionDto,
    pub expected_session_id: String,
}

#[derive(Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlaybackReadThumbnailInputDto {
    pub playback_id: String,
    pub window_id: String,
    #[specta(type = Number)]
    pub generation: u64,
    pub entry_id: String,
    pub expected_session_id: String,
    #[serde(default)]
    pub large: Option<bool>,
}

#[derive(Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlaybackReleaseMediaInputDto {
    pub url: String,
    pub expected_session_id: String,
}

#[derive(Debug, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackReleaseMediaResultDto {
    pub released: bool,
}

#[derive(Debug, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MediaHandleUrlDto {
    pub url: String,
    #[specta(type = Option<Number>)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub byte_size: Option<u64>,
}

#[derive(Debug, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TextReadDto {
    pub text: String,
    pub truncated: bool,
    pub encoding: String,
}

#[derive(Debug, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackCloseResultDto {
    pub closed: bool,
}

#[derive(Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlaybackHostActionInputDto {
    pub playback_id: String,
    pub window_id: String,
    #[specta(type = Number)]
    pub generation: u64,
    pub action: ViewerHostAction,
    pub expected_session_id: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum HostActionRouteDto {
    Viewer,
    Workspace,
}

#[derive(Debug, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackHostActionResultDto {
    pub accepted: bool,
    pub route: HostActionRouteDto,
}

#[derive(Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MediaOpenDefaultAppInputDto {
    pub entry_id: String,
    pub expected_session_id: String,
}

#[derive(Debug, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MediaOpenDefaultAppResultDto {
    pub opened: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackStateDto {
    pub phase: PlaybackPhase,
    #[specta(type = Number)]
    pub position_ms: u64,
    #[specta(type = Number)]
    pub duration_ms: u64,
    pub variant_id: Option<String>,
    pub rate: PlaybackRate,
    pub volume: u8,
    pub muted: bool,
    pub audio_track: Option<String>,
    pub subtitle_track: Option<String>,
    pub tracks: Vec<MediaTrack>,
}

impl From<PlaybackState> for PlaybackStateDto {
    fn from(value: PlaybackState) -> Self {
        Self {
            phase: value.phase,
            position_ms: value.position_ms,
            duration_ms: value.duration_ms,
            variant_id: value.variant_id,
            rate: value.rate,
            volume: value.volume,
            muted: value.muted,
            audio_track: value.audio_track,
            subtitle_track: value.subtitle_track,
            tracks: value.tracks,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct OpenedPlaybackDto {
    pub playback_id: String,
    pub window_id: String,
    #[specta(type = Number)]
    pub generation: u64,
    pub state: PlaybackStateDto,
    pub film: FilmQueue,
    pub variants: Vec<MediaVariant>,
    #[specta(type = Option<Number>)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resume_from_ms: Option<u64>,
}

impl From<OpenedPlayback> for OpenedPlaybackDto {
    fn from(value: OpenedPlayback) -> Self {
        Self {
            playback_id: value.key.playback_id.0,
            window_id: value.key.window_label.0,
            generation: value.key.generation,
            state: value.state.into(),
            film: value.film,
            variants: value.variants,
            resume_from_ms: value.resume_from_ms,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackEventDto {
    pub playback_id: String,
    pub window_id: String,
    #[specta(type = Number)]
    pub generation: u64,
    pub kind: PlaybackEventKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<PlaybackStateDto>,
    #[specta(type = Option<Number>)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tracks: Option<Vec<MediaTrack>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub film: Option<FilmQueue>,
}

impl From<PlaybackEvent> for PlaybackEventDto {
    fn from(value: PlaybackEvent) -> Self {
        Self {
            playback_id: value.session.playback_id.0,
            window_id: value.session.window_label.0,
            generation: value.session.generation,
            kind: value.kind,
            state: value.state.map(PlaybackStateDto::from),
            position_ms: value.position_ms,
            tracks: value.tracks,
            film: value.film,
        }
    }
}

#[derive(Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkspaceFeedbackSubscribeInputDto {
    pub expected_session_id: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum WorkspaceFeedbackKindDto {
    HostActionRequested,
    HostActionResult,
    DefaultAppOpened,
    /// M8-R98b-2: the player window of an open was revealed, or the open
    /// failed/timed out; `outcome_code` carries `"revealed"|"failed"|"timeout"`.
    PlayerWindowOpened,
    /// SAI-R12: the player closed and the run continues.
    #[serde(rename = "subtitleAiContinues")]
    SubtitleAiContinues,
    /// SAI-R12: the run finished.
    #[serde(rename = "subtitleAiDone")]
    SubtitleAiDone,
    /// SAI-R12: the run failed.
    #[serde(rename = "subtitleAiFailed")]
    SubtitleAiFailed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceFeedbackDto {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub playback_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub viewer_window_id: Option<String>,
    pub workspace_window_id: String,
    #[specta(type = Option<Number>)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub generation: Option<u64>,
    pub expected_session_id: String,
    pub kind: WorkspaceFeedbackKindDto,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action: Option<ViewerHostAction>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub entry_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub entry_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outcome_code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message_key: Option<String>,
    #[specta(type = Option<Number>)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub affected_count: Option<u64>,
    /// SAI-R12: the run id. Left out when empty.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run_id: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn lc100_open_input_without_order_is_accepted() {
        let absent: PlaybackOpenInputDto = serde_json::from_value(json!({
            "entryId": "entry-a",
            "expectedSessionId": "session-a",
        }))
        .unwrap();
        assert_eq!(absent.order, None);

        let null: PlaybackOpenInputDto = serde_json::from_value(json!({
            "entryId": "entry-a",
            "expectedSessionId": "session-a",
            "order": null,
        }))
        .unwrap();
        assert_eq!(null.order, None);

        let parts: PlaybackOpenInputDto = serde_json::from_value(json!({
            "entryId": "entry-a",
            "expectedSessionId": "session-a",
            "order": "parts",
        }))
        .unwrap();
        assert_eq!(parts.order, Some(PlaybackOrderDto::Parts));
    }

    #[test]
    fn lc116_the_viewer_knows_a_shared_file() {
        use mypikpak_domain::playback::{MediaCategory, MediaEntryRef};

        let make = |entry_id: &str| BootstrappedPlayback {
            opened: OpenedPlayback {
                key: SessionKey {
                    playback_id: PlaybackId("pb-1".into()),
                    window_label: WindowLabel("viewer-1".into()),
                    generation: 1,
                },
                state: PlaybackState::default(),
                film: FilmQueue {
                    items: vec![MediaEntryRef {
                        width: None,
                        height: None,
                        entry_id: EntryId(entry_id.into()),
                        entry_name: "photo.jpg".into(),
                        category: MediaCategory::Image,
                        parent_id: None,
                        size_bytes: None,
                        modified_at: None,
                    }],
                    index: 0,
                    total: 1,
                    truncated: false,
                },
                variants: Vec::new(),
                resume_from_ms: None,
            },
            expected_session_id: "session-a".into(),
        };

        let shared = PlaybackBootstrapResultDto::from_bootstrapped(
            make("shared:handle1:file1"),
            vec![ViewerHostActionNameDto::SaveShared],
        );
        assert!(shared.shared);
        assert_eq!(
            serde_json::to_value(&shared).unwrap().get("shared"),
            Some(&json!(true))
        );

        let own = PlaybackBootstrapResultDto::from_bootstrapped(make("own-file-1"), Vec::new());
        assert!(!own.shared);
        assert_eq!(
            serde_json::to_value(&own).unwrap().get("shared"),
            Some(&json!(false))
        );
    }

    #[test]
    fn sai_r12_feedback_kinds_and_empty_run_fields() {
        let with_run = WorkspaceFeedbackDto {
            playback_id: None,
            viewer_window_id: None,
            workspace_window_id: "workspace".into(),
            generation: None,
            expected_session_id: "session-a".into(),
            kind: WorkspaceFeedbackKindDto::SubtitleAiContinues,
            action: None,
            entry_id: None,
            entry_name: Some("film.mp4".into()),
            outcome_code: None,
            message_key: None,
            affected_count: None,
            run_id: Some("run-1".into()),
        };
        let value = serde_json::to_value(&with_run).unwrap();
        assert_eq!(value.get("kind"), Some(&json!("subtitleAiContinues")));
        assert_eq!(value.get("runId"), Some(&json!("run-1")));
        assert_eq!(value.get("entryName"), Some(&json!("film.mp4")));

        let empty = WorkspaceFeedbackDto {
            run_id: None,
            entry_name: None,
            kind: WorkspaceFeedbackKindDto::SubtitleAiFailed,
            ..with_run
        };
        let empty_value = serde_json::to_value(&empty).unwrap();
        assert_eq!(empty_value.get("kind"), Some(&json!("subtitleAiFailed")));
        assert_eq!(empty_value.get("runId"), None);
        assert_eq!(empty_value.get("entryName"), None);
        assert_eq!(
            serde_json::to_value(WorkspaceFeedbackKindDto::SubtitleAiDone).unwrap(),
            json!("subtitleAiDone")
        );
    }
}
