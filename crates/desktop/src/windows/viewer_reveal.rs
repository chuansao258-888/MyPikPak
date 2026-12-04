//! M8-R95/VWR-B17 reveal gate: which signal is allowed to show a viewer
//! window, and what the host reports once the window is up.
//!
//! Every open attempt arms a fresh one-shot reveal token per window label.
//! VWR-B17 (supersedes M8-R98-A / R98b-1): media player windows reveal on the
//! page-paint signal — the player page paints its loading cover from its very
//! first render — not at the first frame; the first `MPV_EVENT_PLAYBACK_RESTART`
//! and an open error still reveal (earlier of the signals wins, exactly once
//! per attempt). Image and text viewers keep the M8-R95 page-paint reveal.
//! All windows use the 1.5 s page fallback (M8-R95 value). A page-paint signal
//! only reveals when it carries the window's current arm token (PV2-P02);
//! a ready for any other token is ignored, and a newer open replacing the
//! token also cancels the older fallback. Revealing a player window always
//! announces the R98b-2 open outcome to the workspace — on page paint, first
//! frame, error or fallback — exactly once per attempt. Arming never hides
//! anything: a warm window that is already visible stays visible.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};

/// The signal asking a pending viewer window to appear.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RevealTrigger {
    /// The viewer page painted its first frame (M8-R95; VWR-B17: players too).
    PagePaint,
    /// This open's first `MPV_EVENT_PLAYBACK_RESTART` (player path).
    FirstFrame,
    /// The open errored before the window appeared; reveal so the error UI shows.
    Error,
}

#[derive(Debug)]
pub(crate) struct PendingReveal {
    token: u64,
    /// Player-kind window: its reveal is announced as an open outcome (R98b-2)
    /// on any trigger, and it accepts the `FirstFrame` signal.
    player: bool,
}

#[derive(Default)]
pub struct ViewerRevealGate {
    next_token: u64,
    pending: HashMap<String, PendingReveal>,
}

impl ViewerRevealGate {
    /// Arms one open attempt of a label with a fresh token (PV2-P02). A
    /// pending reveal from an older attempt is replaced, so neither its
    /// page-paint signal nor its fallback can reveal this attempt's window.
    pub fn arm(&mut self, label: &str, player: bool) -> u64 {
        self.next_token = self.next_token.wrapping_add(1).max(1);
        self.pending.insert(
            label.to_owned(),
            PendingReveal {
                token: self.next_token,
                player,
            },
        );
        self.next_token
    }

    /// Ensures this attempt's token is pending (the command armed before the
    /// core session started; a concurrent close may have cancelled it since).
    /// Returns `true` when the entry was (re-)inserted, so the caller knows
    /// whether to schedule the fallback.
    pub(crate) fn ensure(&mut self, label: &str, player: bool, token: u64) -> bool {
        if self.pending.get(label).is_some_and(|p| p.token == token) {
            return false;
        }
        self.pending
            .insert(label.to_owned(), PendingReveal { token, player });
        true
    }

    pub fn token_of(&self, label: &str) -> Option<u64> {
        self.pending.get(label).map(|pending| pending.token)
    }

    /// Reveals on a host-internal trigger. Page paint needs the token, so it
    /// goes through [`ViewerRevealGate::take_page_paint`] instead.
    pub(crate) fn take_reveal(
        &mut self,
        label: &str,
        trigger: RevealTrigger,
    ) -> Option<PendingReveal> {
        let allowed = match trigger {
            RevealTrigger::PagePaint => false,
            RevealTrigger::FirstFrame => self.pending.get(label).is_some_and(|p| p.player),
            RevealTrigger::Error => self.pending.contains_key(label),
        };
        if allowed {
            self.pending.remove(label)
        } else {
            None
        }
    }

    /// The page's paint signal for one attempt: reveals only when `attempt`
    /// matches the label's current arm token (VWR-B17 / PV2-P02).
    pub(crate) fn take_page_paint(&mut self, label: &str, attempt: u64) -> Option<PendingReveal> {
        if self.pending.get(label).is_some_and(|p| p.token == attempt) {
            self.pending.remove(label)
        } else {
            None
        }
    }

    pub fn try_reveal(&mut self, label: &str, trigger: RevealTrigger) -> bool {
        self.take_reveal(label, trigger).is_some()
    }

    pub fn try_page_paint(&mut self, label: &str, attempt: u64) -> bool {
        self.take_page_paint(label, attempt).is_some()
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
    /// M8-R98b-2: this player window's open attempt was revealed (page paint,
    /// first frame, open error or the fallback). Only fired for player windows.
    fn announce_open(&self, _label: &str) {}
}

/// Gate + shower + the reveal timeout. VWR-B17: every window kind — players
/// included — reveals on the page paint with the M8-R95 1.5 s fallback.
pub struct ViewerReveal {
    gate: Mutex<ViewerRevealGate>,
    shower: Arc<dyn WindowShower>,
    page_fallback_after: Duration,
}

impl ViewerReveal {
    pub fn new(shower: Arc<dyn WindowShower>, page_fallback_after: Duration) -> Self {
        Self {
            gate: Mutex::new(ViewerRevealGate::default()),
            shower,
            page_fallback_after,
        }
    }

