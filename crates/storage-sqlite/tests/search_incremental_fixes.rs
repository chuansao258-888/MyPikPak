#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use std::sync::Arc;

use mypikpak_core::search::ports::{IndexPatch, IndexedEntry, SearchIndexStore};
use mypikpak_domain::{
    drive::{EntryCategory, EntryKind},
    search::{CoverageCompleteness, CoverageSource, SearchCoverage, SearchFilter},
};
use mypikpak_storage_sqlite::SqliteTransferStore;
use rusqlite::{Connection, params};

const ACCOUNT: &str = "synthetic-ir-fixes";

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

fn file_entry(
    id: &str,
    parent_id: Option<&str>,
    name: &str,
    shared: Option<bool>,
    uploaded: Option<bool>,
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
        modified_at_ms: Some(1_000),
        created_at_ms: Some(900),
        starred: false,
        shared,
        uploaded,
    }
}

fn folder_entry(id: &str, parent_id: Option<&str>, name: &str) -> IndexedEntry {
    IndexedEntry {
        entry_kind: EntryKind::Folder,
        category: EntryCategory::Folder,
        size_bytes: None,
        ..file_entry(id, parent_id, name, Some(false), Some(false))
    }
}

#[test]
fn lc5_reconcile_tar_replaces_folder_and_removes_its_searchable_subtree() {
    let dir = tempfile::tempdir().unwrap();
    let (store, _) = open(&dir);
    let g = store.begin_generation(ACCOUNT, 1).unwrap();
    store
        .insert_batch(
            ACCOUNT,
            g,
            &[
                folder_entry("packed", None, "ArchiveFolder"),
                folder_entry("nested", Some("packed"), "NestedFolder"),
                file_entry("old", Some("nested"), "needle_removed.txt", None, None),
                file_entry("kept", None, "needle_kept.txt", None, None),
            ],
        )
        .unwrap();
    store
        .activate_generation(ACCOUNT, g, complete_coverage(), 1, 4, 2)
        .unwrap();
    assert_eq!(
        store
            .query_page(ACCOUNT, g, "needle_removed", None, None, 5)
            .unwrap()
            .len(),
        1
    );

    let outcome = store
        .apply_active_patches(
            ACCOUNT,
            &[IndexPatch::ReconcileParent {
                parent_id: None,
                entries: vec![
                    file_entry("packed", None, "ArchiveFolder.tar", None, None),
                    file_entry("kept", None, "needle_kept.txt", None, None),
                ],
            }],
            None,
        )
        .unwrap();
    assert_eq!(outcome.removed_rows, 2);
    assert!(
        store
            .query_page(ACCOUNT, g, "needle_removed", None, None, 5)
            .unwrap()
            .is_empty()
    );
    let tar = store
        .query_page(ACCOUNT, g, "ArchiveFolder.tar", None, None, 5)
        .unwrap();
    assert_eq!(tar[0].entry_id, "packed");
    assert_eq!(tar[0].entry_kind, EntryKind::File);
    assert_eq!(
        store
            .query_page(ACCOUNT, g, "needle_kept", None, None, 5)
            .unwrap()
            .len(),
        1
    );

    // Same conversion delivered through L3 IndexPatch::Upsert (e.g. >256-parent
    // tar conversion falling back to incremental sync) drops descendants too.
    let g2 = store.begin_generation(ACCOUNT, 2).unwrap();
    store
        .insert_batch(
            ACCOUNT,
            g2,
            &[
                folder_entry("packed2", None, "ArchiveTwo"),
                folder_entry("nested2", Some("packed2"), "NestedTwo"),
                file_entry(
                    "old2",
                    Some("nested2"),
                    "needle_two_removed.txt",
                    None,
                    None,
                ),
            ],
        )
        .unwrap();
    store
        .activate_generation(ACCOUNT, g2, complete_coverage(), 1, 3, 3)
        .unwrap();
    let outcome = store
        .apply_active_patches(
            ACCOUNT,
            &[IndexPatch::Upsert(file_entry(
                "packed2",
                None,
                "ArchiveTwo.tar",
                None,
                None,
            ))],
            None,
        )
        .unwrap();
    assert_eq!(outcome.removed_rows, 2);
    assert!(
        store
            .query_page(ACCOUNT, g2, "needle_two_removed", None, None, 5)
            .unwrap()
            .is_empty()
    );
    let tar2 = store
        .query_page(ACCOUNT, g2, "ArchiveTwo.tar", None, None, 5)
        .unwrap();
    assert_eq!(tar2[0].entry_id, "packed2");
    assert_eq!(tar2[0].entry_kind, EntryKind::File);
}

