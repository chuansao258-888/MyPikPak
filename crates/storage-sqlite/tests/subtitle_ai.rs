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
use mypikpak_core::playback::{
    ports::{RememberedSubtitleChoice, SubtitleChoiceStore},
    subtitle_ai::{
        LanguageCode, Piece, RunKey, RunState, StoredRun, TranslatedLine, ports::RunStore,
    },
};
use mypikpak_domain::{error::DomainError, playback::EntryId};
use mypikpak_storage_sqlite::{SqliteTransferStore, migrations};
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
        uploaded_name: None,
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

fn choice(kind: &str, key: &str) -> RememberedSubtitleChoice {
    RememberedSubtitleChoice {
        kind: kind.into(),
        key: key.into(),
    }
}

#[test]
fn sai_r6_the_database_keeps_an_ai_choice() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("choice.db");
    let entry = EntryId("video-ai".into());
    let ai = choice("ai", "");
    {
        let store = SqliteTransferStore::open(&path).unwrap();
        store.set("acct", &entry, &ai).unwrap();
    }
    let store = SqliteTransferStore::open(&path).unwrap();
    assert_eq!(store.get("acct", &entry).unwrap(), Some(ai));
    let cloud = choice("cloud", "file-1");
    store.set("acct", &entry, &cloud).unwrap();
    assert_eq!(store.get("acct", &entry).unwrap(), Some(cloud));
    let off = choice("off", "");
    store.set("acct", &entry, &off).unwrap();
    assert_eq!(store.get("acct", &entry).unwrap(), Some(off));
}

#[test]
fn sai_r6_the_upgrade_keeps_older_choices() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("upgrade.db");
    let rows = [
        ("acct-a", "e-embedded", "embedded", "track-1", 11_i64),
        ("acct-a", "e-cloud", "cloud", "sub-1", 12),
        ("acct-a", "e-server", "server", "srv-1", 13),
        ("acct-a", "e-off", "off", "", 14),
        ("acct-b", "e-embedded", "embedded", "track-2", 21),
        ("acct-b", "e-cloud", "cloud", "sub-2", 22),
        ("acct-b", "e-server", "server", "srv-2", 23),
        ("acct-b", "e-off", "off", "", 24),
    ];
    {
        let mut conn = rusqlite::Connection::open(&path).unwrap();
        migrations::apply(&mut conn, &migrations::MIGRATIONS[..39]).unwrap();
        for (account, entry, kind, key, updated_at) in rows {
            conn.execute(
                "INSERT INTO playback_subtitle_choice(account_scope, entry_id, kind, choice_key, updated_at) VALUES (?1, ?2, ?3, ?4, ?5)",
                rusqlite::params![account, entry, kind, key, updated_at],
            )
            .unwrap();
        }
    }
    drop(SqliteTransferStore::open(&path).unwrap());
    let conn = rusqlite::Connection::open(&path).unwrap();
    let version: i64 = conn
        .query_row("SELECT MAX(version) FROM schema_migrations", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(version, 41);
    let kept: Vec<(String, String, String, String, i64)> = conn
        .prepare(
            "SELECT account_scope, entry_id, kind, choice_key, updated_at FROM playback_subtitle_choice ORDER BY account_scope, entry_id",
        )
        .unwrap()
        .query_map([], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
            ))
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let mut expected: Vec<(String, String, String, String, i64)> = rows
        .into_iter()
        .map(|(account, entry, kind, key, updated_at)| {
            (
                account.into(),
                entry.into(),
                kind.into(),
                key.into(),
                updated_at,
            )
        })
        .collect();
    expected.sort_by(|left, right| left.0.cmp(&right.0).then(left.1.cmp(&right.1)));
    assert_eq!(kept, expected);
}

#[test]
fn sai_r6_an_unknown_kind_is_still_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("unknown.db");
    let store = SqliteTransferStore::open(&path).unwrap();
    let entry = EntryId("video-unknown".into());
    assert_eq!(
        store
            .set("acct", &entry, &choice("other", "x"))
            .unwrap_err(),
        DomainError::InvalidInput
    );
    drop(store);
    let conn = rusqlite::Connection::open(&path).unwrap();
    let refused = conn.execute(
        "INSERT INTO playback_subtitle_choice(account_scope, entry_id, kind, choice_key, updated_at) VALUES ('acct', 'video-unknown', 'other', 'x', 1)",
        [],
    );
    assert!(refused.is_err());
}
