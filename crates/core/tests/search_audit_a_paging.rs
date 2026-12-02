//! SRC-B07a / BRW-B08a: search paging keeps one effective sort across pages, and
//! Local Recent continuation pages ride a bounded ordered-id snapshot instead of
//! re-reading and re-sorting the whole 30-day window.

mod search_common;

use mypikpak_core::capability::{AdapterKind, CapabilityService};
use mypikpak_core::search::{
    IndexPatch, IndexedEntry, IndexedRow, SearchIndexSource, SearchIndexStore, SearchService,
};
use mypikpak_core::session::{LOGIN_OPERATION, SessionService};
use mypikpak_domain::drive::{
    DriveFacet, DriveFacetQuery, EntryCategory, EntryKind, FilterCategory, SortDirection, SortField,
};
use mypikpak_domain::error::DomainError;
use mypikpak_domain::search::{
    CoverageCompleteness, CoverageSource, SearchCoverage, SearchFilter, SearchSortKey,
    SearchSortSpec,
};
use mypikpak_domain::session::AccountScope;
use search_common::incremental::{FakeClock, ProgrammableSource};
use search_common::session::Identity;
use search_common::store::MemStore;
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
};

const CATALOG: &str = include_str!("../../../specs/providers/pikpak/catalog.json");

/// MemStore with a scripted effective sort mode and read counters, so a test can
/// see exactly which reads a continuation page performs.
#[derive(Default)]
struct AuditStore {
    inner: MemStore,
    sort_applied: AtomicBool,
    facet_reads: AtomicUsize,
    id_reads: AtomicUsize,
}

impl SearchIndexStore for AuditStore {
    fn status(
        &self,
        account: &str,
    ) -> Result<mypikpak_core::search::IndexStatusRecord, DomainError> {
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

    #[allow(clippy::too_many_arguments)]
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
        let (rows, _) = self.inner.query_generations_sorted(
            account,
            generations,
            folded_keyword,
            filter,
            sort,
            after,
            limit,
        )?;
        Ok((rows, self.sort_applied.load(Relaxed)))
    }

    fn facet_entries(
        &self,
        account: &str,
        facet: DriveFacet,
        created_after_ms: Option<i64>,
    ) -> Result<Vec<IndexedRow>, DomainError> {
        self.facet_reads.fetch_add(1, Relaxed);
        self.inner.facet_entries(account, facet, created_after_ms)
    }