    pub fn fallback_after(&self) -> Duration {
        self.page_fallback_after
    }

    /// Arms one open attempt: returns its fresh token and the fallback delay,
    /// so the caller schedules the fallback (the token also reaches the page
    /// via the window URL / `viewer:reopen`).
    pub fn arm(&self, label: &str, player: bool) -> (u64, Duration) {
        let mut gate = self.gate.lock().unwrap();
        let token = gate.arm(label, player);
        (token, self.page_fallback_after)
    }

    /// Makes sure this attempt's token is pending (idempotent while armed).
    /// Returns `true` when the fallback must be (re-)scheduled.
    pub fn ensure_armed(&self, label: &str, player: bool, token: u64) -> bool {
        self.gate.lock().unwrap().ensure(label, player, token)
    }

    pub fn reveal(&self, label: &str, trigger: RevealTrigger) {
        let pending = self.gate.lock().unwrap().take_reveal(label, trigger);
        if let Some(pending) = pending {
            self.deliver(&pending, label);
        }
    }

    /// The page's paint signal carrying an attempt token: a stale token
    /// (older attempt) reveals nothing (PV2-P02).
    pub fn reveal_from_page(&self, label: &str, attempt: u64) {
        let pending = self.gate.lock().unwrap().take_page_paint(label, attempt);
        if let Some(pending) = pending {
            self.deliver(&pending, label);
        }
    }

    pub fn cancel(&self, label: &str) {
        self.gate.lock().unwrap().cancel(label);
    }

    /// Reveals after the fallback timeout unless this token was already
    /// consumed or superseded. Split out from the spawn so tests can drive it
    /// with paused tokio time.
    pub async fn run_fallback(
        self: Arc<Self>,
        label: String,
        token: u64,
        fallback_after: Duration,
    ) {
        tokio::time::sleep(fallback_after).await;
        let pending = self.gate.lock().unwrap().fallback_pending(&label, token);
        if let Some(pending) = pending {
            self.deliver(&pending, &label);
        }
    }

