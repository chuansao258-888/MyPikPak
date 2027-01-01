/// M8-R98 step 1: timeline marks that may appear at most once per open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaybackTimelineOnce {
    ResolveDone,
    FileLoaded,
    FirstRestart,
}

/// Debug-only playback start timeline (M8-R98 step 1): one
/// `op=playback_timeline` line per mark, every `t_ms` relative to
/// `open_ipc_start` and tagged with the per-open counter. Release builds keep
/// only the no-op shims below and print nothing.
#[cfg(debug_assertions)]
mod playback_timeline {
    use std::{sync::Mutex, time::Instant};

    use super::super::{DiagEvent, LogLevel, log_event};
    use super::PlaybackTimelineOnce;
    use crate::limits::TIMELINE_CLICK_FRESH_WINDOW as CLICK_FRESH_WINDOW;

    const UI_MARK_EVENT: &str = "diag:playback-mark";

    pub fn line(mark: &str, t_ms: i64, open: u64) -> String {
        format!("mypikpak-diag op=playback_timeline mark={mark} t_ms={t_ms} open={open}")
    }

    /// Signed distance from `origin`, so a UI mark that predates the open is
    /// printed as a negative offset instead of being clamped to zero.
    pub(super) fn offset_ms(at: Instant, origin: Instant) -> i64 {
        match at.checked_duration_since(origin) {
            Some(after) => after.as_millis() as i64,
            None => -(origin.duration_since(at).as_millis() as i64),
        }
    }

    /// Timeline of the newest open. A new open resets the once-flags, so a
    /// second `PLAYBACK_RESTART` in the same open never re-emits `first_restart`.
    pub struct OpenTimeline {
        open: u64,
        origin: Option<Instant>,
        pending_click: Option<Instant>,
        /// The UI's `click` event races the open IPC and usually lands after
        /// `open_ipc_start`. R98-B: such a click is printed for the current
        /// open instead of being deferred until it is stale.
        click_printed: bool,
        resolve_done: bool,
        file_loaded: bool,
        first_restart: bool,
    }

    impl OpenTimeline {
        pub const fn empty() -> Self {
            Self {
                open: 0,
                origin: None,
                pending_click: None,
                click_printed: false,
                resolve_done: false,
                file_loaded: false,
                first_restart: false,
            }
        }

        pub fn start_open(&mut self, now: Instant) -> Vec<String> {
            self.open += 1;
            self.origin = Some(now);
            self.resolve_done = false;
            self.file_loaded = false;
            self.first_restart = false;
            self.click_printed = false;
            let click = self.pending_click.take().filter(|at| {
                now.checked_duration_since(*at)
                    .is_some_and(|lag| lag < CLICK_FRESH_WINDOW)
            });
            let mut lines = Vec::with_capacity(2);
            if let Some(at) = click {
                lines.push(line("click", offset_ms(at, now), self.open));
            }
            lines.push(line("open_ipc_start", 0, self.open));
            lines
        }

        pub fn mark_at(&self, name: &str, now: Instant) -> Option<String> {
            self.origin
                .map(|origin| line(name, offset_ms(now, origin), self.open))
        }

        pub fn mark_once_at(&mut self, mark: PlaybackTimelineOnce, now: Instant) -> Option<String> {
            self.origin?;
            let name = match mark {
                PlaybackTimelineOnce::ResolveDone if !self.resolve_done => {
                    self.resolve_done = true;
                    "resolve_done"
                }
                PlaybackTimelineOnce::FileLoaded if !self.file_loaded => {
                    self.file_loaded = true;
                    "file_loaded"
                }
                PlaybackTimelineOnce::FirstRestart if !self.first_restart => {
                    self.first_restart = true;
                    "first_restart"
                }
                _ => return None,
            };
            self.mark_at(name, now)
        }

        /// `at` is the UI-side moment (lead-corrected); `now` is when the mark
        /// arrived. A click arriving shortly after its open belongs to that
        /// open (the UI emits it asynchronously next to the open IPC) and is
        /// printed immediately, even when `at` predates `open_ipc_start`.
        pub fn note_ui_mark_at(&mut self, name: &str, at: Instant, now: Instant) -> Option<String> {
            match name {
                "click" => {
                    let arrives_fresh = self.origin.is_some_and(|origin| {
                        now.saturating_duration_since(origin) < CLICK_FRESH_WINDOW
                    });
                    if !arrives_fresh || self.click_printed {
                        self.pending_click = Some(at);
                        None
                    } else {
                        self.click_printed = true;
                        self.pending_click = None;
                        self.mark_at("click", at)
                    }
                }
                "cover_hidden" => self.mark_at("cover_hidden", at),
                _ => None,
            }
        }
    }

