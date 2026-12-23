#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod common;

use std::{
    collections::HashSet,
    fs,
    sync::Arc,
    time::{Duration, Instant},
};

#[path = "../../core/tests/support/budget.rs"]
mod budget_support;

use budget_support::budget;

use common::search::{A, build, coverage, open, row};
use mypikpak_core::search::{
    NameCheckItem, escape_like_pattern, fold_name,
    ports::{IndexedEntry, SearchIndexStore},
};
use mypikpak_domain::{
    drive::{EntryCategory, EntryKind},
    search::SearchFilter,
};
use mypikpak_storage_sqlite::SqliteTransferStore;
use rusqlite::{Connection, params};

fn filter_sql(filter: Option<SearchFilter>) -> &'static str {
    match filter {
        None => "",
        Some(SearchFilter::Starred) => " AND starred = 1",
        Some(SearchFilter::Audio) => " AND category = 'audio'",
        Some(SearchFilter::Image) => " AND category = 'image'",
        Some(SearchFilter::Video) => " AND category = 'video'",
        Some(SearchFilter::Folder) => " AND entry_kind = 'folder'",
        Some(SearchFilter::Shared) => " AND shared = 1",
        Some(SearchFilter::Uploaded) => " AND uploaded = 1",
    }
}

/// Reference implementation of the pre-F14 path: `folded_name LIKE '%kw%'`
/// with the same ordering, filters, keyset cursor and limit as `query_page`.
fn like_page(
    conn: &Connection,
    account: &str,
    generation: i64,
    keyword: &str,
    filter: Option<SearchFilter>,
    after: Option<(i64, &str)>,
    limit: i64,
) -> Vec<String> {
    let (after_sql, limit_param) = if after.is_some() {
        (
            " AND COALESCE(modified_at, -1) <= ?4 AND (COALESCE(modified_at, -1) < ?4 OR (COALESCE(modified_at, -1) = ?4 AND entry_id > ?5))",
            "?6",
        )
    } else {
        ("", "?4")
    };
    let filter_clause = filter_sql(filter);
    let sql = format!(
        "SELECT entry_id FROM search_index_entries
         WHERE account_scope = ?1 AND generation = ?2
           AND folded_name LIKE '%' || ?3 || '%' ESCAPE '\\'
           {filter_clause}{after_sql}
         ORDER BY COALESCE(modified_at, -1) DESC, entry_id ASC
         LIMIT {limit_param}"
    );
    let pattern = escape_like_pattern(keyword);
    let mut statement = conn.prepare(&sql).unwrap();
    let rows = match after {
        Some((time, id)) => statement
            .query_map(
                params![account, generation, pattern, time, id, limit],
                row_id,
            )
            .unwrap(),
        None => statement
            .query_map(params![account, generation, pattern, limit], row_id)
            .unwrap(),
    };
    rows.collect::<Result<Vec<_>, _>>().unwrap()
}

fn row_id(row: &rusqlite::Row<'_>) -> rusqlite::Result<String> {
    row.get::<_, String>(0)
}

fn store_ids(
    store: &Arc<SqliteTransferStore>,
    account: &str,
    generation: i64,
    keyword: &str,
) -> Vec<String> {
    store
        .query_page(account, generation, keyword, None, None, 300)
        .unwrap()
        .into_iter()
        .map(|row| row.entry_id)
        .collect()
}

fn fixture_names(count: usize) -> Vec<String> {
    const CJK: [char; 8] = ['文', '件', '测', '试', '海', '边', '图', '片'];
    const ASCII: [char; 11] = ['a', 'b', 'c', 'X', 'Y', 'Z', '7', '%', '_', '\\', '-'];
    let mut names = vec![
        "a".to_string(),
        "中文".to_string(),
        "aaa".to_string(),
        "的的的".to_string(),
        "100%完成_照片\\档".to_string(),
        "Coastal-ROUTES".to_string(),
        "İstanbul".to_string(),
    ];
    let mut value = 20251128u32;
    for _ in 0..count {
        value = value.wrapping_mul(1664525).wrapping_add(1013904223);
        let length = 3 + (value >> 16) as usize % 18;
        let mut name = String::new();
        for _ in 0..length {
            value = value.wrapping_mul(1664525).wrapping_add(1013904223);
            let pick = ((value >> 8) as usize) % (CJK.len() + ASCII.len());
            name.push(if pick < CJK.len() {
                CJK[pick]
            } else {
                ASCII[pick - CJK.len()]
            });
        }
        if name.chars().count() < 3 {
            name.push_str("报告");
        }
        names.push(name);
    }
    names
}

