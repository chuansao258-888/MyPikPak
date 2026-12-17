//! VWR-B17a-4: per-window pending-open barrier.
//!
//! `playback_open` may create the player window before the core session is
//! resolved. The page then calls `playback_bootstrap` immediately, which must
//! wait for that specific open instead of failing with `stale_session`. A
//! committed open resolves `Ok(())`; a failed/timed-out open resolves the IPC
//! error so the already-open window can paint its error card (VWR-B17).

use std::{collections::HashMap, sync::Mutex, time::Duration};

use mypikpak_domain::error::DomainError;
use tokio::sync::watch;

use crate::ipc::error::IpcError;

/// Cloneable failure outcome; `IpcError` owns static strings only, so keeping
/// the domain error lets `playback_bootstrap` rebuild the same stable code.
#[derive(Clone, Copy, Debug)]
pub enum PendingOpenFailure {
    Open(DomainError),
    Timeout,
    Window,
    Stale,
}

impl PendingOpenFailure {
    fn to_ipc(self) -> IpcError {
        match self {
            Self::Open(error) => IpcError::playback(error, "playback_open"),
            Self::Timeout => IpcError::playback(DomainError::PlaybackOpenTimeout, "playback_open"),
            Self::Window => IpcError::window_failed(),
            Self::Stale => IpcError::stale_request(),
        }
    }
}

type Outcome = Option<Result<(), PendingOpenFailure>>;

/// VWR-B17a-4: barriers keyed by viewer window label. A label has at most one
/// open in flight; a newer open cancels the older barrier before registering.
#[derive(Default)]
pub struct PendingViewerOpens {
    pending: Mutex<HashMap<String, watch::Sender<Outcome>>>,
}

impl PendingViewerOpens {
    /// Registers a barrier for `label` before the early window is created, so
    /// the page can never call `playback_bootstrap` ahead of it.
    pub fn register(&self, label: &str) {
        // A label has at most one open in flight: an older barrier is
        // cancelled (its bootstrap receives `stale`) before the new one.
        let _ = self.cancel(label);
        let (tx, _rx) = watch::channel(None);
        mypikpak_core::sync::lock(&self.pending).insert(label.to_owned(), tx);
    }

    /// The barrier a `playback_bootstrap` call should await, if one is pending.
    /// `None` means the open already settled (or no early window exists), so
    /// bootstrap proceeds directly to the committed core session.
    pub fn subscribe(&self, label: &str) -> Option<watch::Receiver<Outcome>> {
        mypikpak_core::sync::lock(&self.pending)
            .get(label)
            .map(watch::Sender::subscribe)
    }

    /// Settles `label`'s barrier as stale. Returns whether an open was actually
    /// in flight: a close that finds one must destroy the window rather than
    /// park it warm, so `playback_open`'s post-open guard sees the label gone
    /// and tears down the late-committed core session (VWR-B22b).
    pub fn cancel(&self, label: &str) -> bool {
        if let Some(tx) = mypikpak_core::sync::lock(&self.pending).remove(label) {
            // Wake a waiting bootstrap; the window is closing or superseded.
            let _ = tx.send(Some(Err(PendingOpenFailure::Stale)));
            true
        } else {
            false
        }
    }

    /// Settles the early open. The late-arriving page bootstrap receives the
    /// same outcome once, then falls through to the core session (`Ok`) or
    /// surfaces the error card (`Err`).
    pub fn resolve(&self, label: &str, result: Result<(), PendingOpenFailure>) {
        if let Some(tx) = mypikpak_core::sync::lock(&self.pending).remove(label) {
            let _ = tx.send(Some(result));
        }
    }

    /// Waits for `label`'s barrier, bounded by the caller's open deadline.
    /// No barrier means the open already settled; proceed directly.
    pub async fn await_open(&self, label: &str, timeout: Duration) -> Result<(), IpcError> {
        let Some(mut rx) = self.subscribe(label) else {
            return Ok(());
        };
        let wait = async {
            loop {
                if let Some(outcome) = *rx.borrow() {
                    return outcome;
                }
                if rx.changed().await.is_err() {
                    return Err(PendingOpenFailure::Stale);
                }
            }
        };
        match tokio::time::timeout(timeout, wait).await {
            Ok(outcome) => outcome.map_err(PendingOpenFailure::to_ipc),
            Err(_) => Err(IpcError::playback(
                DomainError::PlaybackOpenTimeout,
                "playback_bootstrap",
            )),
        }
    }
}