    static TIMELINE: Mutex<OpenTimeline> = Mutex::new(OpenTimeline::empty());
    /// Ring of the emitted lines so the delivery chain is assertable from
    /// tests (`playback_timeline_lines`); debug module, never compiled in release.
    static LINES: Mutex<std::collections::VecDeque<String>> =
        Mutex::new(std::collections::VecDeque::new());

    pub(super) fn emit(lines: impl IntoIterator<Item = String>) {
        for line in lines {
            let stripped = line.strip_prefix("mypikpak-diag ").unwrap_or(&line);
            let mut op = "playback_timeline";
            let mut fields: Vec<(&str, &str)> = Vec::new();
            for token in stripped.split_whitespace() {
                let Some((key, value)) = token.split_once('=') else {
                    continue;
                };
                if key == "op" {
                    op = value;
                } else {
                    fields.push((key, value));
                }
            }
            log_event(
                LogLevel::Debug,
                "timeline",
                &DiagEvent {
                    op,
                    code: "-",
                    elapsed_ms: None,
                    fields: &fields,
                },
            );
            let mut ring = mypikpak_core::sync::lock(&LINES);
            if ring.len() >= 256 {
                ring.pop_front();
            }
            ring.push_back(line);
        }
    }

    #[doc(hidden)]
    pub fn timeline_lines() -> Vec<String> {
        mypikpak_core::sync::lock(&LINES).iter().cloned().collect()
    }

    #[doc(hidden)]
    pub fn reset_timeline() {
        *timeline() = OpenTimeline::empty();
        mypikpak_core::sync::lock(&LINES).clear();
        super::switch::reset();
    }

