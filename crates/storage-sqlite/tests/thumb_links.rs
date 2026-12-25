#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]

#[path = "../../core/tests/support/budget.rs"]
mod budget_support;

use budget_support::budget;
use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use mypikpak_core::{
    playback::ports::{RememberedSubtitleChoice, SubtitleChoiceStore},
    thumbnails::{StoredThumbnailLink, ThumbnailLinkStore},
};
use mypikpak_domain::playback::EntryId;
use mypikpak_storage_sqlite::SqliteTransferStore;
use rusqlite::Connection;

fn link(entry_id: &str, url: &str, expires_at: u64) -> StoredThumbnailLink {
    StoredThumbnailLink {
        entry_id: entry_id.to_owned(),
        url: url.to_owned(),
        expires_at,
    }
}

fn row_count(db: &PathBuf, account: &str) -> usize {
    count_rows(&Connection::open(db).unwrap(), account)
}

fn count_rows(conn: &Connection, account: &str) -> usize {
    conn.query_row(
        "SELECT count(*) FROM thumbnail_links WHERE account_scope=?1",
        rusqlite::params![account],
        |row| row.get::<_, i64>(0),
    )
    .unwrap() as usize
}

/// Fails `event` at the row `entry_id` while `work` runs. Only the jobs that
/// were committed before that row stay, so the job size is exact and no
/// observer has to catch the counts in between.
fn stop_at(db: &PathBuf, event: &str, entry_id: &str, work: impl FnOnce() -> bool) {
    let conn = Connection::open(db).unwrap();
    conn.busy_timeout(Duration::from_secs(5)).unwrap();
    let row = if event == "INSERT" { "new" } else { "old" };
    conn.execute_batch(&format!(
        "CREATE TRIGGER stop_job BEFORE {event} ON thumbnail_links \
         WHEN {row}.entry_id='{entry_id}' BEGIN SELECT RAISE(ABORT, 'stop'); END;"
    ))
    .unwrap();
    assert!(!work(), "the {event} job of {entry_id} must fail");
    conn.execute_batch("DROP TRIGGER stop_job;").unwrap();
}

fn open(name: &str) -> (tempfile::TempDir, PathBuf, Arc<SqliteTransferStore>) {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join(name);
    let store = Arc::new(SqliteTransferStore::open(&db).unwrap());
    (dir, db, store)
}

/// THC-B12 cap source: seed `search_index_entries` with `media` image/video
/// rows and `non_media` doc rows for the account.
fn seed_index_rows(db: &PathBuf, account: &str, prefix: &str, media: usize, non_media: usize) {
    let mut conn = Connection::open(db).unwrap();
    conn.busy_timeout(Duration::from_secs(5)).unwrap();
    conn.execute(
        "INSERT OR IGNORE INTO search_index_generations(account_scope,generation,state,started_at) \
         VALUES (?1,1,'active',0)",
        rusqlite::params![account],
    )
    .unwrap();
    let tx = conn.transaction().unwrap();
    {
        let mut statement = tx
            .prepare(
                "INSERT INTO search_index_entries(account_scope,generation,entry_id,display_name,folded_name,entry_kind,category) \
                 VALUES (?1,1,?2,?2,?2,'file',?3)",
            )
            .unwrap();
        for i in 0..media {
            let category = if i % 2 == 0 { "image" } else { "video" };
            statement
                .execute(rusqlite::params![
                    account,
                    format!("{prefix}m-{i:06}"),
                    category
                ])
                .unwrap();
        }
        for i in 0..non_media {
            statement
                .execute(rusqlite::params![
                    account,
                    format!("{prefix}n-{i:06}"),
                    "doc"
                ])
                .unwrap();
        }
    }
    tx.commit().unwrap();
}

