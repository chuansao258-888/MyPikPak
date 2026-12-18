#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod common;

#[path = "../../core/tests/support/budget.rs"]
mod budget_support;

use budget_support::budget;
use mypikpak_storage_sqlite::migrations::{self, MIGRATIONS};
use rusqlite::Connection;

#[test]
fn perf_l01_migration_0012_and_covering_plan() {
    let mut conn = Connection::open_in_memory().unwrap();
    migrations::apply(&mut conn, MIGRATIONS).unwrap();
    assert!(MIGRATIONS.iter().any(|m| m.version == 12));
    let details: Vec<String> = conn
        .prepare(
            "EXPLAIN QUERY PLAN SELECT entry_id, category, modified_at FROM search_index_entries
         WHERE account_scope = ?1 AND generation = ?2 AND parent_id = ?3
         AND entry_kind = 'file' AND category IN ('image', 'video') ORDER BY entry_id LIMIT ?4",
        )
        .unwrap()
        .query_map(rusqlite::params!["account", 1, "folder", 3], |row| {
            row.get(3)
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let plan = details.join(" ");
    assert!(
        plan.contains("COVERING INDEX idx_search_entries_preview"),
        "{plan}"
    );
    assert!(!plan.contains("TEMP B-TREE"), "{plan}");
}

#[test]
fn perf_l02_limit_per_parent_matches_order_and_handles_1200_folders() {
    use common::search::{A, build, open, row};
    use mypikpak_core::search::ports::SearchIndexStore;
    use mypikpak_domain::drive::EntryCategory;
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    let parents: Vec<_> = (0..1201).map(|i| format!("folder-{i:04}")).collect();
    let mut entries = Vec::new();
    for parent in &parents {
        for i in (0..50).rev() {
            let mut item = row(&format!("{parent}-{i:02}"), "image", Some(i));
            item.parent_id = Some(parent.clone());
            item.category = if i % 2 == 0 {
                EntryCategory::Image
            } else {
                EntryCategory::Video
            };
            entries.push(item);
        }
    }
    build(&store, A, &entries);
    let started = std::time::Instant::now();
    let previews = store.preview_children(A, &parents, 3).unwrap();
    let elapsed = started.elapsed();
    eprintln!("perf_l02_limit_per_parent preview_children elapsed={elapsed:?}");
    assert!(elapsed < budget(std::time::Duration::from_secs(5)));
    assert_eq!(previews.len(), parents.len() * 3);
    for (parent, chunk) in parents.iter().zip(previews.as_chunks::<3>().0) {
        for (i, (actual_parent, item)) in chunk.iter().enumerate() {
            assert_eq!(actual_parent, parent);
            assert_eq!(item.entry_id, format!("{parent}-{i:02}"));
            assert_eq!(item.modified_at_ms, Some(i as i64));
            assert_eq!(
                item.category,
                if i % 2 == 0 {
                    EntryCategory::Image
                } else {
                    EntryCategory::Video
                }
            );
        }
    }
}
