/// Deterministic fake scenarios (§6.7.3.5 / M8b).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PlaybackScenario {
    /// Image opens on the first attempt; no resumable progress is written.
    ImageOk,
    /// The first image load fails (frame 199), the retry succeeds (200).
    ImageLoadFailOnce,
    /// The image film holds exactly one item; stepping reports the boundary (201).
    ImageSingleItem,
    /// The stream grant expires (194): the refresh attempt fails, the
    /// session stays Failed(LinkExpired).
    StreamExpired,
    /// Reconnect succeeds (195 -> 196): refresh returns a new grant, the
    /// session resumes on a new generation.
    ReconnectOk,
    /// Reconnect fails on controller start after refresh succeeds.
    ReconnectFail,
    /// Variant switch fails at the controller and falls back to the old stream.
    VariantSwitchFail,
    /// Every variant of the media item is unselectable -> media_unavailable.
    VariantAllUnselectable,
    /// Picking/loading a local subtitle fails -> SubtitleUnavailable.
    SubtitleReadFail,
    /// The server subtitle library has no match for the video.
    ServerSubtitleEmpty,
    /// The server subtitle query fails.
    ServerSubtitleError,
    /// Same-folder subtitles and embedded Chinese track for VWR-B19.
    SubtitleAuto,
    /// TracksChanged scenario: controller reports embedded audio/subtitle tracks.
    TracksChanged,
    /// A seeded resumable history row exists: opening restores its position (30).
    ResumeAvailable,
    /// One resumable and one unavailable row are seeded for the history list.
    HistorySeededBothStatuses,
    /// Progress that arrives after a history clear must not resurrect rows.
    LateProgressAfterClear,
    /// Two viewer windows own independent sessions; closing A leaves B alive.
    CrossWindowOwnership,
}
