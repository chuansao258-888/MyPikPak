//! VWR-B13 (PERF-V1 Phase 0): the debug switch-timeline port owned by core.
//!
//! `reopen` reports its four milestones through this port, keyed by
//! `window_label` only. Core never depends on the desktop shell; the default
//! port is a no-op and release builds attach no-op implementations, so the
//! marks produce no output there. No URL, grant, token or path ever crosses
//! this port (VWR-B10).

/// Milestones of one step/select switch as seen from core.
pub trait PlaybackDiag: Send + Sync {
    /// The descriptor (and initial grant) for the target entry is resolved.
    /// `source` is `"network"` or `"cache"`.
    fn switch_resolve_done(&self, window: &str, source: &'static str);
    /// The candidate controller accepted the new session key.
    fn switch_started(&self, window: &str);
    /// The new generation is committed and pending events drained.
    fn switch_committed(&self, window: &str);
    /// The previous generation's controller release returned.
    fn switch_old_released(&self, window: &str);
    fn subtitle_auto_done(&self, _key: &mypikpak_domain::playback::SessionKey) {}
    /// Stable outcome code from the controller adapter, without error details.
    fn controller_release_outcome(&self, _outcome: &'static str) {}
    /// The subtitle-choice store refused a write. `kind` is the choice kind only.
    fn subtitle_choice_refused(&self, _kind: &str) {}
}

/// Default port: prints nothing in every build profile.
pub struct NoopPlaybackDiag;

impl PlaybackDiag for NoopPlaybackDiag {
    fn switch_resolve_done(&self, _window: &str, _source: &'static str) {}
    fn switch_started(&self, _window: &str) {}
    fn switch_committed(&self, _window: &str) {}
    fn switch_old_released(&self, _window: &str) {}
}