    /// Exactly one show + one R98b-2 announce per consumed attempt.
    fn deliver(&self, pending: &PendingReveal, label: &str) {
        self.shower.show_ready(label);
        if pending.player {
            self.shower.announce_open(label);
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

    // VWR-B17: the page-paint fallback (M8-R95 value) applies to every window
    // kind, players included.
    const PAGE_FALLBACK: Duration = Duration::from_millis(1_500);

    fn reveal() -> (Arc<ViewerReveal>, Arc<RecordingShower>) {
        let shower = Arc::new(RecordingShower::default());
        (
            Arc::new(ViewerReveal::new(shower.clone(), PAGE_FALLBACK)),
            shower,
        )
    }

    // VWR-B17 supersedes M8-R98-A: the player window appears when its page
    // painted the loading cover, without waiting for the first frame.
    #[test]
    fn player_open_reveals_on_page_paint_before_first_frame() {
        let (reveal, shower) = reveal();
        let (token, _) = reveal.arm("viewer-1", true);

        reveal.reveal_from_page("viewer-1", token);
        assert_eq!(shower.shown(), vec!["viewer-1".to_owned()]);

        // The first frame of the same open arrives later: the attempt was
        // already revealed and consumed; nothing re-shows or re-announces.
        reveal.reveal("viewer-1", RevealTrigger::FirstFrame);
        assert_eq!(shower.shown(), vec!["viewer-1".to_owned()]);
        assert_eq!(shower.announced(), vec!["viewer-1".to_owned()]);
    }

    // VWR-B17 + M8-R98b-2: a page-paint reveal of a player window announces
    // the open outcome exactly once for that attempt.
    #[test]
    fn player_reveal_announces_open_on_page_paint() {
        let (reveal, shower) = reveal();
        let (token, fallback_after) = reveal.arm("viewer-1", true);

        reveal.reveal_from_page("viewer-1", token);
        // A duplicate ready for the same attempt reveals/announces nothing.
        reveal.reveal_from_page("viewer-1", token);
        assert_eq!(shower.shown(), vec!["viewer-1".to_owned()]);
        assert_eq!(shower.announced(), vec!["viewer-1".to_owned()]);
        // The reveal consumed the attempt: its fallback can no longer fire.
        assert!(!reveal.gate.lock().unwrap().fallback("viewer-1", token));
        assert_eq!(fallback_after, PAGE_FALLBACK);
    }

    // VWR-B17 error clause: an open error before any paint still reveals the
    // window (with its error UI) and announces the outcome.
    #[test]
    fn player_open_error_before_paint_still_reveals() {
        let (reveal, shower) = reveal();
        reveal.arm("viewer-1", true);

        reveal.reveal("viewer-1", RevealTrigger::Error);
        assert_eq!(shower.shown(), vec!["viewer-1".to_owned()]);
        assert_eq!(shower.announced(), vec!["viewer-1".to_owned()]);

        // A later page paint (the error card also paints) shows nothing new.
        let stale = reveal.gate.lock().unwrap().token_of("viewer-1");
        assert!(stale.is_none());
        reveal.reveal_from_page("viewer-1", 1);
        assert_eq!(shower.shown(), vec!["viewer-1".to_owned()]);
    }

    // VWR-B17: image and text viewers are unchanged — page paint reveals with
    // no player-open announcement; media signals they never receive stay inert.
    #[test]
    fn image_viewer_reveal_unchanged() {
        let (reveal, shower) = reveal();
        let (token, _) = reveal.arm("viewer-2", false);

        reveal.reveal("viewer-2", RevealTrigger::FirstFrame);
        assert!(shower.shown().is_empty());
        reveal.reveal_from_page("viewer-2", token);
        assert_eq!(shower.shown(), vec!["viewer-2".to_owned()]);
        assert!(shower.announced().is_empty());
    }

    // PV2-P02: A's ready arriving after B is armed must not reveal B; B's own
    // ready reveals once.
    #[test]
    fn stale_ready_from_attempt_a_after_b_armed_does_not_reveal_b() {
        let (reveal, shower) = reveal();
        let token_a = {
            let (token, _) = reveal.arm("viewer-1", true);
            token
        };
        // A newer open re-arms the same label with a fresh token.
        let token_b = {
            let (token, _) = reveal.arm("viewer-1", true);
            token
        };
        assert_ne!(token_a, token_b);

        reveal.reveal_from_page("viewer-1", token_a);
        assert!(shower.shown().is_empty(), "A's ready must not reveal B");
        assert!(shower.announced().is_empty());

        // A's fallback is cancelled by the supersession as well.
        assert!(!reveal.gate.lock().unwrap().fallback("viewer-1", token_a));

        reveal.reveal_from_page("viewer-1", token_b);
        assert_eq!(shower.shown(), vec!["viewer-1".to_owned()]);
        assert_eq!(shower.announced(), vec!["viewer-1".to_owned()]);
    }

    // VWR-B17 warm-reuse clause: re-arming a still-visible window never hides
    // it (the gate has no hide path at all), and the new attempt reveals —
    // and announces — once on its own paint.
    #[test]
    fn warm_player_reuse_does_not_rearm_hidden() {
        let (reveal, shower) = reveal();
        let token_1 = {
            let (token, _) = reveal.arm("viewer-1", true);
            token
        };
        reveal.reveal_from_page("viewer-1", token_1);
        let shows_after_first = shower.shown().len();
        assert_eq!(shows_after_first, 1);

        let (token_2, _) = reveal.arm("viewer-1", true);
        // Arming alone never touched the visible window.
        assert_eq!(shower.shown().len(), 1);
        // Re-ensuring the same live token is idempotent (command + create).
        assert!(!reveal.ensure_armed("viewer-1", true, token_2));
        reveal.reveal_from_page("viewer-1", token_2);
        // The shower only ever received show calls; each attempt announced.
        assert_eq!(shower.shown(), vec!["viewer-1".to_owned(); 2]);
        assert_eq!(shower.announced(), vec!["viewer-1".to_owned(); 2]);
    }

    // VWR-B17: the player reveal fallback is the 1.5 s page fallback again
    // (M8-R98b-1's 5 s wait is superseded together with R98-A).
    #[tokio::test(start_paused = true)]
    async fn player_reveal_fallback_is_the_page_fallback() {
        let (reveal, shower) = reveal();
        let (token, fallback_after) = reveal.arm("viewer-1", true);
        assert_eq!(fallback_after, PAGE_FALLBACK);
        let task = tokio::spawn(Arc::clone(&reveal).run_fallback(
            "viewer-1".to_owned(),
            token,
            fallback_after,
        ));

        tokio::time::advance(Duration::from_millis(1_499)).await;
        tokio::task::yield_now().await;
        assert!(shower.shown().is_empty(), "still before the 1.5 s mark");

        tokio::time::advance(Duration::from_millis(2)).await;
        task.await.unwrap();
        assert_eq!(shower.shown(), vec!["viewer-1".to_owned()]);
        // The fallback reveal is the R98b-2 outcome the list spinner waits for.
        assert_eq!(shower.announced(), vec!["viewer-1".to_owned()]);
    }

    #[tokio::test(start_paused = true)]
    async fn image_viewer_fallback_stays_one_and_a_half_seconds() {
        let (reveal, shower) = reveal();
        let (token, fallback_after) = reveal.arm("viewer-2", false);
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
            "the image viewer keeps the M8-R95 1.5 s fallback"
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
        let old_token = gate.arm("viewer-1", true);
        gate.cancel("viewer-1");
        let new_token = gate.arm("viewer-1", true);

        assert!(!gate.fallback("viewer-1", old_token));
        assert!(gate.try_page_paint("viewer-1", new_token));
    }

    #[test]
    fn first_frame_never_reveals_an_image_window() {
        let mut gate = ViewerRevealGate::default();
        gate.arm("viewer-2", false);
        assert!(!gate.try_reveal("viewer-2", RevealTrigger::FirstFrame));
        assert!(gate.try_page_paint("viewer-2", gate.token_of("viewer-2").unwrap()));
    }
}
