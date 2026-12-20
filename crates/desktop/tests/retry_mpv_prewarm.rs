#![cfg(windows)]
#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! Exercise the real, never-shown Windows prewarm surface using fake libmpv only.
#[allow(dead_code)]
#[path = "mpv_native/fake_ffi.rs"]
mod fake_ffi;
#[path = "mpv_native/fake_track_node.rs"]
mod fake_track_node;
#[allow(dead_code)]
#[path = "mpv_native/waiting.rs"]
mod waiting;

use fake_ffi::FakeMpvApi;
use mypikpak_desktop::platform::mpv::{GrantResolver, MpvController, SecretText};
use mypikpak_domain::{error::DomainError, playback::StreamGrant};
use std::sync::{Arc, atomic::Ordering};
use std::time::{Duration, Instant};
use waiting::{lock_ok, wait_until};

struct NoMedia;
impl GrantResolver for NoMedia {
    fn resolve(&self, _: &str, _: &StreamGrant) -> Result<SecretText, DomainError> {
        panic!("prewarming must never request a stream")
    }
}

#[test]
fn prewarm_is_bounded_media_less_and_one_shot() {
    let api = Arc::new(FakeMpvApi::default());
    let (tx, _events) = tokio::sync::mpsc::unbounded_channel();
    let controller = Arc::new(MpvController::new(
        api.clone(),
        Arc::new(NoMedia),
        Arc::new(|_| None),
        false,
        tx,
    ));
    let start = Instant::now();
    controller.prewarm();
    controller.prewarm();
    wait_until("prewarm closes its dummy player", || {
        api.terminate_calls.load(Ordering::SeqCst) != 0
    });
    // The 300 ms VO pump must not be replaced by immediate destruction.
    assert!(start.elapsed() >= Duration::from_millis(300));
    assert_eq!(api.handles_count(), 1);
    assert_eq!(controller.session_count(), 0);
    assert!(!api.terminate_while_waiting.load(Ordering::SeqCst));
    let handle = api.handle(0);
    let state = lock_ok(&handle);
    assert!(state.initialized);
    assert!(state.wid.is_some_and(|wid| wid != 0));
    assert_eq!(state.terminated, 1);
    assert!(state.commands.is_empty() && state.async_commands.is_empty());
}
