//! DSK-START-01 (PV2-P04): no main window is presented at startup until the
//! session-restore commit has selected it AND its page reported first paint —
//! or a 1.5 s fallback for that selection fires.
//!
//! The state machine is pure and non-blocking: the commit loop records the
//! latest selected label and never awaits paint. A per-label `painted` flag is
//! set by the `window_main_ready` signal (it may arrive before or after the
//! selection). Each selection gets a sequence number; a stale fallback (an
//! older selection) is ignored, so only the latest selection is ever shown.
//! After the initial presentation, login↔workspace handovers show immediately
//! with the DESK-R4 place take-over (the incoming page is already painted).

use mypikpak_core::sync::lock;
use std::collections::HashSet;

use tauri::{AppHandle, Manager, Runtime};

use super::AppState;

impl AppState {
    pub fn startup_select(&self, label: &'static str) -> SelectOutcome {
        lock(&self.startup).select(label)
    }

    /// DSK-START-01: records the page paint; returns `true` when this signal
    /// completes the initial presentation (the caller shows the window).
    pub fn startup_main_painted(&self, label: &'static str) -> bool {
        lock(&self.startup).main_painted(label).is_some()
    }

    pub fn startup_fallback_due(&self, selection: u64) -> Option<&'static str> {
        lock(&self.startup).fallback_due(selection)
    }

    pub fn main_window_presented(&self) -> bool {
        lock(&self.startup).is_presented()
    }
}

/// DSK-START-01: the paint-wait fallback, matching the M8-R95 page fallback
/// (a broken page must still appear).
pub use crate::limits::STARTUP_MAIN_PRESENT_FALLBACK as MAIN_PRESENT_FALLBACK;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectOutcome {
    /// The selection did not change; nothing to present or reschedule.
    Unchanged,
    /// Show the window now: after the initial presentation a handover is
    /// immediate, and pre-presentation selection of an already-painted window
    /// shows on the ready signal.
    ShowNow,
    /// Waiting for this selection's paint signal; schedule the fallback for
    /// exactly this selection sequence.
    Wait { selection: u64 },
}

#[derive(Default)]
pub struct StartupPresentation {
    selected: Option<(&'static str, u64)>,
    painted: HashSet<&'static str>,
    next_selection: u64,
    presented: bool,
    held: bool,
}

impl StartupPresentation {
    pub fn hold(&mut self) {
        self.held = true;
    }

    pub fn release(&mut self) -> Option<(&'static str, SelectOutcome)> {
        if !self.held {
            return None;
        }
        self.held = false;
        let (label, _) = self.selected.take()?;
        Some((label, self.select(label)))
    }

    /// Records the commit's latest selected main label.
    pub fn select(&mut self, label: &'static str) -> SelectOutcome {
        if self.selected.is_some_and(|(current, _)| current == label) {
            return SelectOutcome::Unchanged;
        }
        self.next_selection += 1;
        let selection = self.next_selection;
        self.selected = Some((label, selection));
        if self.held {
            SelectOutcome::Unchanged
        } else if self.presented || self.painted.contains(label) {
            self.presented = true;
            SelectOutcome::ShowNow
        } else {
            SelectOutcome::Wait { selection }
        }
    }

    /// The page of `label` painted its first frame. Returns the label to
    /// present when this completes the initial presentation.
    pub fn main_painted(&mut self, label: &'static str) -> Option<&'static str> {
        self.painted.insert(label);
        if !self.held
            && !self.presented
            && self.selected.is_some_and(|(current, _)| current == label)
        {
            self.presented = true;
            Some(label)
        } else {
            None
        }
    }

    /// The fallback for `selection` fired. Returns the label to present only
    /// while that selection is still the latest (PV2-P04: a newer selection
    /// cancels the older timer).
    pub fn fallback_due(&mut self, selection: u64) -> Option<&'static str> {
        if self.held || self.presented {
            return None;
        }
        if self
            .selected
            .is_some_and(|(_, current)| current == selection)
        {
            self.presented = true;
            self.selected.map(|(label, _)| label)
        } else {
            None
        }
    }

