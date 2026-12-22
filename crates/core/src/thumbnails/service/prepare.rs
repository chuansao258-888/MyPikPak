use std::{
    sync::{Arc, Mutex, atomic::Ordering},
    time::Duration,
};

use mypikpak_domain::{drive::EntryId, error::DomainError, session::AccountScope};
use tokio::sync::watch;

use super::{
    PrepareMisses, PrepareRegistry, ThumbnailCacheStore, ThumbnailCancelToken, ThumbnailService,
    normalize_modified_at,
};
use crate::{
    drive::LIST_OPERATION,
    thumbnails::{
        ThumbnailSize,
        mem_cache::{CacheKey, MemLruCache},
    },
};

/// THC-B13 (TL-PR-7): the longest a fetch waits on a background link prepare
/// before falling back to the provider's own single-id self-refresh.
const PREPARE_WAIT_MAX: Duration = Duration::from_millis(crate::limits::PREPARE_WAIT_MAX_MS);

impl ThumbnailService {
    /// Registers a background link prepare for the entries that miss the
    /// memory LRU and returns without awaiting any I/O (THC-B13): the spawned
    /// task probes the disk, publishes its miss set, then refreshes those
    /// links in batch via DRV-05. Fetches of registered ids wait on the
    /// ticket instead of the caller.
    pub async fn prepare_batch(
        &self,
        expected_session_id: &str,
        items: &[(EntryId, Option<String>)],
    ) -> Result<AccountScope, DomainError> {
        self.prepare_batch_sized(expected_session_id, items, ThumbnailSize::Grid)
            .await
    }

    /// COL-3g-4: `prepare_batch` for one explicit rendition size. Size is part
    /// of the memory/disk/prepare-ticket keys, so a large prepare never
    /// short-circuits a grid prepare or its caches.
    // reuse-ignore: moved unchanged; warms a batch, fetch_thumbnail_sized serves one image
    pub async fn prepare_batch_sized(
        &self,
        expected_session_id: &str,
        items: &[(EntryId, Option<String>)],
        size: ThumbnailSize,
    ) -> Result<AccountScope, DomainError> {
        self.capability.require_enabled(LIST_OPERATION)?;
        let account =
            self.session
                .with_committed_account(expected_session_id, None, |_, account| {
                    Ok(AccountScope::from(account))
                })?;
        let Some(remote) = self.remote.as_ref().map(Arc::clone) else {
            return Ok(account);
        };
        // THC-B09a: memory is probed synchronously; the disk probe for the
        // remaining candidates runs as one batch on a blocking worker inside
        // the prepare task.
        let pairs: Vec<(String, Option<String>)> = items
            .iter()
            .filter(|(entry_id, _)| !entry_id.0.trim().is_empty())
            .map(|(entry_id, modified_at)| (entry_id.0.clone(), modified_at.clone()))
            .collect();
        let candidates = Self::probe_memory_misses(&self.mem_cache, &account, &pairs, size);
        if candidates.is_empty() {
            return Ok(account);
        }
        let ticket = self.next_prepare_ticket.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = watch::channel::<Option<PrepareMisses>>(None);
        let mut own: Vec<(String, Option<String>)> = Vec::with_capacity(candidates.len());
        {
            let mut prepares = crate::shared::sync::lock(&self.link_prepares);
            for (entry_id, modified_at) in candidates {
                let key = (account.clone(), entry_id.clone(), size);
                // R2: an overlapping prepare already owns this id; the fetch
                // waits on the first ticket instead of stacking a second one.
                if prepares.contains_key(&key) {
                    continue;
                }
                prepares.insert(key, (ticket, rx.clone()));
                own.push((entry_id, normalize_modified_at(modified_at.as_deref())));
            }
        }
        if own.is_empty() {
            return Ok(account);
        }
        drop(rx);
        let disk = self.disk_cache.clone();
        let mem_cache = Arc::clone(&self.mem_cache);
        let account_id = account.clone();
        let ids: Vec<String> = own.iter().map(|(id, _)| id.clone()).collect();
        let registry = Arc::clone(&self.link_prepares);
        let diag = self.diag.clone();
        self.tasks.spawn(
            "thumbnails.prepare",
            crate::shared::tasks::TaskScope::Global,
            async move {
            let _guard = PrepareGuard {
                registry,
                account_id: account_id.clone(),
                ticket,
                ids,
                size,
                tx: Arc::new(tx),
            };
            // DIAG-2: phase 1 (re-probe memory, one batched blocking disk probe)
            // and phase 2 (the DRV-05 batch) are timed separately.
            let probed = crate::shared::clock::monotonic_now();
            // Phase 1: re-probe memory (a fetch may have filled entries since
            // registration), then one batched blocking disk probe.
            let live = Self::probe_memory_misses(&mem_cache, &account_id, &own, size);
            let misses: Vec<String> = match disk.as_ref().map(Arc::clone) {
                Some(disk) => Self::probe_disk_misses(disk, account_id.clone(), live, size)
                    .await
                    .into_iter()
                    .map(|(entry_id, _)| entry_id)
                    .collect(),
                None => live.into_iter().map(|(entry_id, _)| entry_id).collect(),
            };
            let probe_ms = probed.elapsed().as_millis();
            let miss_set: PrepareMisses = Arc::new(Mutex::new(misses.iter().cloned().collect()));
            _guard.tx_send(Some(Arc::clone(&miss_set)));
            // Phase 2: batch refresh; errors never propagate — an unresolved
            // id self-refreshes in the provider on fetch (THC-B13).
            let refreshed = crate::shared::clock::monotonic_now();
            let mut refresh = "ok".to_owned();
            // THC-B17: the provider reports every chunk as it lands; dropping
            // those ids from the shared set and re-sending releases exactly the
            // tiles whose own link is resolved. Ids the refresh never reports
            // stay in the set and are released by the sender drop (THC-B13).
            let progress: crate::drive::LinkProgress = {
                let set = Arc::clone(&miss_set);
                let tx = Arc::clone(&_guard.tx);
                Arc::new(move |chunk: &[EntryId]| {
                    {
                        let mut misses = crate::shared::sync::lock(&set);
                        for id in chunk {
                            misses.remove(&id.0);
                        }
                    }
                    // Re-send so every waiter re-checks its own id. The lock is
                    // already released: nothing is held across the send.
                    tx.send_replace(Some(Arc::clone(&set)));
                })
            };
            if !misses.is_empty() {
                let entry_ids: Vec<EntryId> = misses.iter().map(|id| EntryId(id.clone())).collect();
                let mut outcome = remote
                    .refresh_thumbnail_links_sized(
                        &account_id,
                        &entry_ids,
                        size,
                        Some(Arc::clone(&progress)),
                    )
                    .await;
                // THC-B15: one shared retry while the ticket is still live, so
                // a failed refresh does not send every waiting tile into its
                // own single-id batchGet (2026-12-10 request storm).
                if outcome.is_err() {
                    outcome = remote
                        .refresh_thumbnail_links_sized(
                            &account_id,
                            &entry_ids,
                            size,
                            Some(Arc::clone(&progress)),
                        )
                        .await;
                    refresh = match &outcome {
                        Ok(()) => "retry-ok".to_owned(),
                        Err(error) => format!("err:{error:?}"),
                    };
                }
            }
            if let Some(sink) = &diag {
                sink(format!(
                    "thumb prepare ids={} misses={} probe_ms={} refresh_ms={} refresh={refresh}",
                    _guard.ids.len(),
                    misses.len(),
                    probe_ms,
                    refreshed.elapsed().as_millis(),
                ));
            }
            },
        );
        Ok(account)
    }

