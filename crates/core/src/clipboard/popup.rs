/// R-CLD2: at most one popup window per link; more than this many links in one
/// clipboard hit collapse into a single summary window.
pub const MAX_POPUP_LINKS: usize = 5;

/// R-CLD2 / CLD-POP-1: the same group of links is presented at most once in
/// this window (official client `432e5` ms), memory-only.
pub const POPUP_DEDUP_WINDOW_MS: i64 = 43_200_000;

/// R-CLD2: the main window's presentation state, resolved by the desktop host
/// and injected so routing never needs a real window in tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MainPresence {
    pub visible: bool,
    pub minimized: bool,
    pub focused: bool,
}

impl MainPresence {
    /// CLD-POP-2: an in-front, focused main window keeps the in-page dialog;
    /// minimized, hidden or unfocused falls back to the independent popup.
    pub fn shows_in_app_dialog(&self) -> bool {
        self.visible && self.focused && !self.minimized
    }
}

/// R-CLD1: one de-dupe owner for the popup presentation (group digest + 12 h).
#[derive(Debug, Default)]
pub struct ClipboardPopupDedup {
    last: Option<(String, i64)>,
}

impl ClipboardPopupDedup {
    /// Returns `true` when this group may be presented now and remembers it.
    pub fn admit(&mut self, group_digest: &str, now_ms: i64) -> bool {
        if let Some((last, at)) = self.last.as_ref()
            && last == group_digest
            && now_ms.saturating_sub(*at) < POPUP_DEDUP_WINDOW_MS
        {
            return false;
        }
        self.last = Some((group_digest.to_owned(), now_ms));
        true
    }
}
