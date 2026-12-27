#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use mypikpak_core::library::LibraryStore;
use mypikpak_domain::library::{FacetFilter, WorkSort};
use mypikpak_storage_sqlite::SqliteTransferStore;
use rusqlite::{Connection, params};
use std::time::Duration;

#[path = "../../core/tests/support/budget.rs"]
mod budget_support;

use budget_support::budget;

fn fixture() -> (tempfile::TempDir, SqliteTransferStore) {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteTransferStore::open(&dir.path().join("library.sqlite3")).unwrap();
    let c = Connection::open(dir.path().join("library.sqlite3")).unwrap();
    for (id, root, code, at) in [
        ("w1", "r", "A-1", 10_i64),
        ("w2", "r", "A-2", 10),
        ("w3", "r", "B-1", 5),
    ] {
        c.execute("INSERT INTO library_works(account_scope,folder_id,root_id,state,visible,code,discovered_at,updated_at) VALUES('a',?1,?2,'scraped',1,?3,?4,1)",params![id,root,code,at]).unwrap();
    }
    for (id, kind, name) in [
        (1, "actor", "Actor A"),
        (2, "actor", "Actor B"),
        (3, "series", "Series X"),
        (4, "series", "Series Y"),
        (5, "studio", "Studio"),
        (6, "label", "Label"),
        (7, "tag", "Tag A"),
        (8, "tag", "Tag B"),
    ] {
        c.execute("INSERT INTO library_entities(entity_id,account_scope,kind,name,folded_name) VALUES(?1,'a',?2,?3,lower(?3))",params![id,kind,name]).unwrap();
    }
    for (w, e, k, o) in [
        ("w1", 1, "actor", 0),
        ("w1", 2, "actor", 1),
        ("w2", 1, "actor", 0),
        ("w3", 2, "actor", 0),
        ("w1", 3, "series", 0),
        ("w2", 3, "series", 0),
        ("w3", 4, "series", 0),
        ("w1", 5, "studio", 0),
        ("w2", 5, "studio", 0),
        ("w1", 6, "label", 0),
        ("w3", 6, "label", 0),
        ("w1", 7, "tag", 0),
        ("w1", 8, "tag", 1),
        ("w2", 7, "tag", 0),
    ] {
        c.execute("INSERT INTO library_work_entities(account_scope,folder_id,entity_id,kind,ord) VALUES('a',?1,?2,?3,?4)",params![w,e,k,o]).unwrap();
    }
    (dir, store)
}

fn perf_work_fixture(count: usize) -> (tempfile::TempDir, SqliteTransferStore) {
    let (dir, store) = fixture();
    let c = Connection::open(dir.path().join("library.sqlite3")).unwrap();
    let tx = c.unchecked_transaction().unwrap();
    tx.execute("DELETE FROM library_work_entities", []).unwrap();
    tx.execute("DELETE FROM library_works", []).unwrap();
    {
        let mut work = tx.prepare("INSERT INTO library_works(account_scope,folder_id,root_id,state,visible,code,discovered_at,updated_at) VALUES('a',?1,'r','scraped',1,?2,?3,1)").unwrap();
        let mut relation = tx.prepare("INSERT INTO library_work_entities(account_scope,folder_id,entity_id,kind,ord) VALUES('a',?1,1,'actor',0)").unwrap();
        for i in 0..count {
            let id = format!("perf-{i:05}");
            work.execute(params![id, format!("ABP-{i:05}"), i as i64])
                .unwrap();
            relation.execute([id]).unwrap();
        }
    }
    tx.commit().unwrap();
    c.execute_batch("ANALYZE").unwrap();
    (dir, store)
}

/// The median of 40 runs; the README names the p50 and p95 printed here.
fn timed_p50(mut operation: impl FnMut()) -> std::time::Duration {
    let mut runs: Vec<_> = (0..40)
        .map(|_| {
            let start = std::time::Instant::now();
            operation();
            start.elapsed()
        })
        .collect();
    runs.sort_unstable();
    println!("40 runs: p50={:?} p95={:?}", runs[20], runs[37]);
    runs[20]
}

#[test]
fn lib_b05_and_across_and_within() {
    let (_dir, store) = fixture();
    let filter = FacetFilter {
        actor_ids: vec![1, 2],
        tag_ids: vec![7, 8],
        series_id: Some(3),
        ..Default::default()
    };
    let page = LibraryStore::works_page(&store, "a", &filter, WorkSort::Added, None, 20).unwrap();
    assert_eq!(
        page.0
            .iter()
            .map(|w| w.folder_id.as_str())
            .collect::<Vec<_>>(),
        ["w1"]
    );
}

