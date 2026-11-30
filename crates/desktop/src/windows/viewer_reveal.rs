//! M8-R95/R98/R98b reveal gate: which signal is allowed to show a viewer
//! window, and what the host reports once the window is up.
//!
//! Every open arms a one-shot reveal token per window label. Image and text
//! viewers reveal on the page-paint signal (M8-R95) with the 1.5 s fallback.
//! Media player windows are restart-gated (M8-R98-A): they reveal on this
//! open's first `MPV_EVENT_PLAYBACK_RESTART` (or immediately on an open
//! error, R98-A error clause), never on page paint, so the user never sees an
//! empty or black window while the first frame is still decoding. Since
//! M8-R98b-1 the player path waits longer before the fallback reveal — 5 s —
//! because the 1.5 s fallback showed an empty frame too often. Arming a
//! reveal for a player window also registers the R98b-2 open outcome: when
//! the window is revealed (first frame, error or fallback) the host notifies
//! the workspace so the clicked list row can clear its spinner. A newer open
//! replaces the prior token, so an old fallback cannot reveal a reset warm
//! window. Arming never hides anything: a warm window that is already visible
//! stays visible (warm-reuse clause of the R98 ruling).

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
pub(crate) struct PendingReveal {
    token: u64,
    /// Player-kind window: page paint must not reveal it (R98-A), and the
    /// reveal is announced as an open outcome (R98b-2).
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

    /// Reveals on the allowed trigger, consuming and returning the pending
    /// entry when the reveal happened.
    pub(crate) fn take_reveal(
        &mut self,
        label: &str,
        trigger: RevealTrigger,
    ) -> Option<PendingReveal> {
        let allowed = self
            .pending
            .get(label)
            .is_some_and(|pending| match trigger {
                RevealTrigger::PagePaint => !pending.restart_gated,
                RevealTrigger::FirstFrame => pending.restart_gated,
                RevealTrigger::Error => true,
            });
        if allowed {
            self.pending.remove(label)
        } else {
            None
        }
    }

    pub fn try_reveal(&mut self, label: &str, trigger: RevealTrigger) -> bool {
        self.take_reveal(label, trigger).is_some()
    }

    pub fn fallback(&mut self, label: &str, token: u64) -> bool {
        self.fallback_pending(label, token).is_some()
    }

