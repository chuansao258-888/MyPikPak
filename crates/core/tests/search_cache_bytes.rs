#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod search_common;

use std::{
    collections::HashMap,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicUsize, Ordering::Relaxed},
    },
    time::Duration,
};

use mypikpak_core::{
    capability::{AdapterKind, CapabilityService},
    search::{
        ActiveGeneration, ChildPage, FolderCoverage, IndexPatch, IndexStatusRecord, IndexedChild,
        IndexedEntry, IndexedRow, PatchOutcome, SearchFuture, SearchIndexSource, SearchIndexStore,
        SearchService, fold_name,
    },
    session::{LOGIN_OPERATION, LogoutInput, SessionService},
};
use mypikpak_domain::{
    drive::{
        DriveEntry, DriveFacet, DriveListQuery, EntryCategory, EntryId, EntryKind, FolderStats,
    },
    error::DomainError,
    search::{SearchCoverage, SearchFilter, SearchIndexPhase, SearchSortKey, SearchSortSpec},
    session::AccountScope,
};

use search_common::{
    entry,
    session::{Identity, TickClock},
    store::MemStore,
};

const CATALOG: &str = include_str!("../../../specs/providers/pikpak/catalog.json");

#[derive(Default)]
struct FakeSource {
    entries: Mutex<HashMap<String, Vec<DriveEntry>>>,
}

impl FakeSource {
    fn add(&self, account: &str, entry: DriveEntry) {
        self.entries
            .lock()
            .unwrap()
            .entry(account.to_owned())
            .or_default()
            .push(entry);
    }
}

impl SearchIndexSource for FakeSource {
    fn list_children<'a>(
        &'a self,
        scope: &'a AccountScope,
        parent: Option<&'a EntryId>,
        _cursor: Option<&'a str>,
    ) -> SearchFuture<'a, ChildPage> {
        let items = if parent.is_none() {
            self.entries
                .lock()
                .unwrap()
                .get(scope)
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .map(|entry| IndexedChild {
                    entry,
                    created_at: None,
                    shared: false,
                    uploaded: false,
                })
                .collect()
        } else {
            Vec::new()
        };
        Box::pin(async move {
            let _ = DriveListQuery::default();
            Ok(ChildPage {
                items,
                next_cursor: None,
            })
        })
    }
}

type CacheBytesHook = Box<dyn FnOnce(&str) + Send>;

struct ScanGate {
    started: (Mutex<bool>, Condvar),
    released: (Mutex<bool>, Condvar),
}

impl ScanGate {
    fn new() -> Self {
        Self {
            started: (Mutex::new(false), Condvar::new()),
            released: (Mutex::new(false), Condvar::new()),
        }
    }

    fn block_scan(&self) {
        *self.started.0.lock().unwrap() = true;
        self.started.1.notify_all();
        let released = self.released.0.lock().unwrap();
        let _ = self
            .released
            .1
            .wait_timeout_while(released, Duration::from_secs(2), |released| !*released)
            .unwrap();
    }

    fn wait_until_started(&self) -> bool {
        let started = self.started.0.lock().unwrap();
        self.started
            .1
            .wait_timeout_while(started, Duration::from_secs(1), |started| !*started)
            .unwrap()
            .0
            .to_owned()
    }

    fn release(&self) {
        *self.released.0.lock().unwrap() = true;
        self.released.1.notify_all();
    }
}

#[derive(Default)]
struct CountingStore {
    inner: MemStore,
    cache_bytes_calls: AtomicUsize,
    per_account_calls: Mutex<HashMap<String, usize>>,
    on_cache_bytes: Mutex<Option<CacheBytesHook>>,
    scan_gate: Mutex<Option<Arc<ScanGate>>>,
}

impl CountingStore {
    fn calls(&self) -> usize {
        self.cache_bytes_calls.load(Relaxed)
    }

    fn calls_for(&self, account: &str) -> usize {
        self.per_account_calls
            .lock()
            .unwrap()
            .get(account)
            .copied()
            .unwrap_or(0)
    }

    fn arm_cache_bytes_hook(&self, hook: impl FnOnce(&str) + Send + 'static) {
        *self.on_cache_bytes.lock().unwrap() = Some(Box::new(hook));
    }

