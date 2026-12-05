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
