#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod common;

use common::{ACCOUNT, accepted_item, insert, open_store, request, task};
use mypikpak_core::transfers::ports::TransferStore;
use mypikpak_domain::transfers::{
    FileIdentity, PrivatePath, StagingFile, StagingState, TransferId, TransferState,
};
use mypikpak_storage_sqlite::{
    SqliteTransferStore,
    migrations::{self, MIGRATIONS},
};
use rusqlite::Connection;

const ID: &str = "t1";

#[test]
fn trf_d02_migration_0011_is_pinned_after_0010() {
    let at = MIGRATIONS
        .iter()
        .position(|entry| entry.version == 11)
        .expect("migration 0011 is present");
    assert_eq!(MIGRATIONS[at - 1].version, 10);
    assert_eq!(
        migrations::checksum(MIGRATIONS[at].sql),
        migrations::checksum(include_str!(
            "../migrations/0011_staging_cleanup_pending.sql"
        ))
    );
}

fn staging(owner: &str) -> StagingFile {
    StagingFile {
        path: PrivatePath(format!("synthetic-staging/{owner}")),
        owner: owner.to_string(),
        identity: Some(FileIdentity {
            volume_serial: "vol-1".into(),
            file_index: format!("index-{owner}"),
        }),
    }
}

fn seeded(dir: &tempfile::TempDir) -> SqliteTransferStore {
    let store = open_store(dir);
    let mut paused = task(ID, "req-1", "e1");
    paused.state = TransferState::Paused;
    insert(
        &store,
        &request("req-1", "digest-1", vec![accepted_item("e1", ID)]),
        &[paused],
    );
    store
        .record_staging(&TransferId(ID.into()), &staging("owner-1"))
        .unwrap();
    store
}

#[test]
fn trf_d02_migration_defaults_the_cleanup_marker_to_zero() {
    let dir = tempfile::tempdir().unwrap();
    let store = seeded(&dir);
    assert!(
        pending(&store).is_empty(),
        "a recorded staging file is not pending"
    );
    let rows: i64 = Connection::open(dir.path().join("mypikpak.sqlite3"))
        .unwrap()
        .query_row(
            "SELECT staging_cleanup_pending FROM transfers WHERE transfer_id = ?1",
            [ID],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(rows, 0);
}

#[test]
fn trf_d02_cleanup_marker_round_trips_through_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mypikpak.sqlite3");
    let id = TransferId(ID.into());
    {
        let store = seeded(&dir);
        store.mark_staging_cleanup_pending(&id).unwrap();
    }
    {
        let store = SqliteTransferStore::open(&path).unwrap();
        let deferred = pending(&store);
        assert_eq!(deferred.len(), 1, "the marker survives the reopen");
        assert_eq!(deferred[0].0, id);
        assert_eq!(deferred[0].1.path, staging("owner-1").path);
        assert_eq!(deferred[0].1.owner, "owner-1");
        assert_eq!(deferred[0].1.identity, staging("owner-1").identity);
        let row = &store.load_account(ACCOUNT).unwrap()[0];
        assert_eq!(row.staging_state, StagingState::Owned);
        assert!(row.commit.is_none(), "the commit intent is not kept");
        store.clear_staging(&id).unwrap();
    }
    {
        let store = SqliteTransferStore::open(&path).unwrap();
        assert!(
            pending(&store).is_empty(),
            "a successful cleanup drops the marker"
        );
        assert!(store.load_account(ACCOUNT).unwrap()[0].staging.is_none());
    }
}

#[test]
fn trf_d02_removed_tombstone_keeps_the_staging_record_until_the_file_is_gone() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mypikpak.sqlite3");
    let id = TransferId(ID.into());
    {
        let store = seeded(&dir);
        store.mark_removed_pending_cleanup(&id).unwrap();
    }
    {
        let store = SqliteTransferStore::open(&path).unwrap();
        let row = &store.load_account(ACCOUNT).unwrap()[0];
        assert_eq!(row.state, TransferState::Removed);
        assert!(!row.removal_intent);
        assert_eq!(
            row.staging.as_ref().map(|file| file.path.clone()),
            Some(staging("owner-1").path),
            "the tombstone still names the file it owns"
        );
        let deferred = pending(&store);
        assert_eq!(deferred.len(), 1);
        assert_eq!(deferred[0].1.owner, "owner-1");
        store.mark_removed(&id).unwrap();
    }
    {
        let store = SqliteTransferStore::open(&path).unwrap();
        assert!(pending(&store).is_empty());
        let row = &store.load_account(ACCOUNT).unwrap()[0];
        assert_eq!(row.state, TransferState::Removed);
        assert!(row.staging.is_none());
    }
}

fn pending(store: &SqliteTransferStore) -> Vec<(TransferId, StagingFile)> {
    store.load_staging_cleanups().unwrap()
}
