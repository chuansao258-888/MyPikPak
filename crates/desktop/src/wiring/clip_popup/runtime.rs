use mypikpak_core::sync::lock;
use mypikpak_domain::error::DomainError;
use std::{
    collections::{HashMap, VecDeque},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, AtomicU64, Ordering},
    },
};

use mypikpak_core::clipboard::{ClipboardLinkKind, ClipboardPopupDedup, MainPresence};

use crate::platform::pickers::ScopedGrantStore;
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

/// LC-115: safe share hit reference sent to a popup or the workspace. The share
/// code and passcode never leave `ClipShareGrants` (memory only).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClipPopupShare {
    pub grant_id: String,
    pub has_passcode: bool,
}

/// Stored share link inside memory-only `ClipShareGrants`. `Debug` prints
/// neither the share code nor the passcode (SEC-01).
#[derive(Clone)]
pub struct ShareGrantValue {
    pub share_code: String,
    pub passcode: Option<String>,
}

impl std::fmt::Debug for ShareGrantValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ShareGrantValue")
            .field("share_code", &"[redacted]")
            .field("has_passcode", &self.passcode.is_some())
            .finish()
    }
}

/// Memory-only store of clipboard share grants, bound to window label and
/// session with the same TTL as `CloudGrants`.
pub struct ClipShareGrants {
    store: ScopedGrantStore<ShareGrantValue>,
}

impl Default for ClipShareGrants {
    fn default() -> Self {
        Self {
            store: ScopedGrantStore::new("share-grant", "clip-share", "clip_share.grant"),
        }
    }
}

impl ClipShareGrants {
    pub fn issue_share(
        &self,
        window: &str,
        session: &str,
        share_code: String,
        passcode: Option<String>,
        now_ms: u64,
    ) -> ClipPopupShare {
        let has_passcode = passcode.is_some();
        let grant_id = self.store.issue(
            window,
            session,
            ShareGrantValue {
                share_code,
                passcode,
            },
            now_ms,
        );
        ClipPopupShare {
            grant_id,
            has_passcode,
        }
    }

    pub fn resolve_share(
        &self,
        token: &str,
        window: &str,
        session: &str,
        now_ms: u64,
    ) -> Result<ShareGrantValue, DomainError> {
        self.store.resolve(token, window, session, now_ms)
    }

    pub fn remember_passcode(
        &self,
        token: &str,
        window: &str,
        session: &str,
        passcode: &str,
        now_ms: u64,
    ) {
        self.store.update(token, window, session, now_ms, |value| {
            value.passcode = Some(passcode.to_owned());
        });
    }
}

/// LC-119 R2: the kind of independent clipboard popup window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipPopupKind {
    Link,
    Summary,
    Share,
}

/// The data a popup window reads for itself (`clip_popup_payload`).
#[derive(Clone, Debug)]
pub struct ClipPopupPayload {
    pub session_id: String,
    pub summary: bool,
    pub items: Vec<ClipPopupItem>,
    pub share: Option<ClipPopupShare>,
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
    /// LC-115: focused, visible main gets the share hit event directly.
    fn emit_share_hit(&self, share: ClipPopupShare);
    /// Open one independent popup for `label`; the payload is already stored.
    /// `false` when no window could be built.
    fn open_popup(&self, label: String, kind: ClipPopupKind) -> bool;
    /// True while a popup window with `label` still exists (F2: the fixed
    /// summary label is reused instead of built twice).
    fn popup_exists(&self, label: &str) -> bool;
    /// The stored payload behind `label` changed: the window reloads it and
    /// comes forward without taking focus from other apps (F2).
    fn notify_payload_updated(&self, label: &str);
    /// Close `label` (F3: evicting the oldest per-link popup).
    fn close_popup(&self, label: &str);
}

/// LC-124 R6: a save order handed from a popup window to the workspace. Kept
/// in memory only (FIFO) until the workspace drains it; deliberately without
/// `Debug` so neither passcodes nor grants are formatted into logs.
#[derive(Clone)]
pub enum ClipPopupSaveOrder {
    Links {
        session_id: String,
        hits: Vec<ClipboardMagnetHit>,
        target_folder_id: Option<String>,
        target_folder_name: String,
    },
    Share {
        session_id: String,
        share: ClipPopupShare,
        title: Option<String>,
        item_count: Option<u32>,
        size_bytes: Option<u64>,
        passcode: Option<String>,
        target_folder_id: Option<String>,
        target_folder_name: String,
        stay_in_shared: bool,
    },
}

/// Process-wide popup state: the single 12 h de-dupe, the label sequence, the
/// payloads each popup reads, the share grants, and the injected host.
#[derive(Default)]
pub struct ClipPopupRuntime {
    dedup: Mutex<ClipboardPopupDedup>,
    seq: AtomicU64,
    payloads: Mutex<HashMap<String, ClipPopupPayload>>,
    share_grants: ClipShareGrants,
    /// Per-link popup labels in open order (oldest first), capped at
    /// `MAX_POPUP_LINKS`; `remove_payload` frees a closed window's slot.
    open_links: Mutex<VecDeque<String>>,
    /// LC-124 R6: save orders queued for the workspace until it listens and takes them.
    pending_save_orders: Mutex<VecDeque<ClipPopupSaveOrder>>,
    /// LC-115 R3: sequence number written by this instance (0 = none).
    own_sequence: AtomicU32,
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

    pub fn share_grants(&self) -> &ClipShareGrants {
        &self.share_grants
    }

    pub fn record_own_sequence(&self, sequence: u32) {
        if sequence != 0 {
            self.own_sequence.store(sequence, Ordering::Release);
        }
    }

    pub fn own_sequence(&self) -> Option<u32> {
        let sequence = self.own_sequence.load(Ordering::Acquire);
        (sequence != 0).then_some(sequence)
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

    pub fn push_save_order(&self, order: ClipPopupSaveOrder) -> Result<(), DomainError> {
        let mut pending = lock(&self.pending_save_orders);
        if pending.len() >= crate::limits::MAX_PENDING_SAVE_ORDERS {
            return Err(DomainError::RateLimited);
        }
        pending.push_back(order);
        Ok(())
    }

    pub fn take_save_orders(&self, session_id: &str) -> Vec<ClipPopupSaveOrder> {
        let mut pending = lock(&self.pending_save_orders);
        let mut taken = Vec::new();
        while let Some(order) = pending.pop_front() {
            let order_session = match &order {
                ClipPopupSaveOrder::Links { session_id, .. }
                | ClipPopupSaveOrder::Share { session_id, .. } => session_id.as_str(),
            };
            if order_session == session_id {
                taken.push(order);
            }
        }
        taken
    }
}