    fn arm_scan_gate(&self) -> Arc<ScanGate> {
        let gate = Arc::new(ScanGate::new());
        *self.scan_gate.lock().unwrap() = Some(gate.clone());
        gate
    }

    fn active(&self, account: &str) -> Option<ActiveGeneration> {
        self.inner.active(account)
    }
}

impl SearchIndexStore for CountingStore {
    fn entries_named(
        &self,
        account: &str,
        parent_id: Option<&str>,
        name: &str,
    ) -> Result<Vec<IndexedRow>, DomainError> {
        self.inner.entries_named(account, parent_id, name)
    }

    fn status(&self, account: &str) -> Result<IndexStatusRecord, DomainError> {
        self.inner.status(account)
    }

    fn begin_generation(&self, account: &str, started_at_ms: i64) -> Result<i64, DomainError> {
        self.inner.begin_generation(account, started_at_ms)
    }

    fn insert_batch(
        &self,
        account: &str,
        generation: i64,
        entries: &[IndexedEntry],
    ) -> Result<(), DomainError> {
        self.inner.insert_batch(account, generation, entries)
    }

    fn commit_build_page(
        &self,
        account: &str,
        generation: i64,
        entries: &[IndexedEntry],
        resume_page_token: Option<&str>,
        sync_time: Option<&str>,
        scanned_directories: u64,
        indexed_entries: u64,
    ) -> Result<(), DomainError> {
        self.inner.commit_build_page(
            account,
            generation,
            entries,
            resume_page_token,
            sync_time,
            scanned_directories,
            indexed_entries,
        )
    }

    fn activate_generation(
        &self,
        account: &str,
        generation: i64,
        coverage: SearchCoverage,
        scanned_directories: u64,
        indexed_entries: u64,
        finished_at_ms: i64,
    ) -> Result<(), DomainError> {
        self.inner.activate_generation(
            account,
            generation,
            coverage,
            scanned_directories,
            indexed_entries,
            finished_at_ms,
        )
    }

    fn activate_generation_with_sync(
        &self,
        account: &str,
        generation: i64,
        coverage: SearchCoverage,
        scanned_directories: u64,
        indexed_entries: u64,
        finished_at_ms: i64,
        sync_time: Option<&str>,
        last_full_build_at_ms: i64,
        patches: &[IndexPatch],
    ) -> Result<(), DomainError> {
        self.inner.activate_generation_with_sync(
            account,
            generation,
            coverage,
            scanned_directories,
            indexed_entries,
            finished_at_ms,
            sync_time,
            last_full_build_at_ms,
            patches,
        )
    }

    fn apply_active_patches(
        &self,
        account: &str,
        patches: &[IndexPatch],
        new_sync_time: Option<&str>,
    ) -> Result<PatchOutcome, DomainError> {
        self.inner
            .apply_active_patches(account, patches, new_sync_time)
    }

    fn fail_generation(
        &self,
        account: &str,
        generation: i64,
        error_code: &str,
        finished_at_ms: i64,
    ) -> Result<(), DomainError> {
        self.inner
            .fail_generation(account, generation, error_code, finished_at_ms)
    }

    fn query_page(
        &self,
        account: &str,
        generation: i64,
        folded_keyword: &str,
        filter: Option<SearchFilter>,
        after: Option<(i64, &str)>,
        limit: u64,
    ) -> Result<Vec<IndexedRow>, DomainError> {
        self.inner
            .query_page(account, generation, folded_keyword, filter, after, limit)
    }

    fn query_generations(
        &self,
        account: &str,
        generations: &[i64],
        folded_keyword: &str,
        filter: Option<SearchFilter>,
        after: Option<(i64, &str)>,
        limit: u64,
    ) -> Result<Vec<IndexedRow>, DomainError> {
        self.inner
            .query_generations(account, generations, folded_keyword, filter, after, limit)
    }

    fn query_generations_sorted(
        &self,
        account: &str,
        generations: &[i64],
        folded_keyword: &str,
        filter: Option<SearchFilter>,
        sort: SearchSortSpec,
        after: Option<&SearchSortKey>,
        limit: u64,
    ) -> Result<(Vec<IndexedRow>, bool), DomainError> {
        self.inner.query_generations_sorted(
            account,
            generations,
            folded_keyword,
            filter,
            sort,
            after,
            limit,
        )
    }