    pub fn is_presented(&self) -> bool {
        self.presented
    }
}

/// DESK-R4: present one main window in the other's place (the handover body
/// shared by the commit loop, the ready signal and the fallback timer).
pub fn present_main_window<R: Runtime>(app: &AppHandle<R>, label: &str) {
    let other = if label == "login" {
        "workspace"
    } else {
        "login"
    };
    let Some(window) = app.get_webview_window(label) else {
        return;
    };
    if let Some(old) = app.get_webview_window(other) {
        crate::windows::workspace::take_place_of(&window, &old);
    }
    let _ = window.show();
    let _ = window.set_focus();
    super::captcha_challenge::clear_human_check_needs_window();
    if label == "workspace" {
        super::log_startup_stage("workspace_window_shown");
    }
    if let Some(old) = app.get_webview_window(other) {
        let _ = old.hide();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_r4_a_held_start_arms_no_timer_and_shows_nothing() {
        let mut p = StartupPresentation::default();
        p.hold();
        assert_eq!(p.select("login"), SelectOutcome::Unchanged);
        assert_eq!(p.main_painted("login"), None);
        assert_eq!(p.fallback_due(1), None);
        assert!(!p.is_presented());
    }

    #[test]
    fn cli_r4_release_shows_the_recorded_label() {
        let mut p = StartupPresentation::default();
        p.hold();
        p.select("login");
        let Some((label, SelectOutcome::Wait { selection })) = p.release() else {
            panic!("expected paint wait")
        };
        assert_eq!(label, "login");
        assert_eq!(p.fallback_due(selection), Some("login"));
    }

    const LOGIN: &str = "login";
    const WORKSPACE: &str = "workspace";

    // Part 2 test name: only the restored (selected) window shows, and only
    // after its page painted; the other window is never presented.
    #[test]
    fn startup_shows_only_restored_window_after_paint() {
        let mut p = StartupPresentation::default();
        assert_eq!(p.select(WORKSPACE), SelectOutcome::Wait { selection: 1 });
        // The login page's ready must not present anything while workspace is
        // the selected label.
        assert_eq!(p.main_painted(LOGIN), None);
        assert!(!p.is_presented());
        assert_eq!(p.main_painted(WORKSPACE), Some(WORKSPACE));
        assert!(p.is_presented());
        // A second ready (remount) presents nothing again.
        assert_eq!(p.main_painted(WORKSPACE), None);
    }

    #[test]
    fn startup_fallback_shows_window_without_paint_signal() {
        let mut p = StartupPresentation::default();
        let SelectOutcome::Wait { selection } = p.select(WORKSPACE) else {
            unreachable!()
        };
        assert!(!p.is_presented());
        assert_eq!(p.fallback_due(selection), Some(WORKSPACE));
        assert!(p.is_presented());
        // The consumed selection can never present again.
        assert_eq!(p.fallback_due(selection), None);
    }

    // PV2-P04: ready-before-selection.
    #[test]
    fn startup_ready_before_selection_shows_on_selection() {
        let mut p = StartupPresentation::default();
        assert_eq!(p.main_painted(LOGIN), None);
        assert!(!p.is_presented());
        assert_eq!(p.select(LOGIN), SelectOutcome::ShowNow);
        assert!(p.is_presented());
    }

    // PV2-P04: selection change while waiting — the older timer is ignored.
    #[test]
    fn startup_selection_change_ignores_older_fallback() {
        let mut p = StartupPresentation::default();
        let SelectOutcome::Wait { selection: a } = p.select(LOGIN) else {
            unreachable!()
        };
        let SelectOutcome::Wait { selection: b } = p.select(WORKSPACE) else {
            unreachable!()
        };
        assert_ne!(a, b);
        assert_eq!(
            p.fallback_due(a),
            None,
            "a superseded selection never shows"
        );
        assert_eq!(p.fallback_due(b), Some(WORKSPACE));
    }

    // PV2-P04: repeated commits of the same selection keep one timer (the
    // decision is not re-issued).
    #[test]
    fn startup_same_selection_is_unchanged() {
        let mut p = StartupPresentation::default();
        assert_eq!(p.select(LOGIN), SelectOutcome::Wait { selection: 1 });
        assert_eq!(p.select(LOGIN), SelectOutcome::Unchanged);
    }

    // PV2-P04: after the initial presentation a handover is immediate — no
    // Wait is ever returned again.
    #[test]
    fn startup_post_presentation_handover_is_immediate() {
        let mut p = StartupPresentation::default();
        p.select(LOGIN);
        assert_eq!(p.main_painted(LOGIN), Some(LOGIN));
        // The workspace page may not even have reported paint yet.
        assert_eq!(p.select(WORKSPACE), SelectOutcome::ShowNow);
        assert_eq!(p.select(LOGIN), SelectOutcome::ShowNow);
    }

    // PV2-P04: `workspace::activate` must not show a main window before the
    // initial presentation; the gate reads exactly this flag.
    #[test]
    fn startup_blocks_activation_until_presented() {
        let mut p = StartupPresentation::default();
        assert!(!p.is_presented());
        p.select(WORKSPACE);
        assert_eq!(p.main_painted(WORKSPACE), Some(WORKSPACE));
        assert!(p.is_presented());
    }
}
