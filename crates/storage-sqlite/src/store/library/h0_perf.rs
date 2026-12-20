//! H0 lane H-C ignored perf proofs (L09, L10, L27, L28) on a 1 M-row search
//! index with 20 k works (two roots), 5 k entities and 100 k entity links.
//! Run: `cargo test -p mypikpak-storage-sqlite --lib h0_ -- --ignored --nocapture`
#![cfg(test)]

use std::time::{Duration, Instant};

use crate::store::budget_support::budget;
use rusqlite::{Connection, params};
use tempfile::TempDir;

use crate::store::SqliteTransferStore;
use mypikpak_core::library::LibraryStore;
use mypikpak_domain::library::{EntitySort, FacetFilter, WorkSort, WorkState};

const WORK_COUNT: i64 = 20_000;
/// Patch-load contrast: works under the patched root vs the whole table.
const ROOT_A_WORKS: i64 = 200;
const HIDDEN_COUNT: i64 = 2_000;
const ENTITIES_PER_KIND: i64 = 1_000;

struct PerfFixture {
    _dir: TempDir,
    store: SqliteTransferStore,
    conn: Connection,
}

fn build() -> PerfFixture {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.sqlite3");
    let store = SqliteTransferStore::open(&path).unwrap();
    let conn = Connection::open(&path).unwrap();
    conn.execute(
        "INSERT INTO search_index_generations(account_scope,generation,state,coverage,started_at) VALUES('a',1,'active','complete',1)",
        [],
    )
    .unwrap();
    conn.execute_batch(
        "INSERT INTO library_roots(account_scope,root_id,content_kind,added_at) VALUES('a','root-a','jav',1),('a','root-b','jav',1)",
    )
    .unwrap();
    let tx = conn.unchecked_transaction().unwrap();
    seed_index(&tx);
    seed_works(&tx);
    seed_entities(&tx);
    seed_links(&tx);
    tx.commit().unwrap();
    conn.execute_batch("ANALYZE").unwrap();
    PerfFixture {
        _dir: dir,
        store,
        conn,
    }
}

fn root_of(i: i64) -> &'static str {
    if i < ROOT_A_WORKS { "root-a" } else { "root-b" }
}

fn folder_id(i: i64) -> String {
    format!("work-{i:05}")
}

fn seed_index(tx: &rusqlite::Transaction<'_>) {
    let mut entry = tx
        .prepare("INSERT INTO search_index_entries(account_scope,generation,entry_id,parent_id,display_name,folded_name,entry_kind,category) VALUES('a',1,?1,?2,?3,lower(?3),?4,?5)")
        .unwrap();
    let mut coverage = tx
        .prepare("INSERT INTO search_folder_coverage(account_scope,generation,parent_id,complete) VALUES('a',1,?1,1)")
        .unwrap();
    for root in ["root-a", "root-b"] {
        entry
            .execute(params![
                root,
                Option::<String>::None,
                root,
                "folder",
                "folder"
            ])
            .unwrap();
        coverage.execute([root]).unwrap();
    }
    for i in 0..WORK_COUNT {
        let folder = folder_id(i);
        entry
            .execute(params![folder, root_of(i), folder, "folder", "folder"])
            .unwrap();
        coverage.execute([folder_id(i)]).unwrap();
        entry
            .execute(params![
                format!("{folder}-v"),
                folder,
                format!("ABP-{i:05}.mp4"),
                "file",
                "video"
            ])
            .unwrap();
        entry
            .execute(params![
                format!("{folder}-s"),
                folder,
                format!("ABP-{i:05}.srt"),
                "file",
                "other"
            ])
            .unwrap();
    }
    for i in 0..940_001_i64 {
        entry
            .execute(params![
                format!("noise-{i:07}"),
                "outside",
                format!("document-{i:07}.txt"),
                "file",
                "doc"
            ])
            .unwrap();
    }
}