#[test]
fn thl_a_load_uses_primary_key() {
    let (_dir, db, store) = open("load-plan.db");
    let links: Vec<StoredThumbnailLink> = (0..250u32)
        .map(|i| {
            link(
                &format!("e-{i}"),
                &format!("https://cdn.invalid/{i}?expire=999999"),
                500,
            )
        })
        .collect();
    store
        .put_many("acct-a", &links, store.write_epoch("acct-a"))
        .unwrap();
    // 250 ids exceed the 200-id chunk: both read-pool queries must answer.
    let ids: Vec<String> = (0..250u32).map(|i| format!("e-{i}")).collect();
    let loaded = store.load("acct-a", &ids, 100).unwrap();
    assert_eq!(loaded.len(), 250);
    assert_eq!(loaded.iter().filter(|l| l.entry_id == "e-7").count(), 1);
    assert_eq!(loaded.iter().filter(|l| l.url.is_empty()).count(), 0);
    assert!(
        store
            .load("acct-a", &["missing".to_owned()], 100)
            .unwrap()
            .is_empty()
    );

    // Access path fixed at plan time (EXPLAIN, plan thumb-link A): the PK,
    // never the expiry index, answers the id-IN lookup.
    let conn = Connection::open(&db).unwrap();
    let mut plan = conn
        .prepare(
            "EXPLAIN QUERY PLAN SELECT entry_id,url,expires_at FROM thumbnail_links \
             WHERE account_scope=?1 AND entry_id IN (?2,?3,?4) AND +expires_at>?5",
        )
        .unwrap();
    let details = plan
        .query_map(
            rusqlite::params!["acct-a", "e-1", "e-2", "e-3", 100i64],
            |row| row.get::<_, String>(3),
        )
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap()
        .join(" | ");
    assert!(
        details
            .contains("SEARCH thumbnail_links USING PRIMARY KEY (account_scope=? AND entry_id=?)"),
        "load did not use the primary key: {details}"
    );
}

#[test]
fn thl_a_expired_link_not_loaded() {
    let (_dir, _db, store) = open("expiry.db");
    store
        .put_many(
            "acct-a",
            &[
                link("e-live", "https://cdn.invalid/live?expire=999", 200),
                link("e-dead", "https://cdn.invalid/dead?expire=9", 100),
            ],
            store.write_epoch("acct-a"),
        )
        .unwrap();
    let ids = ["e-live".to_owned(), "e-dead".to_owned()];
    let loaded = store.load("acct-a", &ids, 150).unwrap();
    assert_eq!(
        loaded
            .iter()
            .map(|l| l.entry_id.as_str())
            .collect::<Vec<_>>(),
        vec!["e-live"],
        "rows with expires_at <= now are never loaded"
    );
    // The boundary is exclusive: expires_at == now does not load either.
    assert!(store.load("acct-a", &ids, 200).unwrap().is_empty());
}

#[test]
fn thl_a_late_put_after_clear_is_dropped() {
    let (_dir, db, store) = open("epoch.db");
    let account = "acct-a";
    // Harvest captures the epoch first (the provider does this before spawn_blocking).
    let epoch = store.write_epoch(account);
    store
        .put_many(account, &[link("e-1", "https://cdn.invalid/1", 900)], epoch)
        .unwrap();
    assert_eq!(row_count(&db, account), 1);
    // Logout clears: the epoch bumps BEFORE the delete is enqueued.
    store.clear_account(account).unwrap();
    assert_eq!(row_count(&db, account), 0);
    // A batch captured before the clear (even issued after it) is dropped
    // inside the writer job — logout must leave zero links on disk.
    store
        .put_many(
            account,
            &[
                link("e-2", "https://cdn.invalid/2", 900),
                link("e-3", "https://cdn.invalid/3", 900),
            ],
            epoch,
        )
        .unwrap();
    assert_eq!(row_count(&db, account), 0);
    // A batch captured at the NEW epoch still writes normally.
    let fresh = store.write_epoch(account);
    assert_ne!(fresh, epoch);
    store
        .put_many(account, &[link("e-4", "https://cdn.invalid/4", 900)], fresh)
        .unwrap();
    assert_eq!(row_count(&db, account), 1);
}

