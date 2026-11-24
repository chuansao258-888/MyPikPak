use std::sync::Arc;

use mypikpak_core::search::ports::{IndexedEntry, SearchIndexStore};
use mypikpak_domain::{
    drive::{EntryCategory, EntryKind},
    search::{CoverageCompleteness, CoverageReason, CoverageSource, SearchCoverage, SearchFilter},
};
use mypikpak_storage_sqlite::SqliteTransferStore;

const A: &str = "synthetic-a";
const B: &str = "synthetic-b";

fn open(dir: &tempfile::TempDir) -> Arc<SqliteTransferStore> {
    Arc::new(SqliteTransferStore::open(&dir.path().join("mypikpak.sqlite3")).expect("store opens"))
}

fn coverage(complete: bool) -> SearchCoverage {
    SearchCoverage {
        source: CoverageSource::Local,
        completeness: if complete {
            CoverageCompleteness::Complete
        } else {
            CoverageCompleteness::Partial
        },
        reason: (!complete).then_some(CoverageReason::Limit),
    }
}

fn row(id: &str, name: &str, time: Option<i64>) -> IndexedEntry {
    let folded: String = name.chars().flat_map(char::to_lowercase).collect();
    IndexedEntry {
        entry_id: id.into(),
        parent_id: None,
        display_name: name.into(),
        folded_name: folded,
        entry_kind: EntryKind::File,
        category: EntryCategory::Doc,
        size_bytes: Some(10),
        modified_at_ms: time,
        starred: false,
        shared: Some(false),
        uploaded: Some(false),
    }
}

fn build(store: &Arc<SqliteTransferStore>, account: &str, entries: &[IndexedEntry]) -> i64 {
    let generation = store.begin_generation(account, 1).unwrap();
    store.insert_batch(account, generation, entries).unwrap();
    store
        .activate_generation(
            account,
            generation,
            coverage(true),
            1,
            entries.len() as u64,
            2,
        )
        .unwrap();
    generation
}

#[test]
fn generations_activate_atomically_and_failures_keep_the_previous_active() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    let g1 = build(&store, A, &[row("keep", "保留", Some(100))]);
    let status = store.status(A).unwrap();
    assert_eq!(status.active.as_ref().unwrap().generation, g1);
    assert_eq!(status.active.as_ref().unwrap().coverage, coverage(true));

    // A second build: the new generation replaces the old one in activation,
    // cascading entry rows of the previous generation.
    let g2 = store.begin_generation(A, 3).unwrap();
    assert_eq!(g2, g1 + 1);
    store
        .insert_batch(A, g2, &[row("fresh", "新文件", Some(200))])
        .unwrap();
    store
        .activate_generation(A, g2, coverage(false), 4, 1, 5)
        .unwrap();
    let status = store.status(A).unwrap();
    assert_eq!(status.active.as_ref().unwrap().generation, g2);
    assert_eq!(status.active.as_ref().unwrap().coverage, coverage(false));
    let rows = store.query_page(A, g2, "", None, None, 10).unwrap();
    assert_eq!(rows[0].entry_id, "fresh");
    assert!(
        store
            .query_page(A, g1, "", None, None, 10)
            .unwrap()
            .is_empty()
    );

    // Failure: new rows dropped, old active untouched (M7-D01).
    let g3 = store.begin_generation(A, 6).unwrap();
    store
        .insert_batch(A, g3, &[row("ghost", "幽灵", Some(300))])
        .unwrap();
    store.fail_generation(A, g3, "network_failed", 7).unwrap();
    let status = store.status(A).unwrap();
    assert_eq!(status.active.as_ref().unwrap().generation, g2);
    assert_eq!(
        status.latest.as_ref().unwrap().error_code.as_deref(),
        Some("network_failed")
    );
    assert!(
        store
            .query_page(A, g3, "幽灵", None, None, 10)
            .unwrap()
            .is_empty()
    );
    // Batches for a failed or stale generation are refused.
    assert!(
        store
            .insert_batch(A, g3, &[row("late", "迟到", None)])
            .is_err()
    );

    // begin_generation clears failed rows before taking MAX(generation)+1, so
    // numbering does not grow unboundedly across rebuild attempts.
    let g4 = store.begin_generation(A, 8).unwrap();
    let generations = store.status(A).unwrap();
    assert_eq!(g4, g3, "the cleaned failed row releases its number");
    assert_eq!(generations.active.as_ref().unwrap().generation, g2);
    store.fail_generation(A, g4, "cancelled", 9).unwrap();
}

