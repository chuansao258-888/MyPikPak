#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod common;

use common::search::{A, B, build, coverage, open, row};
use mypikpak_core::search::IndexPatch;
use mypikpak_core::search::ports::{GenerationState, IndexedEntry, SearchIndexStore};
use mypikpak_domain::{
    drive::{EntryCategory, EntryKind},
    search::SearchFilter,
};

#[test]
fn dup_01_rename_star_browse_do_not_clear_hash() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    let mut item = row("hash-me", "hash-me.bin", Some(100));
    item.content_hash = Some("gcid-a".into());
    let generation = build(&store, A, &[item]);

    let rows = store.query_page(A, generation, "", None, None, 10).unwrap();
    assert_eq!(rows[0].content_hash.as_deref(), Some("gcid-a"));

    store
        .apply_active_patches(
            A,
            &[
                IndexPatch::Rename {
                    entry_id: "hash-me".into(),
                    display_name: "renamed.bin".into(),
                    folded_name: "renamed.bin".into(),
                    modified_at_ms: None,
                },
                IndexPatch::SetStarred {
                    entry_id: "hash-me".into(),
                    starred: true,
                },
            ],
            None,
        )
        .unwrap();
    let rows = store.query_page(A, generation, "", None, None, 10).unwrap();
    assert_eq!(rows[0].content_hash.as_deref(), Some("gcid-a"));
    assert!(rows[0].starred);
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

    // Failed rows are retired asynchronously; generation allocation remains
    // monotonic while cleanup is pending and may reuse the number afterward.
    let g4 = store.begin_generation(A, 8).unwrap();
    let generations = store.status(A).unwrap();
    assert!(g4 >= g3, "background cleanup may release the failed number");
    assert_eq!(generations.active.as_ref().unwrap().generation, g2);
    store.fail_generation(A, g4, "cancelled", 9).unwrap();
}

#[test]
fn startup_preserves_building_generation_and_resume_token() {
    let dir = tempfile::tempdir().unwrap();
    {
        let store = open(&dir);
        build(&store, A, &[row("keep", "保留", Some(1))]);
        let g2 = store.begin_generation(A, 2).unwrap();
        store
            .commit_build_page(
                A,
                g2,
                &[row("half", "半成品", Some(3))],
                Some("tok-page-2"),
                Some("sync-t1"),
                4,
                1,
            )
            .unwrap();
        // Simulated restart: the process exits with a `building` generation.
        drop(store);
    }
    let store = open(&dir);
    let status = store.status(A).unwrap();
    let latest = status.latest.as_ref().unwrap();
    assert_eq!(latest.generation, 2);
    assert_eq!(latest.state, GenerationState::Building);
    assert_eq!(latest.resume_page_token.as_deref(), Some("tok-page-2"));
    assert_eq!(latest.sync_time.as_deref(), Some("sync-t1"));
    assert_eq!(latest.scanned_directories, 4);
    assert_eq!(latest.indexed_entries, 1);
    assert_eq!(status.active.as_ref().unwrap().generation, 1);
    assert_eq!(
        store
            .query_page(A, 2, "半成品", None, None, 10)
            .unwrap()
            .len(),
        1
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

#[test]
fn history_remove_if_used_only_deletes_the_matching_timestamp() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    store.history_record(A, "coastal", "Coastal", 10).unwrap();
    // A stale guarded delete (timestamp 10) must not wipe a newer record of
    // the same keyword (the M7-D01 post-write check race).
    store.history_record(A, "coastal", "Coastal", 20).unwrap();
    store.history_remove_if_used(A, "coastal", 10).unwrap();
    assert_eq!(
        store.history_list(A, 20).unwrap(),
        vec![("Coastal".to_owned(), 20)]
    );
    store.history_remove_if_used(A, "coastal", 20).unwrap();
    assert!(store.history_list(A, 20).unwrap().is_empty());
}

#[test]
fn query_generations_dedupes_with_building_winning_over_active() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    build(
        &store,
        A,
        &[
            row("shared", "海边旧名", Some(100)),
            row("only-active", "海边仅旧代", Some(200)),
        ],
    );
    let g2 = store.begin_generation(A, 2).unwrap();
    store
        .commit_build_page(
            A,
            g2,
            &[
                row("shared", "海边新名", Some(300)),
                row("only-building", "海边仅新代", Some(150)),
            ],
            Some("next"),
            None,
            1,
            2,
        )
        .unwrap();

    let rows = store
        .query_generations(A, &[g2, 1], "海边", None, None, 10)
        .unwrap();
    let ids: Vec<(&str, &str)> = rows
        .iter()
        .map(|r| (r.entry_id.as_str(), r.display_name.as_str()))
        .collect();
    assert_eq!(
        ids,
        vec![
            ("shared", "海边新名"),
            ("only-active", "海边仅旧代"),
            ("only-building", "海边仅新代"),
        ]
    );
}

