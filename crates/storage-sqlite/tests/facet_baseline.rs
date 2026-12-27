#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! Manual 500k-row baseline: cargo test -p mypikpak-storage-sqlite --release --test facet_baseline -- --ignored --nocapture
#[path = "../../core/tests/search_common/session.rs"]
#[allow(dead_code)]
mod identity;

use mypikpak_core::{
    capability::{AdapterKind, CapabilityService},
    search::{FacetPageRequest, SearchClock, SearchIndexStore, SearchService},
    session::{LOGIN_OPERATION, SessionService},
};
use mypikpak_domain::drive::{
    DriveFacet, DriveFacetQuery, DriveListQuery, EntryId, FilterCategory, SortDirection, SortField,
};
use mypikpak_storage_sqlite::SqliteTransferStore;
use std::{
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};
mod common;
use common::search::{coverage, row};

#[path = "../../core/tests/support/budget.rs"]
mod budget_support;

use budget_support::budget;

struct Clock;
impl SearchClock for Clock {
    fn now_ms(&self) -> i64 {
        3_000_000_000
    }
}

/// The real search service, signed in as `account`, on top of `store`.
async fn signed_in(store: &Arc<SqliteTransferStore>, account: &str) -> (SearchService, String) {
    let capability = Arc::new(
        CapabilityService::new(
            include_str!("../../../specs/providers/pikpak/catalog.json"),
            &[
                (LOGIN_OPERATION, AdapterKind::Fake),
                ("drive.list.children", AdapterKind::Fake),
            ],
        )
        .unwrap(),
    );
    let identity = Arc::new(identity::Identity::default());
    *identity.account.lock().unwrap() = account.into();
    let session = Arc::new(SessionService::new(
        "bench".into(),
        capability.clone(),
        Some(identity.clone()),
        identity,
    ));
    let challenge = session.start_login().await.unwrap();
    session.run_login(&challenge.attempt_id).await;
    let sid = session
        .restore_or_get_session()
        .await
        .unwrap()
        .session
        .unwrap()
        .session_id;
    let service = SearchService::new(
        capability,
        session,
        None,
        Some(store.clone()),
        None,
        Arc::new(Clock),
    );
    (service, sid)
}

#[tokio::test]
#[ignore = "perf: 500k-row index, Recent and Starred first page"]
async fn brw_b17_real_facet_baseline() {
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(SqliteTransferStore::open(&dir.path().join("index.sqlite")).unwrap());
    let account = "synthetic-a";
    let g = store.begin_generation(account, 1).unwrap();
    for batch in 0..100 {
        let rows: Vec<_> = (0..5000)
            .map(|n| {
                let i = batch * 5000 + n;
                let mut entry = row(
                    &format!("{i:08}"),
                    &format!("file{i}"),
                    Some(if i % 10 == 0 { 2_999_000_000 } else { 1 }),
                );
                entry.starred = i % 100 == 0;
                entry
            })
            .collect();
        store.insert_batch(account, g, &rows).unwrap();
    }
    store
        .activate_generation(account, g, coverage(true), 1, 500_000, 2)
        .unwrap();
    let (service, sid) = signed_in(&store, account).await;
    let measure = |label: &str| {
        let started = Instant::now();
        let status = store.status(account).unwrap();
        let status_time = started.elapsed();
        let started = Instant::now();
        assert!(store.recent_created_at_complete(account).unwrap());
        let complete_time = started.elapsed();
        for facet in [DriveFacet::Recent, DriveFacet::Starred] {
            let query = DriveFacetQuery {
                facet,
                filter_category: FilterCategory::All,
                sort_field: SortField::Name,
                sort_direction: SortDirection::Asc,
                cursor: None,
            };
            let started = Instant::now();
            let page = service.local_facet_page_for_session(&sid, &query).unwrap();
            let total_time = started.elapsed();
            let request = FacetPageRequest {
                facet,
                created_after_ms: (facet == DriveFacet::Recent).then_some(408_000_000),
                filter_category: FilterCategory::All,
                sort_field: SortField::Name,
                sort_direction: SortDirection::Asc,
                offset: 0,
                limit: 100,
                expected_generation: None,
            };
            let started = Instant::now();
            let sql = store.facet_page(account, &request).unwrap();
            let query_time = started.elapsed();
            let rust_post = total_time.saturating_sub(query_time);
            // STU-B02: first rows idle, while building and while the writer is held.
            assert_eq!(page.items.len(), 100, "{label} {facet:?}");
            assert!(
                total_time <= budget(Duration::from_millis(300)),
                "{label} {facet:?} first page took {total_time:?}"
            );
            eprintln!(
                "{label} {facet:?}: status={status_time:?} completeness={complete_time:?} sql_page={query_time:?} core_first_page={total_time:?} rust_post={rust_post:?} rows={} has_more={} active={}",
                page.items.len(),
                sql.has_more,
                status.active.as_ref().unwrap().generation
            );
        }
    };
    measure("idle");
    let _building = store.begin_generation(account, 3).unwrap();
    measure("building");
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let writer_store = store.clone();
    let writer = std::thread::spawn(move || {
        writer_store
            .gate_write_tx_for_test(entered_tx, release_rx)
            .unwrap()
    });
    entered_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    measure("write-held");
    release_tx.send(()).unwrap();
    writer.join().unwrap();
}

/// The README names this figure: opening a folder reads the local index only.
#[tokio::test]
#[ignore = "perf: M1-R03, 1M-row index, first page of 200 folders"]
async fn folder_opens_within_50ms_on_1m_rows() {
    const FOLDERS: usize = 2_000;
    const PER_FOLDER: usize = 500;
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(SqliteTransferStore::open(&dir.path().join("index.sqlite")).unwrap());
    let account = "synthetic-a";
    let g = store.begin_generation(account, 1).unwrap();
    for folder in 0..FOLDERS {
        let rows: Vec<_> = (0..PER_FOLDER)
            .map(|n| {
                let i = (folder * PER_FOLDER + n) as i64;
                let mut entry = row(&format!("{i:08}"), &format!("file{i}"), Some(i));
                entry.parent_id = Some(format!("folder-{folder}"));
                entry
            })
            .collect();
        store.insert_batch(account, g, &rows).unwrap();
    }
    let total = (FOLDERS * PER_FOLDER) as u64;
    store
        .activate_generation(account, g, coverage(true), 1, total, 2)
        .unwrap();
    let (service, sid) = signed_in(&store, account).await;
    let mut times: Vec<_> = (0..200)
        .map(|n| {
            let query = DriveListQuery {
                parent_id: Some(EntryId(format!("folder-{}", n * 9))),
                ..Default::default()
            };
            let started = Instant::now();
            let page = service.local_folder_page_for_session(&sid, &query).unwrap();
            let elapsed = started.elapsed();
            assert!(!page.items.is_empty(), "folder {n} must show rows");
            elapsed
        })
        .collect();
    times.sort_unstable();
    let (p50, p95) = (times[100], times[190]);
    eprintln!(
        "folder open on {total} rows: p50={p50:?} p95={p95:?} max={:?}",
        times[199]
    );
    assert!(p95 <= budget(Duration::from_millis(50)), "p95 {p95:?}");
}