fn probe_keywords(names: &[String]) -> Vec<String> {
    let mut probes: Vec<String> = [
        "文", "件", "海", "a", "Z", "7", "%", "_", "\\", "-", "的", "c", "q", "İ", "Co", "is",
        "ab", "a_", "%_", "海边", "文文", "zq", "\\c", "cc",
    ]
    .iter()
    .map(|keyword| keyword.to_string())
    .collect();
    let mut seen: HashSet<(char, char)> = HashSet::new();
    let mut extras = 0usize;
    'outer: for name in names {
        let chars: Vec<char> = fold_name(name).chars().collect();
        for pair in chars.windows(2) {
            if seen.insert((pair[0], pair[1])) {
                probes.push(pair.iter().collect());
                extras += 1;
                if extras == 40 {
                    break 'outer;
                }
            }
        }
    }
    probes
}

#[test]
fn one_and_two_char_queries_match_the_like_path() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    let names = fixture_names(2000);
    let entries: Vec<IndexedEntry> = names
        .iter()
        .enumerate()
        .map(|(index, name)| {
            let mut entry = row(
                &format!("e{index:04}"),
                name,
                Some(1_000_000 - (index as i64 * 37) % 500_000),
            );
            if index % 25 == 0 {
                entry.starred = true;
            }
            if index % 31 == 0 {
                entry.entry_kind = EntryKind::Folder;
                entry.category = EntryCategory::Folder;
            }
            entry
        })
        .collect();
    let generation = build(&store, A, &entries);
    let conn = Connection::open(dir.path().join("mypikpak.sqlite3")).unwrap();

    for keyword in probe_keywords(&names) {
        let got = store_ids(&store, A, generation, &keyword);
        let want = like_page(&conn, A, generation, &keyword, None, None, 300);
        assert_eq!(got, want, "keyword {keyword:?} diverges from the LIKE path");
    }

    // Keyset paging through a 1-char CJK keyword matches the paged LIKE scan.
    let mut after: Option<(i64, String)> = None;
    let mut seen_ids: Vec<String> = Vec::new();
    for page in 0..4 {
        let rows = store
            .query_page(
                A,
                generation,
                "文",
                None,
                after.as_ref().map(|(time, id)| (*time, id.as_str())),
                7,
            )
            .unwrap();
        let want = like_page(
            &conn,
            A,
            generation,
            "文",
            None,
            after.as_ref().map(|(time, id)| (*time, id.as_str())),
            7,
        );
        let got: Vec<String> = rows.iter().map(|row| row.entry_id.clone()).collect();
        assert_eq!(got, want, "page {page} of keyword \"文\" diverges");
        let tail = rows.last().expect("non-empty page");
        after = Some((tail.modified_at_ms.unwrap(), tail.entry_id.clone()));
        seen_ids.extend(got);
    }
    let unique: HashSet<String> = seen_ids.iter().cloned().collect();
    assert_eq!(unique.len(), seen_ids.len(), "keyset paging repeated a row");

    // Filters behave identically through the candidate restriction.
    for filter in [SearchFilter::Starred, SearchFilter::Folder] {
        for keyword in ["文", "a"] {
            let got: Vec<String> = store
                .query_page(A, generation, keyword, Some(filter), None, 300)
                .unwrap()
                .into_iter()
                .map(|row| row.entry_id)
                .collect();
            let want = like_page(&conn, A, generation, keyword, Some(filter), None, 300);
            assert_eq!(got, want, "filter {filter:?} keyword {keyword:?} diverges");
        }
    }
}