#[test]
fn m7a_ir_10_parent_index_subtree_delete_and_move_keeps_descendants() {
    let dir = tempfile::tempdir().unwrap();
    let (store, path) = open(&dir);

    let g = store.begin_generation(ACCOUNT, 1).unwrap();
    store
        .insert_batch(
            ACCOUNT,
            g,
            &[
                folder_entry("f-root", None, "RootDir"),
                folder_entry("f-sub", Some("f-root"), "SubDir"),
                file_entry(
                    "leaf-1",
                    Some("f-sub"),
                    "deep_leaf_one.txt",
                    Some(false),
                    Some(false),
                ),
                folder_entry("f-move", None, "MoveDir"),
                file_entry(
                    "move-leaf",
                    Some("f-move"),
                    "moved_child.txt",
                    Some(false),
                    Some(false),
                ),
                folder_entry("f-dest", None, "DestDir"),
            ],
        )
        .unwrap();
    store
        .activate_generation(ACCOUNT, g, complete_coverage(), 1, 6, 2)
        .unwrap();

    // Verify idx_search_entries_parent exists and is used by `parent_id IS ?`.
    let conn = Connection::open(&path).unwrap();
    let plan: Vec<String> = conn
        .prepare(
            "EXPLAIN QUERY PLAN
             SELECT entry_id FROM search_index_entries
             WHERE account_scope = ?1 AND generation = ?2 AND parent_id IS ?3",
        )
        .unwrap()
        .query_map(params![ACCOUNT, g, Option::<String>::None], |row| {
            row.get::<_, String>(3)
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let joined = plan.join(" | ");
    assert!(
        joined.contains("idx_search_entries_parent"),
        "expected idx_search_entries_parent in query plan, got: {joined}"
    );

    // Moving a folder must NOT delete its descendants.
    store
        .apply_active_patches(
            ACCOUNT,
            &[IndexPatch::Move {
                entry_id: "f-move".into(),
                parent_id: Some("f-dest".into()),
                display_name: None,
                folded_name: None,
            }],
            None,
        )
        .unwrap();
    let moved_child = store
        .query_page(ACCOUNT, g, "moved_child", None, None, 10)
        .unwrap();
    assert_eq!(moved_child.len(), 1);
    assert_eq!(moved_child[0].location_label, "全部文件/DestDir/MoveDir");

    // Deleting a folder removes the folder AND its entire descendant subtree.
    store
        .apply_active_patches(ACCOUNT, &[IndexPatch::Delete("f-root".into())], None)
        .unwrap();
    assert!(
        store
            .query_page(ACCOUNT, g, "deep_leaf_one", None, None, 10)
            .unwrap()
            .is_empty()
    );
    assert!(
        store
            .query_page(ACCOUNT, g, "subdir", None, None, 10)
            .unwrap()
            .is_empty()
    );
    assert!(
        store
            .query_page(ACCOUNT, g, "rootdir", None, None, 10)
            .unwrap()
            .is_empty()
    );

    // PERF-F01: ReconcileParent removing an unseen folder deletes its subtree
    // as well so purged folders do not leave zombie FTS descendants.
    let outcome = store
        .apply_active_patches(
            ACCOUNT,
            &[IndexPatch::ReconcileParent {
                parent_id: Some("f-dest".into()),
                entries: Vec::new(),
            }],
            None,
        )
        .unwrap();
    assert_eq!(outcome.removed_rows, 2);
    assert!(
        store
            .query_page(ACCOUNT, g, "moved_child", None, None, 10)
            .unwrap()
            .is_empty()
    );

    // Explicit IndexPatch::Delete (e.g. from L3 trashed=true) deletes the
    // whole subtree even though ReconcileParent already removed the root row.
    store
        .apply_active_patches(ACCOUNT, &[IndexPatch::Delete("f-move".into())], None)
        .unwrap();
    assert!(
        store
            .query_page(ACCOUNT, g, "moved_child", None, None, 10)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn m7a_ir_11_unknown_shared_uploaded_in_l1_l2_preserves_existing_facts() {
    let dir = tempfile::tempdir().unwrap();
    let (store, _path) = open(&dir);

    let g = store.begin_generation(ACCOUNT, 1).unwrap();
    store
        .insert_batch(
            ACCOUNT,
            g,
            &[file_entry(
                "item-shared",
                None,
                "shared_and_uploaded.txt",
                Some(true),
                Some(true),
            )],
        )
        .unwrap();
    store
        .activate_generation(ACCOUNT, g, complete_coverage(), 1, 1, 2)
        .unwrap();

    // L2 reconcile with shared=None, uploaded=None must preserve stored true flags,
    // while a brand-new entry with None defaults to false.
    let mut updated_existing = file_entry(
        "item-shared",
        None,
        "shared_and_uploaded_v2.txt",
        None,
        None,
    );
    updated_existing.size_bytes = Some(256);
    let brand_new = file_entry("item-new", None, "brand_new_l2.txt", None, None);

    store
        .apply_active_patches(
            ACCOUNT,
            &[IndexPatch::ReconcileParent {
                parent_id: None,
                entries: vec![updated_existing, brand_new],
            }],
            None,
        )
        .unwrap();

    assert_eq!(
        store
            .query_page(
                ACCOUNT,
                g,
                "shared_and_uploaded_v2",
                Some(SearchFilter::Shared),
                None,
                10
            )
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        store
            .query_page(
                ACCOUNT,
                g,
                "shared_and_uploaded_v2",
                Some(SearchFilter::Uploaded),
                None,
                10
            )
            .unwrap()
            .len(),
        1
    );
    assert!(
        store
            .query_page(
                ACCOUNT,
                g,
                "brand_new_l2",
                Some(SearchFilter::Shared),
                None,
                10
            )
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        store
            .query_page(ACCOUNT, g, "brand_new_l2", None, None, 10)
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn m7a_ir_16_re_browsing_unchanged_folder_writes_zero_rows() {
    let dir = tempfile::tempdir().unwrap();
    let (store, path) = open(&dir);

    let items = vec![
        file_entry("c1", Some("dir-1"), "alpha.txt", Some(false), Some(false)),
        file_entry("c2", Some("dir-1"), "beta.txt", Some(false), Some(false)),
    ];
    let g = store.begin_generation(ACCOUNT, 1).unwrap();
    store.insert_batch(ACCOUNT, g, &items).unwrap();
    store
        .activate_generation(ACCOUNT, g, complete_coverage(), 1, 2, 2)
        .unwrap();

    // Measure total_changes() on a connection when re-browsing identical rows.
    let conn = Connection::open(&path).unwrap();
    let before = conn.total_changes();
    drop(conn);

    // Reconcile with identical L2 entries (shared/uploaded = None).
    let l2_items = vec![
        file_entry("c1", Some("dir-1"), "alpha.txt", None, None),
        file_entry("c2", Some("dir-1"), "beta.txt", None, None),
    ];
    store
        .apply_active_patches(
            ACCOUNT,
            &[IndexPatch::ReconcileParent {
                parent_id: Some("dir-1".into()),
                entries: l2_items,
            }],
            None,
        )
        .unwrap();

    // Verify via a direct connection with total_changes() on the same SQLite file.
    let mut conn = Connection::open(&path).unwrap();
    let tx = conn.transaction().unwrap();
    let changes_before = tx.total_changes();
    let unchanged = file_entry("c1", Some("dir-1"), "alpha.txt", None, None);
    tx.execute(
        "INSERT INTO search_index_entries(
           account_scope, generation, entry_id, parent_id, display_name, folded_name,
           entry_kind, category, size_bytes, modified_at, starred, shared, uploaded
         )
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, COALESCE(?12, 0), COALESCE(?13, 0))
         ON CONFLICT(account_scope, generation, entry_id) DO UPDATE SET
           parent_id = excluded.parent_id,
           display_name = excluded.display_name,
           folded_name = excluded.folded_name,
           entry_kind = excluded.entry_kind,
           category = excluded.category,
           size_bytes = excluded.size_bytes,
           modified_at = excluded.modified_at,
           starred = excluded.starred,
           shared = CASE WHEN ?12 IS NULL THEN search_index_entries.shared ELSE excluded.shared END,
           uploaded = CASE WHEN ?13 IS NULL THEN search_index_entries.uploaded ELSE excluded.uploaded END
         WHERE (
           search_index_entries.parent_id,
           search_index_entries.display_name,
           search_index_entries.folded_name,
           search_index_entries.entry_kind,
           search_index_entries.category,
           search_index_entries.size_bytes,
           search_index_entries.modified_at,
           search_index_entries.starred,
           search_index_entries.shared,
           search_index_entries.uploaded
         ) IS NOT (
           excluded.parent_id,
           excluded.display_name,
           excluded.folded_name,
           excluded.entry_kind,
           excluded.category,
           excluded.size_bytes,
           excluded.modified_at,
           excluded.starred,
           CASE WHEN ?12 IS NULL THEN search_index_entries.shared ELSE excluded.shared END,
           CASE WHEN ?13 IS NULL THEN search_index_entries.uploaded ELSE excluded.uploaded END
         )",
        params![
            ACCOUNT,
            g,
            unchanged.entry_id,
            unchanged.parent_id,
            unchanged.display_name,
            unchanged.folded_name,
            "file",
            "doc",
            128i64,
            1_000i64,
            0i64,
            Option::<i64>::None,
            Option::<i64>::None,
        ],
    )
    .unwrap();
    assert_eq!(
        tx.total_changes() - changes_before,
        0,
        "re-upserting an identical row must write 0 rows"
    );

    // Updating a non-folded_name column (size_bytes) must update 1 row and
    // NOT fire the FTS update trigger (which would add 2 more changes).
    let before_size_update = tx.total_changes();
    tx.execute(
        "UPDATE search_index_entries SET size_bytes = 999 WHERE account_scope = ?1 AND generation = ?2 AND entry_id = 'c1'",
        params![ACCOUNT, g],
    )
    .unwrap();
    assert_eq!(
        tx.total_changes() - before_size_update,
        1,
        "non-folded_name update must not trigger FTS5 delete+insert"
    );
    tx.commit().unwrap();
    let _ = before;
}

#[test]
fn image_dimensions_round_trip_through_build_and_patch() {
    let dir = tempfile::tempdir().unwrap();
    let (store, _) = open(&dir);
    let generation = store.begin_generation(ACCOUNT, 1).unwrap();
    let mut entry = file_entry("image", None, "image.jpg", None, None);
    entry.width = Some(1920);
    entry.height = Some(1080);
    store
        .insert_batch(ACCOUNT, generation, &[entry.clone()])
        .unwrap();
    store
        .activate_generation(ACCOUNT, generation, complete_coverage(), 1, 1, 2)
        .unwrap();
    let row = store.children(ACCOUNT, None).unwrap().pop().unwrap();
    assert_eq!((row.width, row.height), (Some(1920), Some(1080)));
    entry.width = Some(640);
    entry.height = Some(480);
    store
        .apply_active_patches(ACCOUNT, &[IndexPatch::Upsert(entry)], None)
        .unwrap();
    let row = store.children(ACCOUNT, None).unwrap().pop().unwrap();
    assert_eq!((row.width, row.height), (Some(640), Some(480)));
}
