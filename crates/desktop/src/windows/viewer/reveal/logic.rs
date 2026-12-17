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
        let mut gate = mypikpak_core::sync::lock(&self.gate);
        let token = gate.arm(label, player);
        (token, self.page_fallback_after)
    }

    /// Makes sure this attempt's token is pending (idempotent while armed).
    /// Returns `true` when the fallback must be (re-)scheduled.
    pub fn ensure_armed(&self, label: &str, player: bool, token: u64) -> bool {
        mypikpak_core::sync::lock(&self.gate).ensure(label, player, token)
    }

    pub fn reveal(&self, label: &str, trigger: RevealTrigger) {
        let pending = mypikpak_core::sync::lock(&self.gate).take_reveal(label, trigger);
        if let Some(pending) = pending {
            self.deliver(&pending, label);
        }
    }

    /// The page's paint signal carrying an attempt token: a stale token
    /// (older attempt) reveals nothing (PV2-P02).
    pub fn reveal_from_page(&self, label: &str, attempt: u64) {
        let pending = mypikpak_core::sync::lock(&self.gate).take_page_paint(label, attempt);
        if let Some(pending) = pending {
            self.deliver(&pending, label);
        }
    }

    pub fn cancel(&self, label: &str) {
        mypikpak_core::sync::lock(&self.gate).cancel(label);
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
        mypikpak_core::retry::sleep_for(fallback_after).await;
        let pending = mypikpak_core::sync::lock(&self.gate).fallback_pending(&label, token);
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
#[path = "tests.rs"]
mod tests;