    fn timeline() -> std::sync::MutexGuard<'static, OpenTimeline> {
        mypikpak_core::sync::lock(&TIMELINE)
    }

    pub fn open_start() {
        emit(timeline().start_open(crate::platform::clock::monotonic_now()));
    }

    pub fn mark(name: &str) {
        emit(timeline().mark_at(name, crate::platform::clock::monotonic_now()));
    }

    pub fn mark_once(mark: PlaybackTimelineOnce) {
        emit(timeline().mark_once_at(mark, crate::platform::clock::monotonic_now()));
    }

    pub fn ui_mark(name: &str, mark_at: f64, sent_at: f64) {
        let now = crate::platform::clock::monotonic_now();
        let lead = sent_at - mark_at;
        if !lead.is_finite() {
            return;
        }
        let at = now
            .checked_sub(crate::limits::timeline_ui_lead(lead))
            .unwrap_or(now);
        emit(timeline().note_ui_mark_at(name, at, now));
    }

    #[derive(serde::Deserialize)]
    struct UiMark {
        mark: String,
        #[serde(rename = "markAt")]
        mark_at: f64,
        #[serde(rename = "sentAt")]
        sent_at: f64,
    }

    /// Attaches the UI-side mark channel to a running app.
    ///
    /// `core:event:allow-emit` is intentionally absent from the release
    /// capability files, so a debug build grants it at runtime for the windows
    /// that send marks (`workspace` for `click`, viewer windows for
    /// `cover_hidden`) before listening for the event.
    pub fn attach<R: tauri::Runtime>(handle: &tauri::AppHandle<R>) {
        use tauri::{Listener, Manager};
        let capability = tauri::ipc::CapabilityBuilder::new("m8-r98-playback-timeline")
            .windows(["workspace", "viewer", "viewer-*"])
            .permission("core:event:allow-emit");
        // A debug-only diagnostic channel must never take the app down: without
        // the grant no mark arrives, so no listener is registered either.
        if handle.add_capability(capability).is_ok() {
            handle.listen(UI_MARK_EVENT, |event| {
                if let Ok(mark) = serde_json::from_str::<UiMark>(event.payload()) {
                    ui_mark(&mark.mark, mark.mark_at, mark.sent_at);
                }
            });
        }
    }

    #[cfg(test)]
    mod tests {
        use std::time::Duration;

        use super::*;

        #[test]
        fn line_matches_the_timeline_contract() {
            assert_eq!(
                line("open_ipc_start", 0, 7),
                "mypikpak-diag op=playback_timeline mark=open_ipc_start t_ms=0 open=7"
            );
            assert_eq!(
                line("click", -42, 7),
                "mypikpak-diag op=playback_timeline mark=click t_ms=-42 open=7"
            );
        }

        #[test]
        fn second_restart_does_not_remark_and_a_new_open_resets() {
            let started = crate::platform::clock::monotonic_now();
            let mut state = OpenTimeline::empty();
            assert_eq!(
                state.start_open(started),
                vec![line("open_ipc_start", 0, 1)]
            );
            let later = started + Duration::from_millis(900);
            assert_eq!(
                state.mark_once_at(PlaybackTimelineOnce::FirstRestart, later),
                Some(line("first_restart", 900, 1))
            );
            assert_eq!(
                state.mark_once_at(
                    PlaybackTimelineOnce::FirstRestart,
                    started + Duration::from_millis(1_500)
                ),
                None
            );
            let reopened = started + Duration::from_secs(3);
            assert_eq!(
                state.start_open(reopened),
                vec![line("open_ipc_start", 0, 2)]
            );
            assert_eq!(
                state.mark_once_at(PlaybackTimelineOnce::FirstRestart, reopened),
                Some(line("first_restart", 0, 2))
            );
        }

        #[test]
        fn once_marks_are_independent_and_stale_opens_are_silent() {
            let started = crate::platform::clock::monotonic_now();
            let mut state = OpenTimeline::empty();
            assert_eq!(state.mark_at("loadfile_sent", started), None);
            assert_eq!(
                state.mark_once_at(PlaybackTimelineOnce::FileLoaded, started),
                None
            );
            state.start_open(started);
            assert_eq!(
                state.mark_once_at(PlaybackTimelineOnce::FileLoaded, started),
                Some(line("file_loaded", 0, 1))
            );
            assert_eq!(
                state.mark_once_at(PlaybackTimelineOnce::ResolveDone, started),
                Some(line("resolve_done", 0, 1))
            );
        }

        #[test]
        fn a_fresh_pending_click_prints_before_the_open_and_only_once() {
            let started = crate::platform::clock::monotonic_now();
            let mut state = OpenTimeline::empty();
            assert_eq!(
                state.note_ui_mark_at(
                    "click",
                    started - Duration::from_millis(40),
                    started - Duration::from_millis(40)
                ),
                None
            );
            assert_eq!(
                state.start_open(started),
                vec![line("click", -40, 1), line("open_ipc_start", 0, 1)]
            );
            assert_eq!(
                state.start_open(started),
                vec![line("open_ipc_start", 0, 2)]
            );
        }

        #[test]
        fn a_stale_pending_click_is_dropped() {
            let started = crate::platform::clock::monotonic_now();
            let mut state = OpenTimeline::empty();
            state.note_ui_mark_at(
                "click",
                started - CLICK_FRESH_WINDOW,
                started - CLICK_FRESH_WINDOW,
            );
            assert_eq!(
                state.start_open(started),
                vec![line("open_ipc_start", 0, 1)]
            );
        }

        #[test]
        fn an_unknown_ui_mark_is_ignored_and_cover_hidden_is_timed() {
            let started = crate::platform::clock::monotonic_now();
            let mut state = OpenTimeline::empty();
            state.start_open(started);
            assert_eq!(state.note_ui_mark_at("entry-42", started, started), None);
            assert_eq!(
                state.note_ui_mark_at(
                    "cover_hidden",
                    started + Duration::from_millis(1_200),
                    started + Duration::from_millis(1_200)
                ),
                Some(line("cover_hidden", 1_200, 1))
            );
        }

        // R98-B regression: the UI emits `click` right before the open IPC, but
        // the dynamic import on the UI side and the two IPC legs race, so in
        // live use the mark lands AFTER `open_ipc_start` has been printed. The
        // old code only ever printed a click at the NEXT open (and then dropped
        // it as stale because users watch the video for more than 2 s), so no
        // `mark=click` line was ever emitted in the live measurement.
        #[test]
        fn a_click_arriving_after_its_open_is_printed_for_that_open() {
            let started = crate::platform::clock::monotonic_now();
            let mut state = OpenTimeline::empty();
            state.start_open(started);
            assert_eq!(
                state.note_ui_mark_at(
                    "click",
                    started + Duration::from_millis(12),
                    started + Duration::from_millis(12)
                ),
                Some(line("click", 12, 1))
            );
            // A second click for the same open is the NEXT open's click.
            assert_eq!(
                state.note_ui_mark_at(
                    "click",
                    started + Duration::from_millis(20),
                    started + Duration::from_millis(20)
                ),
                None
            );
            let next = started + Duration::from_millis(1_900);
            assert_eq!(
                state.start_open(next),
                vec![line("click", -1_880, 2), line("open_ipc_start", 0, 2)]
            );
            assert_eq!(
                state.note_ui_mark_at(
                    "click",
                    next + Duration::from_millis(9),
                    next + Duration::from_millis(9)
                ),
                Some(line("click", 9, 2))
            );
        }

        #[test]
        fn a_click_more_than_two_seconds_into_the_open_belongs_to_the_next_one() {
            let started = crate::platform::clock::monotonic_now();
            let mut state = OpenTimeline::empty();
            state.start_open(started);
            let late = started + Duration::from_secs(5);
            assert_eq!(state.note_ui_mark_at("click", late, late), None);
            let next = late + Duration::from_millis(250);
            assert_eq!(
                state.start_open(next),
                vec![line("click", -250, 2), line("open_ipc_start", 0, 2)]
            );
        }

        // The exact live race: the open IPC lands first, the click is processed
        // microseconds later with a small send lead, so its corrected `at` is
        // still BEFORE `open_ipc_start`. It must print for THIS open.
        #[test]
        fn a_click_processed_just_after_the_open_prints_even_when_at_precedes_origin() {
            let started = crate::platform::clock::monotonic_now();
            let mut state = OpenTimeline::empty();
            state.start_open(started);
            assert_eq!(
                state.note_ui_mark_at(
                    "click",
                    started - Duration::from_millis(1),
                    started + Duration::from_millis(1)
                ),
                Some(line("click", -1, 1))
            );
        }
    }
}

