use std::{
    collections::BTreeSet,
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
    let conn = Connection::open(db).unwrap();
    conn.query_row(
        "SELECT count(*) FROM thumbnail_links WHERE account_scope=?1",
        rusqlite::params![account],
        |row| row.get::<_, i64>(0),
    )
    .unwrap() as usize
}

fn open(name: &str) -> (tempfile::TempDir, PathBuf, Arc<SqliteTransferStore>) {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join(name);
    let store = Arc::new(SqliteTransferStore::open(&db).unwrap());
    (dir, db, store)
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
    let mut links: Vec<StoredThumbnailLink> = (0..5u32)
        .map(|i| link(&format!("dead-{i}"), "https://cdn.invalid/d", 50 + i as u64))
        .collect();
    links.extend((0..15u32).map(|i| {
        link(
            &format!("live-{i:02}"),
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

    // now = 100 removes the 5 expired rows; the cap (12 → keep 12-3=9) then
    // trims the oldest expiries down to the 9 freshest live rows.
    store.purge(account, 100, 12).unwrap();
    let all_ids: Vec<String> = links.iter().map(|l| l.entry_id.clone()).collect();
    let remaining = store.load(account, &all_ids, 100).unwrap();
    let ids: Vec<&str> = remaining.iter().map(|l| l.entry_id.as_str()).collect();
    assert_eq!(
        ids,
        vec![
            "live-06", "live-07", "live-08", "live-09", "live-10", "live-11", "live-12", "live-13",
            "live-14"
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

    let purge_store = store.clone();
    let purge_account = account.to_owned();
    let deadline = Instant::now() + Duration::from_secs(60);
    let purge = std::thread::spawn(move || purge_store.purge(&purge_account, 100, 200_000));

    // One 12 000-row transaction would commit atomically: the count would jump
    // straight from 12 000 to 0 with no intermediate state. TL-PR-2 requires
    // ≤ 1 000 rows per background job, so several partial commits are visible.
    let mut distinct_intermediate = BTreeSet::new();
    let mut foreground_best = Duration::MAX;
    while !purge.is_finished() {
        let count = row_count(&db, account);
        if count > 0 && count < 12_000 {
            distinct_intermediate.insert(count);
        }
        // STU-B05: a user-initiated (foreground) write still gets the writer
        // between chunks.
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
        std::thread::sleep(Duration::from_micros(200));
        assert!(Instant::now() < deadline, "purge did not finish in time");
    }
    purge.join().unwrap().unwrap();
    assert_eq!(row_count(&db, account), 0);
    assert!(
        distinct_intermediate.len() >= 3,
        "purge committed {distinct_intermediate:?} — expected several chunk commits, not one bulk delete"
    );
    assert!(
        foreground_best < Duration::from_secs(5),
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