#[test]
fn gap_src_1_bounded_name_asc_across_3_pages_matches_full_sort() {
    use mypikpak_domain::{
        drive::{DriveEntry, EntryCategory, EntryId, EntryKind, SortDirection, SortField},
        drive_sort::sort_entries,
        search::{SearchSortKey, SearchSortSpec},
        time::format_rfc3339_utc_ms,
    };

    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    let mut entries = Vec::new();
    for i in 0..14 {
        let mut e = row(
            &format!("id-{i:02}"),
            &format!("海边_{:02}", 14 - i),
            Some(1000 + i),
        );
        if i % 4 == 0 {
            e.entry_kind = EntryKind::Folder;
            e.category = EntryCategory::Folder;
        }
        e.size_bytes = Some((i as u64 + 1) * 100);
        entries.push(e);
    }
    let generation = build(&store, A, &entries);
    let spec = SearchSortSpec {
        field: SortField::Name,
        direction: SortDirection::Asc,
        folders_first: true,
    };

    let mut expected: Vec<DriveEntry> = entries
        .iter()
        .map(|e| DriveEntry {
            width: None,
            height: None,
            id: EntryId(e.entry_id.clone()),
            name: e.display_name.clone(),
            kind: e.entry_kind,
            category: e.category,
            size_bytes: e.size_bytes,
            content_hash: e.content_hash.clone(),
            modified_at: e.modified_at_ms.map(format_rfc3339_utc_ms),
            created_at: e.created_at_ms.map(format_rfc3339_utc_ms),
            starred: e.starred,
        })
        .collect();
    sort_entries(
        &mut expected,
        spec.field,
        spec.direction,
        spec.folders_first,
    );
    let expected_ids: Vec<String> = expected.into_iter().map(|e| e.id.0).collect();

    let mut collected = Vec::new();
    let mut after: Option<SearchSortKey> = None;
    for _ in 0..3 {
        let (rows, applied) = store
            .query_generations_sorted(A, &[generation], "海边", None, spec, after.as_ref(), 5)
            .unwrap();
        assert!(applied);
        if let Some(last) = rows.last() {
            after = Some(SearchSortKey {
                kind: last.entry_kind,
                category: last.category,
                name: last.display_name.clone(),
                size_bytes: last.size_bytes,
                modified_at_ms: last.modified_at_ms,
                entry_id: last.entry_id.clone(),
            });
        }
        collected.extend(rows.into_iter().map(|r| r.entry_id));
    }
    assert_eq!(collected, expected_ids);
}