#[test]
fn like_metacharacters_match_literally() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    let entries = vec![
        row("pct", "100%完成", Some(5)),
        row("und", "a_b测试", Some(4)),
        row("bsl", "c\\d归档", Some(3)),
        row("plain", "abc笔记", Some(2)),
    ];
    let generation = build(&store, A, &entries);

    assert_eq!(store_ids(&store, A, generation, "%"), ["pct"]);
    assert_eq!(store_ids(&store, A, generation, "_"), ["und"]);
    assert_eq!(store_ids(&store, A, generation, "\\"), ["bsl"]);
    assert_eq!(store_ids(&store, A, generation, "a_"), ["und"]);
    assert_eq!(store_ids(&store, A, generation, "%_"), [] as [String; 0]);
    assert_eq!(store_ids(&store, A, generation, "c\\"), ["bsl"]);
}

#[test]
fn dense_short_keyword_falls_back_to_ordered_scan() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    let total = 5_300usize;
    let entries: Vec<IndexedEntry> = (0..total)
        .map(|index| {
            row(
                &format!("d{index:04}"),
                &format!("文{index}档"),
                Some(index as i64),
            )
        })
        .collect();
    let generation = build(&store, A, &entries);
    let conn = Connection::open(dir.path().join("mypikpak.sqlite3")).unwrap();

    // More than FTS_CANDIDATE_LIMIT rows match the 1-char keyword: the
    // paged store walk must equal one big ordered-scan LIKE page.
    let mut got: Vec<String> = Vec::new();
    let mut after: Option<(i64, String)> = None;
    loop {
        let rows = store
            .query_page(
                A,
                generation,
                "文",
                None,
                after.as_ref().map(|(time, id)| (*time, id.as_str())),
                500,
            )
            .unwrap();
        let count = rows.len();
        got.extend(rows.iter().map(|r| r.entry_id.clone()));
        if count < 500 {
            break;
        }
        let tail = rows.last().unwrap();
        after = Some((tail.modified_at_ms.unwrap_or(-1), tail.entry_id.clone()));
    }
    let want = like_page(&conn, A, generation, "文", None, None, total as i64 + 1);
    assert_eq!(got, want);
    assert_eq!(got.len(), total);
}

/// Wall-clock base for the 1 M-row corpus: unique, strictly decreasing
/// `modified_at` per row, so the sort index order is the insertion order.
const BASE_MODIFIED_AT: i64 = 1_761_600_000_000;

