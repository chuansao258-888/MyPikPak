#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
#[allow(dead_code)]
mod library_support;
#[path = "../../core/tests/session_common/mod.rs"]
#[allow(dead_code, unused_imports)]
mod session_common;
use library_support::*;
use mypikpak_core::library::LibraryStore;
use mypikpak_domain::library::*;
use std::collections::BTreeSet;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

#[path = "../../core/tests/support/budget.rs"]
mod budget_support;

use budget_support::budget;

#[tokio::test]
async fn lib_b25_import_returns_before_sync() {
    let h = Harness::new().await;
    h.sql("INSERT INTO search_index_entries(account_scope,generation,entry_id,parent_id,display_name,folded_name,entry_kind,category,size_bytes) VALUES ('a',1,'root',NULL,'Root','root','folder','folder',NULL),('a',1,'new-work','root','ABP-123','abp-123','folder','folder',NULL),('a',1,'new-video','new-work','ABP-123.mp4','abp-123.mp4','file','video',100); INSERT INTO search_folder_coverage(account_scope,generation,parent_id,complete) VALUES ('a',1,'root',1),('a',1,'new-work',1);");
    h.service
        .import_roots(&h.sid, &["root".into()], 10)
        .unwrap();
    let count: i64 = rusqlite::Connection::open(h.path())
        .unwrap()
        .query_row(
            "SELECT count(*) FROM library_works WHERE account_scope='a' AND folder_id='new-work'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        count, 0,
        "import_roots must leave discovery to the queue worker"
    );
}

#[tokio::test]
async fn lib_b25_request_sync_checks_session() {
    let h = Harness::new().await;
    assert_eq!(
        h.service.request_sync("stale"),
        Err(mypikpak_domain::error::DomainError::SessionChanged)
    );
    let (tx, rx) = mpsc::sync_channel(1);
    let queue = mypikpak_core::library::LibrarySyncQueue::new(
        h.store.clone(),
        Arc::new(SyncResultCapture(tx)),
    )
    .expect("library sync queue worker");
    h.service.attach_sync_queue(queue);
    h.service.request_sync(&h.sid).unwrap();
    assert!(!rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap());
}

struct SyncResultCapture(mpsc::SyncSender<bool>);
impl mypikpak_core::library::SyncNotifier for SyncResultCapture {
    fn finished(
        &self,
        _: &str,
        _: &BTreeSet<String>,
        outcome: &Result<mypikpak_core::library::SyncStats, mypikpak_domain::error::DomainError>,
    ) {
        let _ = self.0.send(outcome.is_err());
    }
}

#[tokio::test]
async fn lib_b25_failed_sync_notifies_failed() {
    let h = Harness::new().await;
    h.sql("DROP TABLE search_index_generations;");
    let (tx, rx) = mpsc::sync_channel(1);
    let queue = mypikpak_core::library::LibrarySyncQueue::new(
        h.store.clone(),
        Arc::new(SyncResultCapture(tx)),
    )
    .expect("library sync queue worker");
    queue.enqueue_full("a", &BTreeSet::from([h.sid.clone()]));
    assert!(rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap());
}

fn tag_id(h: &Harness, name: &str) -> i64 {
    rusqlite::Connection::open(h.path())
        .unwrap()
        .query_row(
            "SELECT entity_id FROM library_entities WHERE account_scope='a' AND kind='tag' AND folded_name=?1",
            [name.to_lowercase()],
            |row| row.get(0),
        )
        .unwrap()
}

fn tag_rows(h: &Harness) -> Vec<(i64, String, i64)> {
    let conn = rusqlite::Connection::open(h.path()).unwrap();
    let mut stmt = conn
        .prepare("SELECT e.entity_id,e.name,count(we.folder_id) FROM library_entities e LEFT JOIN library_work_entities we ON we.account_scope=e.account_scope AND we.entity_id=e.entity_id WHERE e.account_scope='a' AND e.kind='tag' GROUP BY e.entity_id ORDER BY e.entity_id")
        .unwrap();
    stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap()
}

