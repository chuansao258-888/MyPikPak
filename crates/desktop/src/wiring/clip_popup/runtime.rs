use std::{
    collections::HashMap,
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
    /// Focused, visible main: deliver the in-page dialog hit to the workspace.
    fn emit_link_hit(&self, hit: ClipboardMagnetHit);
    /// Open one independent popup for `label`; the payload is already stored.
    fn open_popup(&self, label: String, summary: bool);
}

/// Process-wide popup state: the single 12 h de-dupe, the label sequence, the
/// payloads each popup reads, and the injected host.
#[derive(Default)]
pub struct ClipPopupRuntime {
    dedup: Mutex<ClipboardPopupDedup>,
    seq: AtomicU64,
    payloads: Mutex<HashMap<String, ClipPopupPayload>>,
    host: Mutex<Option<Arc<dyn ClipboardPopupHost>>>,
}

impl ClipPopupRuntime {
    pub fn admit(&self, group_digest: &str, now_ms: i64) -> bool {
        self.dedup.lock().unwrap().admit(group_digest, now_ms)
    }

    pub fn next_seq(&self) -> u64 {
        self.seq.fetch_add(1, Ordering::Relaxed)
    }

    pub fn set_host(&self, host: Arc<dyn ClipboardPopupHost>) {
        *self.host.lock().unwrap() = Some(host);
    }

    pub fn host(&self) -> Option<Arc<dyn ClipboardPopupHost>> {
        self.host.lock().unwrap().clone()
    }

    pub fn store_payload(&self, label: &str, payload: ClipPopupPayload) {
        self.payloads
            .lock()
            .unwrap()
            .insert(label.to_owned(), payload);
    }

    pub fn payload(&self, label: &str) -> Option<ClipPopupPayload> {
        self.payloads.lock().unwrap().get(label).cloned()
    }

    pub fn remove_payload(&self, label: &str) {
        self.payloads.lock().unwrap().remove(label);
    }
}