/// SRC-B02 latency contract: on a 1 000 000-entry index, 1- and 2-character
/// keywords answer their first page within 300 ms warm.
///
/// Each keyword gets one untimed warm run (index pages and the statement plan
/// settle) followed by 3 timed runs; the median of the 3 is compared with the
/// budget, so a single scheduler hiccup cannot make the proof flaky. The corpus
/// is the deterministic generator used by the correctness tests above, so a run
/// is reproducible.
///
/// Opt-in: it writes a roughly 1 GB temporary database and takes minutes. From
/// the worktree root:
///
/// ```text
/// set CARGO_TARGET_DIR=<worktree>\target
/// cargo test -p mypikpak-storage-sqlite --test search_name_index -- ^
///     --ignored --exact ^
///     warm_short_keyword_queries_answer_the_first_page_within_300ms_on_1m_rows ^
///     --nocapture
/// ```
///
/// Through the shared compile lock (PowerShell):
///
/// ```powershell
/// & <repo>\.local\tools\heavy.ps1 cmd /c "set CARGO_TARGET_DIR=<worktree>\target&& cd /d <worktree>&& cargo test -p mypikpak-storage-sqlite --test search_name_index -- --ignored --exact warm_short_keyword_queries_answer_the_first_page_within_300ms_on_1m_rows --nocapture"
/// ```
#[test]
#[ignore = "perf: SRC-B02, builds a ~1 GB 1M-row temporary index"]
fn warm_short_keyword_queries_answer_the_first_page_within_300ms_on_1m_rows() {
    const ROWS: usize = 1_000_000;
    const BATCH: usize = 20_000;
    const PAGE: u64 = 50;
    const RUNS: usize = 3;
    let limit = budget(Duration::from_millis(300)).as_millis();

    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    let names = fixture_names(ROWS);
    let generation = store.begin_generation(A, 1).unwrap();
    for (chunk, group) in names.chunks(BATCH).enumerate() {
        let entries: Vec<IndexedEntry> = group
            .iter()
            .enumerate()
            .map(|(inner, name)| {
                let index = (chunk * BATCH + inner) as i64;
                row(
                    &format!("m{index:07}"),
                    name,
                    Some(BASE_MODIFIED_AT - index),
                )
            })
            .collect();
        store.insert_batch(A, generation, &entries).unwrap();
    }
    store
        .activate_generation(A, generation, coverage(true), 1, ROWS as u64, 2)
        .unwrap();
    let db_bytes = fs::metadata(dir.path().join("mypikpak.sqlite3"))
        .map(|meta| meta.len())
        .unwrap_or(0);
    eprintln!("SRC-B02 index: {ROWS} rows, {} MiB", db_bytes / 1024 / 1024);

    // 1 and 2 characters, CJK and ASCII, including LIKE metacharacters.
    for keyword in ["文", "海", "海边", "ab", "%_", "z7"] {
        let warm = store
            .query_page(A, generation, keyword, None, None, PAGE)
            .unwrap();
        assert_eq!(
            warm.len() as u64,
            PAGE,
            "keyword {keyword:?} must fill the first page of the warm index"
        );

        let want: Vec<String> = warm.iter().map(|entry| entry.entry_id.clone()).collect();
        let mut timings = Vec::with_capacity(RUNS);
        for _ in 0..RUNS {
            let started = Instant::now();
            let page = store
                .query_page(A, generation, keyword, None, None, PAGE)
                .unwrap();
            timings.push(started.elapsed().as_millis());
            assert_eq!(
                page.iter()
                    .map(|entry| entry.entry_id.clone())
                    .collect::<Vec<_>>(),
                want,
                "keyword {keyword:?} first page is not stable across warm runs"
            );
        }
        timings.sort_unstable();
        let median = timings[RUNS / 2];
        eprintln!(
            "SRC-B02 {keyword:?}: median {median} ms (runs {:?})",
            timings.iter().map(|ms| ms.to_string()).collect::<Vec<_>>()
        );
        assert!(
            median <= limit,
            "keyword {keyword:?} warm median {median} ms exceeds the SRC-B02 budget of {limit} ms"
        );
    }
}

/// SC-C budget: on a 1 000 000-entry index, a code keyword (`stars299` finding
/// `STARS-299`) answers its first page within 300 ms warm. Opt-in like the
/// short-keyword benchmark above; the corpus is built in batches to keep memory
/// bounded.
#[test]
#[ignore = "perf: SC-C, builds a ~1 GB 1M-row temporary index"]
fn sc_c_warm_code_keyword_answers_the_first_page_within_300ms_on_1m_rows() {
    const ROWS: usize = 1_000_000;
    const BATCH: usize = 20_000;
    const PAGE: u64 = 50;
    const RUNS: usize = 3;
    let limit = budget(Duration::from_millis(300)).as_millis();

    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    let generation = store.begin_generation(A, 1).unwrap();
    for start in (0..ROWS).step_by(BATCH) {
        let end = (start + BATCH).min(ROWS);
        let entries: Vec<IndexedEntry> = (start..end)
            .map(|index| {
                let name = if index % 5_000 == 0 {
                    format!("STARS-299 clip {index:07}")
                } else {
                    format!("plain 海边视频 {index:07}")
                };
                row(
                    &format!("c{index:07}"),
                    &name,
                    Some(BASE_MODIFIED_AT - index as i64),
                )
            })
            .collect();
        store.insert_batch(A, generation, &entries).unwrap();
    }
    store
        .activate_generation(A, generation, coverage(true), 1, ROWS as u64, 2)
        .unwrap();

    let warm = store
        .query_page(A, generation, "stars299", None, None, PAGE)
        .unwrap();
    assert_eq!(
        warm.len() as u64,
        PAGE,
        "the code keyword must fill the first page of the warm index"
    );
    let want: Vec<String> = warm.iter().map(|entry| entry.entry_id.clone()).collect();
    let mut timings = Vec::with_capacity(RUNS);
    for _ in 0..RUNS {
        let started = Instant::now();
        let page = store
            .query_page(A, generation, "stars299", None, None, PAGE)
            .unwrap();
        timings.push(started.elapsed().as_millis());
        assert_eq!(
            page.iter()
                .map(|entry| entry.entry_id.clone())
                .collect::<Vec<_>>(),
            want,
            "the code keyword first page is not stable across warm runs"
        );
    }
    timings.sort_unstable();
    let median = timings[RUNS / 2];
    eprintln!(
        "SC-C stars299: median {median} ms (runs {:?})",
        timings.iter().map(|ms| ms.to_string()).collect::<Vec<_>>()
    );
    assert!(
        median <= limit,
        "code keyword warm median {median} ms exceeds the 300 ms budget of {limit} ms"
    );
}