    fn entries_by_ids(
        &self,
        account: &str,
        entry_ids: &[String],
    ) -> Result<Vec<IndexedRow>, DomainError> {
        self.id_reads.fetch_add(1, Relaxed);
        self.inner.entries_by_ids(account, entry_ids)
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

    fn folder_coverage(
        &self,
        account: &str,
        parent_id: Option<&str>,
    ) -> Result<mypikpak_core::search::FolderCoverage, DomainError> {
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

    fn recent_created_at_complete(&self, account: &str) -> Result<bool, DomainError> {
        self.inner.recent_created_at_complete(account)
    }

    fn apply_active_patches(
        &self,
        account: &str,
        patches: &[IndexPatch],
        new_sync_time: Option<&str>,
    ) -> Result<mypikpak_core::search::PatchOutcome, DomainError> {
        self.inner
            .apply_active_patches(account, patches, new_sync_time)
    }
}

fn complete_coverage() -> SearchCoverage {
    SearchCoverage {
        source: CoverageSource::Local,
        completeness: CoverageCompleteness::Complete,
        reason: None,
    }
}

fn indexed(id: &str, name: &str, at: i64) -> IndexedEntry {
    IndexedEntry {
        entry_id: id.to_owned(),
        parent_id: None,
        display_name: name.to_owned(),
        folded_name: name.to_lowercase(),
        entry_kind: EntryKind::File,
        category: EntryCategory::Doc,
        size_bytes: Some(10),
        modified_at_ms: Some(at),
        created_at_ms: Some(at),
        starred: false,
        shared: Some(false),
        uploaded: Some(false),
    }
}

/// An active generation holding [rows] rows named [prefix]-NNN, created inside
/// the Recent window of the harness clock (1_700_000_000_000 ms).
fn populate(store: &Arc<AuditStore>, account: &AccountScope, prefix: &str, rows: u64) {
    let generation = store.begin_generation(account, 1).unwrap();
    let entries: Vec<IndexedEntry> = (0..rows)
        .map(|index| {
            indexed(
                &format!("{prefix}-{index:03}"),
                &format!("{prefix}-{index:03}"),
                1_700_000_000_000 - index as i64,
            )
        })
        .collect();
    store.insert_batch(account, generation, &entries).unwrap();
    store
        .activate_generation(account, generation, complete_coverage(), 1, rows, 2)
        .unwrap();
}

async fn build_service(
    store: Arc<AuditStore>,
    account: &AccountScope,
) -> (Arc<SearchService>, String) {
    let wired = vec![
        (LOGIN_OPERATION, AdapterKind::Fake),
        ("drive.list.children", AdapterKind::Fake),
    ];
    let capability = Arc::new(CapabilityService::new(CATALOG, &wired).unwrap());
    let identity = Arc::new(Identity::default());
    *identity.account.lock().unwrap() = account.to_string();
    let auth: Arc<dyn mypikpak_core::session::AuthRemote> = identity.clone();
    let credentials: Arc<dyn mypikpak_core::session::CredentialStore> = identity.clone();
    let session = Arc::new(SessionService::new(
        "audit-a-paging".into(),
        Arc::clone(&capability),
        Some(auth),
        credentials,
    ));
    let service = Arc::new(SearchService::new(
        capability,
        session.clone(),
        Some(Arc::new(ProgrammableSource::default()) as Arc<dyn SearchIndexSource>),
        Some(store as Arc<dyn SearchIndexStore>),
        None,
        Arc::new(FakeClock::new(1_700_000_000_000)),
    ));
    let attempt = session.start_login().await.unwrap();
    session.run_login(&attempt.attempt_id).await;
    let sid = session
        .restore_or_get_session()
        .await
        .unwrap()
        .session
        .unwrap()
        .session_id;
    (service, sid)
}

#[tokio::test]
async fn src_b07a_cursor_rejects_sort_mode_flip() {
    let account: AccountScope = "acc-src-b07a".to_owned();
    let store = Arc::new(AuditStore::default());
    populate(&store, &account, "flip", 120);
    store.sort_applied.store(true, Relaxed);
    let (service, sid) = build_service(Arc::clone(&store), &account).await;

    let first = service
        .query(&sid, "flip", None, None)
        .await
        .expect("page 1 succeeds");
    assert!(first.sort_applied);
    let cursor = first.next_cursor.expect("a full page produces a cursor");
    let first_ids: Vec<String> = first
        .hits
        .iter()
        .map(|hit| hit.entry.id.clone())
        .collect();

    // Index growth flips the effective mode: the keyset tail means something else
    // now, so the cursor is stale instead of silently re-ordered.
    store.sort_applied.store(false, Relaxed);
    assert_eq!(
        service
            .query(&sid, "flip", None, Some(&cursor))
            .await
            .expect_err("a flipped sort mode rejects the cursor"),
        DomainError::SearchCursorExpired
    );

    // Same cursor, same mode: pagination continues without a gap or a repeat.
    store.sort_applied.store(true, Relaxed);
    let second = service
        .query(&sid, "flip", None, Some(&cursor))
        .await
        .expect("an unflipped cursor still pages");
    let second_ids: Vec<String> = second
        .hits
        .iter()
        .map(|hit| hit.entry.id.clone())
        .collect();
    assert!(!second_ids.is_empty());
    let overlap: Vec<&String> = second_ids
        .iter()
        .filter(|id| first_ids.contains(id))
        .collect();
    assert!(
        overlap.is_empty(),
        "page 2 must not repeat page 1: {overlap:?}"
    );
}

fn recent_query(cursor: Option<String>) -> DriveFacetQuery {
    DriveFacetQuery {
        facet: DriveFacet::Recent,
        filter_category: FilterCategory::All,
        sort_field: SortField::Name,
        sort_direction: SortDirection::Asc,
        cursor,
    }
}

#[tokio::test]
async fn brw_b08a_recent_continuation_uses_snapshot_without_full_rescan() {
    let account: AccountScope = "acc-b08a-snapshot".to_owned();
    let store = Arc::new(AuditStore::default());
    populate(&store, &account, "r", 150);
    let (service, sid) = build_service(Arc::clone(&store), &account).await;

    let first = service
        .local_facet_page_for_session(&sid, &recent_query(None))
        .unwrap();
    assert_eq!(first.items.len(), 100, "page 1 keeps its 100-row size");
    let cursor = first.next_cursor.expect("150 rows continue");
    assert_eq!(
        store.facet_reads.load(Relaxed),
        1,
        "page 1 reads the 30-day window exactly once"
    );

    let window_reads = store.facet_reads.load(Relaxed);
    let second = service
        .local_facet_page_for_session(&sid, &recent_query(Some(cursor)))
        .unwrap();
    assert_eq!(second.items.len(), 50, "page 2 fits its 500-row budget");
    assert_eq!(
        store.facet_reads.load(Relaxed),
        window_reads,
        "BRW-B08a: the continuation page must not re-read the full window"
    );
    assert_eq!(store.id_reads.load(Relaxed), 1, "one batched by-id read");
    assert!(second.next_cursor.is_none());

    let first_ids: Vec<String> = first.items.iter().map(|item| item.id.0.clone()).collect();
    let second_ids: Vec<String> = second.items.iter().map(|item| item.id.0.clone()).collect();
    assert_eq!(
        second_ids.first().expect("page 2 has rows"),
        "r-100",
        "the continuation follows page 1's order"
    );
    assert!(
        second_ids.iter().all(|id| !first_ids.contains(id)),
        "no row repeats across the snapshot pages"
    );
}

#[tokio::test]
async fn brw_b08a_recent_snapshot_evicted_falls_back_correctly() {
    let account: AccountScope = "acc-b08a-evicted".to_owned();
    let store = Arc::new(AuditStore::default());
    populate(&store, &account, "r", 150);
    let (service, sid) = build_service(Arc::clone(&store), &account).await;

    let first = service
        .local_facet_page_for_session(&sid, &recent_query(None))
        .unwrap();
    let cursor = first.next_cursor.expect("continuation cursor");

    // Eight more page-1 reads overflow the 8-chain bound and evict the first.
    for _ in 0..8 {
        service
            .local_facet_page_for_session(&sid, &recent_query(None))
            .unwrap();
    }
    let reads_before = store.facet_reads.load(Relaxed);

    let resumed = service
        .local_facet_page_for_session(&sid, &recent_query(Some(cursor)))
        .unwrap_or_else(|error| panic!("an evicted chain still pages: {error:?}"));

    assert_eq!(
        store.facet_reads.load(Relaxed),
        reads_before + 1,
        "BRW-B08a: the eviction falls back to the full window read"
    );
    let resumed_ids: Vec<String> = resumed.items.iter().map(|item| item.id.0.clone()).collect();
    assert_eq!(resumed_ids.len(), 50);
    assert_eq!(
        resumed_ids.first().expect("page 2 has rows"),
        "r-100",
        "BRW-B08a: the fallback page keeps the same window and order"
    );
}