    fn children(
        &self,
        account: &str,
        parent_id: Option<&str>,
    ) -> Result<Vec<IndexedRow>, DomainError> {
        self.inner.children(account, parent_id)
    }

    fn entry(&self, account: &str, entry_id: &str) -> Result<Option<IndexedRow>, DomainError> {
        self.inner.entry(account, entry_id)
    }

    fn folder_stats(
        &self,
        account: &str,
        folder_id: &str,
        max_rows: u64,
        timeout_ms: u64,
    ) -> Result<Option<FolderStats>, DomainError> {
        self.inner
            .folder_stats(account, folder_id, max_rows, timeout_ms)
    }

    fn facet_entries(
        &self,
        account: &str,
        facet: DriveFacet,
        created_after_ms: Option<i64>,
    ) -> Result<Vec<IndexedRow>, DomainError> {
        self.inner.facet_entries(account, facet, created_after_ms)
    }

    fn recent_created_at_complete(&self, account: &str) -> Result<bool, DomainError> {
        self.inner.recent_created_at_complete(account)
    }

    fn active_generation_predates_0008(&self, account: &str) -> Result<bool, DomainError> {
        self.inner.active_generation_predates_0008(account)
    }

    fn preview_children(
        &self,
        account: &str,
        parent_ids: &[String],
        limit: usize,
    ) -> Result<Vec<(String, IndexedRow)>, DomainError> {
        self.inner.preview_children(account, parent_ids, limit)
    }

    fn folder_coverage(
        &self,
        account: &str,
        parent_id: Option<&str>,
    ) -> Result<FolderCoverage, DomainError> {
        self.inner.folder_coverage(account, parent_id)
    }

    fn mark_folder_coverage(
        &self,
        account: &str,
        parent_id: Option<&str>,
        complete: bool,
        last_reconciled_at_ms: Option<i64>,
    ) -> Result<(), DomainError> {
        self.inner
            .mark_folder_coverage(account, parent_id, complete, last_reconciled_at_ms)
    }

    fn mark_generation_folder_coverage(
        &self,
        account: &str,
        generation: i64,
        parent_id: Option<&str>,
        complete: bool,
        last_reconciled_at_ms: Option<i64>,
    ) -> Result<(), DomainError> {
        self.inner.mark_generation_folder_coverage(
            account,
            generation,
            parent_id,
            complete,
            last_reconciled_at_ms,
        )
    }

    fn history_list(&self, account: &str, limit: usize) -> Result<Vec<(String, i64)>, DomainError> {
        self.inner.history_list(account, limit)
    }

    fn history_record(
        &self,
        account: &str,
        folded_keyword: &str,
        keyword: &str,
        used_at_ms: i64,
    ) -> Result<(), DomainError> {
        self.inner
            .history_record(account, folded_keyword, keyword, used_at_ms)
    }

    fn history_remove(&self, account: &str, folded_keyword: &str) -> Result<(), DomainError> {
        self.inner.history_remove(account, folded_keyword)
    }

    fn history_clear(&self, account: &str) -> Result<(), DomainError> {
        self.inner.history_clear(account)
    }

    fn clear_account(&self, account: &str) -> Result<(), DomainError> {
        self.inner.clear_account(account)
    }

    fn compact_after_clear(&self) -> Result<(), DomainError> {
        self.inner.compact_after_clear()
    }

    fn cache_bytes(&self, account: &str) -> Result<u64, DomainError> {
        self.cache_bytes_calls.fetch_add(1, Relaxed);
        *self
            .per_account_calls
            .lock()
            .unwrap()
            .entry(account.to_owned())
            .or_insert(0) += 1;
        if let Some(gate) = self.scan_gate.lock().unwrap().clone() {
            gate.block_scan();
        }
        let bytes = self.inner.cache_bytes(account)?;
        if let Some(hook) = self.on_cache_bytes.lock().unwrap().take() {
            hook(account);
        }
        Ok(bytes)
    }
}

