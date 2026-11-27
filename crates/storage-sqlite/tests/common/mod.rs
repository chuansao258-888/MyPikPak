#![allow(dead_code)]

pub mod search;

use mypikpak_core::transfers::ports::TransferStore;
use mypikpak_domain::{
    drive::{EntryCategory, EntryId},
    transfers::{
        PrivatePath, RequestItem, RequestItemOutcome, StagingState, TransferId,
        TransferRequestRecord, TransferState, TransferTask,
    },
};
use mypikpak_storage_sqlite::SqliteTransferStore;

pub const ACCOUNT: &str = "synthetic-a";

pub fn open_store(dir: &tempfile::TempDir) -> SqliteTransferStore {
    SqliteTransferStore::open(&dir.path().join("mypikpak.sqlite3")).expect("store opens")
}

pub fn task(id: &str, request_id: &str, entry: &str) -> TransferTask {
    TransferTask {
        transfer_id: TransferId(id.to_string()),
        account_scope: ACCOUNT.to_string(),
        request_id: request_id.to_string(),
        source_entry_id: EntryId(entry.to_string()),
        source_identity: format!("identity-{entry}"),
        display_name: format!("{entry}.bin"),
        category: EntryCategory::Video,
        relative_dir: String::new(),
        total_bytes: Some(1024),
        transferred_bytes: 0,
        state: TransferState::Queued,
        staging_state: StagingState::None,
        staging: None,
        destination_path: PrivatePath("synthetic-destination".to_string()),
        destination_label: "下载".to_string(),
        commit: None,
        final_file: None,
        removal_intent: false,
        error_code: None,
        created_at_ms: 1_700_000_000_000,
        updated_at_ms: 1_700_000_000_000,
        completed_at_ms: None,
    }
}

pub fn accepted_item(entry: &str, transfer_id: &str) -> RequestItem {
    RequestItem {
        item_key: format!("{entry}\u{1f}"),
        source_entry_id: EntryId(entry.to_string()),
        outcome: RequestItemOutcome::Accepted,
        transfer_id: Some(TransferId(transfer_id.to_string())),
        error_code: None,
    }
}

pub fn request(request_id: &str, digest: &str, items: Vec<RequestItem>) -> TransferRequestRecord {
    TransferRequestRecord {
        account_scope: ACCOUNT.to_string(),
        request_id: request_id.to_string(),
        request_digest: digest.to_string(),
        created_at_ms: 1_700_000_000_000,
        items,
    }
}

pub fn insert(
    store: &SqliteTransferStore,
    request: &TransferRequestRecord,
    tasks: &[TransferTask],
) {
    store
        .insert_request_and_tasks(request, tasks)
        .expect("insert succeeds");
}