    /// The memory half of the local-bytes probe (THC-B09a): returns the
    /// candidates whose bytes are NOT in the memory LRU. Shared by
    /// `prepare_batch_sized` and `classify_direct_sized` (THC-S14, PR-1) so
    /// the two paths can never diverge.
    pub(super) fn probe_memory_misses(
        mem_cache: &Mutex<MemLruCache>,
        account: &AccountScope,
        candidates: &[(String, Option<String>)],
        size: ThumbnailSize,
    ) -> Vec<(String, Option<String>)> {
        let mut mem_cache = crate::shared::sync::lock(mem_cache);
        candidates
            .iter()
            .filter(|(entry_id, modified_at)| {
                mem_cache
                    .get(&CacheKey {
                        account_id: account.clone(),
                        entry_id: entry_id.clone(),
                        modified_at: normalize_modified_at(modified_at.as_deref()),
                        size,
                    })
                    .is_none()
            })
            .cloned()
            .collect()
    }

    /// The disk half of the local-bytes probe: ONE batched blocking `contains`
    /// (THC-B09a). A failed blocking probe proves nothing about the cache, so
    /// every candidate is then treated as a miss.
    // reuse-ignore: moved unchanged; disk probe of the prepare path
    pub(super) async fn probe_disk_misses(
        disk: Arc<dyn ThumbnailCacheStore>,
        account: AccountScope,
        candidates: Vec<(String, Option<String>)>,
        size: ThumbnailSize,
    ) -> Vec<(String, Option<String>)> {
        let all = candidates.clone();
        crate::tasks::spawn_blocking(move || {
            candidates
                .into_iter()
                .filter(|(entry_id, modified_at)| {
                    // The disk cache is keyed by the normalised modified time
                    // (as the memory probe and the fetch path use); callers
                    // may pass raw or already-normalised values (idempotent).
                    let modified_key = normalize_modified_at(modified_at.as_deref());
                    !disk.contains(&account, entry_id, modified_key.as_deref(), size)
                })
                .collect()
        })
        .await
        .unwrap_or(all)
    }

