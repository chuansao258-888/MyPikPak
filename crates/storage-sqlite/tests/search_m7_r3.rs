#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use std::sync::Arc;

use mypikpak_core::search::ports::{IndexedEntry, SearchIndexStore};
use mypikpak_domain::{
    drive::{EntryCategory, EntryKind},
    search::{CoverageCompleteness, CoverageSource, SearchCoverage},
};
use mypikpak_storage_sqlite::{SqliteTransferStore, migrations};
use rusqlite::{Connection, params};

const ACCOUNT: &str = "synthetic-m7-r3";

fn open(dir: &tempfile::TempDir) -> (Arc<SqliteTransferStore>, std::path::PathBuf) {
    let path = dir.path().join("mypikpak.sqlite3");
    let store = Arc::new(SqliteTransferStore::open(&path).expect("store opens"));
    (store, path)
}

fn complete_coverage() -> SearchCoverage {
    SearchCoverage {
        source: CoverageSource::Local,
        completeness: CoverageCompleteness::Complete,
        reason: None,
    }
}

fn entry(
    id: &str,
    parent_id: Option<&str>,
    name: &str,
    modified_at_ms: Option<i64>,
) -> IndexedEntry {
    IndexedEntry {
        width: None,
        height: None,
        entry_id: id.into(),
        parent_id: parent_id.map(str::to_owned),
        display_name: name.into(),
        folded_name: name.chars().flat_map(char::to_lowercase).collect(),
        entry_kind: EntryKind::File,
        category: EntryCategory::Doc,
        size_bytes: Some(128),
        content_hash: None,
        modified_at_ms,
        created_at_ms: modified_at_ms,
        starred: false,
        shared: Some(false),
        uploaded: Some(false),
    }
}

fn folder(
    id: &str,
    parent_id: Option<&str>,
    name: &str,
    modified_at_ms: Option<i64>,
) -> IndexedEntry {
    IndexedEntry {
        entry_kind: EntryKind::Folder,
        category: EntryCategory::Folder,
        size_bytes: None,
        ..entry(id, parent_id, name, modified_at_ms)
    }
}

fn build(store: &Arc<SqliteTransferStore>, entries: &[IndexedEntry]) -> i64 {
    let g = store.begin_generation(ACCOUNT, 1).unwrap();
    for chunk in entries.chunks(500) {
        store.insert_batch(ACCOUNT, g, chunk).unwrap();
    }
    store
        .activate_generation(ACCOUNT, g, complete_coverage(), 1, entries.len() as u64, 2)
        .unwrap();
    g
}

fn collect_all_pages(
    store: &Arc<SqliteTransferStore>,
    generation: i64,
    folded_keyword: &str,
    page_size: u64,
) -> Vec<String> {
    let mut ids = Vec::new();
    let mut after: Option<(i64, String)> = None;
    loop {
        let rows = store
            .query_page(
                ACCOUNT,
                generation,
                folded_keyword,
                None,
                after.as_ref().map(|(t, id)| (*t, id.as_str())),
                page_size,
            )
            .unwrap();
        if rows.is_empty() {
            break;
        }
        let count = rows.len() as u64;
        for r in &rows {
            ids.push(r.entry_id.clone());
        }
        if count < page_size {
            break;
        }
        let last = rows.last().unwrap();
        after = Some((last.modified_at_ms.unwrap_or(-1), last.entry_id.clone()));
    }
    ids
}

#[test]
fn fts_and_scan_paths_match_literals_and_short_keywords_identically() {
    let dir = tempfile::tempdir().unwrap();
    let (store, _path) = open(&dir);
    let entries = vec![
        entry("pct", None, "100%完成", Some(600)),
        entry("und", None, "a_b测试", Some(500)),
        entry("bsl", None, "c\\d归档", Some(400)),
        entry("quo", None, "e\"f笔记", Some(300)),
        entry("zh2", None, "海边日记", Some(200)),
        entry("noise", None, "100x aXb cXd eXf", Some(100)),
    ];
    let g = build(&store, &entries);

    // >= 3 chars: FTS5 trigram candidate path + LIKE verification
    assert_eq!(collect_all_pages(&store, g, "100%", 10), vec!["pct"]);
    assert_eq!(collect_all_pages(&store, g, "a_b", 10), vec!["und"]);
    assert_eq!(collect_all_pages(&store, g, "c\\d", 10), vec!["bsl"]);
    assert_eq!(collect_all_pages(&store, g, "e\"f", 10), vec!["quo"]);
    assert_eq!(collect_all_pages(&store, g, "海边日", 10), vec!["zh2"]);

    // 1 and 2 chars (including Chinese 2-char): covering name-index candidate
    // path, identical results to the ordered scan
    assert_eq!(collect_all_pages(&store, g, "%", 10), vec!["pct"]);
    assert_eq!(collect_all_pages(&store, g, "_", 10), vec!["und"]);
    assert_eq!(collect_all_pages(&store, g, "\\", 10), vec!["bsl"]);
    assert_eq!(collect_all_pages(&store, g, "\"", 10), vec!["quo"]);
    assert_eq!(collect_all_pages(&store, g, "海", 10), vec!["zh2"]);
    assert_eq!(collect_all_pages(&store, g, "海边", 10), vec!["zh2"]);
}

