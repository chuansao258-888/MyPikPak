use std::sync::Arc;

use mypikpak_core::search::ports::{IndexedEntry, SearchIndexStore};
use mypikpak_domain::{
    drive::{EntryCategory, EntryKind},
    search::{CoverageCompleteness, CoverageReason, CoverageSource, SearchCoverage},
};
use mypikpak_storage_sqlite::SqliteTransferStore;

pub const A: &str = "synthetic-a";
pub const B: &str = "synthetic-b";

pub fn open(dir: &tempfile::TempDir) -> Arc<SqliteTransferStore> {
    Arc::new(SqliteTransferStore::open(&dir.path().join("mypikpak.sqlite3")).expect("store opens"))
}

pub fn coverage(complete: bool) -> SearchCoverage {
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

pub fn row(id: &str, name: &str, time: Option<i64>) -> IndexedEntry {
    let folded: String = name.chars().flat_map(char::to_lowercase).collect();
    IndexedEntry {
        width: None,
        height: None,
        entry_id: id.into(),
        parent_id: None,
        display_name: name.into(),
        folded_name: folded,
        entry_kind: EntryKind::File,
        category: EntryCategory::Doc,
        size_bytes: Some(10),
        content_hash: None,
        modified_at_ms: time,
        created_at_ms: time,
        starred: false,
        shared: Some(false),
        uploaded: Some(false),
    }
}

pub fn build(store: &Arc<SqliteTransferStore>, account: &str, entries: &[IndexedEntry]) -> i64 {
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
