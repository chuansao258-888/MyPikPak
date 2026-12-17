use std::{
    collections::{HashMap, VecDeque},
    sync::Mutex,
};

use mypikpak_domain::{error::DomainError, transfers::UploadCandidate};

/// TRF-DD02: a drop claim is valid for 30 s and nothing longer.
const DROP_TTL_MS: u64 = 30_000;
/// Memory bound: the oldest record is evicted beyond this many live claims.
const DROP_INBOX_CAPACITY: usize = 16;

pub(crate) type DroppedSources = Vec<(UploadCandidate, u32)>;

struct DropRecord {
    window: String,
    session: String,
    candidates: DroppedSources,
    expires_at_ms: u64,
}

/// TRF-DD02 (UPL-PR-9): one-shot, window- and session-bound hand-off of the
/// candidates produced by a native `DragDrop::Drop` to
/// `transfer_take_dropped_sources`. Memory-only, never persisted, never
/// logged; ids come from the OS RNG.
pub(crate) struct DropInbox {
    now_ms: Box<dyn Fn() -> u64 + Send + Sync>,
    records: Mutex<(HashMap<String, DropRecord>, VecDeque<String>)>,
}

impl DropInbox {
    pub fn new(now_ms: impl Fn() -> u64 + Send + Sync + 'static) -> Self {
        Self {
            now_ms: Box::new(now_ms),
            records: Mutex::new((HashMap::new(), VecDeque::new())),
        }
    }

    /// Production inbox on the platform monotonic millisecond clock.
    pub fn system() -> Self {
        use mypikpak_core::transfers::ports::Clock;
        let clock = crate::platform::clock::MonotonicClock::new();
        Self::new(move || clock.now_ms())
    }

    pub fn put(
        &self,
        window: &str,
        session: &str,
        candidates: DroppedSources,
    ) -> Result<String, DomainError> {
        let drop_id =
            crate::platform::token::confirmation_token().ok_or(DomainError::InvalidInput)?;
        let now = (self.now_ms)();
        let mut records = mypikpak_core::sync::lock(&self.records);
        let (map, order) = &mut *records;
        order.retain(|id| {
            let live = map.get(id).is_some_and(|r| r.expires_at_ms > now);
            if !live {
                map.remove(id);
            }
            live
        });
        while order.len() >= DROP_INBOX_CAPACITY {
            if let Some(oldest) = order.pop_front() {
                map.remove(&oldest);
            }
        }
        map.insert(
            drop_id.clone(),
            DropRecord {
                window: window.to_string(),
                session: session.to_string(),
                candidates,
                expires_at_ms: now.saturating_add(DROP_TTL_MS),
            },
        );
        order.push_back(drop_id.clone());
        Ok(drop_id)
    }

    /// Consumes the claim once. Unknown, expired or foreign window/session
    /// claims answer `InvalidInput` and never leak the candidates.
    pub fn take(
        &self,
        drop_id: &str,
        window: &str,
        session: &str,
    ) -> Result<DroppedSources, DomainError> {
        let mut records = mypikpak_core::sync::lock(&self.records);
        let (map, order) = &mut *records;
        let Some(record) = map.get(drop_id) else {
            return Err(DomainError::InvalidInput);
        };
        if (self.now_ms)() >= record.expires_at_ms {
            map.remove(drop_id);
            order.retain(|id| id != drop_id);
            return Err(DomainError::InvalidInput);
        }
        if record.window != window || record.session != session {
            return Err(DomainError::InvalidInput);
        }
        let taken = map.remove(drop_id).map(|record| record.candidates);
        order.retain(|id| id != drop_id);
        taken.ok_or(DomainError::InvalidInput)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mypikpak_domain::transfers::{SourceGrantId, UploadCandidate, UploadCandidateKind};
    use std::sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    };

    fn candidate(id: &str) -> UploadCandidate {
        UploadCandidate {
            source_grant_id: SourceGrantId(id.to_string()),
            kind: UploadCandidateKind::File,
            display_name: id.to_string(),
            relative_dir: String::new(),
            file_count: 1,
            total_bytes: 10,
        }
    }

    fn sources(count: usize) -> DroppedSources {
        (0..count)
            .map(|index| (candidate(&format!("grant-{index}")), 0))
            .collect()
    }

    fn inbox_with(clock: Arc<AtomicU64>) -> DropInbox {
        DropInbox::new(move || clock.load(Ordering::Relaxed))
    }

    #[test]
    fn upl_dd02_drop_inbox_take_once() {
        let clock = Arc::new(AtomicU64::new(1_000));
        let inbox = inbox_with(clock);
        let drop_id = inbox
            .put("workspace", "session-a", sources(3))
            .expect("put yields an id");
        let taken = inbox.take(&drop_id, "workspace", "session-a").unwrap();
        assert_eq!(taken.len(), 3);
        assert_eq!(
            inbox.take(&drop_id, "workspace", "session-a").unwrap_err(),
            DomainError::InvalidInput
        );
    }

    #[test]
    fn upl_dd02_drop_inbox_rejects_other_window_or_session() {
        let clock = Arc::new(AtomicU64::new(0));
        let inbox = inbox_with(clock);
        let drop_id = inbox.put("workspace", "session-a", sources(1)).unwrap();
        assert_eq!(
            inbox.take(&drop_id, "viewer", "session-a").unwrap_err(),
            DomainError::InvalidInput
        );
        assert_eq!(
            inbox.take(&drop_id, "workspace", "session-b").unwrap_err(),
            DomainError::InvalidInput
        );
        // The foreign attempts did not consume the claim.
        assert_eq!(
            inbox
                .take(&drop_id, "workspace", "session-a")
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn upl_dd02_drop_inbox_expires_after_30s() {
        let clock = Arc::new(AtomicU64::new(500_000));
        let inbox = inbox_with(Arc::clone(&clock));
        let drop_id = inbox.put("workspace", "session-a", sources(2)).unwrap();
        clock.store(500_000 + DROP_TTL_MS - 1, Ordering::Relaxed);
        assert_eq!(
            inbox
                .take(&drop_id, "workspace", "session-a")
                .unwrap()
                .len(),
            2
        );
        let other = inbox.put("workspace", "session-a", sources(1)).unwrap();
        clock.store(500_000 + 30_000 + DROP_TTL_MS, Ordering::Relaxed);
        assert_eq!(
            inbox.take(&drop_id, "workspace", "session-a").unwrap_err(),
            DomainError::InvalidInput
        );
        // An expired claim is gone even for its own window/session.
        assert_eq!(
            inbox.take(&other, "workspace", "session-a").unwrap_err(),
            DomainError::InvalidInput
        );
    }

    #[test]
    fn upl_dd02_drop_inbox_bounds_to_sixteen_oldest_first() {
        let clock = Arc::new(AtomicU64::new(0));
        let inbox = inbox_with(clock);
        let mut ids = Vec::new();
        for _ in 0..DROP_INBOX_CAPACITY {
            ids.push(inbox.put("workspace", "session-a", sources(1)).unwrap());
        }
        let newest = inbox.put("workspace", "session-a", sources(1)).unwrap();
        assert_eq!(
            inbox.take(&ids[0], "workspace", "session-a").unwrap_err(),
            DomainError::InvalidInput,
            "the oldest claim was evicted"
        );
        assert_eq!(
            inbox.take(&ids[1], "workspace", "session-a").unwrap().len(),
            1
        );
        assert_eq!(
            inbox.take(&newest, "workspace", "session-a").unwrap().len(),
            1
        );
    }
}