/// VWR-B13 (PERF-V1 Phase 0): the switch-timeline engine, debug-only.
#[cfg(debug_assertions)]
mod switch;

#[cfg(debug_assertions)]
pub use playback_timeline::{
    attach as playback_timeline_attach, mark as playback_timeline_mark,
    mark_once as playback_timeline_mark_once, open_start as playback_timeline_open_start,
    reset_timeline as playback_timeline_reset, timeline_lines as playback_timeline_lines,
};

#[cfg(debug_assertions)]
pub use switch::{
    PlaybackSwitchDiag, next_instance_id as playback_switch_instance_id, playback_switch_bind,
    playback_switch_native_mark, playback_switch_return, playback_switch_start,
};

#[cfg(not(debug_assertions))]
pub fn playback_timeline_open_start() {}

#[cfg(not(debug_assertions))]
pub fn playback_timeline_mark(_name: &str) {}

#[cfg(not(debug_assertions))]
pub fn playback_timeline_mark_once(_mark: PlaybackTimelineOnce) {}

#[cfg(not(debug_assertions))]
pub struct PlaybackSwitchDiag;

// Release builds compile the switch diagnostics to no-ops (VWR-B13); the
// facade functions below keep every call site free of cfg attributes.
#[cfg(not(debug_assertions))]
impl mypikpak_core::playback::PlaybackDiag for PlaybackSwitchDiag {
    fn switch_resolve_done(&self, _window: &str, _source: &'static str) {}
    fn switch_started(&self, _window: &str) {}
    fn switch_committed(&self, _window: &str) {}
    fn switch_old_released(&self, _window: &str) {}
    fn subtitle_auto_done(&self, _key: &mypikpak_domain::playback::SessionKey) {}
    // reuse-ignore: release twin of PlaybackSwitchDiag; the debug impl lives in timeline/switch.rs
    fn subtitle_choice_refused(&self, kind: &str) {
        // Kind only: never a name or an id.
        crate::platform::diag::record_detail("playback.subtitle_choice", "store_refused", kind);
    }
}

#[cfg(not(debug_assertions))]
pub fn playback_switch_start(_window: &str) -> u64 {
    0
}

#[cfg(not(debug_assertions))]
pub fn playback_switch_return(_window: &str, _request: u64) {}

#[cfg(not(debug_assertions))]
pub fn playback_switch_bind(_window: &str, _instance: u64) {}

#[cfg(not(debug_assertions))]
pub fn playback_switch_native_mark(_instance: u64, _mark: &str) {}

#[cfg(not(debug_assertions))]
pub fn playback_switch_instance_id() -> u64 {
    0
}

#[cfg(all(test, not(debug_assertions)))]
mod release_noop_tests {
    use super::*;
    use mypikpak_core::playback::PlaybackDiag;

    /// Proof for VWR-B13 that a release build carries no switch timeline: the
    /// facades accept every call, return the inert attempt id and record
    /// nothing (no state, no output, no panic).
    #[test]
    fn release_switch_timeline_facades_are_noops() {
        let request = playback_switch_start("viewer-1");
        playback_switch_bind("viewer-1", request + 7);
        playback_switch_native_mark(request + 7, "loadfile_sent");
        let diag = PlaybackSwitchDiag;
        diag.switch_resolve_done("viewer-1", "network");
        diag.switch_started("viewer-1");
        diag.switch_old_released("viewer-1");
        diag.switch_committed("viewer-1");
        playback_switch_return("viewer-1", request);
        assert_eq!(request, 0);
    }
}