    /// Test hook: whether a background prepare ticket currently owns this id.
    #[doc(hidden)]
    pub fn has_prepare_ticket_for_test(
        &self,
        account: &AccountScope,
        entry_id: &str,
        size: ThumbnailSize,
    ) -> bool {
        crate::shared::sync::lock(&self.link_prepares).contains_key(&(
            account.clone(),
            entry_id.to_owned(),
            size,
        ))
    }

    /// Test hook (TL-PR-6): wait until every live prepare ticket has settled
    /// (its task finished and dropped the sender). Returns a timeout error
    /// after 10 s so a test can never hang (PK-008).
    #[doc(hidden)]
    pub async fn wait_prepares_idle_for_test(&self) -> Result<(), DomainError> {
        let deadline = crate::shared::clock::monotonic_now() + PREPARE_WAIT_MAX;
        loop {
            let pending: Vec<watch::Receiver<Option<PrepareMisses>>> =
                crate::shared::sync::lock(&self.link_prepares)
                    .values()
                    .map(|(_, rx)| rx.clone())
                    .collect();
            if pending.is_empty() {
                return Ok(());
            }
            for mut rx in pending {
                loop {
                    match tokio::time::timeout_at(deadline, rx.changed()).await {
                        Err(_) => return Err(DomainError::DriveTimeout),
                        Ok(Err(_)) => break,
                        Ok(Ok(())) => {}
                    }
                }
            }
        }
    }
}

/// THC-B13 (TL-PR-7/9): the prepare task's ticket lives exactly as long as
/// the task. On drop — success, error or panic — it removes only the map
/// entries carrying its own ticket, then the sender goes with it and waiters
/// learn the prepare settled.
struct PrepareGuard {
    registry: Arc<PrepareRegistry>,
    account_id: AccountScope,
    ticket: u64,
    ids: Vec<String>,
    size: ThumbnailSize,
    tx: Arc<watch::Sender<Option<PrepareMisses>>>,
}

impl PrepareGuard {
    fn tx_send(&self, value: Option<PrepareMisses>) {
        self.tx.send_replace(value);
    }
}

impl Drop for PrepareGuard {
    fn drop(&mut self) {
        if let Ok(mut prepares) = self.registry.lock() {
            for id in &self.ids {
                let key = (self.account_id.clone(), id.clone(), self.size);
                if prepares
                    .get(&key)
                    .is_some_and(|(ticket, _)| *ticket == self.ticket)
                {
                    prepares.remove(&key);
                }
            }
        }
    }
}

/// THC-B13 (TL-PR-7): returns true only when the caller was cancelled.
/// An id outside the published misses continues at once; a prepare that
/// settled (sender dropped) or timed out (10 s) also continues — the
/// provider fetch then self-refreshes the link.
///
/// THC-B17: the set is shrinkable, so "outside the misses" is re-checked every
/// time a chunk lands; a tile leaves as soon as its OWN id is resolved.
// reuse-ignore: moved unchanged; waits for one prepare ticket, not a poller
pub(super) async fn wait_for_prepare(
    rx: watch::Receiver<Option<PrepareMisses>>,
    entry: String,
    cancel: &ThumbnailCancelToken,
) -> bool {
    struct PrepareWait<'a> {
        rx: watch::Receiver<Option<PrepareMisses>>,
        entry: String,
        cancel: &'a ThumbnailCancelToken,
        deadline: tokio::time::Instant,
        outcome: bool,
    }

    let mut wait = PrepareWait {
        rx,
        entry,
        cancel,
        deadline: crate::shared::clock::monotonic_now() + PREPARE_WAIT_MAX,
        outcome: false,
    };
    crate::shared::tasks::run_poller_with_state(
        &mut wait,
        crate::shared::tasks::PollSpec::new(0),
        |state, _poll| {
            Box::pin(async move {
                let mut released = false;
                match &*state.rx.borrow_and_update() {
                    None => {}
                    Some(misses) => {
                        released = !crate::shared::sync::lock(misses).contains(&state.entry)
                    }
                }
                if released {
                    state.outcome = false;
                    return crate::shared::tasks::PollTick::Stop;
                }
                let cancel = state.cancel;
                let deadline = state.deadline;
                tokio::select! {
                    biased;
                    _ = cancel.cancelled() => {
                        state.outcome = true;
                        return crate::shared::tasks::PollTick::Stop;
                    }
                    changed = state.rx.changed() => {
                        if changed.is_err() {
                            state.outcome = false;
                            return crate::shared::tasks::PollTick::Stop;
                        }
                    }
                    _ = tokio::time::sleep_until(deadline) => {
                        state.outcome = false;
                        return crate::shared::tasks::PollTick::Stop;
                    }
                }
                crate::shared::tasks::PollTick::Idle
            })
        },
    )
    .await;
    wait.outcome
}