fn seed_works(tx: &rusqlite::Transaction<'_>) {
    let mut work = tx
        .prepare("INSERT INTO library_works(account_scope,folder_id,root_id,state,visible,last_parent_id,code,discovered_at,updated_at) VALUES('a',?1,?2,?3,?4,?5,?6,?7,1)")
        .unwrap();
    for i in 0..WORK_COUNT {
        let state = if i % 10 == 0 {
            "failed"
        } else if i % 10 == 1 {
            "unscraped"
        } else {
            "scraped"
        };
        work.execute(params![
            folder_id(i),
            root_of(i),
            state,
            true,
            root_of(i),
            format!("ABP-{i:05}"),
            i
        ])
        .unwrap();
    }
    for i in 0..HIDDEN_COUNT {
        work.execute(params![
            format!("hidden-{i:04}"),
            "root-b",
            "outside",
            false,
            "outside",
            format!("HID-{i:04}"),
            WORK_COUNT + i
        ])
        .unwrap();
    }
}

fn entity_id(kind: &str, i: i64) -> i64 {
    let base = match kind {
        "actor" => 1,
        "series" => 1_000_001,
        "studio" => 2_000_001,
        "label" => 3_000_001,
        _ => 4_000_001,
    };
    base + i
}

fn seed_entities(tx: &rusqlite::Transaction<'_>) {
    let mut entity = tx
        .prepare("INSERT INTO library_entities(entity_id,account_scope,kind,name,folded_name) VALUES(?1,'a',?2,?3,lower(?3))")
        .unwrap();
    for kind in ["actor", "series", "studio", "label", "tag"] {
        for i in 0..ENTITIES_PER_KIND {
            entity
                .execute(params![entity_id(kind, i), kind, format!("{kind} {i:04}")])
                .unwrap();
        }
    }
}

fn seed_links(tx: &rusqlite::Transaction<'_>) {
    let mut link = tx
        .prepare("INSERT INTO library_work_entities(account_scope,folder_id,entity_id,kind,ord) VALUES('a',?1,?2,?3,?4)")
        .unwrap();
    for i in 0..WORK_COUNT {
        for (ord, kind) in ["actor", "series", "studio", "label", "tag"]
            .iter()
            .enumerate()
        {
            link.execute(params![
                folder_id(i),
                entity_id(kind, i % ENTITIES_PER_KIND),
                kind,
                ord as i64
            ])
            .unwrap();
        }
    }
}

fn best_of_three(mut call: impl FnMut()) -> Duration {
    let mut best = Duration::MAX;
    for _ in 0..3 {
        let start = Instant::now();
        call();
        best = best.min(start.elapsed());
    }
    best
}

fn plan(conn: &Connection, sql: &str, args: &[&dyn rusqlite::ToSql]) -> String {
    conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
        .unwrap()
        .query_map(args, |row| row.get::<_, String>(3))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap()
        .join(" | ")
}

fn failed_filter() -> FacetFilter {
    FacetFilter {
        state: Some(WorkState::Failed),
        ..FacetFilter::default()
    }
}

