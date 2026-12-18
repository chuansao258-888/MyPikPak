#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]

#[path = "../../core/tests/support/budget.rs"]
mod budget_support;

use budget_support::budget;
use mypikpak_core::playback::ports::{RememberedSubtitleChoice, SubtitleChoiceStore};
use mypikpak_domain::playback::{EntryId, HistoryClearScope};
use mypikpak_storage_sqlite::SqliteTransferStore;

#[test]
fn vwr_b19_migration_0021_and_choice_scope() {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteTransferStore::open(&dir.path().join("subtitle.db")).unwrap();
    let entry = EntryId("video-1".into());
    assert_eq!(store.get("acct-a", &entry).unwrap(), None);
    let choice = RememberedSubtitleChoice {
        kind: "cloud".into(),
        key: "sub-1".into(),
    };
    store.set("acct-a", &entry, &choice).unwrap();
    assert_eq!(store.get("acct-a", &entry).unwrap(), Some(choice.clone()));
    assert_eq!(store.get("acct-b", &entry).unwrap(), None);
    let off = RememberedSubtitleChoice {
        kind: "off".into(),
        key: String::new(),
    };
    store.set("acct-a", &entry, &off).unwrap();
    assert_eq!(store.get("acct-a", &entry).unwrap(), Some(off));
    store
        .clear("acct-a", &HistoryClearScope::Entry(entry.clone()))
        .unwrap();
    assert_eq!(store.get("acct-a", &entry).unwrap(), None);
}

#[test]
fn vwr_b19_off_is_remembered() {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteTransferStore::open(&dir.path().join("subtitle-off.db")).unwrap();
    let entry = EntryId("video-off".into());
    let off = RememberedSubtitleChoice {
        kind: "off".into(),
        key: String::new(),
    };
    store.set("acct", &entry, &off).unwrap();
    assert_eq!(store.get("acct", &entry).unwrap(), Some(off));
}

#[test]
fn vwr_b19_remembered_read_under_2ms() {
    use std::time::{Duration, Instant};
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteTransferStore::open(&dir.path().join("subtitle-read.db")).unwrap();
    let entry = EntryId("video".into());
    let choice = RememberedSubtitleChoice {
        kind: "cloud".into(),
        key: "subtitle".into(),
    };
    store.set("acct", &entry, &choice).unwrap();
    let mut best = Duration::MAX;
    for _ in 0..5 {
        let start = Instant::now();
        let actual = store.get("acct", &entry).unwrap();
        best = best.min(start.elapsed());
        assert_eq!(actual.as_ref(), Some(&choice));
    }
    println!("vwr_b19_remembered_read_under_2ms sqlite_best={best:?}");
    assert!(best <= budget(Duration::from_millis(2)), "{best:?}");
}