#[test]
fn startup_recovers_interrupted_buildings_as_failed() {
    let dir = tempfile::tempdir().unwrap();
    {
        let store = open(&dir);
        build(&store, A, &[row("keep", "保留", Some(1))]);
        let g2 = store.begin_generation(A, 2).unwrap();
        store
            .insert_batch(A, g2, &[row("half", "半成品", Some(3))])
            .unwrap();
        // Simulated crash: the process exits with a `building` generation.
        drop(store);
    }
    let store = open(&dir);
    let status = store.status(A).unwrap();
    assert_eq!(
        status.latest.as_ref().unwrap().error_code.as_deref(),
        Some("interrupted")
    );
    assert_eq!(status.active.as_ref().unwrap().generation, 1);
    assert!(
        store
            .query_page(A, 2, "半成品", None, None, 10)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn like_matching_escapes_metacharacters_and_folds_case() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    let entries = [
        row("percent", "100%完成照片", Some(500)),
        row("underscore", "a_b测试", Some(400)),
        row("backslash", "c\\d归档", Some(300)),
        row("latin", "Coastal-ROUTES", Some(200)),
        row("wildcardsuspect", "aXb cXd 100x", Some(100)),
    ];
    let generation = build(&store, A, &entries);
    let ids = |pattern: &str, filter: Option<SearchFilter>| {
        store
            .query_page(A, generation, pattern, filter, None, 10)
            .unwrap()
            .into_iter()
            .map(|row| row.entry_id)
            .collect::<Vec<_>>()
    };
    // Core folds keywords before calling query_page; query_page escapes
    // LIKE metacharacters so %, _, and \ match literally.
    assert_eq!(ids("%", None), ["percent"]);
    assert_eq!(ids("a_b", None), ["underscore"]);
    assert_eq!(ids("c\\d", None), ["backslash"]);
    assert_eq!(ids("coastal", None), ["latin"], "both sides are pre-folded");
    assert_eq!(
        ids("Coastal", None),
        ["latin"],
        "SQLite LIKE is ASCII case-insensitive; core still folds before binding"
    );
    assert_eq!(ids("", None).len(), 5);

    // Filters map to the indexed flag/category columns.
    let mut starred = row("star", "星标文档", Some(600));
    starred.starred = true;
    let mut shared = row("share", "分享文档", Some(550));
    shared.shared = Some(true);
    let mut uploaded = row("upload", "上传文档", Some(540));
    uploaded.uploaded = Some(true);
    let mut folder = row("folder", "目录", Some(530));
    folder.entry_kind = EntryKind::Folder;
    folder.category = EntryCategory::Folder;
    let generation = {
        let g = store.begin_generation(A, 9).unwrap();
        let mut all = entries.to_vec();
        all.extend([
            starred.clone(),
            shared.clone(),
            uploaded.clone(),
            folder.clone(),
        ]);
        store.insert_batch(A, g, &all).unwrap();
        store
            .activate_generation(A, g, coverage(true), 2, all.len() as u64, 10)
            .unwrap();
        g
    };
    let ids = |filter: SearchFilter| {
        store
            .query_page(A, generation, "文档", Some(filter), None, 10)
            .unwrap()
            .into_iter()
            .map(|row| row.entry_id)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        ids(SearchFilter::Starred),
        ["star"],
        "the starred document remains searchable through its facet"
    );
    assert_eq!(
        store
            .query_page(A, generation, "", Some(SearchFilter::Starred), None, 10)
            .unwrap()
            .iter()
            .map(|row| row.entry_id.as_str())
            .collect::<Vec<_>>(),
        ["star"]
    );
    assert_eq!(
        store
            .query_page(A, generation, "", Some(SearchFilter::Shared), None, 10)
            .unwrap()[0]
            .entry_id,
        "share"
    );
    assert_eq!(
        store
            .query_page(A, generation, "", Some(SearchFilter::Uploaded), None, 10)
            .unwrap()[0]
            .entry_id,
        "upload"
    );
    assert_eq!(
        store
            .query_page(A, generation, "", Some(SearchFilter::Folder), None, 10)
            .unwrap()[0]
            .entry_id,
        "folder"
    );
}

#[test]
fn results_sort_newest_first_with_nulls_oldest_and_page_by_keyset() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    let mut entries: Vec<IndexedEntry> = (0..10)
        .map(|index| {
            row(
                &format!("e{index}"),
                &format!("文件{index}"),
                Some(1_000 * (index + 1)),
            )
        })
        .collect();
    entries.push(row("null-a", "空时间A", None));
    entries.push(row("null-b", "空时间B", None));
    let generation = build(&store, A, &entries);
    let page_one = store.query_page(A, generation, "", None, None, 5).unwrap();
    let ids: Vec<_> = page_one.iter().map(|row| row.entry_id.as_str()).collect();
    assert_eq!(ids, ["e9", "e8", "e7", "e6", "e5"]);
    let tail = page_one.last().unwrap();
    let page_two = store
        .query_page(
            A,
            generation,
            "",
            None,
            Some((tail.modified_at_ms.unwrap(), &tail.entry_id)),
            5,
        )
        .unwrap();
    let ids: Vec<_> = page_two.iter().map(|row| row.entry_id.as_str()).collect();
    assert_eq!(ids, ["e4", "e3", "e2", "e1", "e0"]);
    let tail = page_two.last().unwrap();
    let page_three = store
        .query_page(
            A,
            generation,
            "",
            None,
            Some((tail.modified_at_ms.unwrap(), &tail.entry_id)),
            5,
        )
        .unwrap();
    let ids: Vec<_> = page_three.iter().map(|row| row.entry_id.as_str()).collect();
    assert_eq!(ids, ["null-a", "null-b"], "empty times sort as oldest");
    assert_eq!(
        store
            .query_page(A, generation, "", None, Some((-1, "null-b")), 5)
            .unwrap()
            .len(),
        0
    );
}