#[test]
fn dense_keyword_falls_back_to_ordered_scan_and_pages_completely() {
    let dir = tempfile::tempdir().unwrap();
    let (store, _path) = open(&dir);
    let total = 5_200usize;
    let entries: Vec<IndexedEntry> = (0..total)
        .map(|i| {
            entry(
                &format!("d{i:04}"),
                None,
                &format!("densekey-{i:04}"),
                Some(i as i64),
            )
        })
        .collect();
    let g = build(&store, &entries);

    let all = collect_all_pages(&store, g, "densekey", 500);
    assert_eq!(all.len(), total);
    assert_eq!(all.first().unwrap(), "d5199");
    assert_eq!(all.last().unwrap(), "d0000");
}

#[test]
fn keyset_paging_has_no_duplicates_or_gaps_across_fts_and_scan() {
    let dir = tempfile::tempdir().unwrap();
    let (store, _path) = open(&dir);
    let entries = vec![
        entry("a", None, "pk_pagekey_1", Some(200)),
        entry("b", None, "pk_pagekey_2", Some(200)),
        entry("c", None, "pk_pagekey_3", Some(200)),
        entry("d", None, "pk_pagekey_4", Some(100)),
        entry("e", None, "pk_pagekey_5", None),
        entry("f", None, "pk_pagekey_6", None),
        entry("g", None, "pk_pagekey_7", Some(300)),
    ];
    let g = build(&store, &entries);
    let expected = vec!["g", "a", "b", "c", "d", "e", "f"];

    // FTS path (>= 3 chars)
    assert_eq!(collect_all_pages(&store, g, "pagekey", 2), expected);
    // Short-keyword candidate path (< 3 chars)
    assert_eq!(collect_all_pages(&store, g, "pk", 2), expected);
}

#[test]
fn explain_query_plan_uses_sort_index_without_temp_btree_on_50k_rows() {
    let mut conn = Connection::open_in_memory().unwrap();
    migrations::apply(&mut conn, migrations::MIGRATIONS).unwrap();
    conn.execute(
        "INSERT INTO search_index_generations(account_scope, generation, state, coverage, started_at)
         VALUES ('acc', 1, 'active', 'complete', 1)",
        [],
    )
    .unwrap();
    {
        let tx = conn.transaction().unwrap();
        let mut stmt = tx
            .prepare(
                "INSERT INTO search_index_entries(account_scope, generation, entry_id,
                   parent_id, display_name, folded_name, entry_kind, category, modified_at)
                 VALUES ('acc', 1, ?1, NULL, ?2, ?2, 'file', 'doc', ?3)",
            )
            .unwrap();
        for i in 0..50_000i64 {
            stmt.execute(params![format!("id-{i:05}"), format!("ab-item-{i:05}"), i])
                .unwrap();
        }
        drop(stmt);
        tx.commit().unwrap();
    }
    conn.execute_batch("ANALYZE;").unwrap();

    for sql in [
        "EXPLAIN QUERY PLAN
         SELECT entry_id, parent_id, display_name, folded_name, entry_kind, category,
                size_bytes, modified_at, starred
         FROM search_index_entries
         WHERE account_scope = 'acc' AND generation = 1
           AND folded_name LIKE '%ab%' ESCAPE '\\'
         ORDER BY COALESCE(modified_at, -1) DESC, entry_id ASC
         LIMIT 50",
        "EXPLAIN QUERY PLAN
         SELECT entry_id, parent_id, display_name, folded_name, entry_kind, category,
                size_bytes, modified_at, starred
         FROM search_index_entries
         WHERE account_scope = 'acc' AND generation = 1
           AND folded_name LIKE '%ab%' ESCAPE '\\'
           AND (COALESCE(modified_at, -1) < 25000
                OR (COALESCE(modified_at, -1) = 25000 AND entry_id > 'id-25000'))
         ORDER BY COALESCE(modified_at, -1) DESC, entry_id ASC
         LIMIT 50",
    ] {
        let details: Vec<String> = conn
            .prepare(sql)
            .unwrap()
            .query_map([], |row| row.get::<_, String>(3))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        let joined = details.join(" | ");
        assert!(
            joined.contains("idx_search_entries_sort"),
            "expected idx_search_entries_sort in query plan, got: {joined}"
        );
        assert!(
            !joined
                .to_ascii_uppercase()
                .contains("TEMP B-TREE FOR ORDER BY"),
            "unexpected temp B-tree for ORDER BY: {joined}"
        );
    }
}

