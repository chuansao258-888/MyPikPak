#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::disallowed_methods,
    clippy::disallowed_macros
)]
#[path = "../../core/tests/support/budget.rs"]
mod budget_support;

use budget_support::budget;
use mypikpak_core::playback::subtitle_ai::{
    LanguageCode, Piece, RunKey, RunState, StoredRun, TranslatedLine, ports::RunStore,
};
use mypikpak_domain::{error::DomainError, playback::EntryId};
use mypikpak_storage_sqlite::SqliteTransferStore;
use std::time::{Duration, Instant};

fn run(account: &str, entry: &str, state: RunState, time: i64) -> StoredRun {
    StoredRun {
        request_id: "request".into(),
        key: RunKey {
            account: account.into(),
            entry: EntryId(entry.into()),
            target: LanguageCode::parse("zh").unwrap(),
        },
        asked_source: Some(LanguageCode::parse("yue").unwrap()),
        source: Some(LanguageCode::parse("ja").unwrap()),
        duration_ms: 7_200_000,
        audio_track: Some("track".into()),
        video_name: "video".into(),
        parent: Some(EntryId("folder".into())),
        done_pieces: vec![Piece {
            start_ms: 10,
            length_ms: 20,
        }],
        lines: vec![TranslatedLine {
            start_ms: 11,
            end_ms: 19,
            source: "source".into(),
            text: "translation".into(),
        }],
        state,
        uploaded: None,
        updated_at_ms: time,
    }
}
#[test]
fn sai_r6_a_run_comes_back_with_its_lines_and_pieces() {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteTransferStore::open(&dir.path().join("test.db")).unwrap();
    for state in [RunState::Stopped, RunState::UploadFailed, RunState::Done] {
        let value = run("a", "e", state, 10);
        store.save_run(&value).unwrap();
        assert_eq!(store.load_run(&value.key).unwrap(), Some(value));
    }
}
#[test]
fn sai_r6_a_failed_run_comes_back_as_stopped() {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteTransferStore::open(&dir.path().join("test.db")).unwrap();
    let failed = run(
        "a",
        "e",
        RunState::Failed(DomainError::RateLimitedFor(123)),
        10,
    );
    store.save_run(&failed).unwrap();
    let stopped = run("a", "e", RunState::Stopped, 10);
    assert_eq!(store.load_run(&failed.key).unwrap(), Some(stopped));
}
#[test]
fn sai_r6_open_uploads_are_listed_for_their_account_only() {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteTransferStore::open(&dir.path().join("test.db")).unwrap();
    let a = run("a", "one", RunState::Uploading, 1);
    let b = run("a", "two", RunState::UploadFailed, 2);
    for value in [
        &a,
        &b,
        &run("b", "three", RunState::Uploading, 3),
        &run("a", "four", RunState::Done, 4),
    ] {
        store.save_run(value).unwrap();
    }
    let found = store.list_open_uploads("a").unwrap();
    assert_eq!(found.len(), 2);
    assert!(found.contains(&a) && found.contains(&b));
}
#[test]
fn sai_r6_runs_older_than_the_limit_are_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteTransferStore::open(&dir.path().join("test.db")).unwrap();
    let old = run("a", "old", RunState::Stopped, 9);
    let kept = run("a", "kept", RunState::Stopped, 10);
    store.save_run(&old).unwrap();
    store.save_run(&kept).unwrap();
    store.delete_runs_before(10).unwrap();
    assert_eq!(store.load_run(&old.key).unwrap(), None);
    assert_eq!(store.load_run(&kept.key).unwrap(), Some(kept));
}
#[test]
fn sai_r6_a_broken_row_counts_as_missing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.db");
    let store = SqliteTransferStore::open(&path).unwrap();
    let value = run("a", "e", RunState::Uploading, 1);
    store.save_run(&value).unwrap();
    let conn = rusqlite::Connection::open(path).unwrap();
    conn.execute("UPDATE subtitle_ai_runs SET lines='broken'", [])
        .unwrap();
    assert_eq!(store.load_run(&value.key).unwrap(), None);
    assert!(store.list_open_uploads("a").unwrap().is_empty());
}
#[test]
fn sai_perf_store_round() {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteTransferStore::open(&dir.path().join("test.db")).unwrap();
    let mut value = run("a", "e", RunState::Translating, 1);
    value.lines = (0..5_000)
        .map(|i| TranslatedLine {
            start_ms: i * 1000,
            end_ms: i * 1000 + 800,
            source: "A spoken line".into(),
            text: "A translated line".into(),
        })
        .collect();
    let best = (0..5)
        .map(|_| {
            let start = Instant::now();
            store.save_run(&value).unwrap();
            start.elapsed()
        })
        .min()
        .unwrap();
    println!("sai_perf_store_round best={best:?}");
    assert!(best <= budget(Duration::from_millis(50)), "{best:?}");
}