#[test]
fn lib_b05_single_valued_dims() {
    let (_dir, store) = fixture();
    let filter = FacetFilter {
        series_id: Some(3),
        ..Default::default()
    };
    let page = LibraryStore::works_page(&store, "a", &filter, WorkSort::Added, None, 20).unwrap();
    assert_eq!(page.0.len(), 2);
    let label = FacetFilter {
        label_id: Some(6),
        ..Default::default()
    };
    let page = LibraryStore::works_page(&store, "a", &label, WorkSort::Added, None, 20).unwrap();
    assert_eq!(
        page.0
            .iter()
            .map(|work| work.folder_id.as_str())
            .collect::<Vec<_>>(),
        ["w1", "w3"]
    );
}

#[test]
fn lib_b05_counts_under_other_filters() {
    let (_dir, store) = fixture();
    let filter = FacetFilter {
        series_id: Some(3),
        ..Default::default()
    };
    let actors = LibraryStore::facets(&store, "a", &filter, "actor", None, 20).unwrap();
    assert_eq!(actors.iter().find(|v| v.entity_id == 1).unwrap().count, 2);
    assert_eq!(actors.iter().find(|v| v.entity_id == 2).unwrap().count, 1);
}

#[test]
fn lib_b05_folded_facet_query_uses_nfkc_and_strips_spaces() {
    let (_dir, store) = fixture();
    let c = Connection::open(_dir.path().join("library.sqlite3")).unwrap();
    c.execute(
        "UPDATE library_entities SET name='Ａｃｔｏｒ Ａ',folded_name='actora' WHERE entity_id=1",
        [],
    )
    .unwrap();
    let result = LibraryStore::facets(
        &store,
        "a",
        &FacetFilter::default(),
        "actor",
        Some("ＡＣＴＯＲ　Ａ"),
        20,
    )
    .unwrap();
    assert_eq!(
        result
            .iter()
            .map(|value| value.entity_id)
            .collect::<Vec<_>>(),
        [1]
    );
}

#[test]
fn lib_b05_sort_ties() {
    let (_dir, store) = fixture();
    let page = LibraryStore::works_page(
        &store,
        "a",
        &FacetFilter::default(),
        WorkSort::Added,
        None,
        20,
    )
    .unwrap();
    assert_eq!(
        page.0
            .iter()
            .take(2)
            .map(|w| w.folder_id.as_str())
            .collect::<Vec<_>>(),
        ["w1", "w2"]
    );
}

#[test]
fn lib_b15_query_plans_match() {
    let (dir, _store) = fixture();
    let c = Connection::open(dir.path().join("library.sqlite3")).unwrap();
    for i in 0..2_000 {
        c.execute("INSERT INTO library_works(account_scope,folder_id,root_id,state,visible,code,discovered_at,updated_at) VALUES('a',?1,'r','scraped',1,?2,?3,1)",params![format!("bulk-{i:05}"),format!("A-{i}"),i]).unwrap();
    }
    c.execute_batch("ANALYZE").unwrap();
    let plan = |sql: &str| {
        let mut q = c.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
        q.query_map([], |r| r.get::<_, String>(3))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
            .join("\n")
    };
    let home = plan(
        "SELECT discovered_at,folder_id FROM library_works WHERE account_scope='a' AND visible=1 ORDER BY discovered_at DESC,folder_id LIMIT 20",
    );
    assert!(home.contains("idx_library_works_added"), "{home}");
    let and = plan(
        "WITH hit AS (SELECT folder_id FROM library_work_entities INDEXED BY idx_library_we_entity WHERE account_scope='a' AND entity_id IN (1,2) GROUP BY folder_id HAVING COUNT(*)=2) SELECT w.folder_id FROM hit CROSS JOIN library_works w WHERE w.account_scope='a' AND w.folder_id=hit.folder_id ORDER BY w.folder_id",
    );
    assert!(and.contains("idx_library_we_entity"), "{and}");
    assert!(and.contains("PRIMARY KEY"), "{and}");
    let candidate = plan(
        "WITH hit AS (SELECT folder_id FROM library_work_entities INDEXED BY idx_library_we_entity WHERE account_scope='a' AND entity_id IN (1,2) GROUP BY folder_id HAVING COUNT(*)=2) SELECT we.entity_id FROM hit CROSS JOIN library_work_entities we ON we.account_scope='a' AND we.folder_id=hit.folder_id WHERE +we.kind='actor'",
    );
    assert!(candidate.contains("PRIMARY KEY"), "{candidate}");
    let facet = plan(
        "SELECT entity_id FROM library_work_entities WHERE account_scope='a' AND kind='actor' GROUP BY entity_id",
    );
    assert!(facet.contains("idx_library_we_kind"), "{facet}");
}