#[test]
fn upsert_and_retired_generations_keep_fts_consistent_and_pass_integrity_check() {
    let dir = tempfile::tempdir().unwrap();
    let (store, path) = open(&dir);

    // G1: insert then upsert-rename before activating.
    let g1 = store.begin_generation(ACCOUNT, 1).unwrap();
    store
        .insert_batch(ACCOUNT, g1, &[entry("e1", None, "oldalpha_name", Some(10))])
        .unwrap();
    store
        .insert_batch(ACCOUNT, g1, &[entry("e1", None, "newbeta_name", Some(20))])
        .unwrap();
    store
        .activate_generation(ACCOUNT, g1, complete_coverage(), 1, 1, 2)
        .unwrap();

    assert!(
        store
            .query_page(ACCOUNT, g1, "oldalpha", None, None, 10)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        store
            .query_page(ACCOUNT, g1, "newbeta", None, None, 10)
            .unwrap()[0]
            .entry_id,
        "e1"
    );

    // G2 retires G1; G3 fails. Neither G1 nor G3 may leave FTS rows behind.
    let g2 = store.begin_generation(ACCOUNT, 3).unwrap();
    store
        .insert_batch(ACCOUNT, g2, &[entry("e2", None, "gamma_only", Some(30))])
        .unwrap();
    store
        .activate_generation(ACCOUNT, g2, complete_coverage(), 1, 1, 4)
        .unwrap();

    let g3 = store.begin_generation(ACCOUNT, 5).unwrap();
    store
        .insert_batch(ACCOUNT, g3, &[entry("e3", None, "failed_delta", Some(40))])
        .unwrap();
    store.fail_generation(ACCOUNT, g3, "cancelled", 6).unwrap();

    let conn = Connection::open(&path).unwrap();
    conn.execute(
        "INSERT INTO search_index_fts(search_index_fts) VALUES('integrity-check')",
        [],
    )
    .expect("FTS5 integrity-check must pass");

    let fts_matches = |term: &str| -> i64 {
        conn.query_row(
            "SELECT COUNT(*) FROM search_index_fts WHERE search_index_fts MATCH ?1",
            params![format!("\"{term}\"")],
            |row| row.get(0),
        )
        .unwrap()
    };
    // The worker purges a retired generation in the background, chunk by chunk.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while fts_matches("newbeta") + fts_matches("failed_delta") > 0
        && std::time::Instant::now() < deadline
    {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(fts_matches("oldalpha"), 0);
    assert_eq!(fts_matches("newbeta"), 0);
    assert_eq!(fts_matches("failed_delta"), 0);
    assert_eq!(fts_matches("gamma_only"), 1);
}

#[test]
fn location_label_walk_handles_nested_moved_broken_and_cycle_chains() {
    let dir = tempfile::tempdir().unwrap();
    let (store, _path) = open(&dir);

    let mut entries = vec![
        folder("f1", None, "工作", Some(100)),
        folder("f2", Some("f1"), "项目", Some(100)),
        folder("f3", None, "归档", Some(100)),
        entry("nested_file", Some("f2"), "target_nested", Some(90)),
        entry(
            "broken_direct",
            Some("missing_parent"),
            "target_broken_direct",
            Some(80),
        ),
        folder("broken_mid", Some("missing_parent"), "孤立目录", Some(80)),
        entry(
            "broken_child",
            Some("broken_mid"),
            "target_broken_child",
            Some(70),
        ),
        folder("cyc_a", Some("cyc_b"), "环A", Some(60)),
        folder("cyc_b", Some("cyc_a"), "环B", Some(60)),
        entry("cyc_file", Some("cyc_a"), "target_cycle", Some(50)),
    ];

    // 70-level deep chain to verify the 64-hop depth cap.
    let mut prev: Option<String> = None;
    for i in 0..70 {
        let id = format!("deep_{i:02}");
        entries.push(folder(&id, prev.as_deref(), &format!("L{i:02}"), Some(40)));
        prev = Some(id);
    }
    entries.push(entry("deep_file", prev.as_deref(), "target_deep", Some(30)));

    let g = store.begin_generation(ACCOUNT, 1).unwrap();
    for chunk in entries.chunks(500) {
        store.insert_batch(ACCOUNT, g, chunk).unwrap();
    }

    let label_of = |generation: i64, kw: &str| -> String {
        store
            .query_page(ACCOUNT, generation, kw, None, None, 5)
            .unwrap()
            .into_iter()
            .next()
            .unwrap()
            .location_label
    };

    // Move f2 from f1 to f3 before activating (simulating upsert without touching nested_file).
    store
        .activate_generation(ACCOUNT, g, complete_coverage(), 1, entries.len() as u64, 2)
        .unwrap();
    assert_eq!(label_of(g, "target_nested"), "全部文件/工作/项目");
    assert_eq!(
        store
            .query_page(ACCOUNT, g, "target_nested", None, None, 5)
            .unwrap()[0]
            .ancestor_ids,
        ["f1", "f2"]
    );
    assert_eq!(label_of(g, "target_broken_direct"), "全部文件");
    assert_eq!(
        store
            .query_page(ACCOUNT, g, "target_broken_direct", None, None, 5)
            .unwrap()[0]
            .ancestor_ids,
        ["missing_parent"]
    );
    assert_eq!(label_of(g, "target_broken_child"), "全部文件/孤立目录");

    let cyc_label = label_of(g, "target_cycle");
    assert!(
        cyc_label.starts_with("全部文件/"),
        "cycle label: {cyc_label}"
    );

    let deep_label = label_of(g, "target_deep");
    let depth = deep_label.split('/').count() - 1;
    assert_eq!(depth, 64, "depth cap must limit walk to 64 hops");

    // Verify moved folder in a new generation updates child's label without touching child.
    let g2 = store.begin_generation(ACCOUNT, 3).unwrap();
    let mut moved_entries = entries.clone();
    moved_entries[1] = folder("f2", Some("f3"), "项目", Some(100));
    for chunk in moved_entries.chunks(500) {
        store.insert_batch(ACCOUNT, g2, chunk).unwrap();
    }
    store
        .activate_generation(
            ACCOUNT,
            g2,
            complete_coverage(),
            1,
            moved_entries.len() as u64,
            4,
        )
        .unwrap();
    assert_eq!(label_of(g2, "target_nested"), "全部文件/归档/项目");
}

#[test]
fn activate_with_sync_replays_patches_and_advances_watermark_with_fts_integrity() {
    use mypikpak_core::search::IndexPatch;

    let dir = tempfile::tempdir().unwrap();
    let (store, path) = open(&dir);

    let g = store.begin_generation(ACCOUNT, 10).unwrap();
    store
        .insert_batch(
            ACCOUNT,
            g,
            &[
                entry("e1", None, "alpha_before", Some(100)),
                entry("e2", None, "beta_delete", Some(200)),
            ],
        )
        .unwrap();

    // Replay patches inside activation transaction (double write during build).
    let replay = vec![
        IndexPatch::Rename {
            entry_id: "e1".into(),
            display_name: "alpha_after".into(),
            folded_name: "alpha_after".into(),
            modified_at_ms: Some(150),
        },
        IndexPatch::Delete("e2".into()),
        IndexPatch::Upsert(entry("e3", None, "gamma_during_build", Some(300))),
    ];
    store
        .activate_generation_with_sync(
            ACCOUNT,
            g,
            complete_coverage(),
            1,
            2,
            20,
            Some("sync-100"),
            20,
            &replay,
        )
        .unwrap();

    let active = store.status(ACCOUNT).unwrap().active.unwrap();
    assert_eq!(active.sync_time.as_deref(), Some("sync-100"));
    assert_eq!(active.last_full_build_at_ms, Some(20));
    assert!(
        store
            .query_page(ACCOUNT, g, "alpha_before", None, None, 10)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        store
            .query_page(ACCOUNT, g, "alpha_after", None, None, 10)
            .unwrap()
            .len(),
        1
    );
    assert!(
        store
            .query_page(ACCOUNT, g, "beta_delete", None, None, 10)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        store
            .query_page(ACCOUNT, g, "gamma_during_build", None, None, 10)
            .unwrap()
            .len(),
        1
    );

    // Active patches + watermark advance in one transaction.
    assert!(
        store
            .apply_active_patches(
                ACCOUNT,
                &[IndexPatch::SetStarred {
                    entry_id: "e1".into(),
                    starred: true,
                }],
                Some("sync-200"),
            )
            .unwrap()
            .applied
    );
    assert_eq!(
        store
            .status(ACCOUNT)
            .unwrap()
            .active
            .unwrap()
            .sync_time
            .as_deref(),
        Some("sync-200")
    );
    assert_eq!(
        store
            .query_page(
                ACCOUNT,
                g,
                "alpha_after",
                Some(mypikpak_domain::search::SearchFilter::Starred),
                None,
                10
            )
            .unwrap()
            .len(),
        1
    );

    let conn = Connection::open(&path).unwrap();
    conn.execute(
        "INSERT INTO search_index_fts(search_index_fts) VALUES('integrity-check')",
        [],
    )
    .expect("FTS5 integrity-check after incremental patches");
}