#[test]
fn thl_a_purge_and_cap() {
    let (_dir, db, store) = open("purge-cap.db");
    let account = "acct-a";
    // 10 index media rows → cap 10 × 1.2 = 12 (THC-B12 amended).
    seed_index_rows(&db, account, "a-", 10, 0);
    let mut links: Vec<StoredThumbnailLink> = (0..5u32)
        .map(|i| link(&format!("dead-{i}"), "https://cdn.invalid/d", 50 + i as u64))
        .collect();
    links.extend((0..1_000u32).map(|i| {
        link(
            &format!("live-{i:04}"),
            "https://cdn.invalid/l",
            101 + i as u64,
        )
    }));
    store
        .put_many(account, &links, store.write_epoch(account))
        .unwrap();
    // Other accounts are untouched by this account's purge.
    store
        .put_many(
            "acct-b",
            &[link("keep", "https://cdn.invalid/k", 1)],
            store.write_epoch("acct-b"),
        )
        .unwrap();

    // now = 100 removes the 5 expired rows; total 1 005 exceeds one purge chunk,
    // so the cap (12 → keep 12-3=9) trims oldest expiries to the 9 freshest live rows.
    store.purge(account, 100).unwrap();
    let all_ids: Vec<String> = links.iter().map(|l| l.entry_id.clone()).collect();
    let remaining = store.load(account, &all_ids, 100).unwrap();
    let mut ids: Vec<&str> = remaining.iter().map(|l| l.entry_id.as_str()).collect();
    ids.sort();
    assert_eq!(
        ids,
        vec![
            "live-0991",
            "live-0992",
            "live-0993",
            "live-0994",
            "live-0995",
            "live-0996",
            "live-0997",
            "live-0998",
            "live-0999"
        ],
        "purge drops expired rows, then trims oldest expiries to the cap target"
    );
    assert_eq!(row_count(&db, account), 9);
    assert_eq!(row_count(&db, "acct-b"), 1);
}

#[test]
fn thl_a_purge_is_chunked() {
    let (_dir, db, store) = open("purge-chunk.db");
    let account = "acct-a";
    let links: Vec<StoredThumbnailLink> = (0..12_000u32)
        .map(|i| link(&format!("e-{i:05}"), "", 50 + (i % 10) as u64))
        .collect();
    store
        .put_many(account, &links, store.write_epoch(account))
        .unwrap();
    assert_eq!(row_count(&db, account), 12_000);

    // TL-PR-2: at most 1 000 rows per background job. The trigger stops the purge inside the
    // second thousand, so exactly the first job stays committed. One 12 000-row transaction
    // would roll back to 12 000, and no observer has to catch the counts in between.
    let conn = Connection::open(&db).unwrap();
    conn.busy_timeout(Duration::from_secs(5)).unwrap();
    conn.execute_batch(
        "CREATE TRIGGER stop_purge BEFORE DELETE ON thumbnail_links \
         WHEN (SELECT count(*) FROM thumbnail_links) <= 10500 \
         BEGIN SELECT RAISE(ABORT, 'stop'); END;",
    )
    .unwrap();
    assert!(store.purge(account, 100).is_err());
    assert_eq!(row_count(&db, account), 11_000);
    conn.execute_batch("DROP TRIGGER stop_purge;").unwrap();

    let purge_store = store.clone();
    let purge_account = account.to_owned();
    let deadline = Instant::now() + Duration::from_secs(60);
    let purge = std::thread::spawn(move || purge_store.purge(&purge_account, 100));

    // STU-B05: a user-initiated (foreground) write still gets the writer between chunks.
    let mut foreground_best = Duration::MAX;
    loop {
        let finished = purge.is_finished();
        let mark = Instant::now();
        store
            .set(
                "acct-fg",
                &EntryId("video".into()),
                &RememberedSubtitleChoice {
                    kind: "off".into(),
                    key: String::new(),
                },
            )
            .unwrap();
        foreground_best = foreground_best.min(mark.elapsed());
        if finished {
            break;
        }
        std::thread::sleep(Duration::from_micros(200));
        assert!(Instant::now() < deadline, "purge did not finish in time");
    }
    purge.join().unwrap().unwrap();
    assert_eq!(row_count(&db, account), 0);
    eprintln!("thl_a_purge_is_chunked foreground_best={foreground_best:?}");
    assert!(
        foreground_best < budget(Duration::from_secs(5)),
        "a foreground write waited {foreground_best:?} behind the purge"
    );
}