#[test]
fn history_dedupes_case_insensitively_and_is_account_scoped() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    store.history_record(A, "coastal", "Coastal", 10).unwrap();
    store.history_record(A, "coastal", "COASTAL", 20).unwrap();
    store.history_record(A, "海边", "海边", 15).unwrap();
    store.history_record(B, "coastal", "coastal-b", 30).unwrap();
    assert_eq!(
        store.history_list(A, 20).unwrap(),
        vec![("COASTAL".to_owned(), 20), ("海边".to_owned(), 15)],
        "dedupe keeps the newest spelling, ordered by recency"
    );
    assert_eq!(
        store.history_list(B, 20).unwrap(),
        vec![("coastal-b".to_owned(), 30)]
    );
    // Removal is idempotent and per account.
    store.history_remove(A, "coastal").unwrap();
    store.history_remove(A, "coastal").unwrap();
    store.history_remove(A, "never").unwrap();
    assert_eq!(store.history_list(A, 20).unwrap().len(), 1);
    assert_eq!(store.history_list(B, 20).unwrap().len(), 1);
    store.history_clear(A).unwrap();
    store.history_clear(A).unwrap();
    assert!(store.history_list(A, 20).unwrap().is_empty());
    assert_eq!(store.history_list(B, 20).unwrap().len(), 1);
}
