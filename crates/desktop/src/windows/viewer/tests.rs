//! Gate-level tests for the viewer window layer (PERF-V2 P06: split out of
//! `viewer/service.rs` to keep that file under the L-01 line cap).

use super::*;
use crate::windows::viewer::reveal::ViewerRevealGate;
use std::time::Duration;

#[test]
fn r95_new_window_waits_for_ready_before_show() {
    let mut gate = ViewerRevealGate::default();
    let token = gate.arm("viewer-1", false);

    assert_eq!(gate.token_of("viewer-1"), Some(token));
    assert!(!gate.fallback("viewer-1", token.wrapping_add(1)));
    assert!(gate.try_page_paint("viewer-1", token));
    assert!(!gate.fallback("viewer-1", token));
}

// VWR-B17 supersedes M8-R98b-1: the player reveal waits for the page-paint
// signal (or the first frame / error) with the 1.5 s page fallback.
#[test]
fn vwr_b17_fallback_reveals_after_the_ready_timeout() {
    let mut gate = ViewerRevealGate::default();
    let token = gate.arm("viewer-1", true);

    assert_eq!(VIEWER_READY_FALLBACK, Duration::from_millis(1_500));
    assert!(gate.fallback("viewer-1", token));
    assert!(!gate.try_page_paint("viewer-1", token));
}

#[test]
fn r95_warm_reuse_waits_for_its_new_ready_signal() {
    let mut gate = ViewerRevealGate::default();
    let old_token = gate.arm("viewer-1", true);
    // Closing the warm window cancels; the reopen arms a fresh token.
    gate.cancel("viewer-1");
    let new_token = gate.arm("viewer-1", true);

    assert_ne!(old_token, new_token);
    assert!(!gate.fallback("viewer-1", old_token));
    // VWR-B17: the reopened player window reveals on its own page paint,
    // and a stale (old attempt) ready is ignored.
    assert!(!gate.try_page_paint("viewer-1", old_token));
    assert!(gate.try_page_paint("viewer-1", new_token));
    assert!(!gate.fallback("viewer-1", new_token));
}

#[test]
fn r95_builder_contract_is_hidden_with_the_stage_background() {
    assert_eq!(
        viewer_window_build_options(),
        ViewerWindowBuildOptions {
            visible: false,
            background_rgba: (20, 24, 32, 255),
        }
    );
}
