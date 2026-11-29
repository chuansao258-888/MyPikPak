use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::Instant,
};

use crate::ipc::error::IpcError;

const OPERATIONS: [&str; 10] = [
    "transfer.pick_directory",
    "transfer.enqueue_download",
    "transfer.get_snapshot",
    "transfer.subscribe",
    "transfer.pause",
    "transfer.resume",
    "transfer.retry",
    "transfer.cancel",
    "transfer.remove",
    "transfer.reveal",
];

static COUNTS: [AtomicU64; 10] = [const { AtomicU64::new(0) }; 10];

/// Stable event codes, counts and durations only; never paths or URLs.
pub fn record(operation: &str, code: &str, elapsed_ms: u64) {
    if let Some(index) = OPERATIONS.iter().position(|op| *op == operation) {
        COUNTS[index].fetch_add(1, Ordering::Relaxed);
    }
    if cfg!(debug_assertions) {
        eprintln!("mypikpak-diag op={operation} code={code} elapsed_ms={elapsed_ms}");
    }
}

pub fn record_detail(operation: &str, code: &str, detail: &str) {
    if cfg!(debug_assertions) {
        eprintln!("mypikpak-diag op={operation} code={code} detail={detail}");
    }
}

pub fn count(operation: &str) -> u64 {
    OPERATIONS
        .iter()
        .position(|op| *op == operation)
        .map(|index| COUNTS[index].load(Ordering::Relaxed))
        .unwrap_or(0)
}

pub fn report<T>(operation: &'static str, started: Instant, result: &Result<T, IpcError>) {
    let code = match result {
        Ok(_) => "ok",
        Err(error) => error.code,
    };
    record(operation, code, started.elapsed().as_millis() as u64);
}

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
    use std::{
        sync::Mutex,
        time::{Duration, Instant},
    };

    use super::PlaybackTimelineOnce;

    const UI_MARK_EVENT: &str = "diag:playback-mark";
    const CLICK_FRESH_WINDOW: Duration = Duration::from_secs(2);
    const UI_LEAD_CAP: Duration = Duration::from_secs(60);

    pub fn line(mark: &str, t_ms: i64, open: u64) -> String {
        format!("mypikpak-diag op=playback_timeline mark={mark} t_ms={t_ms} open={open}")
    }

    /// Signed distance from `origin`, so a UI mark that predates the open is
    /// printed as a negative offset instead of being clamped to zero.
    fn offset_ms(at: Instant, origin: Instant) -> i64 {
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

        pub fn note_ui_mark_at(&mut self, name: &str, at: Instant) -> Option<String> {
            match name {
                "click" => {
                    self.pending_click = Some(at);
                    None
                }
                "cover_hidden" => self.mark_at("cover_hidden", at),
                _ => None,
            }
        }
    }

    static TIMELINE: Mutex<OpenTimeline> = Mutex::new(OpenTimeline::empty());

    fn emit(lines: impl IntoIterator<Item = String>) {
        for line in lines {
            eprintln!("{line}");
        }
    }

    fn timeline() -> std::sync::MutexGuard<'static, OpenTimeline> {
        TIMELINE
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn open_start() {
        emit(timeline().start_open(Instant::now()));
    }

    pub fn mark(name: &str) {
        emit(timeline().mark_at(name, Instant::now()));
    }

    pub fn mark_once(mark: PlaybackTimelineOnce) {
        emit(timeline().mark_once_at(mark, Instant::now()));
    }

    pub fn ui_mark(name: &str, mark_at: f64, sent_at: f64) {
        let now = Instant::now();
        let lead = sent_at - mark_at;
        if !lead.is_finite() {
            return;
        }
        let at = now
            .checked_sub(Duration::from_secs_f64(
                lead.clamp(0.0, UI_LEAD_CAP.as_millis() as f64) / 1000.0,
            ))
            .unwrap_or(now);
        emit(timeline().note_ui_mark_at(name, at));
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
            let started = Instant::now();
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
            let started = Instant::now();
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
            let started = Instant::now();
            let mut state = OpenTimeline::empty();
            assert_eq!(
                state.note_ui_mark_at("click", started - Duration::from_millis(40)),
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
            let started = Instant::now();
            let mut state = OpenTimeline::empty();
            state.note_ui_mark_at("click", started - CLICK_FRESH_WINDOW);
            assert_eq!(
                state.start_open(started),
                vec![line("open_ipc_start", 0, 1)]
            );
        }

        #[test]
        fn an_unknown_ui_mark_is_ignored_and_cover_hidden_is_timed() {
            let started = Instant::now();
            let mut state = OpenTimeline::empty();
            state.start_open(started);
            assert_eq!(state.note_ui_mark_at("entry-42", started), None);
            assert_eq!(
                state.note_ui_mark_at("cover_hidden", started + Duration::from_millis(1_200)),
                Some(line("cover_hidden", 1_200, 1))
            );
        }
    }
}

#[cfg(debug_assertions)]
pub use playback_timeline::{
    attach as playback_timeline_attach, mark as playback_timeline_mark,
    mark_once as playback_timeline_mark_once, open_start as playback_timeline_open_start,
};

#[cfg(not(debug_assertions))]
pub fn playback_timeline_open_start() {}

#[cfg(not(debug_assertions))]
pub fn playback_timeline_mark(_name: &str) {}

#[cfg(not(debug_assertions))]
pub fn playback_timeline_mark_once(_mark: PlaybackTimelineOnce) {}