/// L09: only the first page counts, and the state count is index-backed.
#[test]
#[ignore = "perf: 1M-row index, 20k works"]
fn h0_l09_works_page_perf_1m() {
    let f = build();
    let filter = failed_filter();
    let (where_sql, count_values) = super::works::filtered_where("a", &filter, 1, None);
    let count_args: Vec<&dyn rusqlite::ToSql> = count_values
        .iter()
        .map(|value| value as &dyn rusqlite::ToSql)
        .collect();
    let count_sql = format!("SELECT count(*) FROM library_works AS w WHERE {where_sql}");
    let failed = WORK_COUNT / 10;
    f.conn
        .execute_batch("DROP INDEX idx_library_works_state")
        .unwrap();
    f.conn.execute_batch("ANALYZE").unwrap();
    let before_plan = plan(&f.conn, &count_sql, count_args.as_slice());
    let before = best_of_three(|| {
        let n: i64 = f
            .conn
            .query_row(
                &count_sql,
                rusqlite::params_from_iter(count_values.iter()),
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(n, failed);
    });
    f.conn
        .execute_batch(
            "CREATE INDEX idx_library_works_state ON library_works(account_scope, visible, state)",
        )
        .unwrap();
    f.conn.execute_batch("ANALYZE").unwrap();
    let after_plan = plan(&f.conn, &count_sql, count_args.as_slice());
    let after = best_of_three(|| {
        let _: i64 = f
            .conn
            .query_row(
                &count_sql,
                rusqlite::params_from_iter(count_values.iter()),
                |row| row.get(0),
            )
            .unwrap();
    });
    println!("L09 count(state=failed) plan before: {before_plan}");
    println!("L09 count(state=failed) plan after:  {after_plan}");
    println!("L09 count best-of-three before: {before:?}; after: {after:?}");
    assert!(
        !before_plan.contains("idx_library_works_state"),
        "{before_plan}"
    );
    assert!(
        after_plan.contains("idx_library_works_state"),
        "{after_plan}"
    );

    let first = best_of_three(|| {
        let (works, next, total) =
            LibraryStore::works_page(&f.store, "a", &filter, WorkSort::Added, None, 20).unwrap();
        assert_eq!(works.len(), 20);
        assert_eq!(total, Some(failed as u64));
        assert!(next.is_some());
    });
    let cursor_page = best_of_three(|| {
        let (_, cursor, _) =
            LibraryStore::works_page(&f.store, "a", &filter, WorkSort::Added, None, 20).unwrap();
        let (works, _, total) = LibraryStore::works_page(
            &f.store,
            "a",
            &filter,
            WorkSort::Added,
            cursor.as_deref(),
            20,
        )
        .unwrap();
        assert_eq!(works.len(), 20);
        assert_eq!(total, None, "later pages must not count");
    });
    println!("L09 works first page best-of-three: {first:?}");
    println!("L09 works cursor page best-of-three: {cursor_page:?}");
    assert!(
        first <= budget(Duration::from_millis(300)),
        "STU-B01 first page {first:?}"
    );
    assert!(
        cursor_page <= budget(Duration::from_millis(300)),
        "{cursor_page:?}"
    );
}

/// L10: a patch sync loads only the works in the patched subtree.
#[test]
#[ignore = "perf: 1M-row index, 20k works"]
fn h0_l10_patch_sync_perf_1m() {
    let f = build();
    LibraryStore::sync_now(&f.store, "a").unwrap();
    let table_rows: i64 = f
        .conn
        .query_row("SELECT count(*) FROM library_works", [], |row| row.get(0))
        .unwrap();
    assert_eq!(table_rows, WORK_COUNT + HIDDEN_COUNT);
    let columns = "folder_id,root_id,state,visible,code,manual_code,title,release_date,discovered_at,last_parent_id,(nfo_entry_id IS NOT NULL),(scraped_at IS NOT NULL OR source IS NOT NULL)";
    f.conn
        .execute_batch("DROP INDEX idx_library_works_parent; DROP INDEX idx_library_works_state")
        .unwrap();
    f.conn.execute_batch("ANALYZE").unwrap();
    let before_sql = format!("SELECT {columns} FROM library_works WHERE account_scope=?1");
    let before_plan = plan(&f.conn, &before_sql, &[&"a"]);
    let before = best_of_three(|| {
        let mut stmt = f.conn.prepare(&before_sql).unwrap();
        let n = stmt.query_map(["a"], |_| Ok(())).unwrap().count();
        assert_eq!(n, (WORK_COUNT + HIDDEN_COUNT) as usize);
    });
    f.conn
        .execute_batch(
            "CREATE INDEX idx_library_works_state ON library_works(account_scope, visible, state); CREATE INDEX idx_library_works_parent ON library_works(account_scope, last_parent_id)",
        )
        .unwrap();
    f.conn.execute_batch("ANALYZE").unwrap();
    let ids = vec![folder_id(0), folder_id(50), folder_id(120)];
    let mut targets: Vec<String> = super::discover::affected_targets(&f.conn, "a", 1, &ids)
        .unwrap()
        .into_iter()
        .collect();
    targets.sort();
    let scoped_sql = format!(
        "SELECT {columns} FROM library_works WHERE account_scope=?1 AND folder_id IN ({})",
        vec!["?"; targets.len()].join(",")
    );
    let mut scoped_args: Vec<&dyn rusqlite::ToSql> = vec![&"a"];
    for id in &targets {
        scoped_args.push(id);
    }
    let scoped_plan = plan(&f.conn, &scoped_sql, scoped_args.as_slice());
    let after = best_of_three(|| {
        let rows = super::works::read_existing(&f.conn, "a", Some(&targets)).unwrap();
        assert_eq!(rows.len(), ROOT_A_WORKS as usize);
    });
    let patch = best_of_three(|| {
        let stats = LibraryStore::sync_parents(&f.store, "a", &ids).unwrap();
        assert_eq!(stats.discovered, ROOT_A_WORKS as u64);
    });
    println!("L10 full-table plan before: {before_plan}");
    println!("L10 scoped plan after:      {scoped_plan}");
    println!("L10 full-table load best-of-three before: {before:?}; scoped after: {after:?}");
    println!("L10 patch sync (3 parents) best-of-three: {patch:?}");
    assert!(
        before_plan.contains("SCAN library_works")
            || before_plan.contains("SEARCH library_works USING INDEX"),
        "the full load walks the whole account partition: {before_plan}"
    );
    assert!(
        scoped_plan.contains("PRIMARY KEY") && scoped_plan.contains("folder_id=?"),
        "the scoped load is a key lookup per affected work: {scoped_plan}"
    );
    assert!(
        patch <= budget(Duration::from_millis(300)),
        "patch sync {patch:?}"
    );
}

/// L27: with a filter the facet query drives from the filtered works and drops DISTINCT.
#[test]
#[ignore = "perf: 1M-row index, 20k works"]
fn h0_l27_facets_perf_1m() {
    let f = build();
    let series_id = entity_id("series", 42);
    let selective = FacetFilter {
        series_id: Some(series_id),
        ..FacetFilter::default()
    };
    let (sql, values) = super::facets::facet_query("a", &selective, "actor", None, 20, 1);
    let args: Vec<&dyn rusqlite::ToSql> =
        values.iter().map(|v| v as &dyn rusqlite::ToSql).collect();
    let selective_plan = plan(&f.conn, &sql, args.as_slice());
    assert!(!sql.contains("DISTINCT"), "{sql}");
    assert!(
        selective_plan
            .split(" | ")
            .next()
            .unwrap_or("")
            .contains("library_works"),
        "{selective_plan}"
    );

    // State facets: the old shape enumerates every tag and its links first.
    let filter = failed_filter();
    let old_sql = "SELECT e.entity_id,e.name,count(DISTINCT w.folder_id),e.avatar_entry_id FROM library_entities AS e CROSS JOIN library_work_entities AS we INDEXED BY idx_library_we_entity CROSS JOIN library_works AS w WHERE e.account_scope='a' AND e.kind='tag' AND we.account_scope=e.account_scope AND we.entity_id=e.entity_id AND +we.kind=e.kind AND w.account_scope=we.account_scope AND w.folder_id=we.folder_id AND w.account_scope='a' AND w.visible=1 AND w.state='failed' AND (NULL IS NULL OR e.folded_name LIKE NULL ESCAPE '\') GROUP BY e.entity_id ORDER BY count(DISTINCT w.folder_id) DESC,e.name COLLATE NOCASE,e.entity_id LIMIT 20";
    let (sql, values) = super::facets::facet_query("a", &filter, "tag", None, 20, 1);
    let args: Vec<&dyn rusqlite::ToSql> =
        values.iter().map(|v| v as &dyn rusqlite::ToSql).collect();
    let after_plan = plan(&f.conn, &sql, args.as_slice());
    let before_plan = plan(&f.conn, old_sql, &[]);
    let before = best_of_three(|| {
        let n: i64 = f
            .conn
            .query_row(&format!("SELECT count(*) FROM ({old_sql})"), [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(n, 20);
    });
    let after = best_of_three(|| {
        let facets = LibraryStore::facets(&f.store, "a", &filter, "tag", None, 20).unwrap();
        assert_eq!(facets.len(), 20);
    });
    let unfiltered = best_of_three(|| {
        LibraryStore::facets(&f.store, "a", &FacetFilter::default(), "series", None, 20).unwrap();
    });
    println!("L27 old plan (e->we->w, DISTINCT): {before_plan}");
    println!("L27 filtered plan after (w->we->e): {after_plan}");
    println!("L27 selective series filter plan (w driven): {selective_plan}");
    println!(
        "L27 state=tag facets best-of-three before: {before:?}; after: {after:?}; unfiltered series facets: {unfiltered:?}"
    );
    assert!(!sql.contains("DISTINCT"), "{sql}");
    let first_step = after_plan.split(" | ").next().unwrap_or("");
    assert!(first_step.contains("library_works"), "{after_plan}");
    assert!(after <= budget(Duration::from_millis(300)), "{after:?}");
}

/// L28: entity pages read `work_count`; only the first page counts.
#[test]
#[ignore = "perf: 1M-row index, 20k works"]
fn h0_l28_entities_page_perf_1m() {
    let f = build();
    let old_page = "SELECT e.entity_id,e.name,e.avatar_entry_id,count(we.folder_id) AS cnt FROM library_entities AS e CROSS JOIN library_work_entities AS we INDEXED BY idx_library_we_kind WHERE e.account_scope='a' AND e.kind='actor' AND we.account_scope=e.account_scope AND we.entity_id=e.entity_id AND we.kind=e.kind GROUP BY e.entity_id HAVING count(we.folder_id)>0 ORDER BY cnt DESC,e.name COLLATE NOCASE,e.entity_id LIMIT 200";
    let old_count = "SELECT count(*) FROM (SELECT we.entity_id FROM library_work_entities AS we INDEXED BY idx_library_we_kind JOIN library_entities AS e ON e.account_scope=we.account_scope AND e.entity_id=we.entity_id AND e.kind=we.kind WHERE we.account_scope='a' AND we.kind='actor' GROUP BY we.entity_id)";
    let before_plan = plan(&f.conn, old_page, &[]);
    let before_count = best_of_three(|| {
        let n: i64 = f.conn.query_row(old_count, [], |row| row.get(0)).unwrap();
        assert_eq!(n, ENTITIES_PER_KIND);
    });
    let sql = super::entity_pages::entities_query(EntitySort::Count, false);
    let after_args: Vec<&dyn rusqlite::ToSql> = vec![
        &"a",
        &"actor",
        &rusqlite::types::Value::Null,
        &rusqlite::types::Value::Null,
        &200_i64,
    ];
    let after_plan = plan(&f.conn, &sql, after_args.as_slice());
    let before_page = best_of_three(|| {
        let n: i64 = f
            .conn
            .query_row(&format!("SELECT count(*) FROM ({old_page})"), [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(n, 200);
    });
    let first = best_of_three(|| {
        let page =
            LibraryStore::entities_page(&f.store, "a", "actor", EntitySort::Count, None, None, 200)
                .unwrap();
        assert_eq!(page.items.len(), 200);
        assert_eq!(page.total, Some(ENTITIES_PER_KIND as u64));
    });
    let later = best_of_three(|| {
        let page =
            LibraryStore::entities_page(&f.store, "a", "actor", EntitySort::Count, None, None, 200)
                .unwrap();
        let cursor = page.next_cursor.expect("second page exists");
        let page = LibraryStore::entities_page(
            &f.store,
            "a",
            "actor",
            EntitySort::Count,
            Some(&cursor),
            None,
            200,
        )
        .unwrap();
        assert_eq!(page.items.len(), 200);
        assert_eq!(page.total, None, "later pages must not count");
    });
    println!("L28 old page plan (aggregate): {before_plan}");
    println!("L28 new page plan (work_count): {after_plan}");
    println!("L28 old aggregate count best-of-three: {before_count:?}");
    println!(
        "L28 aggregate page best-of-three before: {before_page:?}; work_count first page: {first:?}; cursor page: {later:?}"
    );
    assert!(before_plan.contains("idx_library_we_kind"), "{before_plan}");
    assert!(
        after_plan.contains("idx_library_entities_count"),
        "{after_plan}"
    );
    assert!(
        !after_plan.contains("library_work_entities"),
        "{after_plan}"
    );
    assert!(
        first <= budget(Duration::from_millis(300)),
        "STU-B01 first page {first:?}"
    );
}