#[test]
fn thl_a_clear_account_removes_links() {
    let (_dir, db, store) = open("clear.db");
    store
        .put_many(
            "acct-a",
            &[
                link("a-1", "https://cdn.invalid/a1", 900),
                link("a-2", "", 900),
            ],
            store.write_epoch("acct-a"),
        )
        .unwrap();
    store
        .put_many(
            "acct-b",
            &[link("b-1", "https://cdn.invalid/b1", 900)],
            store.write_epoch("acct-b"),
        )
        .unwrap();
    store.clear_account("acct-a").unwrap();
    assert_eq!(row_count(&db, "acct-a"), 0);
    assert!(
        store
            .load("acct-a", &["a-1".to_owned(), "a-2".to_owned()], 100)
            .unwrap()
            .is_empty()
    );
    assert_eq!(row_count(&db, "acct-b"), 1);
}

/// THC-B12 (amended 2026-12-10): cap = index media count × 1.2, recomputed
/// once per purge; the media count is issued once per call, never per chunk.
#[test]
fn thl_cap_proportional_to_index_media() {
    let (_dir, db, store) = open("purge-proportional.db");
    let account = "acct-a";
    // 1 000 media + 30 non-media rows; another account's 1 000 media rows
    // must not leak into this account's cap.
    seed_index_rows(&db, account, "a-", 1_000, 30);
    seed_index_rows(&db, "acct-b", "b-", 1_000, 0);
    // cap = 1 000 × 1.2 = 1 200 → trim target 900.
    let mut links: Vec<StoredThumbnailLink> = (0..5u32)
        .map(|i| link(&format!("dead-{i}"), "", 50 + i as u64))
        .collect();
    links.extend((0..2_500u32).map(|i| {
        link(
            &format!("e-{i:05}"),
            "https://cdn.invalid/l",
            200 + i as u64,
        )
    }));
    store
        .put_many(account, &links, store.write_epoch(account))
        .unwrap();

    store.purge(account, 100).unwrap();
    // The 5 expired rows go first; the cap then trims 2 500 → 900 across TWO
    // 1 000-row jobs, and the media count must have been issued ONCE.
    assert_eq!(row_count(&db, account), 900);
    assert_eq!(store.thumbnail_cap_count_queries_for_test(), 1);
    let all_ids: Vec<String> = links.iter().map(|l| l.entry_id.clone()).collect();
    let remaining = store.load(account, &all_ids, 100).unwrap();
    let mut remaining_ids: Vec<String> = remaining.iter().map(|l| l.entry_id.clone()).collect();
    remaining_ids.sort();
    let expected: Vec<String> = (1_600..2_500u32).map(|i| format!("e-{i:05}")).collect();
    assert_eq!(
        remaining_ids, expected,
        "the freshest 900 expiries survive the proportional cap"
    );

    // Access path fixed at plan time (THC-B12 amended, SC-A5): the partial
    // preview index answers the media count as a covering index.
    let conn = Connection::open(&db).unwrap();
    let mut plan = conn
        .prepare(
            "EXPLAIN QUERY PLAN SELECT count(*) FROM search_index_entries \
             INDEXED BY idx_search_entries_preview \
             WHERE account_scope=?1 AND entry_kind = 'file' AND category IN ('image','video')",
        )
        .unwrap();
    let details = plan
        .query_map(rusqlite::params![account], |row| row.get::<_, String>(3))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap()
        .join(" | ");
    assert!(
        details.contains(
            "SEARCH search_index_entries USING COVERING INDEX idx_search_entries_preview (account_scope=?)"
        ),
        "media count did not use the planned index: {details}"
    );

    // The cap is recomputed on the NEXT purge: +500 media → cap 1 800 →
    // target 1 350; 1 100 fresher links bring the table to 2 000 rows.
    seed_index_rows(&db, account, "x-", 500, 0);
    let fresh: Vec<StoredThumbnailLink> = (0..1_100u32)
        .map(|i| {
            link(
                &format!("f-{i:05}"),
                "https://cdn.invalid/f",
                10_000 + i as u64,
            )
        })
        .collect();
    store
        .put_many(account, &fresh, store.write_epoch(account))
        .unwrap();
    store.purge(account, 100).unwrap();
    assert_eq!(row_count(&db, account), 1_350);
    assert_eq!(store.thumbnail_cap_count_queries_for_test(), 2);
}

