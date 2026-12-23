use mypikpak_core::sync::lock;
use std::{
    collections::{HashMap, VecDeque},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

use mypikpak_core::clipboard::{ClipboardLinkKind, ClipboardPopupDedup, MainPresence};

use crate::wiring::ClipboardMagnetHit;

/// One link shown in a clipboard popup window. `grant_id` is bound to the
/// popup's own label; the raw URI never leaves `CloudGrants`.
#[derive(Clone, Debug)]
pub struct ClipPopupItem {
    pub kind: ClipboardLinkKind,
    pub grant_id: String,
    pub fingerprint: String,
    pub display_name: String,
}

/// The data a popup window reads for itself (`clip_popup_payload`).
#[derive(Clone, Debug)]
pub struct ClipPopupPayload {
    pub session_id: String,
    pub summary: bool,
    pub items: Vec<ClipPopupItem>,
}

/// CLD-POP-2/4: the host side of the popup decision. Window state lives behind
/// this trait so tests drive focus/minimize without a real window, and so the
/// routing path never calls `show`/`unminimize` on the main window.
pub trait ClipboardPopupHost: Send + Sync {
    /// `None` when there is no workspace window at all (login-only start).
    fn main_presence(&self) -> Option<MainPresence>;
    /// LNK-1/F4: the workspace window still exists, so a popup click can open one.
    fn workspace_window_exists(&self) -> bool;
    /// Focused, visible main with exactly one link: deliver the in-page dialog
    /// hit to the workspace.
    fn emit_link_hit(&self, hit: ClipboardMagnetHit);
    /// F1 (R-CLD2): a focused main with two or more links skips the per-link
    /// prompt and prefills its create dialog with every grant through the same
    /// `clipboard://open-create` event the summary's 「在主窗口查看」 uses.
    fn emit_open_create(&self, hits: Vec<ClipboardMagnetHit>);
    /// Open one independent popup for `label`; the payload is already stored.
    /// `false` when no window could be built.
    fn open_popup(&self, label: String, summary: bool) -> bool;
    /// True while a popup window with `label` still exists (F2: the fixed
    /// summary label is reused instead of built twice).
    fn popup_exists(&self, label: &str) -> bool;
    /// The stored payload behind `label` changed: the window reloads it and
    /// comes forward without taking focus from other apps (F2).
    fn notify_payload_updated(&self, label: &str);
    /// Close `label` (F3: evicting the oldest per-link popup).
    fn close_popup(&self, label: &str);
}

/// Process-wide popup state: the single 12 h de-dupe, the label sequence, the
/// payloads each popup reads, and the injected host.
#[derive(Default)]
pub struct ClipPopupRuntime {
    dedup: Mutex<ClipboardPopupDedup>,
    seq: AtomicU64,
    payloads: Mutex<HashMap<String, ClipPopupPayload>>,
    /// Per-link popup labels in open order (oldest first), capped at
    /// `MAX_POPUP_LINKS`; `remove_payload` frees a closed window's slot.
    open_links: Mutex<VecDeque<String>>,
    host: Mutex<Option<Arc<dyn ClipboardPopupHost>>>,
    /// LNK-1/F1: serialises one external-link section (check, take, open, put back).
    external_section: Mutex<()>,
}

impl ClipPopupRuntime {
    pub fn admit(&self, group_digest: &str, now_ms: i64) -> bool {
        lock(&self.dedup).admit(group_digest, now_ms)
    }

    pub fn next_seq(&self) -> u64 {
        self.seq.fetch_add(1, Ordering::Relaxed)
    }

    pub fn set_host(&self, host: Arc<dyn ClipboardPopupHost>) {
        *lock(&self.host) = Some(host);
    }

    pub fn host(&self) -> Option<Arc<dyn ClipboardPopupHost>> {
        lock(&self.host).clone()
    }

    pub fn external_section(&self) -> std::sync::MutexGuard<'_, ()> {
        lock(&self.external_section)
    }

    pub fn store_payload(&self, label: &str, payload: ClipPopupPayload) {
        lock(&self.payloads).insert(label.to_owned(), payload);
    }

    pub fn payload(&self, label: &str) -> Option<ClipPopupPayload> {
        lock(&self.payloads).get(label).cloned()
    }

    pub fn remove_payload(&self, label: &str) {
        lock(&self.payloads).remove(label);
        lock(&self.open_links).retain(|open| open != label);
    }

    /// A per-link popup window exists now; it owns one slot of the cap.
    pub fn mark_link_open(&self, label: &str) {
        lock(&self.open_links).push_back(label.to_owned());
    }

    pub fn link_open_count(&self) -> usize {
        lock(&self.open_links).len()
    }

    /// Oldest still-open per-link popup, removed from the slot list. The caller
    /// closes its window.
    pub fn evict_oldest_link(&self) -> Option<String> {
        lock(&self.open_links).pop_front()
    }
}