#[test]
#[ignore = "perf: 20k works"]
fn lib_b02_sync_20k_works_on_1m_index_under_2s() {
    let (dir, store) = fixture();
    let c = Connection::open(dir.path().join("library.sqlite3")).unwrap();
    let tx = c.unchecked_transaction().unwrap();
    tx.execute("INSERT INTO library_roots(account_scope,root_id,content_kind,added_at) VALUES('a','root','jav',1)", []).unwrap();
    tx.execute("INSERT INTO search_index_generations(account_scope,generation,state,started_at) VALUES('a',1,'active',1)", []).unwrap();
    tx.execute("INSERT INTO search_folder_coverage(account_scope,generation,parent_id,complete) VALUES('a',1,'root',1)", []).unwrap();
    {
        let mut entry = tx.prepare("INSERT INTO search_index_entries(account_scope,generation,entry_id,parent_id,display_name,folded_name,entry_kind,category) VALUES('a',1,?1,?2,?3,lower(?3),?4,?5)").unwrap();
        let mut coverage = tx.prepare("INSERT INTO search_folder_coverage(account_scope,generation,parent_id,complete) VALUES('a',1,?1,1)").unwrap();
        entry
            .execute(params![
                "root",
                Option::<String>::None,
                "Root",
                "folder",
                "folder"
            ])
            .unwrap();
        for i in 0..20_000 {
            let folder = format!("work-{i:05}");
            entry
                .execute(params![
                    folder,
                    "root",
                    format!("ABP-{i:05}"),
                    "folder",
                    "folder"
                ])
                .unwrap();
            coverage.execute([&folder]).unwrap();
            entry
                .execute(params![
                    format!("{folder}-video"),
                    &folder,
                    format!("ABP-{i:05}.mp4"),
                    "file",
                    "video"
                ])
                .unwrap();
        }
        for i in 0..959_999 {
            entry
                .execute(params![
                    format!("noise-{i:06}"),
                    "outside",
                    format!("document-{i:06}.txt"),
                    "file",
                    "doc"
                ])
                .unwrap();
        }
    }
    tx.commit().unwrap();
    c.execute_batch("ANALYZE").unwrap();
    let tree_plan = c.prepare("EXPLAIN QUERY PLAN WITH RECURSIVE tree(id,parent_id,depth) AS (SELECT 'root',NULL,0 UNION ALL SELECT e.entry_id,e.parent_id,t.depth+1 FROM tree t CROSS JOIN search_index_entries e INDEXED BY idx_search_entries_folder ON e.parent_id=t.id WHERE e.account_scope='a' AND e.generation=1 AND e.entry_kind='folder' AND t.depth<9) SELECT id,parent_id,depth FROM tree")
        .unwrap().query_map([], |row| row.get::<_, String>(3)).unwrap().collect::<Result<Vec<_>, _>>().unwrap().join("\n");
    assert!(
        tree_plan.contains("idx_search_entries_folder"),
        "{tree_plan}"
    );
    let video_plan = c.prepare("EXPLAIN QUERY PLAN SELECT parent_id,display_name,size_bytes,entry_id FROM search_index_entries INDEXED BY idx_search_entries_video WHERE account_scope='a' AND generation=1 AND entry_kind='file' AND category='video' AND parent_id IN ('root') ORDER BY parent_id")
        .unwrap().query_map([], |row| row.get::<_, String>(3)).unwrap().collect::<Result<Vec<_>, _>>().unwrap().join("\n");
    assert!(
        video_plan.contains("idx_search_entries_video"),
        "{video_plan}"
    );
    assert!(!video_plan.contains("USE TEMP B-TREE"), "{video_plan}");
    println!("sync_20k plans: tree={tree_plan}; videos={video_plan}");

    // Warm the read cache, then reset only derived works between measured passes.
    LibraryStore::sync_now(&store, "a").unwrap();
    let mut best = std::time::Duration::MAX;
    for run in 0..3 {
        c.execute("DELETE FROM library_works WHERE account_scope='a'", [])
            .unwrap();
        let start = std::time::Instant::now();
        let stats = LibraryStore::sync_now(&store, "a").unwrap();
        let elapsed = start.elapsed();
        println!(
            "sync_20k warm run {}: {elapsed:?} rows_written={}",
            run + 1,
            stats.rows_written
        );
        assert_eq!(stats.discovered, 20_000);
        assert_eq!(stats.added, 20_000);
        best = best.min(elapsed);
    }
    println!("sync_20k best-of-three: {best:?}");
    assert!(best <= budget(Duration::from_secs(2)), "best {best:?}");
}
#[test]
#[ignore = "perf: 20k works"]
fn lib_b15_home_first_page_under_300ms_20k() {
    let (_dir, store) = perf_work_fixture(20_000);
    let p50 = timed_p50(|| {
        let page = LibraryStore::works_page(
            &store,
            "a",
            &FacetFilter::default(),
            WorkSort::Added,
            None,
            20,
        )
        .unwrap();
        assert_eq!(page.0.len(), 20);
        assert_eq!(page.2, Some(20_000));
    });
    println!("home_first_page p50: {p50:?}");
    assert!(
        p50 < budget(Duration::from_millis(240)),
        "p50 {p50:?}; budget 300ms with 20% headroom"
    );
}
#[test]
#[ignore = "perf: 20k works"]
fn lib_b15_filter_under_150ms() {
    let (_dir, store) = perf_work_fixture(20_000);
    let filter = FacetFilter {
        actor_ids: vec![1],
        ..Default::default()
    };
    let p50 = timed_p50(|| {
        let page =
            LibraryStore::works_page(&store, "a", &filter, WorkSort::Added, None, 20).unwrap();
        assert_eq!(page.0.len(), 20);
        assert_eq!(page.2, Some(20_000));
    });
    println!("filter_under_150ms p50: {p50:?}");
    assert!(
        p50 < budget(Duration::from_millis(120)),
        "p50 {p50:?}; budget 150ms with 20% headroom"
    );
}