    pub(crate) fn fallback_pending(&mut self, label: &str, token: u64) -> Option<PendingReveal> {
        if self.pending.get(label).is_some_and(|p| p.token == token) {
            self.pending.remove(label)
        } else {
            None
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
    /// M8-R98b-2: this player window's open was revealed (first frame, open
    /// error or fallback). Only fired for restart-gated (player) windows.
    fn announce_open(&self, _label: &str) {}
}

/// Gate + shower + the reveal timeouts: the M8-R95 1.5 s fallback for
/// image/text pages and the M8-R98b-1 5 s fallback for media players.
pub struct ViewerReveal {
    gate: Mutex<ViewerRevealGate>,
    shower: Arc<dyn WindowShower>,
    page_fallback_after: Duration,
    restart_fallback_after: Duration,
}

impl ViewerReveal {
    pub fn new(
        shower: Arc<dyn WindowShower>,
        page_fallback_after: Duration,
        restart_fallback_after: Duration,
    ) -> Self {
        Self {
            gate: Mutex::new(ViewerRevealGate::default()),
            shower,
            page_fallback_after,
            restart_fallback_after,
        }
    }

    pub fn fallback_after(&self, restart_gated: bool) -> Duration {
        if restart_gated {
            self.restart_fallback_after
        } else {
            self.page_fallback_after
        }
    }

    /// Arms one open. When this newly armed a pending reveal, returns its
    /// token and the fallback delay that belongs to this window kind (so the
    /// caller schedules the fallback); `None` when the label was already
    /// pending (idempotent re-arm) or nothing must be scheduled.
    pub fn arm(&self, label: &str, restart_gated: bool) -> Option<(u64, Duration)> {
        let mut gate = self.gate.lock().unwrap();
        if !gate.arm(label, restart_gated) {
            return None;
        }
        let token = gate.token_of(label)?;
        Some((token, self.fallback_after(restart_gated)))
    }

    pub fn reveal(&self, label: &str, trigger: RevealTrigger) {
        let pending = self.gate.lock().unwrap().take_reveal(label, trigger);
        if let Some(pending) = pending {
            self.shower.show_ready(label);
            if pending.restart_gated {
                self.shower.announce_open(label);
            }
        }
    }

    pub fn cancel(&self, label: &str) {
        self.gate.lock().unwrap().cancel(label);
    }

    /// Reveals after the fallback timeout unless this token was already
    /// consumed. Split out from the spawn so tests can drive it with paused
    /// tokio time.
    pub async fn run_fallback(
        self: Arc<Self>,
        label: String,
        token: u64,
        fallback_after: Duration,
    ) {
        tokio::time::sleep(fallback_after).await;
        let pending = self.gate.lock().unwrap().fallback_pending(&label, token);
        if let Some(pending) = pending {
            self.shower.show_ready(&label);
            if pending.restart_gated {
                self.shower.announce_open(&label);
            }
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
        announced: StdMutex<Vec<String>>,
    }

    impl WindowShower for RecordingShower {
        fn show_ready(&self, label: &str) {
            self.shown.lock().unwrap().push(label.to_owned());
        }

        fn announce_open(&self, label: &str) {
            self.announced.lock().unwrap().push(label.to_owned());
        }
    }

    impl RecordingShower {
        fn shown(&self) -> Vec<String> {
            self.shown.lock().unwrap().clone()
        }

        fn announced(&self) -> Vec<String> {
            self.announced.lock().unwrap().clone()
        }
    }

    const PAGE_FALLBACK: Duration = Duration::from_millis(1_500);
    const RESTART_FALLBACK: Duration = Duration::from_millis(5_000);

    fn reveal() -> (Arc<ViewerReveal>, Arc<RecordingShower>) {
        let shower = Arc::new(RecordingShower::default());
        (
            Arc::new(ViewerReveal::new(
                shower.clone(),
                PAGE_FALLBACK,
                RESTART_FALLBACK,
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
        // M8-R98b-2: the revealed player window is announced to the workspace.
        assert_eq!(shower.announced(), vec!["viewer-1".to_owned()]);

        // Later restarts of the same open never re-reveal.
        reveal.reveal("viewer-1", RevealTrigger::FirstFrame);
        assert_eq!(shower.shown(), vec!["viewer-1".to_owned()]);
        assert_eq!(shower.announced(), vec!["viewer-1".to_owned()]);
    }

    #[test]
    fn media_window_reveals_immediately_on_open_error() {
        let (reveal, shower) = reveal();
        reveal.arm("viewer-1", true);

        reveal.reveal("viewer-1", RevealTrigger::Error);
        assert_eq!(shower.shown(), vec!["viewer-1".to_owned()]);
        // The error UI became visible: R98b-2 treats this as revealed too.
        assert_eq!(shower.announced(), vec!["viewer-1".to_owned()]);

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
        // R98b-2: image windows carry no player-open spinner, no announce.
        assert!(shower.announced().is_empty());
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

        let (token, _) = reveal.arm("viewer-1", true).unwrap();
        // The visible window is still visible here: no shower call hid it.
        assert_eq!(shower.shown().len(), 1);
        reveal.reveal("viewer-1", RevealTrigger::PagePaint);
        assert_eq!(shower.shown().len(), 1);
        reveal.reveal("viewer-1", RevealTrigger::FirstFrame);
        assert_eq!(shower.shown().len(), 2);
        // The reveal consumed this open's token; its fallback can no longer
        // fire (a stalled frame instead reveals via the fallback, covered by
        // `media_reveal_fallback_is_five_seconds`).
        assert!(!reveal.gate.lock().unwrap().fallback("viewer-1", token));
    }

    // M8-R98b-1: the media player reveal fallback is 5 s, not 1.5 s.
    #[tokio::test(start_paused = true)]
    async fn media_reveal_fallback_is_five_seconds() {
        let (reveal, shower) = reveal();
        let (token, fallback_after) = reveal.arm("viewer-1", true).unwrap();
        assert_eq!(fallback_after, Duration::from_millis(5_000));
        let task = tokio::spawn(Arc::clone(&reveal).run_fallback(
            "viewer-1".to_owned(),
            token,
            fallback_after,
        ));

        tokio::time::advance(Duration::from_millis(1_501)).await;
        tokio::task::yield_now().await;
        assert!(
            shower.shown().is_empty(),
            "the old 1.5 s reveal must not fire for a player window (M8-R98b-1)"
        );

        tokio::time::advance(Duration::from_millis(3_498)).await;
        tokio::task::yield_now().await;
        assert!(shower.shown().is_empty(), "still before the 5 s mark");

        tokio::time::advance(Duration::from_millis(3)).await;
        task.await.unwrap();
        assert_eq!(shower.shown(), vec!["viewer-1".to_owned()]);
        // The fallback reveal is the R98b-2 outcome the list spinner waits for.
        assert_eq!(shower.announced(), vec!["viewer-1".to_owned()]);
    }

    // M8-R98b-1: image and text viewers keep the M8-R95 1.5 s fallback.
    #[tokio::test(start_paused = true)]
    async fn image_viewer_fallback_stays_one_and_a_half_seconds() {
        let (reveal, shower) = reveal();
        let (token, fallback_after) = reveal.arm("viewer-2", false).unwrap();
        assert_eq!(fallback_after, Duration::from_millis(1_500));
        let task = tokio::spawn(Arc::clone(&reveal).run_fallback(
            "viewer-2".to_owned(),
            token,
            fallback_after,
        ));

        tokio::time::advance(Duration::from_millis(1_499)).await;
        tokio::task::yield_now().await;
        assert!(
            shower.shown().is_empty(),
            "the image viewer keeps the M8-R95 1.5 s fallback (M8-R98b-1)"
        );

        tokio::time::advance(Duration::from_millis(2)).await;
        task.await.unwrap();
        assert_eq!(shower.shown(), vec!["viewer-2".to_owned()]);
        assert!(
            shower.announced().is_empty(),
            "image windows never announce a player open outcome (R98b-2)"
        );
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