struct CountingFixture {
    identity: Arc<Identity>,
    session: Arc<SessionService>,
    store: Arc<CountingStore>,
    source: Arc<FakeSource>,
    service: Arc<SearchService>,
}

impl CountingFixture {
    fn new() -> Self {
        let wired = vec![
            (LOGIN_OPERATION, AdapterKind::Fake),
            ("drive.list.children", AdapterKind::Fake),
        ];
        let capability = Arc::new(CapabilityService::new(CATALOG, &wired).unwrap());
        let identity = Arc::new(Identity::default());
        let session = Arc::new(SessionService::new(
            "search-cache-bytes-test".into(),
            capability.clone(),
            Some(identity.clone()),
            identity.clone(),
        ));
        let store = Arc::new(CountingStore::default());
        let source = Arc::new(FakeSource::default());
        let clock = Arc::new(TickClock(AtomicUsize::new(0)));
        let service = Arc::new(SearchService::new(
            capability,
            session.clone(),
            Some(source.clone()),
            Some(store.clone()),
            None,
            clock,
        ));
        Self {
            identity,
            session,
            store,
            source,
            service,
        }
    }

    async fn login(&self, account: &str) -> String {
        *self.identity.account.lock().unwrap() = account.into();
        let login = self.session.start_login().await.unwrap();
        self.session.run_login(&login.attempt_id).await;
        self.session
            .restore_or_get_session()
            .await
            .unwrap()
            .session
            .unwrap()
            .session_id
    }

    async fn logout(&self, id: &str) {
        self.session
            .logout(LogoutInput {
                expected_session_id: Some(id.into()),
                ..Default::default()
            })
            .await
            .ok();
    }

    async fn drain(&self) {
        for _ in 0..32 {
            tokio::task::yield_now().await;
        }
    }