fn lc86_query(store: &SqliteTransferStore, query: &str) -> Vec<String> {
    let filter = FacetFilter {
        query: Some(query.into()),
        ..Default::default()
    };
    LibraryStore::works_page(store, "a", &filter, WorkSort::Added, None, 20)
        .unwrap()
        .0
        .into_iter()
        .map(|w| w.folder_id)
        .collect()
}

#[test]
fn lc86_r2_number_without_hyphen() {
    let (_dir, store) = fixture();
    assert_eq!(lc86_query(&store, "a1"), ["w1"]);
}
#[test]
fn lc86_r2_two_words_any_order() {
    let (dir, store) = fixture();
    let c = Connection::open(dir.path().join("library.sqlite3")).unwrap();
    c.execute(
        "UPDATE library_works SET title='Blue Sky' WHERE folder_id='w1'",
        [],
    )
    .unwrap();
    assert_eq!(lc86_query(&store, "sky blue"), ["w1"]);
}
#[test]
fn lc86_r2_performer_and_maker() {
    let (_dir, store) = fixture();
    assert_eq!(lc86_query(&store, "actor studio"), ["w1", "w2"]);
}
#[test]
fn lc86_r2_percent_and_underscore_are_plain() {
    let (dir, store) = fixture();
    let c = Connection::open(dir.path().join("library.sqlite3")).unwrap();
    c.execute(
        "UPDATE library_works SET title='100%_real' WHERE folder_id='w1'",
        [],
    )
    .unwrap();
    assert_eq!(lc86_query(&store, "%_"), ["w1"]);
    assert!(lc86_query(&store, "%missing").is_empty());
}
#[test]
fn lc86_r2_folder_name_when_no_title() {
    let (dir, store) = fixture();
    let c = Connection::open(dir.path().join("library.sqlite3")).unwrap();
    c.execute_batch("INSERT INTO search_index_generations(account_scope,generation,state,started_at) VALUES('a',1,'active',1); INSERT INTO search_index_entries(account_scope,generation,entry_id,display_name,folded_name,entry_kind,category) VALUES('a',1,'w1','Secret folder','secret folder','folder','folder'),('a',1,'w2','Secret folder','secret folder','folder','folder'); UPDATE library_works SET title='Other' WHERE folder_id='w2';").unwrap();
    assert_eq!(lc86_query(&store, "secret"), ["w1"]);
}
#[test]
fn lc86_r2_hidden_work_not_found() {
    let (dir, store) = fixture();
    let c = Connection::open(dir.path().join("library.sqlite3")).unwrap();
    c.execute(
        "UPDATE library_works SET visible=0 WHERE folder_id='w1'",
        [],
    )
    .unwrap();
    assert!(lc86_query(&store, "a1").iter().all(|id| id != "w1"));
}
#[test]
fn lc86_r3_counts_and_facets_follow_the_query() {
    let (_dir, store) = fixture();
    let filter = FacetFilter {
        query: Some("a2".into()),
        ..Default::default()
    };
    let page = LibraryStore::works_page(&store, "a", &filter, WorkSort::Added, None, 20).unwrap();
    assert_eq!(page.2, Some(1));
    let actors = LibraryStore::facets(&store, "a", &filter, "actor", None, 20).unwrap();
    assert_eq!(actors.len(), 1);
    assert_eq!(actors[0].entity_id, 1);
    assert_eq!(actors[0].count, 1);
}
#[test]
#[ignore = "perf: LC-86 first page budget"]
fn lc86_r4_20k_works() {
    let (_dir, store) = perf_work_fixture(20_000);
    let elapsed = timed_p50(|| {
        let _ = lc86_query(&store, "actor");
    });
    assert!(elapsed <= budget(Duration::from_millis(150)), "{elapsed:?}");
}