fn work_tags(h: &Harness, folder: &str) -> Vec<String> {
    let conn = rusqlite::Connection::open(h.path()).unwrap();
    let mut stmt = conn
        .prepare("SELECT e.name FROM library_work_entities we JOIN library_entities e ON e.account_scope=we.account_scope AND e.entity_id=we.entity_id WHERE we.account_scope='a' AND we.folder_id=?1 AND we.kind='tag' ORDER BY we.ord")
        .unwrap();
    stmt.query_map([folder], |row| row.get(0))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap()
}

fn nfo_ops(h: &Harness) -> Vec<String> {
    let conn = rusqlite::Connection::open(h.path()).unwrap();
    let mut stmt = conn
        .prepare("SELECT op_id FROM library_write_ops WHERE account_scope='a' AND step<>'done' AND payload_json LIKE '%\"nfoOnly\":true%' ORDER BY op_id")
        .unwrap();
    stmt.query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap()
}

#[tokio::test]
async fn lib_b06_zero_count_entities_hidden() {
    let h = Harness::new().await;
    h.sql(
        "INSERT INTO library_entities(entity_id,account_scope,kind,name,folded_name) VALUES
         (1,'a','actor','A','a'),(2,'a','actor','B','b');
         INSERT INTO library_work_entities(account_scope,folder_id,entity_id,kind,ord) VALUES
         ('a','w',1,'actor',0);",
    );
    let page = h
        .service
        .entities_page(&h.sid, "actor", "count", None, None, 50)
        .unwrap();
    assert_eq!(page.total, Some(1));
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].name, "A");
    assert_eq!(page.items[0].count, 1);
    assert_eq!(page.items[0].avatar_entry_id, None);
}

#[tokio::test]
async fn lib_b20_add_existing_tag_reuses_entity() {
    let h = Harness::new().await;
    let first = h
        .service
        .tags_edit(&h.sid, "r1", &["w".into()], &["剧情".into()], &[])
        .unwrap();
    assert_eq!(first.tags.len(), 1);
    let id = first.tags[0].entity_id;
    let second = h
        .service
        .tags_edit(&h.sid, "r2", &["w".into()], &["剧情".into()], &[])
        .unwrap();
    assert_eq!(second.tags.len(), 1);
    assert_eq!(second.tags[0].entity_id, id);
    assert_eq!(tag_rows(&h).len(), 1);
    assert_eq!(work_tags(&h, "w"), ["剧情"]);
}

#[tokio::test]
async fn lib_b20_batch_add_remove_counts() {
    let h = Harness::new().await;
    let added = h
        .service
        .tags_edit(
            &h.sid,
            "r1",
            &["w".into(), "z".into()],
            &["剧情".into(), "4K".into()],
            &[],
        )
        .unwrap();
    let counts: Vec<(String, u64)> = added
        .tags
        .iter()
        .map(|tag| (tag.name.clone(), tag.work_count))
        .collect();
    assert!(counts.contains(&("剧情".into(), 2)));
    assert!(counts.contains(&("4K".into(), 2)));
    let hit = tag_id(&h, "剧情");
    let removed = h
        .service
        .tags_edit(&h.sid, "r2", &["w".into()], &[], &[hit])
        .unwrap();
    assert_eq!(removed.tags.len(), 1);
    assert_eq!(removed.tags[0].name, "4K");
    let rows = tag_rows(&h);
    let plot = rows.iter().find(|row| row.1 == "剧情").unwrap();
    assert_eq!(plot.2, 1);
}