    async fn settled_build(&self, session_id: &str) -> SearchIndexPhase {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        loop {
            let status = self.service.status(session_id).unwrap();
            if status.phase != SearchIndexPhase::Building {
                return status.phase;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "build did not settle"
            );
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    }
}

async fn wait_for_calls(store: &CountingStore, expected: usize) {
    for _ in 0..600 {
        if store.calls() >= expected {
            return;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("cache-byte background scan did not run");
}

/// The store call counter rises when the background scan starts reading; the
/// memo is written a moment later. Wait for the memo itself (bounded).
async fn wait_for_memo(
    fx: &CountingFixture,
    sid: &str,
    ready: impl Fn(Option<u64>) -> bool,
) -> u64 {
    for _ in 0..600 {
        let value = fx.service.cache_bytes(sid).unwrap();
        if ready(value) {
            return value.unwrap();
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("cache-byte memo was not stored");
}

async fn cached_fixture() -> (CountingFixture, String, u64) {
    let fx = CountingFixture::new();
    let sid = fx.login("acc-a").await;
    fx.source.add(
        "acc-a",
        entry(
            "f1",
            "Alpha.pdf",
            EntryKind::File,
            Some("2026-11-20T00:00:00Z"),
        ),
    );
    assert_eq!(fx.settled_build(&sid).await, SearchIndexPhase::Active);
    fx.service
        .set_cache_bytes_debounce_for_test(Duration::from_millis(0));
    assert_eq!(fx.service.cache_bytes(&sid).unwrap(), None);
    wait_for_calls(&fx.store, 1).await;
    let bytes = wait_for_memo(&fx, &sid, |value| value.is_some()).await;
    assert_eq!(fx.store.calls(), 1);
    (fx, sid, bytes)
}

fn indexed_entry(id: &str, name: &str) -> IndexedEntry {
    IndexedEntry {
        width: None,
        height: None,
        entry_id: id.into(),
        parent_id: None,
        display_name: name.into(),
        folded_name: fold_name(name),
        entry_kind: EntryKind::File,
        category: EntryCategory::Doc,
        size_bytes: Some(128),
        content_hash: None,
        modified_at_ms: Some(1_700_000_000_000),
        created_at_ms: Some(1_700_000_000_000),
        starred: false,
        shared: None,
        uploaded: None,
    }
}

#[tokio::test]
async fn two_cache_bytes_calls_without_writes_hit_store_once() {
    let fx = CountingFixture::new();
    let sid = fx.login("acc-a").await;
    fx.source.add(
        "acc-a",
        entry(
            "f1",
            "Alpha.pdf",
            EntryKind::File,
            Some("2026-11-20T00:00:00Z"),
        ),
    );
    assert_eq!(fx.settled_build(&sid).await, SearchIndexPhase::Active);

    fx.service
        .set_cache_bytes_debounce_for_test(Duration::from_millis(0));
    assert_eq!(fx.service.cache_bytes(&sid).unwrap(), None);
    wait_for_calls(&fx.store, 1).await;
    let first = wait_for_memo(&fx, &sid, |value| value.is_some()).await;
    let second = fx.service.cache_bytes(&sid).unwrap().unwrap();
    assert!(first > 0);
    assert_eq!(first, second);
    assert_eq!(fx.store.calls(), 1);
}

#[tokio::test]
async fn write_through_apply_invalidates_and_forces_one_recompute() {
    let fx = CountingFixture::new();
    let sid = fx.login("acc-a").await;
    fx.source.add(
        "acc-a",
        entry(
            "f1",
            "Alpha.pdf",
            EntryKind::File,
            Some("2026-11-20T00:00:00Z"),
        ),
    );
    assert_eq!(fx.settled_build(&sid).await, SearchIndexPhase::Active);

    fx.service
        .set_cache_bytes_debounce_for_test(Duration::from_millis(0));
    assert_eq!(fx.service.cache_bytes(&sid).unwrap(), None);
    wait_for_calls(&fx.store, 1).await;
    let before = wait_for_memo(&fx, &sid, |value| value.is_some()).await;
    assert_eq!(fx.store.calls(), 1);

    let outcome = fx.service.apply_changes(
        &"acc-a".to_owned(),
        vec![IndexPatch::Upsert(indexed_entry("f2", "Beta.pdf"))],
    );
    assert!(outcome.applied);

    // PERF-R5b serves the previous estimate until the debounced scan finishes.
    assert_eq!(fx.service.cache_bytes(&sid).unwrap(), Some(before));
    wait_for_calls(&fx.store, 2).await;
    let after = wait_for_memo(&fx, &sid, |value| value != Some(before)).await;
    assert!(after > before);
    assert_eq!(fx.store.calls(), 2);

    // Subsequent read without another write hits the memo again.
    assert_eq!(fx.service.cache_bytes(&sid).unwrap(), Some(after));
    assert_eq!(fx.store.calls(), 2);
}

#[tokio::test]
async fn build_commit_invalidates_memo() {
    let fx = CountingFixture::new();
    let sid = fx.login("acc-a").await;
    fx.source.add(
        "acc-a",
        entry(
            "f1",
            "Alpha.pdf",
            EntryKind::File,
            Some("2026-11-20T00:00:00Z"),
        ),
    );
    assert_eq!(fx.settled_build(&sid).await, SearchIndexPhase::Active);

    fx.service
        .set_cache_bytes_debounce_for_test(Duration::from_millis(0));
    assert_eq!(fx.service.cache_bytes(&sid).unwrap(), None);
    wait_for_calls(&fx.store, 1).await;
    let before = wait_for_memo(&fx, &sid, |value| value.is_some()).await;
    assert_eq!(fx.store.calls(), 1);

    fx.source.add(
        "acc-a",
        entry(
            "f2",
            "Gamma.pdf",
            EntryKind::File,
            Some("2026-11-21T00:00:00Z"),
        ),
    );
    let gen_one = fx.store.active("acc-a").unwrap().generation;
    // Keep the build's per-page invalidations from turning into a background
    // scan while the build is still finalizing; the explicit read below is the
    // one this test measures.
    fx.service
        .set_cache_bytes_debounce_for_test(Duration::from_secs(60));
    fx.service.rebuild(&sid).unwrap();
    assert_eq!(fx.settled_build(&sid).await, SearchIndexPhase::Active);
    assert_ne!(fx.store.active("acc-a").unwrap().generation, gen_one);
    fx.service
        .set_cache_bytes_debounce_for_test(Duration::from_millis(0));

    assert_eq!(fx.service.cache_bytes(&sid).unwrap(), Some(before));
    wait_for_calls(&fx.store, 2).await;
    let after = wait_for_memo(&fx, &sid, |value| value.is_some_and(|b| b > before)).await;
    assert!(after > before);
    assert_eq!(fx.store.calls(), 2);

    assert_eq!(fx.service.cache_bytes(&sid).unwrap(), Some(after));
    assert_eq!(fx.store.calls(), 2);
}

#[tokio::test]
async fn clear_account_returns_exact_value_and_memoizes_it() {
    let fx = CountingFixture::new();
    let sid = fx.login("acc-a").await;
    fx.source.add(
        "acc-a",
        entry(
            "f1",
            "Alpha.pdf",
            EntryKind::File,
            Some("2026-11-20T00:00:00Z"),
        ),
    );
    assert_eq!(fx.settled_build(&sid).await, SearchIndexPhase::Active);

    fx.service
        .set_cache_bytes_debounce_for_test(Duration::from_millis(0));
    assert_eq!(fx.service.cache_bytes(&sid).unwrap(), None);
    wait_for_calls(&fx.store, 1).await;
    assert!(wait_for_memo(&fx, &sid, |value| value.is_some_and(|b| b > 0)).await > 0);
    assert_eq!(fx.store.calls(), 1);

    let cleared = fx.service.clear_account(&sid).unwrap();
    assert_eq!(cleared, 0);
    // clear_account reads the exact post-clear value from the store once.
    assert_eq!(fx.store.calls(), 2);

    // Next cache_bytes call must use the memoized post-clear value without hitting the store.
    assert_eq!(fx.service.cache_bytes(&sid).unwrap(), Some(0));
    assert_eq!(fx.store.calls(), 2);
}

#[tokio::test]
async fn concurrent_write_during_recompute_leaves_memo_invalid() {
    let fx = CountingFixture::new();
    let sid = fx.login("acc-a").await;
    fx.source.add(
        "acc-a",
        entry(
            "f1",
            "Alpha.pdf",
            EntryKind::File,
            Some("2026-11-20T00:00:00Z"),
        ),
    );
    assert_eq!(fx.settled_build(&sid).await, SearchIndexPhase::Active);

    fx.service
        .set_cache_bytes_debounce_for_test(Duration::from_millis(0));
    let service_for_hook = Arc::clone(&fx.service);
    fx.store.arm_cache_bytes_hook(move |account| {
        let outcome = service_for_hook.apply_changes(
            &account.to_owned(),
            vec![IndexPatch::Upsert(indexed_entry("f2", "Concurrent.pdf"))],
        );
        assert!(outcome.applied);
    });

    // First call schedules background recompute without scanning synchronously.
    assert_eq!(fx.service.cache_bytes(&sid).unwrap(), None);
    assert_eq!(fx.store.calls(), 0);

    // Background scan 1 races the write, discards its stale result, and reschedules scan 2.
    wait_for_calls(&fx.store, 2).await;
    let fresh = wait_for_memo(&fx, &sid, |value| value.is_some()).await;
    assert!(fresh > 0);
    assert_eq!(fx.store.calls(), 2);

    // Now the fresh value is memoized.
    assert_eq!(fx.service.cache_bytes(&sid).unwrap(), Some(fresh));
    assert_eq!(fx.store.calls(), 2);
}

#[tokio::test]
async fn cache_bytes_memo_isolates_accounts() {
    let fx = CountingFixture::new();
    let sid_a = fx.login("acc-a").await;
    fx.source.add(
        "acc-a",
        entry(
            "a1",
            "Alpha.pdf",
            EntryKind::File,
            Some("2026-11-20T00:00:00Z"),
        ),
    );
    assert_eq!(fx.settled_build(&sid_a).await, SearchIndexPhase::Active);
    fx.service
        .set_cache_bytes_debounce_for_test(Duration::from_millis(0));
    assert_eq!(fx.service.cache_bytes(&sid_a).unwrap(), None);
    wait_for_calls(&fx.store, 1).await;
    let a_before = wait_for_memo(&fx, &sid_a, |value| value.is_some()).await;
    assert_eq!(fx.store.calls_for("acc-a"), 1);
    fx.logout(&sid_a).await;

    // Account B's build must not leave a completed prefetch scan behind it;
    // hold the debounce until the explicit read below triggers it.
    fx.service
        .set_cache_bytes_debounce_for_test(Duration::from_secs(60));
    let sid_b = fx.login("acc-b").await;
    fx.source.add(
        "acc-b",
        entry(
            "b1",
            "Beta.pdf",
            EntryKind::File,
            Some("2026-11-20T00:00:00Z"),
        ),
    );
    assert_eq!(fx.settled_build(&sid_b).await, SearchIndexPhase::Active);
    fx.service
        .set_cache_bytes_debounce_for_test(Duration::from_millis(0));
    assert_eq!(fx.service.cache_bytes(&sid_b).unwrap(), None);
    wait_for_calls(&fx.store, 2).await;
    let b_before = wait_for_memo(&fx, &sid_b, |value| value.is_some()).await;
    assert_eq!(fx.store.calls_for("acc-b"), 1);

    // Mutate account A only.
    let outcome = fx.service.apply_changes(
        &"acc-a".to_owned(),
        vec![IndexPatch::Upsert(indexed_entry("a2", "Alpha2.pdf"))],
    );
    assert!(outcome.applied);

    // Account B's memo remains valid and does not hit the store.
    assert_eq!(fx.service.cache_bytes(&sid_b).unwrap(), Some(b_before));
    assert_eq!(fx.store.calls_for("acc-b"), 1);
    fx.logout(&sid_b).await;

    // Switch back to A and let its background recompute finish.
    let sid_a2 = fx.login("acc-a").await;
    wait_for_calls(&fx.store, 3).await;
    assert!(
        wait_for_memo(&fx, &sid_a2, |value| value.is_some_and(|b| b > a_before)).await > a_before
    );
    assert_eq!(fx.store.calls_for("acc-a"), 2);
    assert_eq!(fx.store.calls_for("acc-b"), 1);
    fx.drain().await;
}

#[tokio::test]
async fn stale_value_is_returned_without_scanning_after_invalidation() {
    let (fx, sid, before) = cached_fixture().await;
    fx.service
        .set_cache_bytes_debounce_for_test(Duration::from_secs(1));
    assert!(
        fx.service
            .apply_changes(
                &"acc-a".to_owned(),
                vec![IndexPatch::Upsert(indexed_entry("f2", "Beta.pdf"))],
            )
            .applied
    );

    assert_eq!(fx.service.cache_bytes(&sid).unwrap(), Some(before));
    assert_eq!(fx.store.calls(), 1);
}

#[tokio::test]
async fn burst_of_invalidations_triggers_one_background_scan() {
    let (fx, sid, before) = cached_fixture().await;
    fx.service
        .set_cache_bytes_debounce_for_test(Duration::from_millis(10));
    for id in ["f2", "f3", "f4"] {
        assert!(
            fx.service
                .apply_changes(
                    &"acc-a".to_owned(),
                    vec![IndexPatch::Upsert(indexed_entry(id, id))],
                )
                .applied
        );
    }
    wait_for_calls(&fx.store, 2).await;
    let fresh = wait_for_memo(&fx, &sid, |value| value.is_some_and(|b| b > before)).await;
    assert!(fresh > before);
    // Negative check: give a stray extra scan time to show up before counting.
    tokio::time::sleep(Duration::from_millis(30)).await;
    assert_eq!(fx.store.calls(), 2);
}

#[tokio::test]
async fn background_result_is_stored_and_served() {
    let (fx, sid, before) = cached_fixture().await;
    fx.service
        .set_cache_bytes_debounce_for_test(Duration::from_millis(0));
    assert!(
        fx.service
            .apply_changes(
                &"acc-a".to_owned(),
                vec![IndexPatch::Upsert(indexed_entry("f2", "Beta.pdf"))],
            )
            .applied
    );
    assert_eq!(fx.service.cache_bytes(&sid).unwrap(), Some(before));
    wait_for_calls(&fx.store, 2).await;
    let fresh = wait_for_memo(&fx, &sid, |value| value.is_some_and(|b| b > before)).await;
    assert!(fresh > before);
    assert_eq!(fx.service.cache_bytes(&sid).unwrap(), Some(fresh));
    assert_eq!(fx.store.calls(), 2);
}

#[tokio::test]
async fn write_during_scan_reschedules_and_discards_stale_result() {
    let (fx, sid, before) = cached_fixture().await;
    fx.service
        .set_cache_bytes_debounce_for_test(Duration::from_millis(0));
    let gate = fx.store.arm_scan_gate();
    assert!(
        fx.service
            .apply_changes(
                &"acc-a".to_owned(),
                vec![IndexPatch::Upsert(indexed_entry("f2", "Beta.pdf"))],
            )
            .applied
    );
    let waiting = gate.clone();
    assert!(
        tokio::task::spawn_blocking(move || waiting.wait_until_started())
            .await
            .unwrap()
    );
    assert!(
        fx.service
            .apply_changes(
                &"acc-a".to_owned(),
                vec![IndexPatch::Upsert(indexed_entry("f3", "Gamma.pdf"))],
            )
            .applied
    );
    gate.release();
    wait_for_calls(&fx.store, 3).await;
    assert!(wait_for_memo(&fx, &sid, |value| value.is_some_and(|b| b > before)).await > before);
    assert_eq!(fx.store.calls(), 3);
}

#[test]
fn without_runtime_returns_none_without_scanning() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let (fx, sid) = runtime.block_on(async {
        let fx = CountingFixture::new();
        let sid = fx.login("acc-a").await;
        fx.source.add(
            "acc-a",
            entry(
                "f1",
                "Alpha.pdf",
                EntryKind::File,
                Some("2026-11-20T00:00:00Z"),
            ),
        );
        assert_eq!(fx.settled_build(&sid).await, SearchIndexPhase::Active);
        (fx, sid)
    });
    drop(runtime);
    assert!(
        fx.service
            .apply_changes(
                &"acc-a".to_owned(),
                vec![IndexPatch::Upsert(indexed_entry("f2", "Beta.pdf"))],
            )
            .applied
    );
    assert_eq!(fx.service.cache_bytes(&sid).unwrap(), None);
    assert_eq!(fx.store.calls(), 0);
}

#[tokio::test]
async fn sign_in_prefetch_makes_first_call_hit_memory() {
    let fx = CountingFixture::new();
    let sid = fx.login("acc-a").await;
    fx.source.add(
        "acc-a",
        entry(
            "f1",
            "Alpha.pdf",
            EntryKind::File,
            Some("2026-11-20T00:00:00Z"),
        ),
    );
    assert_eq!(fx.settled_build(&sid).await, SearchIndexPhase::Active);
    fx.service
        .set_cache_bytes_debounce_for_test(Duration::from_millis(0));
    fx.service.clone().on_sign_in(&sid);
    wait_for_calls(&fx.store, 1).await;
    assert!(wait_for_memo(&fx, &sid, |value| value.is_some_and(|b| b > 0)).await > 0);
    assert_eq!(fx.store.calls(), 1);
}

#[tokio::test]
async fn first_call_without_value_returns_none_and_does_not_scan() {
    let fx = CountingFixture::new();
    let sid = fx.login("acc-a").await;
    fx.source.add(
        "acc-a",
        entry(
            "f1",
            "Alpha.pdf",
            EntryKind::File,
            Some("2026-11-20T00:00:00Z"),
        ),
    );
    assert_eq!(fx.settled_build(&sid).await, SearchIndexPhase::Active);
    fx.service
        .set_cache_bytes_debounce_for_test(Duration::from_millis(0));

    assert_eq!(fx.service.cache_bytes(&sid).unwrap(), None);
    assert_eq!(fx.store.calls(), 0);

    wait_for_calls(&fx.store, 1).await;
    assert!(wait_for_memo(&fx, &sid, |value| value.is_some_and(|b| b > 0)).await > 0);
    assert_eq!(fx.store.calls(), 1);
}

#[tokio::test]
async fn clear_returns_exact_and_next_read_is_some() {
    let (fx, sid, _) = cached_fixture().await;
    assert_eq!(fx.service.clear_account(&sid).unwrap(), 0);
    assert_eq!(fx.service.cache_bytes(&sid).unwrap(), Some(0));
    assert_eq!(fx.store.calls(), 2);
}
