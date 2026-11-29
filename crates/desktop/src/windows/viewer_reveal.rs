//! M8-R95/R98 reveal gate: which signal is allowed to show a viewer window.
//!
//! Every open arms a one-shot reveal token per window label. Image and text
//! viewers reveal on the page-paint signal (M8-R95). Media player windows are
//! restart-gated (M8-R98-A): they reveal on this open's first
//! `MPV_EVENT_PLAYBACK_RESTART` (or immediately on an open error, R98-A
//! error clause), never on page paint, so the user never sees an empty or
//! black window while the first frame is still decoding. A newer open replaces
//! the prior token, so an old fallback cannot reveal a reset warm window.
//! Arming never hides anything: a warm window that is already visible stays
//! visible (warm-reuse clause of the R98 ruling).

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};

/// The signal asking a pending viewer window to appear.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RevealTrigger {
    /// The viewer page painted its first frame (image/text path, M8-R95).
    PagePaint,
    /// This open's first `MPV_EVENT_PLAYBACK_RESTART` (player path, R98-A).
    FirstFrame,
    /// The open errored before a first frame; reveal so the error UI shows.
    Error,
}

#[derive(Debug)]
struct PendingReveal {
    token: u64,
    /// Player-kind window: page paint must not reveal it (R98-A).
    restart_gated: bool,
}

#[derive(Default)]
pub struct ViewerRevealGate {
    next_token: u64,
    pending: HashMap<String, PendingReveal>,
}

impl ViewerRevealGate {
    /// Arms a hidden window for one open. Returns `false` when the label is
    /// already pending for this open (idempotent re-arm from the command
    /// layer and from window creation).
    pub fn arm(&mut self, label: &str, restart_gated: bool) -> bool {
        if self.pending.contains_key(label) {
            return false;
        }
        self.next_token = self.next_token.wrapping_add(1).max(1);
        self.pending.insert(
            label.to_owned(),
            PendingReveal {
                token: self.next_token,
                restart_gated,
            },
        );
        true
    }

    pub fn token_of(&self, label: &str) -> Option<u64> {
        self.pending.get(label).map(|pending| pending.token)
    }

    pub fn try_reveal(&mut self, label: &str, trigger: RevealTrigger) -> bool {
        let Some(pending) = self.pending.get(label) else {
            return false;
        };
        let allowed = match trigger {
            RevealTrigger::PagePaint => !pending.restart_gated,
            RevealTrigger::FirstFrame => pending.restart_gated,
            RevealTrigger::Error => true,
        };
        if !allowed {
            return false;
        }
        self.pending.remove(label);
        true
    }

    pub fn fallback(&mut self, label: &str, token: u64) -> bool {
        if self.pending.get(label).is_some_and(|p| p.token == token) {
            self.pending.remove(label);
            true
        } else {
            false
        }
    }

    pub fn cancel(&mut self, label: &str) {
        self.pending.remove(label);
    }
}

/// Applies a reveal to a real window. Implemented by the Tauri layer; tests
/// record the calls instead.
pub trait WindowShower: Send + Sync {
    fn show_ready(&self, label: &str);
}

/// Gate + shower + the shared 1.5 s reveal timeout (M8-R95 fallback, kept for
/// R98-A: no first frame in time means reveal anyway with the M8-R96c cover).
pub struct ViewerReveal {
    gate: Mutex<ViewerRevealGate>,
    shower: Arc<dyn WindowShower>,
    fallback_after: Duration,
}

impl ViewerReveal {
    pub fn new(shower: Arc<dyn WindowShower>, fallback_after: Duration) -> Self {
        Self {
            gate: Mutex::new(ViewerRevealGate::default()),
            shower,
            fallback_after,
        }
    }

    pub fn fallback_after(&self) -> Duration {
        self.fallback_after
    }

    /// Arms one open. When this newly armed a pending reveal, returns its
    /// token (schedule the fallback); `None` when the label was already
    /// pending (idempotent re-arm) or nothing must be scheduled.
    pub fn arm(&self, label: &str, restart_gated: bool) -> Option<u64> {
        let mut gate = self.gate.lock().unwrap();
        if !gate.arm(label, restart_gated) {
            return None;
        }
        gate.token_of(label)
    }

    pub fn reveal(&self, label: &str, trigger: RevealTrigger) {
        if self.gate.lock().unwrap().try_reveal(label, trigger) {
            self.shower.show_ready(label);
        }
    }

    pub fn cancel(&self, label: &str) {
        self.gate.lock().unwrap().cancel(label);
    }

