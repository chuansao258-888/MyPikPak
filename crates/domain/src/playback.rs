use std::fmt;

use serde::{Deserialize, Serialize};
use specta::Type;

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Type)]
#[serde(transparent)]
pub struct PlaybackId(pub String);
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Type)]
#[serde(transparent)]
pub struct WindowLabel(pub String);
use crate::drive::EntryCategory;
pub use crate::drive::EntryId;
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SessionKey {
    pub playback_id: PlaybackId,
    pub window_label: WindowLabel,
    pub generation: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MediaEntryRef {
    #[serde(default)]
    pub width: Option<u32>,
    #[serde(default)]
    pub height: Option<u32>,
    pub entry_id: EntryId,
    pub entry_name: String,
    pub category: MediaCategory,
    pub parent_id: Option<EntryId>,
    #[serde(default)]
    #[specta(type = Option<f64>)]
    pub size_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modified_at: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum MediaCategory {
    Video,
    Image,
    Audio,
    Text,
    // LC-57: the viewer opens such a file with the card 此格式暂不支持预览 only.
    // It has no stream, thumbnail, subtitle, resume position or neighbours.
    // (Plain comment: a doc comment makes the TS generator split the line.)
    NoPreview,
}

impl MediaCategory {
    /// LC-57: the one rule for how the viewer shows a listed entry. Every
    /// provider and the local film use it, so they cannot disagree on a file.
    /// `None` is a folder, the only entry that never opens a viewer.
    pub fn of_entry(category: EntryCategory, name: &str) -> Option<Self> {
        match category {
            EntryCategory::Folder => None,
            EntryCategory::Video => Some(Self::Video),
            EntryCategory::Image => Some(Self::Image),
            EntryCategory::Audio => Some(Self::Audio),
            EntryCategory::Doc | EntryCategory::Other if is_text_like_name(name) => {
                Some(Self::Text)
            }
            EntryCategory::Doc | EntryCategory::Archive | EntryCategory::Other => {
                Some(Self::NoPreview)
            }
        }
    }

    /// Video and audio have streams to choose from. Every other file opens
    /// without a stream request.
    pub fn has_streams(self) -> bool {
        matches!(self, Self::Video | Self::Audio)
    }
}

/// A file whose text the viewer can show, by its extension.
pub fn is_text_like_name(name: &str) -> bool {
    const EXTENSIONS: &[&str] = &[
        "txt", "md", "log", "json", "csv", "xml", "yaml", "yml", "ini", "srt", "ass", "vtt", "nfo",
        "js", "ts", "py", "rs", "go", "java", "c", "cpp", "h", "sh", "ps1", "bat", "html", "css",
    ];
    name.rsplit_once('.')
        .is_some_and(|(_, ext)| EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()))
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MediaVariant {
    pub variant_id: String,
    pub label: VariantLabel,
    pub selectable: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum VariantLabel {
    #[serde(rename = "原画")]
    Original,
    #[serde(rename = "720p")]
    P720,
    #[serde(rename = "480p")]
    P480,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum PlaybackRate {
    R0_5,
    #[default]
    R1_0,
    R1_25,
    R1_5,
    R2_0,
    R3_0,
}

impl PlaybackRate {
    pub const ALL: [Self; 6] = [
        Self::R0_5,
        Self::R1_0,
        Self::R1_25,
        Self::R1_5,
        Self::R2_0,
        Self::R3_0,
    ];

    pub const fn millis(self) -> u32 {
        match self {
            Self::R0_5 => 500,
            Self::R1_0 => 1_000,
            Self::R1_25 => 1_250,
            Self::R1_5 => 1_500,
            Self::R2_0 => 2_000,
            Self::R3_0 => 3_000,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum TrackKind {
    Audio,
    Subtitle,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MediaTrack {
    pub track_id: String,
    pub kind: TrackKind,
    pub label: String,
    pub language: Option<String>,
    pub embedded: bool,
    #[serde(skip)]
    pub ff_index: Option<u32>,
    #[serde(skip)]
    pub forced: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum SubtitleMenuSource {
    Embedded,
    Cloud,
    Server,
    Local,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum SubtitleOrigin {
    Auto,
    User,
    Remembered,
}

#[derive(Debug, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleMenuItem {
    pub candidate_id: String,
    pub label: String,
    pub lang: Option<String>,
    pub forced: bool,
    pub selected: bool,
    pub notice: Option<String>,
}

#[derive(Debug, Serialize, Type)]
pub struct SubtitleMenuGroup {
    pub source: SubtitleMenuSource,
    pub items: Vec<SubtitleMenuItem>,
}

#[derive(Debug, Serialize, Type)]
pub struct SubtitleCandidates {
    pub groups: Vec<SubtitleMenuGroup>,
    pub origin: SubtitleOrigin,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum SubtitleFormat {
    Srt,
    Vtt,
    Ass,
    Ssa,
}

impl SubtitleFormat {
    /// MED-02: a subtitle is recognised by its extension only; server MIME
    /// types are unreliable. `extension` carries no leading dot.
    pub fn from_extension(extension: &str) -> Option<Self> {
        [Self::Srt, Self::Vtt, Self::Ass, Self::Ssa]
            .into_iter()
            .find(|format| extension.eq_ignore_ascii_case(format.extension()))
    }

    pub const fn extension(self) -> &'static str {
        match self {
            Self::Srt => "srt",
            Self::Vtt => "vtt",
            Self::Ass => "ass",
            Self::Ssa => "ssa",
        }
    }
}

/// One hit of the server subtitle library (MED-01), field names as on the
/// wire; `fingerprintf_score` is the server's own misspelling. `url` is a
/// presigned direct link: the type is deliberately not serializable and
/// `Debug` redacts it. `gcid`/`cid` identify the subtitle file and
/// `duration` is the subtitle's own length in ms. `languages` is observed as
/// `[""]` and must never drive a UI label.
#[derive(Clone, PartialEq)]
pub struct ServerSubtitleMatch {
    pub gcid: String,
    pub cid: String,
    pub url: String,
    pub ext: String,
    pub name: String,
    pub duration: Option<u64>,
    pub languages: Vec<String>,
    pub source: Option<i64>,
    pub score: Option<f64>,
    pub fingerprintf_score: Option<f64>,
}

impl fmt::Debug for ServerSubtitleMatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ServerSubtitleMatch")
            .field("ext", &self.ext)
            .field("url", &"[REDACTED]")
            .finish_non_exhaustive()
    }
}

/// What the viewer may see of a server match: a session-bound handle plus the
/// display fields.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerSubtitleInfo {
    pub match_id: String,
    pub name: String,
    pub ext: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PickedSubtitleInfo {
    pub grant_id: String,
    pub file_name: String,
    pub format: SubtitleFormat,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExternalPlayer {
    pub app_id: String,
    pub display_name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum PlaybackPhase {
    Loading,
    Playing,
    Paused,
    Buffering,
    Reconnecting,
    Ended,
    Failed(PlaybackFailure),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlaybackState {
    pub phase: PlaybackPhase,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub variant_id: Option<String>,
    pub rate: PlaybackRate,
    pub volume: u8,
    pub muted: bool,
    pub audio_track: Option<String>,
    pub subtitle_track: Option<String>,
    pub tracks: Vec<MediaTrack>,
}

impl Default for PlaybackState {
    fn default() -> Self {
        Self {
            phase: PlaybackPhase::Loading,
            position_ms: 0,
            duration_ms: 0,
            variant_id: None,
            rate: PlaybackRate::R1_0,
            volume: 100,
            muted: false,
            audio_track: None,
            subtitle_track: None,
            tracks: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum PlaybackFailure {
    LinkExpired,
    // FB-12: upstream chunk transfer failure (timeout/IO/5xx/short chunk),
    // not an expired CDN link.
    NetworkFailed,
    QualityFallback,
    SubtitleUnavailable,
    MediaUnavailable,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlaybackEvent {
    pub session: SessionKey,
    pub kind: PlaybackEventKind,
    pub state: Option<PlaybackState>,
    pub position_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tracks: Option<Vec<MediaTrack>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub film: Option<FilmQueue>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum PlaybackEventKind {
    StateChanged,
    PositionTick,
    Buffering,
    Failed,
    Closed,
    TracksChanged,
    SubtitleCandidatesChanged,
    /// M8-R26: the keep-long-edge toggle reaches the viewer with its value.
    KeepLongEdge {
        keep: bool,
    },
    // PERF-F05: background sibling queue update after open (plain comment:
    // a doc comment here makes the TS generator emit a trailing-space line).
    FilmChanged,
    SubtitleAutoSelected {
        kind: SubtitleAutoKind,
        label: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum SubtitleAutoKind {
    Embedded,
    Cloud,
    Server,
    Off,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FilmQueue {
    pub items: Vec<MediaEntryRef>,
    pub index: u32,
    pub total: u32,
    pub truncated: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HistoryEntry {
    pub entry_id: EntryId,
    pub entry_name: String,
    pub category: MediaCategory,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub status: HistoryStatus,
    pub updated_at: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryCursor {
    pub updated_at: i64,
    pub entry_id: EntryId,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryPage {
    pub entries: Vec<HistoryEntry>,
    pub next_cursor: Option<HistoryCursor>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum HistoryStatus {
    Resumable,
    Unavailable,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum HistoryFilter {
    #[default]
    All,
    Resumable,
    Unavailable,
}

/// One server-owned TYPE_PLAY event. Missing file metadata means the original
/// item is no longer available, while absent progress fields decode as zero.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ServerPlayEvent {
    pub event_id: String,
    pub file_id: String,
    pub entry: Option<MediaEntryRef>,
    pub play_seconds: u64,
    pub play_duration: u64,
    pub updated_time: String,
    pub thumbnail: Option<String>,
    pub unavailable: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerPlayPage {
    pub events: Vec<ServerPlayEvent>,
    pub next_page_token: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub enum HistoryClearScope {
    Entry(EntryId),
    All,
}

#[derive(Clone, PartialEq, Eq)]
pub struct HistoryClearToken(String);
impl HistoryClearToken {
    pub fn new(value: String) -> Self {
        Self(value)
    }
    pub fn expose(&self) -> &str {
        &self.0
    }
}
impl fmt::Debug for HistoryClearToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("HistoryClearToken([REDACTED])")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum HistoryWriteVerdict {
    Recorded,
    StaleEpoch,
    StaleSession,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProgressReason {
    Tick,
    Pause,
    Seek,
    Switch,
    Close,
    Ended,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlaybackAction {
    Play,
    Pause,
    Toggle,
    StepPrev,
    StepNext,
    /// M8-R28: film-thumbnail jump; the target must be in the current queue.
    Select(EntryId),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub enum ViewerHostAction {
    Share,
    Star,
    ShowDetails,
    DownloadToDevice,
    Move,
    Copy,
    Rename,
    MoveToTrash,
    OpenDefaultApp,
    // LC-55: turns the shown `.tar` back into a folder.
    UnpackTar,
    // LC-116: asks the share page in the workspace to save this shared entry.
    SaveShared,
    KeepLongEdge(bool),
}

#[derive(Clone, PartialEq, Eq)]
pub struct StreamGrant(String);
impl StreamGrant {
    pub fn new(value: String) -> Self {
        Self(value)
    }
    pub fn expose(&self) -> &str {
        &self.0
    }
}
impl fmt::Debug for StreamGrant {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("StreamGrant([REDACTED])")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Compile-time "does not implement Serialize" assertion (static_assertions
    // style without new dependencies): the call only type-checks while the two
    // marker impls cannot apply at once; deriving Serialize on the probed type
    // turns it into an ambiguity error and the crate stops compiling.
    mod not_serializable {
        pub trait AmbiguousIfSerialize<A> {
            fn assert() {}
        }
        impl<T: ?Sized> AmbiguousIfSerialize<()> for T {}
        impl<T: ?Sized + serde::Serialize> AmbiguousIfSerialize<bool> for T {}
    }

    #[test]
    fn stream_grants_are_never_serializable() {
        <StreamGrant as not_serializable::AmbiguousIfSerialize<_>>::assert();
        <HistoryClearToken as not_serializable::AmbiguousIfSerialize<_>>::assert();
        <Option<StreamGrant> as not_serializable::AmbiguousIfSerialize<_>>::assert();
        <ServerSubtitleMatch as not_serializable::AmbiguousIfSerialize<_>>::assert();
    }

    #[test]
    fn keep_long_edge_event_carries_its_value() {
        let event = PlaybackEvent {
            session: SessionKey {
                playback_id: PlaybackId("p".into()),
                window_label: WindowLabel("w".into()),
                generation: 1,
            },
            kind: PlaybackEventKind::KeepLongEdge { keep: true },
            state: None,
            position_ms: None,
            tracks: None,
            film: None,
        };
        let json = serde_json::to_string(&event).expect("serializes");
        assert!(json.contains("keepLongEdge") && json.contains("true"));
    }

    #[test]
    fn domain_dtos_round_trip_camel_case_and_reject_unknown_fields() {
        let value = HistoryEntry {
            entry_id: EntryId("e".into()),
            entry_name: "name".into(),
            category: MediaCategory::Video,
            position_ms: 1,
            duration_ms: 2,
            status: HistoryStatus::Resumable,
            updated_at: 3,
        };
        let json = serde_json::to_string(&value).unwrap();
        assert!(json.contains("entryId") && json.contains("updatedAt"));
        assert_eq!(serde_json::from_str::<HistoryEntry>(&json).unwrap(), value);
        assert!(
            serde_json::from_str::<HistoryEntry>(&json.replace("}", ",\"unknown\":1}")).is_err()
        );
    }
}

#[cfg(test)]
mod image_dimension_tests {
    use super::*;

    #[test]
    fn film_item_dimensions_serialize_and_round_trip() {
        let item = MediaEntryRef {
            entry_id: EntryId("image".into()),
            entry_name: "image.jpg".into(),
            category: MediaCategory::Image,
            parent_id: None,
            size_bytes: None,
            modified_at: None,
            width: Some(1920),
            height: Some(1080),
        };
        let json = serde_json::to_value(&item).unwrap();
        assert_eq!(json["width"], 1920);
        assert_eq!(json["height"], 1080);
        assert_eq!(serde_json::from_value::<MediaEntryRef>(json).unwrap(), item);
    }
}
