mod common;

use std::{collections::HashSet, sync::Arc};

use common::search::{A, build, open, row};
use mypikpak_core::search::{
    escape_like_pattern, fold_name,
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