/// SC-A5: the link-purge media count reads the preview index as a covering
/// index instead of walking the account through idx_search_entries_parent.
#[test]
fn sc_a5_media_count_uses_the_covering_index() {
    let (_dir, db, _store) = open("purge-covering-plan.db");
    let account = "acct-a";
    seed_index_rows(&db, account, "a-", 4, 1);
    let conn = Connection::open(&db).unwrap();
    let mut plan = conn
        .prepare(
            "EXPLAIN QUERY PLAN SELECT count(*) FROM search_index_entries \
             INDEXED BY idx_search_entries_preview \
             WHERE account_scope=?1 AND entry_kind = 'file' AND category IN ('image','video')",
        )
        .unwrap();
    let details = plan
        .query_map(rusqlite::params![account], |row| row.get::<_, String>(3))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap()
        .join(" | ");
    eprintln!("sc_a5 media count plan: {details}");
    assert!(
        details.contains("USING COVERING INDEX idx_search_entries_preview"),
        "media count did not use the covering preview index: {details}"
    );
    let counted: i64 = conn
        .query_row(
            "SELECT count(*) FROM search_index_entries \
             INDEXED BY idx_search_entries_preview \
             WHERE account_scope=?1 AND entry_kind = 'file' AND category IN ('image','video')",
            rusqlite::params![account],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(counted, 4, "media rows are files in the covering index");
}

/// STU-B05: while a crawl-sized write-behind is in flight, a foreground write
/// waits at most one ≤ 500-row chunk (≤ 50 ms, best-of-N).
#[test]
fn stu_b05_foreground_write_waits_under_50ms_during_crawl_write_behind() {
    let (_dir, db, store) = open("stu-b05-write-behind.db");
    let account = "acct-a";
    let total = 30_000usize;
    let links: Vec<StoredThumbnailLink> = (0..total as u32)
        .map(|i| link(&format!("e-{i:05}"), "https://cdn.invalid/l", 900))
        .collect();
    // 500 rows per writer job, from the first one to the last one.
    for (probe, stop, committed) in [
        ("acct-first", "e-00750", 500),
        ("acct-last", "e-29750", 29_500),
    ] {
        stop_at(&db, "INSERT", stop, || {
            store
                .put_many(probe, &links, store.write_epoch(probe))
                .is_ok()
        });
        assert_eq!(row_count(&db, probe), committed);
    }

    let put_store = store.clone();
    let put_account = account.to_owned();
    let epoch = put_store.write_epoch(&put_account);
    let deadline = Instant::now() + Duration::from_secs(60);
    let writer = std::thread::spawn(move || put_store.put_many(&put_account, &links, epoch));

    let observer = Connection::open(&db).unwrap();
    let mut foreground_best = Duration::MAX;
    let mut samples = 0usize;
    while !writer.is_finished() {
        let count = count_rows(&observer, account);
        // Sample only while the batch is genuinely in flight: an idle writer
        // would trivially satisfy the bound.
        if count > 0 && count < total {
            assert_eq!(
                count % 500,
                0,
                "commits must land on ≤500-row chunk boundaries, got {count}"
            );
            let mark = Instant::now();
            store
                .set(
                    "acct-fg",
                    &EntryId("video".into()),
                    &RememberedSubtitleChoice {
                        kind: "off".into(),
                        key: String::new(),
                    },
                )
                .unwrap();
            foreground_best = foreground_best.min(mark.elapsed());
            samples += 1;
        }
        std::thread::sleep(Duration::from_micros(200));
        assert!(
            Instant::now() < deadline,
            "write-behind did not finish in time"
        );
    }
    writer.join().unwrap().unwrap();
    assert_eq!(row_count(&db, account), total);
    assert!(
        samples > 0,
        "no foreground sample landed during the write-behind"
    );
    println!(
        "STU-B05 write-behind: foreground best {:.3} ms over {samples} in-flight samples",
        foreground_best.as_secs_f64() * 1_000.0
    );
    assert!(
        foreground_best < budget(Duration::from_millis(50)),
        "a foreground write waited {foreground_best:?} behind the crawl write-behind (STU-B05 ≤ 50 ms)"
    );
}

/// STU-B05: during a cap purge on a near-cap table, a foreground write waits
/// at most one ≤ 1 000-row delete job (≤ 50 ms, best-of-N).
#[test]
fn stu_b05_foreground_write_waits_under_50ms_during_cap_purge() {
    let (_dir, db, store) = open("stu-b05-cap-purge.db");
    let account = "acct-a";
    // 60 000 media → cap 72 000 → target 54 000; a near-cap 72 000-row table
    // makes the purge trim 18 000 rows across eighteen 1 000-row jobs.
    seed_index_rows(&db, account, "m-", 60_000, 0);
    let links: Vec<StoredThumbnailLink> = (0..72_000u32)
        .map(|i| {
            link(
                &format!("e-{i:05}"),
                "https://cdn.invalid/l",
                200 + i as u64,
            )
        })
        .collect();
    store
        .put_many(account, &links, store.write_epoch(account))
        .unwrap();
    assert_eq!(row_count(&db, account), 72_000);
    // 1 000 rows per trim job: the second one fails and only the first stays.
    stop_at(&db, "DELETE", "e-01500", || {
        store.purge(account, 100).is_ok()
    });
    assert_eq!(row_count(&db, account), 71_000);
    store
        .put_many(account, &links[..1_000], store.write_epoch(account))
        .unwrap();
    assert_eq!(row_count(&db, account), 72_000);
    let count_queries = store.thumbnail_cap_count_queries_for_test();

    let purge_store = store.clone();
    let purge_account = account.to_owned();
    let deadline = Instant::now() + Duration::from_secs(60);
    let purge = std::thread::spawn(move || purge_store.purge(&purge_account, 100));

    let observer = Connection::open(&db).unwrap();
    let mut foreground_best = Duration::MAX;
    let mut samples = 0usize;
    while !purge.is_finished() {
        let count = count_rows(&observer, account);
        // Sample only while the cap trim is genuinely in flight.
        if count > 54_000 && count < 72_000 {
            assert_eq!(
                count % 1_000,
                0,
                "commits must land on 1 000-row job boundaries, got {count}"
            );
            let mark = Instant::now();
            store
                .set(
                    "acct-fg",
                    &EntryId("video".into()),
                    &RememberedSubtitleChoice {
                        kind: "off".into(),
                        key: String::new(),
                    },
                )
                .unwrap();
            foreground_best = foreground_best.min(mark.elapsed());
            samples += 1;
        }
        std::thread::sleep(Duration::from_micros(200));
        assert!(
            Instant::now() < deadline,
            "cap purge did not finish in time"
        );
    }
    purge.join().unwrap().unwrap();
    assert_eq!(row_count(&db, account), 54_000);
    assert_eq!(
        store.thumbnail_cap_count_queries_for_test() - count_queries,
        1,
        "the media count is issued once per purge, not per delete chunk"
    );
    assert!(
        samples > 0,
        "no foreground sample landed during the cap purge"
    );
    println!(
        "STU-B05 cap purge: foreground best {:.3} ms over {samples} in-flight samples",
        foreground_best.as_secs_f64() * 1_000.0
    );
    assert!(
        foreground_best < budget(Duration::from_millis(50)),
        "a foreground write waited {foreground_best:?} behind the cap purge (STU-B05 ≤ 50 ms)"
    );
}

/// THC-B12 / TL-PR-1: a clear_account between put_many chunks drops every
/// remaining chunk — logout leaves zero links on disk.
#[test]
fn thl_put_many_epoch_drops_remaining_chunks() {
    let (_dir, db, store) = open("epoch-chunks.db");
    let account = "acct-a";
    let total = 30_000usize;
    let links: Vec<StoredThumbnailLink> = (0..total as u32)
        .map(|i| link(&format!("e-{i:05}"), "https://cdn.invalid/l", 900))
        .collect();
    let put_store = store.clone();
    let put_account = account.to_owned();
    let epoch = put_store.write_epoch(&put_account);
    let deadline = Instant::now() + Duration::from_secs(60);
    let writer = std::thread::spawn(move || put_store.put_many(&put_account, &links, epoch));

    // Wait until the batch is mid-flight: some chunks committed, not all.
    let count_at_clear = loop {
        let count = row_count(&db, account);
        if count > 0 && count < total {
            break count;
        }
        assert!(
            Instant::now() < deadline,
            "write-behind did not start in time"
        );
        std::thread::sleep(Duration::from_micros(200));
    };
    // Logout between chunks: the epoch bumps before the delete is enqueued.
    store.clear_account(account).unwrap();
    writer.join().unwrap().unwrap();
    assert!(
        count_at_clear < total,
        "the clear must land mid-batch to exercise the per-chunk epoch check"
    );
    assert_eq!(
        row_count(&db, account),
        0,
        "chunks after the clear must be dropped by the epoch re-check"
    );
    // A batch captured at the NEW epoch still writes normally.
    let fresh = store.write_epoch(account);
    assert_ne!(fresh, epoch);
    store
        .put_many(
            account,
            &[link("late", "https://cdn.invalid/late", 900)],
            fresh,
        )
        .unwrap();
    assert_eq!(row_count(&db, account), 1);
}

/// S8b (PR-6): `retire` is conditional on the URL that failed. A retire for an
/// old URL leaves a row that has since been re-written with a new URL fresh
/// (write order no longer matters); a retire for the current URL expires it; a
/// retire captured at a stale epoch is dropped by the TL-PR-1 re-check.
#[test]
fn thl_s8b_retire_only_matching_url() {
    let (_dir, db, store) = open("s8b-retire.db");
    let account = "acct-a";
    let old_url = "https://cdn.invalid/old?expire=999999";
    let new_url = "https://cdn.invalid/new?expire=999999";

    // A fresh row exists under the OLD url.
    store
        .put_many(
            account,
            &[link("e-1", old_url, 900)],
            store.write_epoch(account),
        )
        .unwrap();
    // A concurrent DRV-05 re-resolve re-writes the row under a NEW url.
    store
        .put_many(
            account,
            &[link("e-1", new_url, 900)],
            store.write_epoch(account),
        )
        .unwrap();

    // 1. Retire with the OLD url after the NEW one was written → matches
    //    nothing, the fresh row survives.
    store.retire(account, "e-1", old_url, 100).unwrap();
    let loaded = store.load(account, &["e-1".to_owned()], 150).unwrap();
    assert_eq!(loaded.len(), 1, "old-url retire must not touch the new row");
    assert_eq!(loaded[0].url, new_url);
    assert_eq!(loaded[0].expires_at, 900, "new row stays fresh");

    // 2. Retire with the CURRENT url → conditional UPDATE expires it.
    store.retire(account, "e-1", new_url, 100).unwrap();
    let loaded = store.load(account, &["e-1".to_owned()], 150).unwrap();
    assert!(loaded.is_empty(), "current-url retire must expire the row");
    // The row still exists (expires_at=100), it is just not loadable while fresh.
    assert_eq!(row_count(&db, account), 1);

    // 3. Epoch bump drops the job: a retire captured at the previous epoch is a
    //    no-op even though the url matches, so a logout race cannot re-plant a
    //    dead link.
    store
        .put_many(
            account,
            &[link("e-2", "https://cdn.invalid/stale", 900)],
            store.write_epoch(account),
        )
        .unwrap();
    let captured = store.write_epoch(account);
    store.bump_thumbnail_epoch_for_test(account);
    assert_ne!(store.write_epoch(account), captured);
    store
        .retire_at_epoch(account, "e-2", "https://cdn.invalid/stale", 100, captured)
        .unwrap();
    let loaded = store.load(account, &["e-2".to_owned()], 150).unwrap();
    assert_eq!(
        loaded.len(),
        1,
        "a stale-epoch retire must be dropped by the TL-PR-1 re-check"
    );
    assert_eq!(loaded[0].expires_at, 900);
    // The same retire at the CURRENT epoch does apply.
    store
        .retire_at_epoch(
            account,
            "e-2",
            "https://cdn.invalid/stale",
            100,
            store.write_epoch(account),
        )
        .unwrap();
    assert!(
        store
            .load(account, &["e-2".to_owned()], 150)
            .unwrap()
            .is_empty(),
        "a current-epoch matching retire expires the row"
    );
}

#[test]
fn lc27_purge_skips_media_count_and_cap_within_one_chunk() {
    let (_dir, db, store) = open("lc27-skip-media-count.db");
    let account = "acct-a";
    seed_index_rows(&db, account, "m-", 10, 0);

    // 32 rows (5 expired + 27 live): expired rows are deleted, media count
    // and cap trim are skipped.
    let mut links: Vec<StoredThumbnailLink> = (0..5u32)
        .map(|i| link(&format!("dead-{i}"), "https://cdn.invalid/d", 50 + i as u64))
        .collect();
    links.extend((0..27u32).map(|i| {
        link(
            &format!("live-{i:02}"),
            "https://cdn.invalid/l",
            200 + i as u64,
        )
    }));
    store
        .put_many(account, &links, store.write_epoch(account))
        .unwrap();

    store.purge(account, 100).unwrap();
    assert_eq!(store.thumbnail_cap_count_queries_for_test(), 0);
    assert_eq!(row_count(&db, account), 27);

    // Boundary: exactly one purge chunk (1 000 rows) still skips the media count.
    let extra: Vec<StoredThumbnailLink> = (0..973u32)
        .map(|i| {
            link(
                &format!("pad-{i:04}"),
                "https://cdn.invalid/p",
                300 + i as u64,
            )
        })
        .collect();
    store
        .put_many(account, &extra, store.write_epoch(account))
        .unwrap();
    assert_eq!(row_count(&db, account), 1_000);
    store.purge(account, 100).unwrap();
    assert_eq!(store.thumbnail_cap_count_queries_for_test(), 0);
    assert_eq!(row_count(&db, account), 1_000);

    // Over one purge chunk (1 001 rows): media count runs once and cap trims.
    store
        .put_many(
            account,
            &[link("over-1", "https://cdn.invalid/o", 2_000)],
            store.write_epoch(account),
        )
        .unwrap();
    assert_eq!(row_count(&db, account), 1_001);
    store.purge(account, 100).unwrap();
    assert_eq!(store.thumbnail_cap_count_queries_for_test(), 1);
    assert_eq!(row_count(&db, account), 9);
}
