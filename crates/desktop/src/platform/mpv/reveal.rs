//! M8-R98-A: the once-per-player reveal signal.
//!
//! The event loop in `events.rs` fires it from its `PLAYBACK_RESTART` and
//! `END_FILE` arms; the wiring layer installs the notification on the
//! controller before any `loadfile`, so a first frame can never be missed.
//! Core and the mpv layer never learn about windows.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

pub(crate) type RevealHook = Arc<dyn Fn(bool) + Send + Sync>;

#[derive(Default)]
pub(crate) struct RevealSignal {
    hook: Mutex<Option<RevealHook>>,
    fired: AtomicBool,
}

impl RevealSignal {
    pub(crate) fn set_hook(&self, hook: RevealHook) {
        *mypikpak_core::sync::lock(&self.hook) = Some(hook);
    }

    /// Fires exactly once per player: the first `PLAYBACK_RESTART` (`true`),
    /// or an `END_FILE` error/EOF before any restart (`false`).
    pub(crate) fn fire(&self, got_first_frame: bool) {
        if !self.fired.swap(true, Ordering::SeqCst)
            && let Some(hook) = mypikpak_core::sync::lock(&self.hook).as_ref()
        {
            hook(got_first_frame);
        }
    }
}
