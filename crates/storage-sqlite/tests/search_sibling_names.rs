#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use mypikpak_core::search::ports::{IndexedEntry, SearchIndexStore};
use mypikpak_domain::{
    drive::{EntryCategory, EntryKind},
    search::{CoverageCompleteness, CoverageSource, SearchCoverage},
};
use mypikpak_storage_sqlite::SqliteTransferStore;

const ACCOUNT: &str = "synthetic-brn-05";

fn open(dir: &tempfile::TempDir) -> SqliteTransferStore {
    SqliteTransferStore::open(&dir.path().join("mypikpak.sqlite3")).expect("store opens")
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
    kind: EntryKind,
    category: EntryCategory,
) -> IndexedEntry {
    IndexedEntry {
        width: None,
        height: None,
        entry_id: id.into(),
        parent_id: parent_id.map(str::to_owned),
        display_name: name.into(),
        folded_name: name.chars().flat_map(char::to_lowercase).collect(),
        entry_kind: kind,
        category,
        size_bytes: Some(128),
        content_hash: None,
        modified_at_ms: Some(1),
        created_at_ms: Some(1),
        starred: false,
        shared: Some(false),
        uploaded: Some(false),
    }
}

#[test]
fn brn_05_sibling_names_query_reads_index() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    let entries = vec![
        entry(
            "root-a",
            None,
            "根目录甲.pdf",
            EntryKind::File,
            EntryCategory::Doc,
        ),
        entry(
            "root-b",
            None,
            "根目录乙.pdf",
            EntryKind::File,
            EntryCategory::Doc,
        ),
        entry("p1", None, "相册", EntryKind::Folder, EntryCategory::Folder),
        entry(
            "a1",
            Some("p1"),
            "甲.jpg",
            EntryKind::File,
            EntryCategory::Image,
        ),
        entry(
            "a2",
            Some("p1"),
            "乙.jpg",
            EntryKind::File,
            EntryCategory::Image,
        ),
        entry(
            "a3",
            Some("p1"),
            "丙.jpg",
            EntryKind::File,
            EntryCategory::Image,
        ),
    ];
    let generation = store.begin_generation(ACCOUNT, 1).unwrap();
    store.insert_batch(ACCOUNT, generation, &entries).unwrap();
    store
        .activate_generation(
            ACCOUNT,
            generation,
            complete_coverage(),
            1,
            entries.len() as u64,
            2,
        )
        .unwrap();

    let rows = store
        .sibling_names(
            ACCOUNT,
            &[
                "a1".to_owned(),
                "root-a".to_owned(),
                "not-in-index".to_owned(),
                "a3".to_owned(),
            ],
        )
        .unwrap();

    // Unknown ids are omitted; the requested order is preserved otherwise.
    let ids: Vec<&str> = rows.iter().map(|row| row.entry_id.as_str()).collect();
    assert_eq!(ids, vec!["a1", "root-a", "a3"]);

    let a1 = &rows[0];
    assert_eq!(a1.parent_id.as_deref(), Some("p1"));
    let mut a1_siblings = a1.sibling_names.clone();
    a1_siblings.sort();
    assert_eq!(a1_siblings, vec!["丙.jpg", "乙.jpg"]);

    // Root entries answer with the parent's other children, excluding self.
    let root_a = &rows[1];
    assert_eq!(root_a.parent_id, None);
    assert!(root_a.sibling_names.contains(&"根目录乙.pdf".to_owned()));
    assert!(!root_a.sibling_names.contains(&"根目录甲.pdf".to_owned()));

    assert_eq!(rows[2].parent_id.as_deref(), Some("p1"));
}

#[test]
fn brn_05_sibling_names_without_generation_is_unavailable() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    assert!(store.sibling_names(ACCOUNT, &["a1".to_owned()]).is_err());
}
