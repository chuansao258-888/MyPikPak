//! Player wrapper lifecycle tests on the fake FFI table (M8-R49/R52).

use crate::ffi::ProbeError;
use crate::player::Player;
use crate::support::*;
#[test]
fn close_is_idempotent() {
    let fake = std::sync::Arc::new(FakeMpv::new());
    let player = new_player(fake.clone(), 0x1234);
    player.close().expect("first close");
    player.close().expect("second close is a no-op");
    player.close().expect("third close is a no-op");
    let count = fake
        .calls
        .lock()
        .unwrap()
        .iter()
        .filter(|c| c.as_str() == "terminate_destroy")
        .count();
    assert_eq!(
        count, 1,
        "mpv_terminate_destroy must be called exactly once (M8-R49)"
    );
    assert_eq!(player.terminate_calls(), 1);
}

#[test]
fn command_after_close_is_an_error() {
    let fake = std::sync::Arc::new(FakeMpv::new());
    let player = new_player(fake.clone(), 0x1234);
    player.close().unwrap();
    let err = player
        .command(&["seek", "1", "absolute"])
        .expect_err("must error");
    assert!(matches!(err, ProbeError::Closed), "got {err}");
    let err = player
        .set_property_string("pause", "yes")
        .expect_err("must error");
    assert!(matches!(err, ProbeError::Closed));
    // No further native command may have been issued after the close.
    let calls = fake.calls.lock().unwrap();
    assert!(
        !calls
            .iter()
            .any(|c| c.starts_with("command ") && c.ends_with("absolute"))
    );
}

#[test]
fn event_thread_joins_on_close() {
    let fake = std::sync::Arc::new(FakeMpv::new());
    let player = new_player(fake, 0x1234);
    assert!(!player.event_thread_joined());
    player.close().unwrap();
    // close() joins with a bounded wait; after it returns the thread is done.
    assert!(
        player.event_thread_joined(),
        "event thread must be joined on close"
    );
}

#[test]
fn options_failure_is_an_error() {
    let fake = std::sync::Arc::new(FakeMpv::with_fail("vo"));
    let err = Player::new(fake.clone(), &[("vo", "gpu-next".to_string())], 0x1234)
        .expect_err("option failure must abort setup (M8-R46)");
    let shown = err.to_string();
    assert!(shown.contains("vo"), "got {shown}");
    let calls = fake.calls.lock().unwrap();
    assert!(
        !calls.iter().any(|c| c == "initialize"),
        "must not initialize after option failure"
    );
    assert!(
        calls.iter().any(|c| c == "terminate_destroy"),
        "failed player must still be cleaned up"
    );
}

// ---------------------------------------------------------------------------
// Extra integrity tests (rejections of the previous invalid attempt)
// ---------------------------------------------------------------------------
#[test]
fn zero_hwnd_is_rejected_before_initialize() {
    let fake = std::sync::Arc::new(FakeMpv::new());
    let err = Player::new(fake.clone(), &[], 0).expect_err("wid=0 must be rejected (M8-R52)");
    assert!(matches!(err, ProbeError::Usage(_)), "got {err}");
    let calls = fake.calls.lock().unwrap();
    assert!(
        calls.is_empty(),
        "no native call may happen with wid=0: {calls:?}"
    );
}

#[test]
fn wid_is_set_before_initialize() {
    let fake = std::sync::Arc::new(FakeMpv::new());
    let _player = new_player(fake.clone(), 0xBEEF);
    let calls = fake.calls.lock().unwrap();
    let wid_at = calls
        .iter()
        .position(|c| c.starts_with(&format!("set_wid {}", 0xBEEFu64)))
        .expect("wid set");
    let init_at = calls
        .iter()
        .position(|c| c == "initialize")
        .expect("initialize called");
    assert!(wid_at < init_at, "wid must precede initialize: {calls:?}");
    assert!(calls.iter().any(|c| c == "create"));
}