#[test]
fn gap_src_1_size_desc_with_folders_first_and_default_spec_and_unbounded() {
    use mypikpak_domain::{
        drive::{EntryCategory, EntryKind, SortDirection, SortField},
        search::SearchSortSpec,
    };

    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    let mut folder = row("f1", "海边目录", Some(100));
    folder.entry_kind = EntryKind::Folder;
    folder.category = EntryCategory::Folder;
    folder.size_bytes = Some(0);
    let mut small = row("a1", "海边小文件", Some(300));
    small.size_bytes = Some(10);
    let mut large = row("a2", "海边大文件", Some(200));
    large.size_bytes = Some(999);
    let generation = build(&store, A, &[folder, small, large]);

    let (rows, applied) = store
        .query_generations_sorted(
            A,
            &[generation],
            "海边",
            None,
            SearchSortSpec {
                field: SortField::SizeBytes,
                direction: SortDirection::Desc,
                folders_first: true,
            },
            None,
            10,
        )
        .unwrap();
    assert!(applied);
    let ids: Vec<&str> = rows.iter().map(|r| r.entry_id.as_str()).collect();
    assert_eq!(ids, vec!["f1", "a2", "a1"]);

    // Default spec is identical to old query_generations.
    let old = store
        .query_generations(A, &[generation], "海边", None, None, 10)
        .unwrap();
    let (default_rows, default_applied) = store
        .query_generations_sorted(
            A,
            &[generation],
            "海边",
            None,
            SearchSortSpec::default(),
            None,
            10,
        )
        .unwrap();
    assert!(default_applied);
    assert_eq!(default_rows, old);

    // Unbounded path (> FTS_CANDIDATE_LIMIT): sort_applied = false and today's order.
    let dir_big = tempfile::tempdir().unwrap();
    let big_store = open(&dir_big);
    let many: Vec<_> = (0..5_050)
        .map(|i| {
            row(
                &format!("m-{i:04}"),
                &format!("海边_{i:04}"),
                Some(i as i64),
            )
        })
        .collect();
    let big_gen = build(&big_store, A, &many);
    let old_big = big_store
        .query_generations(A, &[big_gen], "海边", None, None, 20)
        .unwrap();
    let (unbounded_rows, unbounded_applied) = big_store
        .query_generations_sorted(
            A,
            &[big_gen],
            "海边",
            None,
            SearchSortSpec {
                field: SortField::Name,
                direction: SortDirection::Asc,
                folders_first: true,
            },
            None,
            20,
        )
        .unwrap();
    assert!(!unbounded_applied);
    assert_eq!(unbounded_rows, old_big);
}

#[test]
fn gap_src_1_sorted_query_over_building_and_active_dedupes_building_wins() {
    use mypikpak_domain::{
        drive::{SortDirection, SortField},
        search::{SearchSortKey, SearchSortSpec},
    };

    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);

    let mut active_shared = row("e-shared", "海边-旧版", Some(100));
    active_shared.size_bytes = Some(100);
    let mut active_only = row("e-active", "海边-仅旧代", Some(200));
    active_only.size_bytes = Some(300);
    let active_gen = build(&store, A, &[active_shared, active_only]);

    let building_gen = store.begin_generation(A, 10).unwrap();
    let mut building_shared = row("e-shared", "海边-新版", Some(500));
    building_shared.size_bytes = Some(500);
    let mut building_only = row("e-building", "海边-仅新代", Some(400));
    building_only.size_bytes = Some(200);
    store
        .commit_build_page(
            A,
            building_gen,
            &[building_shared, building_only],
            None,
            None,
            1,
            2,
        )
        .unwrap();

    let spec = SearchSortSpec {
        field: SortField::SizeBytes,
        direction: SortDirection::Desc,
        folders_first: true,
    };

    // Page 1 (limit 2): e-shared (500, building wins) then e-active (300, active).
    let (page1, applied1) = store
        .query_generations_sorted(A, &[building_gen, active_gen], "海边", None, spec, None, 2)
        .unwrap();
    assert!(applied1);
    let p1_ids: Vec<&str> = page1.iter().map(|r| r.entry_id.as_str()).collect();
    assert_eq!(p1_ids, vec!["e-shared", "e-active"]);
    assert_eq!(page1[0].display_name, "海边-新版");
    assert_eq!(page1[0].size_bytes, Some(500));

    // Page 2 using keyset cursor from page 1: e-building (200), no duplicate e-shared.
    let last = page1.last().unwrap();
    let after = SearchSortKey {
        kind: last.entry_kind,
        category: last.category,
        name: last.display_name.clone(),
        size_bytes: last.size_bytes,
        modified_at_ms: last.modified_at_ms,
        entry_id: last.entry_id.clone(),
    };
    let (page2, applied2) = store
        .query_generations_sorted(
            A,
            &[building_gen, active_gen],
            "海边",
            None,
            spec,
            Some(&after),
            2,
        )
        .unwrap();
    assert!(applied2);
    let p2_ids: Vec<&str> = page2.iter().map(|r| r.entry_id.as_str()).collect();
    assert_eq!(p2_ids, vec!["e-building"]);
}