    /// Reveals after the fallback timeout unless this token was already
    /// consumed. Split out from the spawn so tests can drive it with paused
    /// tokio time.
    pub async fn run_fallback(self: Arc<Self>, label: String, token: u64) {
        tokio::time::sleep(self.fallback_after).await;
        if self.gate.lock().unwrap().fallback(&label, token) {
            self.shower.show_ready(&label);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex as StdMutex;

    #[derive(Default)]
    struct RecordingShower {
        shown: StdMutex<Vec<String>>,
    }

    impl WindowShower for RecordingShower {
        fn show_ready(&self, label: &str) {
            self.shown.lock().unwrap().push(label.to_owned());
        }
    }

    impl RecordingShower {
        fn shown(&self) -> Vec<String> {
            self.shown.lock().unwrap().clone()
        }
    }

    fn reveal() -> (Arc<ViewerReveal>, Arc<RecordingShower>) {
        let shower = Arc::new(RecordingShower::default());
        (
            Arc::new(ViewerReveal::new(
                shower.clone(),
                Duration::from_millis(1_500),
            )),
            shower,
        )
    }

    #[test]
    fn media_window_reveals_on_first_restart() {
        let (reveal, shower) = reveal();
        reveal.arm("viewer-1", true);

        // M8-R95 page paint must not reveal a restart-gated player window (R98-A).
        reveal.reveal("viewer-1", RevealTrigger::PagePaint);
        assert!(shower.shown().is_empty());

        reveal.reveal("viewer-1", RevealTrigger::FirstFrame);
        assert_eq!(shower.shown(), vec!["viewer-1".to_owned()]);

        // Later restarts of the same open never re-reveal.
        reveal.reveal("viewer-1", RevealTrigger::FirstFrame);
        assert_eq!(shower.shown(), vec!["viewer-1".to_owned()]);
    }

    #[test]
    fn media_window_reveals_immediately_on_open_error() {
        let (reveal, shower) = reveal();
        reveal.arm("viewer-1", true);

        reveal.reveal("viewer-1", RevealTrigger::Error);
        assert_eq!(shower.shown(), vec!["viewer-1".to_owned()]);

        // An error after the reveal (e.g. a later link expiry) shows nothing new.
        reveal.reveal("viewer-1", RevealTrigger::Error);
        assert_eq!(shower.shown(), vec!["viewer-1".to_owned()]);
    }

    #[test]
    fn image_viewer_keeps_page_painted_reveal() {
        let (reveal, shower) = reveal();
        reveal.arm("viewer-2", false);

        // M8-R95 path unchanged: the image viewer reveals on page paint and
        // ignores media signals it never receives.
        reveal.reveal("viewer-2", RevealTrigger::FirstFrame);
        assert!(shower.shown().is_empty());
        reveal.reveal("viewer-2", RevealTrigger::PagePaint);
        assert_eq!(shower.shown(), vec!["viewer-2".to_owned()]);
    }

    #[test]
    fn warm_reuse_never_hides_a_visible_window() {
        // Arming an open (warm reopen of a still-visible window) cannot hide:
        // `ViewerReveal` exposes no hide path, and the warm window's already
        // delivered page-paint signal just stays unrevealed until this open's
        // first restart or fallback.
        let (reveal, shower) = reveal();
        reveal.arm("viewer-1", true);
        reveal.reveal("viewer-1", RevealTrigger::FirstFrame);
        assert_eq!(shower.shown(), vec!["viewer-1".to_owned()]);

        let token = reveal.arm("viewer-1", true).unwrap();
        // The visible window is still visible here: no shower call hid it.
        assert_eq!(shower.shown().len(), 1);
        reveal.reveal("viewer-1", RevealTrigger::PagePaint);
        assert_eq!(shower.shown().len(), 1);
        reveal.reveal("viewer-1", RevealTrigger::FirstFrame);
        assert_eq!(shower.shown().len(), 2);
        // The reveal consumed this open's token; its fallback can no longer
        // fire (a stalled frame instead reveals via the fallback, covered by
        // `media_window_reveals_on_fallback_without_first_restart`).
        assert!(!reveal.gate.lock().unwrap().fallback("viewer-1", token));
    }

    #[tokio::test(start_paused = true)]
    async fn media_window_reveals_on_fallback_without_first_restart() {
        let (reveal, shower) = reveal();
        let token = reveal.arm("viewer-1", true).unwrap();
        let fallback = tokio::spawn(Arc::clone(&reveal).run_fallback("viewer-1".to_owned(), token));

        tokio::time::advance(Duration::from_millis(1_499)).await;
        tokio::task::yield_now().await;
        assert!(
            shower.shown().is_empty(),
            "the fallback must not fire before 1.5 s (M8-R98-A reuses VIEWER_READY_FALLBACK)"
        );

        tokio::time::advance(Duration::from_millis(2)).await;
        fallback.await.unwrap();
        assert_eq!(shower.shown(), vec!["viewer-1".to_owned()]);
    }

    #[test]
    fn a_stale_fallback_cannot_reveal_a_reused_window() {
        let mut gate = ViewerRevealGate::default();
        assert!(gate.arm("viewer-1", true));
        let old_token = gate.token_of("viewer-1").unwrap();
        gate.cancel("viewer-1");
        assert!(gate.arm("viewer-1", true));

        assert!(!gate.fallback("viewer-1", old_token));
        assert!(gate.try_reveal("viewer-1", RevealTrigger::FirstFrame));
    }
}