/// NAM-2 budget: on a 1 000 000-entry index, one card lookup answers within
/// 50 ms and 500 upload names within 200 ms. Opt-in like the SRC-B02 benchmark
/// above; the corpus is built once in batches and each measurement is the
/// median of three warm runs after one untimed warm-up.
#[test]
#[ignore = "perf: NAM-2, builds a ~1 GB 1M-row temporary index"]
fn names_taken_one_lookup_and_500_names_fit_budget_on_1m_rows() {
    const ROWS: usize = 1_000_000;
    const BATCH: usize = 20_000;
    const RUNS: usize = 3;
    let single_limit = budget(Duration::from_millis(50)).as_millis();
    let batch_limit = budget(Duration::from_millis(200)).as_millis();

    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    let names = fixture_names(ROWS);
    let generation = store.begin_generation(A, 1).unwrap();
    for (chunk, group) in names.chunks(BATCH).enumerate() {
        let entries: Vec<IndexedEntry> = group
            .iter()
            .enumerate()
            .map(|(inner, name)| {
                let index = (chunk * BATCH + inner) as i64;
                row(
                    &format!("m{index:07}"),
                    name,
                    Some(BASE_MODIFIED_AT - index),
                )
            })
            .collect();
        store.insert_batch(A, generation, &entries).unwrap();
    }
    store
        .activate_generation(A, generation, coverage(true), 1, ROWS as u64, 2)
        .unwrap();

    let single = [NameCheckItem {
        name: names[ROWS / 2].clone(),
        kind: EntryKind::File,
    }];
    let warm = store.names_taken(A, None, None, &single).unwrap();
    assert_eq!(warm.items.len(), 1);
    let mut single_timings = Vec::with_capacity(RUNS);
    for _ in 0..RUNS {
        let started = Instant::now();
        let result = store.names_taken(A, None, None, &single).unwrap();
        single_timings.push(started.elapsed().as_millis());
        assert_eq!(result.parent_id, None);
        assert_eq!(result.items.len(), 1);
        assert_eq!(result.items[0].taken, warm.items[0].taken);
    }
    single_timings.sort_unstable();
    let single_median = single_timings[RUNS / 2];
    eprintln!(
        "NAM-2 one lookup: median {single_median} ms (runs {:?})",
        single_timings
            .iter()
            .map(|ms| ms.to_string())
            .collect::<Vec<_>>()
    );
    assert!(
        single_median <= single_limit,
        "one NAM-2 lookup median {single_median} ms exceeds the {single_limit} ms budget"
    );

    let batch: Vec<NameCheckItem> = (0..500)
        .map(|index| NameCheckItem {
            name: format!("未命中-{index:03}.pdf"),
            kind: EntryKind::File,
        })
        .collect();
    let warm = store.names_taken(A, None, None, &batch).unwrap();
    assert_eq!(warm.items.len(), 500);
    assert!(warm.items.iter().all(|item| !item.taken));
    let mut batch_timings = Vec::with_capacity(RUNS);
    for _ in 0..RUNS {
        let started = Instant::now();
        let result = store.names_taken(A, None, None, &batch).unwrap();
        batch_timings.push(started.elapsed().as_millis());
        assert_eq!(result.items.len(), 500);
    }
    batch_timings.sort_unstable();
    let batch_median = batch_timings[RUNS / 2];
    eprintln!(
        "NAM-2 500 names: median {batch_median} ms (runs {:?})",
        batch_timings
            .iter()
            .map(|ms| ms.to_string())
            .collect::<Vec<_>>()
    );
    assert!(
        batch_median <= batch_limit,
        "500 NAM-2 names median {batch_median} ms exceeds the {batch_limit} ms budget"
    );
}