#[tokio::test]
async fn lib_b20_rename_to_existing_merges() {
    let h = Harness::new().await;
    h.service
        .tags_edit(
            &h.sid,
            "r1",
            &["w".into()],
            &["剧情".into(), "4K".into()],
            &[],
        )
        .unwrap();
    let plot = tag_id(&h, "剧情");
    let fourk = tag_id(&h, "4K");
    let required = h.service.tag_rename(&h.sid, plot, "4K", false).unwrap();
    match required {
        TagRenameResult::MergeRequired(merge) => {
            assert_eq!(merge.target_entity_id, fourk);
            assert_eq!(merge.target_name, "4K");
            assert_eq!(merge.target_work_count, 1);
        }
        other => panic!("unexpected {other:?}"),
    }
    let merged = h.service.tag_rename(&h.sid, plot, "4K", true).unwrap();
    assert!(matches!(merged, TagRenameResult::Merged { .. }));
    assert_eq!(work_tags(&h, "w"), ["4K"]);
    assert_eq!(tag_rows(&h).len(), 1);
}

#[tokio::test]
async fn lib_b20_delete_tag_confirms_with_count() {
    let h = Harness::new().await;
    h.service
        .tags_edit(
            &h.sid,
            "r1",
            &["w".into(), "z".into()],
            &["剧情".into()],
            &[],
        )
        .unwrap();
    let plot = tag_id(&h, "剧情");
    let deleted = h.service.tag_delete(&h.sid, plot).unwrap();
    assert_eq!(deleted.affected_works, 2);
    assert!(tag_rows(&h).is_empty());
    let conn = rusqlite::Connection::open(h.path()).unwrap();
    let tombstones: i64 = conn
        .query_row(
            "SELECT count(*) FROM library_removed_values WHERE account_scope='a' AND kind='tag' AND folded_name='剧情'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(tombstones, 2);
}

#[tokio::test]
async fn lib_b20_edits_coalesce_into_one_nfo_rewrite() {
    let h = Harness::new().await;
    let first = h
        .service
        .tags_edit(&h.sid, "r1", &["w".into()], &["剧情".into()], &[])
        .unwrap();
    let second = h
        .service
        .tags_edit(&h.sid, "r2", &["w".into()], &["4K".into()], &[])
        .unwrap();
    assert_eq!(first.op_ids, second.op_ids);
    assert_eq!(first.op_ids.len(), 1);
    assert_eq!(nfo_ops(&h).len(), 1);
}

#[tokio::test]
async fn lib_b20_tag_edit_rewrites_nfo_through_the_normal_writer() {
    let h = Harness::new().await;
    let result = h
        .service
        .tags_edit(&h.sid, "r1", &["w".into()], &["剧情".into()], &[])
        .unwrap();
    let op = result.op_ids.first().unwrap().clone();
    h.service.write_retry(&h.sid, &op, &h.ports).await.unwrap();
    assert_eq!(h.cloud().count("movie.nfo"), 1);
    let state: String = rusqlite::Connection::open(h.path())
        .unwrap()
        .query_row(
            "SELECT state FROM library_works WHERE account_scope='a' AND folder_id='w'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(state, "unscraped");
    assert!(nfo_ops(&h).is_empty());
}

#[tokio::test]
async fn lib_b20_removed_tag_tombstone() {
    let h = Harness::new().await;
    h.service
        .tags_edit(&h.sid, "r1", &["w".into()], &["剧情".into()], &[])
        .unwrap();
    let plot = tag_id(&h, "剧情");
    h.service
        .tags_edit(&h.sid, "r2", &["w".into()], &[], &[plot])
        .unwrap();
    let removed = h.store.list_removed_values("a", "w").unwrap();
    assert!(removed.contains(&("tag".into(), "剧情".into())));
    let readded = h
        .service
        .tags_edit(&h.sid, "r3", &["w".into()], &["剧情".into()], &[])
        .unwrap();
    assert_eq!(readded.tags.len(), 1);
    assert!(h.store.list_removed_values("a", "w").unwrap().is_empty());
    assert_eq!(work_tags(&h, "w"), ["剧情"]);
}

#[tokio::test]
async fn lib_b73_nfo_with_both_spellings_gives_one_tag() {
    let h = Harness::new().await;
    h.sql("INSERT INTO search_index_entries(account_scope,generation,entry_id,parent_id,display_name,folded_name,entry_kind,category,size_bytes,modified_at) VALUES('a',1,'n','w','a.nfo','a.nfo','file','other',100,1)");
    let metadata = NfoMetadata {
        tags: vec!["單體作品".into(), "単体作品".into(), "ハイビジョン".into()],
        ..Default::default()
    };
    let item = h.store.pending_nfos("a").unwrap().remove(0);
    h.store
        .update_nfo_import("a", &item, Some(&metadata))
        .unwrap();
    assert_eq!(work_tags(&h, "w"), ["单体作品"]);
    assert_eq!(tag_rows(&h).len(), 1);
}

const OLD_TAGS_SQL: &str = "INSERT INTO library_entities(entity_id,account_scope,kind,name,folded_name) VALUES
 (1,'a','tag','單體作品','單體作品'),(2,'a','tag','単体作品','単体作品'),(3,'a','tag','デジモ','デジモ'),(4,'a','tag','苗條','苗條');
 INSERT INTO library_work_entities(account_scope,folder_id,entity_id,kind,ord) VALUES
 ('a','w',1,'tag',0),('a','w',2,'tag',1),('a','z',2,'tag',0),('a','w',3,'tag',2),('a','z',4,'tag',1);
 INSERT INTO library_removed_values(account_scope,folder_id,kind,folded_name,removed_at) VALUES('a','w','tag','苗條',7);";

fn assert_unified(h: &Harness) {
    let rows: Vec<(String, i64)> = tag_rows(h)
        .into_iter()
        .map(|(_, name, count)| (name, count))
        .collect();
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert!(rows.contains(&("单体作品".into(), 2)), "{rows:?}");
    assert!(rows.contains(&("苗条".into(), 1)), "{rows:?}");
    let counts: i64 = rusqlite::Connection::open(h.path())
        .unwrap()
        .query_row(
            "SELECT sum(work_count) FROM library_entities WHERE account_scope='a' AND kind='tag'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(counts, 3);
    assert_eq!(
        h.store.list_removed_values("a", "w").unwrap(),
        [("tag".to_owned(), "苗条".to_owned())]
    );
}

#[tokio::test]
async fn lib_b73_merge_keeps_counts_and_removals_and_the_second_run_writes_nothing() {
    let h = Harness::new().await;
    h.sql(OLD_TAGS_SQL);
    assert!(h.store.merge_tag_names("a").unwrap() > 0);
    assert_unified(&h);
    assert!(nfo_ops(&h).is_empty());
    let watcher = rusqlite::Connection::open(h.path()).unwrap();
    let version = || -> i64 {
        watcher
            .query_row("PRAGMA data_version", [], |row| row.get(0))
            .unwrap()
    };
    let before = version();
    assert_eq!(h.store.merge_tag_names("a").unwrap(), 0);
    assert_eq!(version(), before);
}

#[tokio::test]
async fn lib_b73_the_first_sync_renames_stored_tags() {
    let h = Harness::new().await;
    h.sql(OLD_TAGS_SQL);
    let (tx, rx) = mpsc::sync_channel(1);
    let queue = mypikpak_core::library::LibrarySyncQueue::new(
        h.store.clone(),
        Arc::new(SyncResultCapture(tx)),
    )
    .expect("library sync queue worker");
    queue.enqueue_full("a", &BTreeSet::from([h.sid.clone()]));
    assert!(!rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap());
    assert_unified(&h);
}

#[tokio::test]
#[ignore = "perf: 5k actors, 200k associations"]
async fn lib_b15_actor_grid_under_200ms_5k() {
    let h = Harness::new().await;
    {
        let conn = rusqlite::Connection::open(h.path()).unwrap();
        conn.execute_batch(
            "INSERT INTO library_entities(entity_id,account_scope,kind,name,folded_name)
             WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<5000)
             SELECT i,'a','actor','Actor '||i,'actor '||i FROM n;
             INSERT INTO library_works(account_scope,folder_id,root_id,state,visible,code,discovered_at,updated_at)
             WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<20000)
             SELECT 'a','perf-work-'||printf('%05d',i),'r','scraped',1,'PERF-'||i,i,i FROM n;
             INSERT INTO library_work_entities(account_scope,folder_id,entity_id,kind,ord)
             WITH RECURSIVE w(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM w WHERE i<20000),
             k(j) AS (SELECT 0 UNION ALL SELECT j+1 FROM k WHERE j<9)
             SELECT 'a','perf-work-'||printf('%05d',i),((i+j)%5000)+1,'actor',j FROM w,k;
             ANALYZE;",
        )
        .unwrap();
        let mut stmt = conn
            .prepare(
                "EXPLAIN QUERY PLAN SELECT e.entity_id,count(we.folder_id) FROM library_entities e CROSS JOIN library_work_entities we INDEXED BY idx_library_we_kind WHERE e.account_scope='a' AND e.kind='actor' AND we.account_scope=e.account_scope AND we.entity_id=e.entity_id AND we.kind=e.kind GROUP BY e.entity_id",
            )
            .unwrap();
        let plan: Vec<String> = stmt
            .query_map([], |row| row.get(3))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert!(
            plan.iter().any(|line| line.contains("idx_library_we_kind")),
            "{plan:?}"
        );
    }
    let started = Instant::now();
    let page = h
        .store
        .entities_page("a", "actor", EntitySort::Count, None, None, 5000)
        .unwrap();
    let elapsed = started.elapsed();
    assert_eq!(page.total, Some(5000));
    assert_eq!(page.items.len(), 5000);
    println!("actor_grid 5k: {elapsed:?}");
    assert!(
        elapsed <= budget(Duration::from_millis(200)),
        "actor grid took {elapsed:?}"
    );
}

#[tokio::test]
async fn lib_b26_entity_search_queries_by_folded_name() {
    let h = Harness::new().await;
    h.sql("INSERT INTO library_entities(entity_id,account_scope,kind,name,folded_name) VALUES (1,'a','actor','Ａlice Smith','alicesmith'),(2,'a','actor','Bob','bob'); INSERT INTO library_work_entities(account_scope,folder_id,entity_id,kind,ord) VALUES ('a','w',1,'actor',0),('a','w',2,'actor',1);");
    let page = h
        .service
        .entities_page(&h.sid, "actor", "name", None, Some(" Alice "), 20)
        .unwrap();
    assert_eq!(page.total, Some(1));
    assert_eq!(page.items[0].name, "Ａlice Smith");
}

#[tokio::test]
async fn lib_b26_entities_query_plan() {
    let h = Harness::new().await;
    h.sql("INSERT INTO library_entities(entity_id,account_scope,kind,name,folded_name) VALUES (1,'a','actor','Alice','alice'); INSERT INTO library_work_entities(account_scope,folder_id,entity_id,kind,ord) VALUES ('a','w',1,'actor',0);");
    let conn = rusqlite::Connection::open(h.path()).unwrap();
    let lines = conn.prepare("EXPLAIN QUERY PLAN SELECT e.entity_id FROM library_entities AS e CROSS JOIN library_work_entities AS we INDEXED BY idx_library_we_kind WHERE e.account_scope=?1 AND e.kind=?2 AND we.account_scope=e.account_scope AND we.entity_id=e.entity_id AND we.kind=e.kind AND e.folded_name LIKE ?3 ESCAPE '\\'")
        .unwrap().query_map(["a", "actor", "%alice%"], |row| row.get::<_, String>(3)).unwrap()
        .collect::<Result<Vec<_>, _>>().unwrap().join("\n");
    assert!(lines.contains("library_entities"), "{lines}");
    assert!(lines.contains("idx_library_we_kind"), "{lines}");
}
