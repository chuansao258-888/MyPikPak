#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! LUP L1 storage rules: the one-transaction settle (B12), the portion
//! transaction (B11), failed counts from rows (B15), duplicate refusal and
//! replay (B19), restart reads (B13) and the query plans of migration 0032.

use mypikpak_core::transfers::ports::{InsertOutcome, TransferStore};
use mypikpak_domain::{
    drive::EntryId,
    transfers::{
        OperationId, PrivatePath, SourceFingerprint, SourceGrantId, TransferId,
        TransferRequestRecord, TransferState, UploadAdmission, UploadFolderJobRecord,
        UploadFolderJobState, UploadTaskRecord,
    },
};
use mypikpak_storage_sqlite::{SqliteTransferStore, migrations};
use rusqlite::Connection;

const ACCOUNT: &str = "synthetic-a";

fn header(request: &str) -> TransferRequestRecord {
    TransferRequestRecord {
        account_scope: ACCOUNT.into(),
        request_id: request.into(),
        request_digest: format!("upload:{request}"),
        created_at_ms: 1,
        items: Vec::new(),
    }
}

fn job(job_id: &str, request: &str, root: &str, position: u32) -> UploadFolderJobRecord {
    UploadFolderJobRecord {
        job_id: job_id.into(),
        account: ACCOUNT.into(),
        request_id: request.into(),
        position,
        source_root: PrivatePath(root.into()),
        display_name: "folder".into(),
        target: Some(EntryId("target-1".into())),
        target_parent: None,
        target_label: "cloud".into(),
        state: UploadFolderJobState::Running,
        reason: None,
        cursor: None,
        files_total: Some(800),
        bytes_total: Some(800 * 6),
        files_done: 0,
        bytes_done: 0,
        files_skipped: 0,
        resent: false,
        created_at: 1,
        updated_at: 1,
        completed_at: None,
    }
}

fn task(job_id: &str, request: &str, ordinal: u64) -> UploadTaskRecord {
    UploadTaskRecord {
        transfer_id: TransferId(format!("u-{job_id}-{ordinal}")),
        account: ACCOUNT.into(),
        request_id: request.into(),
        item_key: format!("{job_id}:{ordinal:010}"),
        grant_id: SourceGrantId(format!("grant-{job_id}")),
        source: PrivatePath(format!("private/{job_id}/{ordinal}.bin")),
        fingerprint: SourceFingerprint {
            size_bytes: 6,
            modified_at_unix_ms: 1,
            identity: Some("identity".into()),
            content_hash: None,
        },
        target: Some(EntryId("target-1".into())),
        target_label: "cloud".into(),
        relative_dir: String::new(),
        name: format!("{ordinal}.bin"),
        operation: OperationId(format!("upload-job-{job_id}-{ordinal}")),
        state: TransferState::Queued,
        bytes: 0,
        attempt: 0,
        error: None,
        created_at: 1,
        completed_at: None,
        receipt: None,
        needs_reprobe: false,
        create_issued: false,
        remote_file_id: None,
        remote_task_id: None,
    }
}

fn empty_admission(request: &str) -> UploadAdmission {
    UploadAdmission {
        request_id: request.into(),
        items: Vec::new(),
        expanded_file_count: 0,
        empty_directory_count: 0,
    }
}

fn admit(store: &SqliteTransferStore, request: &str, jobs: &[UploadFolderJobRecord]) {
    let outcome = store
        .insert_upload_folder_jobs(&header(request), jobs, &empty_admission(request), &[])
        .unwrap();
    assert!(matches!(outcome.outcome, InsertOutcome::Inserted));
}

fn open(dir: &tempfile::TempDir) -> SqliteTransferStore {
    SqliteTransferStore::open(&dir.path().join("jobs.sqlite3")).unwrap()
}

#[test]
fn lup_b11_portion_writes_tasks_ledger_and_cursor_in_one_transaction() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    admit(&store, "req-1", &[job("j1", "req-1", "private/root", 0)]);
    let tasks: Vec<_> = (0..3).map(|ordinal| task("j1", "req-1", ordinal)).collect();
    store
        .write_upload_folder_portion(ACCOUNT, "j1", Some("2.bin"), 1, 6, &tasks)
        .unwrap();
    let loaded = store.load_upload_folder_job_tasks(ACCOUNT).unwrap();
    assert_eq!(loaded.len(), 3);
    assert!(loaded.iter().all(|(job_id, _)| job_id == "j1"));
    let jobs = store.load_upload_folder_jobs(ACCOUNT).unwrap();
    assert_eq!(jobs[0].cursor.as_deref(), Some("2.bin"));
    assert_eq!(jobs[0].files_skipped, 1);
    assert_eq!(jobs[0].bytes_done, 6);
    // The ledger rows exist (one per task).
    let conn = Connection::open(dir.path().join("jobs.sqlite3")).unwrap();
    let ledger: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM cloud_operation_ledger WHERE request_id='req-1'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(ledger, 3);
    // A portion for an unknown job fails and leaves nothing behind.
    assert!(
        store
            .write_upload_folder_portion(ACCOUNT, "missing", None, 0, 0, &tasks)
            .is_err()
    );
    let after: i64 = conn
        .query_row("SELECT COUNT(*) FROM upload_tasks", [], |row| row.get(0))
        .unwrap();
    assert_eq!(after, 3);
}

#[test]
fn lup_b12_complete_is_one_call_one_transaction_and_never_double_counts() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    admit(&store, "req-1", &[job("j1", "req-1", "private/root", 0)]);
    let record = task("j1", "req-1", 0);
    store
        .write_upload_folder_portion(
            ACCOUNT,
            "j1",
            Some("0.bin"),
            0,
            0,
            std::slice::from_ref(&record),
        )
        .unwrap();
    store
        .save_upload_multipart_session(&record.transfer_id, "upload-1", "remote-1", 1024)
        .unwrap();
    store
        .complete_upload_folder_file(ACCOUNT, "j1", &record.transfer_id, 6)
        .unwrap();
    let jobs = store.load_upload_folder_jobs(ACCOUNT).unwrap();
    assert_eq!(jobs[0].files_done, 1);
    assert_eq!(jobs[0].bytes_done, 6);
    // Task row, ledger row and multipart checkpoint are gone with the counts.
    assert!(store.load_uploads(ACCOUNT).unwrap().is_empty());
    assert!(
        store
            .load_upload_folder_job_tasks(ACCOUNT)
            .unwrap()
            .is_empty()
    );
    assert!(
        store
            .load_upload_multipart_checkpoint(&record.transfer_id)
            .unwrap()
            .is_none()
    );
    let conn = Connection::open(dir.path().join("jobs.sqlite3")).unwrap();
    let ledger: i64 = conn
        .query_row("SELECT COUNT(*) FROM cloud_operation_ledger", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(ledger, 0);
    // A second settle of the same file fails and does not count again.
    assert!(
        store
            .complete_upload_folder_file(ACCOUNT, "j1", &record.transfer_id, 6)
            .is_err()
    );
    let jobs = store.load_upload_folder_jobs(ACCOUNT).unwrap();
    assert_eq!(jobs[0].files_done, 1);
    assert_eq!(jobs[0].bytes_done, 6);
}

#[test]
fn lup_b12_failed_settle_rolls_back_counts_and_rows_together() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    admit(&store, "req-1", &[job("j1", "req-1", "private/root", 0)]);
    let record = task("j1", "req-1", 0);
    store
        .write_upload_folder_portion(
            ACCOUNT,
            "j1",
            Some("0.bin"),
            0,
            0,
            std::slice::from_ref(&record),
        )
        .unwrap();
    // Wrong job id: the delete finds no row, so the whole call must fail
    // without touching the counts.
    assert!(
        store
            .complete_upload_folder_file(ACCOUNT, "other", &record.transfer_id, 6)
            .is_err()
    );
    let jobs = store.load_upload_folder_jobs(ACCOUNT).unwrap();
    assert_eq!(jobs[0].files_done, 0);
    assert_eq!(jobs[0].bytes_done, 0);
    assert_eq!(
        store.load_upload_folder_job_tasks(ACCOUNT).unwrap().len(),
        1
    );
}

#[test]
fn lup_b15_failed_files_are_counted_from_rows_and_paged_by_cursor() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    admit(&store, "req-1", &[job("j1", "req-1", "private/root", 0)]);
    let tasks: Vec<_> = (0..5).map(|ordinal| task("j1", "req-1", ordinal)).collect();
    store
        .write_upload_folder_portion(ACCOUNT, "j1", Some("4.bin"), 0, 0, &tasks)
        .unwrap();
    for record in &tasks[..3] {
        let mut failed = record.clone();
        failed.state = TransferState::Failed;
        failed.error = Some("network_failed".into());
        store
            .save_upload(&failed, TransferState::Queued, 0)
            .unwrap();
    }
    assert_eq!(
        store.count_upload_folder_failures(ACCOUNT, "j1").unwrap(),
        3
    );
    let page = store
        .read_upload_folder_failures(ACCOUNT, "j1", None, 2)
        .unwrap();
    assert_eq!(page.len(), 2);
    assert_eq!(page[0].relative_path, "0.bin");
    assert_eq!(page[0].reason.as_deref(), Some("network_failed"));
    let cursor = format!("j1:{:010}", 1);
    let next = store
        .read_upload_folder_failures(ACCOUNT, "j1", Some(&cursor), 2)
        .unwrap();
    assert_eq!(next.len(), 1);
    assert_eq!(next[0].relative_path, "2.bin");
    // Failed rows never load as open job tasks (engine start leaves them out).
    let open_tasks = store.load_upload_folder_job_tasks(ACCOUNT).unwrap();
    assert_eq!(open_tasks.len(), 2);
    let failed_tasks = store
        .load_upload_folder_failed_tasks(ACCOUNT, "j1")
        .unwrap();
    assert_eq!(failed_tasks.len(), 3);
}

#[test]
fn lup_b19_same_root_and_target_reuses_the_live_job_and_replay_answers_from_jobs() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    admit(&store, "req-1", &[job("j1", "req-1", "private/root", 0)]);
    let again = store
        .insert_upload_folder_jobs(
            &header("req-2"),
            &[job("j2", "req-2", "private/root", 0)],
            &empty_admission("req-2"),
            &[],
        )
        .unwrap();
    assert!(matches!(again.outcome, InsertOutcome::Inserted));
    assert!(again.inserted.is_empty());
    assert_eq!(again.existing.len(), 1);
    assert_eq!(again.existing[0].job_id, "j1");
    assert_eq!(store.load_upload_folder_jobs(ACCOUNT).unwrap().len(), 1);
    // A different target is a different job.
    let mut other_target = job("j3", "req-3", "private/root", 0);
    other_target.target = Some(EntryId("target-2".into()));
    admit(&store, "req-3", &[other_target]);
    assert_eq!(store.load_upload_folder_jobs(ACCOUNT).unwrap().len(), 2);
    // A repeated request id replays from upload_folder_jobs.
    let replay = store
        .insert_upload_folder_jobs(
            &header("req-1"),
            &[job("j9", "req-1", "private/root", 0)],
            &empty_admission("req-1"),
            &[],
        )
        .unwrap();
    assert!(matches!(replay.outcome, InsertOutcome::Replayed(_)));
    let jobs = store.replay_upload_folder_jobs(ACCOUNT, "req-1").unwrap();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].job_id, "j1");
}

/// LC-108: the task cap counts only jobs whose state may still send files.
#[test]
fn lc108_the_store_counts_only_folders_that_may_send() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    let make = |id: &str, request: &str, position: u32, state| {
        let mut record = job(id, request, &format!("private/{id}"), position);
        record.state = state;
        record.files_total = Some(800);
        record
    };
    admit(
        &store,
        "req-1",
        &[
            make("paused", "req-1", 0, UploadFolderJobState::Running),
            make("stopped", "req-1", 1, UploadFolderJobState::Running),
            make("running", "req-1", 2, UploadFolderJobState::Running),
            make("counting", "req-1", 3, UploadFolderJobState::Counting),
        ],
    );

    let portion = |id: &str, start: u64, count: u64| {
        (start..start + count)
            .map(|ordinal| task(id, "req-1", ordinal))
            .collect::<Vec<_>>()
    };
    store
        .write_upload_folder_portion(
            ACCOUNT,
            "paused",
            Some("149.bin"),
            0,
            0,
            &portion("paused", 0, 150),
        )
        .unwrap();
    store
        .set_upload_folder_job_state(ACCOUNT, "paused", UploadFolderJobState::Paused, None, None)
        .unwrap();
    store
        .write_upload_folder_portion(
            ACCOUNT,
            "stopped",
            Some("149.bin"),
            0,
            0,
            &portion("stopped", 0, 150),
        )
        .unwrap();
    store
        .set_upload_folder_job_state(
            ACCOUNT,
            "stopped",
            UploadFolderJobState::Stopped,
            None,
            None,
        )
        .unwrap();
    store
        .write_upload_folder_portion(
            ACCOUNT,
            "running",
            Some("149.bin"),
            0,
            0,
            &portion("running", 0, 150),
        )
        .unwrap();
    store
        .write_upload_folder_portion(
            ACCOUNT,
            "running",
            Some("299.bin"),
            0,
            0,
            &portion("running", 150, 150),
        )
        .unwrap();

    assert!(
        store
            .write_upload_folder_portion(
                ACCOUNT,
                "counting",
                Some("0.bin"),
                0,
                0,
                &portion("counting", 0, 1)
            )
            .is_err()
    );
    store
        .set_upload_folder_job_state(ACCOUNT, "running", UploadFolderJobState::Paused, None, None)
        .unwrap();
    store
        .write_upload_folder_portion(
            ACCOUNT,
            "counting",
            Some("0.bin"),
            0,
            0,
            &portion("counting", 0, 1),
        )
        .unwrap();
}

#[test]
fn lup_b13_restart_loads_jobs_and_open_tasks_but_not_failed_rows() {
    let dir = tempfile::tempdir().unwrap();
    {
        let store = open(&dir);
        admit(&store, "req-1", &[job("j1", "req-1", "private/root", 0)]);
        let tasks: Vec<_> = (0..3).map(|ordinal| task("j1", "req-1", ordinal)).collect();
        store
            .write_upload_folder_portion(ACCOUNT, "j1", Some("2.bin"), 0, 0, &tasks)
            .unwrap();
        let mut failed = tasks[0].clone();
        failed.state = TransferState::Failed;
        failed.error = Some("file_failed".into());
        store
            .save_upload(&failed, TransferState::Queued, 0)
            .unwrap();
        store
            .complete_upload_folder_file(ACCOUNT, "j1", &tasks[1].transfer_id, 6)
            .unwrap();
    }
    let reopened = open(&dir);
    let jobs = reopened.load_upload_folder_jobs(ACCOUNT).unwrap();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].cursor.as_deref(), Some("2.bin"));
    assert_eq!(jobs[0].files_done, 1);
    let open_tasks = reopened.load_upload_folder_job_tasks(ACCOUNT).unwrap();
    assert_eq!(open_tasks.len(), 1);
    assert_eq!(open_tasks[0].1.transfer_id, tasks_id("j1", 2));
    // Normal uploads never see the job rows.
    assert!(reopened.load_uploads(ACCOUNT).unwrap().is_empty());
}

fn tasks_id(job_id: &str, ordinal: u64) -> TransferId {
    TransferId(format!("u-{job_id}-{ordinal}"))
}

#[test]
fn lup_b16_remove_job_deletes_rows_ledger_and_checkpoints() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    admit(&store, "req-1", &[job("j1", "req-1", "private/root", 0)]);
    let tasks: Vec<_> = (0..2).map(|ordinal| task("j1", "req-1", ordinal)).collect();
    store
        .write_upload_folder_portion(ACCOUNT, "j1", Some("1.bin"), 0, 0, &tasks)
        .unwrap();
    store
        .save_upload_multipart_session(&tasks[0].transfer_id, "upload-1", "remote-1", 1024)
        .unwrap();
    store.remove_upload_folder_job(ACCOUNT, "j1").unwrap();
    assert!(store.load_upload_folder_jobs(ACCOUNT).unwrap().is_empty());
    assert!(
        store
            .load_upload_folder_job_tasks(ACCOUNT)
            .unwrap()
            .is_empty()
    );
    assert!(
        store
            .load_upload_multipart_checkpoint(&tasks[0].transfer_id)
            .unwrap()
            .is_none()
    );
    let conn = Connection::open(dir.path().join("jobs.sqlite3")).unwrap();
    let ledger: i64 = conn
        .query_row("SELECT COUNT(*) FROM cloud_operation_ledger", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(ledger, 0);
}

#[test]
fn lup_b10_scan_result_finishes_counting_without_touching_paused_jobs() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    let mut counting = job("j1", "req-1", "private/root", 0);
    counting.state = UploadFolderJobState::Counting;
    counting.files_total = None;
    counting.bytes_total = None;
    let mut paused = job("j2", "req-1", "private/other", 1);
    paused.state = UploadFolderJobState::Paused;
    admit(&store, "req-1", &[counting, paused]);
    store
        .record_upload_folder_scan(ACCOUNT, "j1", 800, 4800)
        .unwrap();
    store
        .record_upload_folder_scan(ACCOUNT, "j2", 10, 60)
        .unwrap();
    let jobs = store.load_upload_folder_jobs(ACCOUNT).unwrap();
    assert_eq!(jobs[0].state, UploadFolderJobState::Running);
    assert_eq!(jobs[0].files_total, Some(800));
    assert_eq!(jobs[1].state, UploadFolderJobState::Paused);
    assert_eq!(jobs[1].files_total, Some(10));
}

#[test]
fn lup_b18_missing_after_resend_becomes_failed_rows_without_running() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    admit(&store, "req-1", &[job("j1", "req-1", "private/root", 0)]);
    let mut final_job = store.load_upload_folder_jobs(ACCOUNT).unwrap().remove(0);
    final_job.state = UploadFolderJobState::Done;
    final_job.files_total = Some(1);
    final_job.bytes_total = Some(6);
    final_job.completed_at = Some(1);
    store
        .finish_upload_folder_comparison(
            &final_job,
            &[("7.bin".into(), "missing_after_retry".into())],
        )
        .unwrap();
    assert_eq!(
        store.count_upload_folder_failures(ACCOUNT, "j1").unwrap(),
        1
    );
    assert!(
        store
            .load_upload_folder_job_tasks(ACCOUNT)
            .unwrap()
            .is_empty()
    );
    let page = store
        .read_upload_folder_failures(ACCOUNT, "j1", None, 100)
        .unwrap();
    assert_eq!(page[0].reason.as_deref(), Some("missing_after_retry"));
}

/// F2: a folder-only admission has a request header and no item rows; the
/// replay must answer with an empty admission, not `storage_failed`.
#[test]
fn lup_f2_folder_only_admission_replays_as_empty_and_reads_its_jobs() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    admit(&store, "req-1", &[job("j1", "req-1", "private/root", 0)]);
    let admission = store.replay_upload(ACCOUNT, "req-1").unwrap();
    assert_eq!(admission.request_id, "req-1");
    assert!(admission.items.is_empty());
    assert_eq!(admission.expanded_file_count, 0);
    let jobs = store.replay_upload_folder_jobs(ACCOUNT, "req-1").unwrap();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].job_id, "j1");
    // A second admission with the same request id is a replay.
    let replay = store
        .insert_upload_folder_jobs(
            &header("req-1"),
            &[job("j2", "req-1", "private/other", 0)],
            &empty_admission("req-1"),
            &[],
        )
        .unwrap();
    assert!(matches!(replay.outcome, InsertOutcome::Replayed(_)));
    assert!(replay.inserted.is_empty());
}

#[test]
fn lupb2_3_lupb2_4_lupb2_17_comparison_replaces_live_counts_and_worker_failure_rows() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    admit(&store, "req-1", &[job("j1", "req-1", "private/root", 0)]);
    let record = task("j1", "req-1", 0);
    store
        .write_upload_folder_portion(
            ACCOUNT,
            "j1",
            Some("0.bin"),
            0,
            0,
            std::slice::from_ref(&record),
        )
        .unwrap();
    store
        .complete_upload_folder_file(ACCOUNT, "j1", &record.transfer_id, 6)
        .unwrap();
    let mut resend = record;
    resend.transfer_id = TransferId("u-j1-resend".into());
    resend.operation = OperationId("upload-job-resend-j1-0".into());
    let paths = ["0.bin".into()];
    store
        .mark_upload_folder_resend(ACCOUNT, "j1", &paths)
        .unwrap();
    assert!(store.load_upload_folder_jobs(ACCOUNT).unwrap()[0].resent);
    store
        .admit_upload_folder_pending(ACCOUNT, "j1", &paths, &[resend.clone()])
        .unwrap();
    resend.state = TransferState::Failed;
    resend.error = Some("file_failed".into());
    store
        .save_upload(&resend, TransferState::Queued, 0)
        .unwrap();
    let mut final_job = store.load_upload_folder_jobs(ACCOUNT).unwrap().remove(0);
    assert_eq!((final_job.files_done, final_job.bytes_done), (1, 6));
    final_job.state = UploadFolderJobState::Done;
    final_job.files_total = Some(2);
    final_job.bytes_total = Some(12);
    final_job.completed_at = Some(1);
    // One previously successful source disappeared. The final walk saw a
    // new missing path and a different file already in the target.
    let missing = [("new.bin".into(), "missing_after_retry".into())];
    store
        .finish_upload_folder_comparison(&final_job, &missing)
        .unwrap();
    assert!(
        store
            .finish_upload_folder_comparison(&final_job, &missing)
            .is_err()
    );
    let persisted = store.load_upload_folder_jobs(ACCOUNT).unwrap().remove(0);
    let failed = store.count_upload_folder_failures(ACCOUNT, "j1").unwrap();
    assert_eq!(persisted.files_done + persisted.files_skipped + failed, 2);
    assert_eq!(
        (persisted.files_done, persisted.bytes_done, failed),
        (1, 6, 1)
    );
    let failures = store
        .read_upload_folder_failures(ACCOUNT, "j1", None, 100)
        .unwrap();
    assert_eq!(failures[0].relative_path, "new.bin");
    let conn = Connection::open(dir.path().join("jobs.sqlite3")).unwrap();
    let ledger: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM cloud_operation_ledger WHERE request_id='req-1'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        ledger, 0,
        "comparison-only failures have no upload ledger rows"
    );
}

/// F8: a state change writes only its own columns; concurrent done counts
/// and the durable totals survive a stop.
#[test]
fn lup_f8_state_update_keeps_counts_and_totals() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    admit(&store, "req-1", &[job("j1", "req-1", "private/root", 0)]);
    let record = task("j1", "req-1", 0);
    store
        .write_upload_folder_portion(
            ACCOUNT,
            "j1",
            Some("0.bin"),
            1,
            6,
            std::slice::from_ref(&record),
        )
        .unwrap();
    store
        .complete_upload_folder_file(ACCOUNT, "j1", &record.transfer_id, 6)
        .unwrap();
    store
        .set_upload_folder_job_state(
            ACCOUNT,
            "j1",
            UploadFolderJobState::Stopped,
            Some("cancelled"),
            None,
        )
        .unwrap();
    let jobs = store.load_upload_folder_jobs(ACCOUNT).unwrap();
    assert_eq!(jobs[0].state, UploadFolderJobState::Stopped);
    assert_eq!(jobs[0].reason.as_deref(), Some("cancelled"));
    assert_eq!(jobs[0].files_done, 1);
    assert_eq!(jobs[0].files_skipped, 1);
    assert_eq!(jobs[0].bytes_done, 12);
    assert_eq!(jobs[0].cursor.as_deref(), Some("0.bin"));
}

/// F11b: a recreated target updates the job row and every task row of it.
#[test]
fn lup_f11b_retarget_writes_every_task_row_of_the_job() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    admit(&store, "req-1", &[job("j1", "req-1", "private/root", 0)]);
    let tasks: Vec<_> = (0..2).map(|ordinal| task("j1", "req-1", ordinal)).collect();
    store
        .write_upload_folder_portion(ACCOUNT, "j1", Some("1.bin"), 0, 0, &tasks)
        .unwrap();
    store
        .set_upload_folder_job_target(ACCOUNT, "j1", Some(&EntryId("target-2".into())))
        .unwrap();
    let jobs = store.load_upload_folder_jobs(ACCOUNT).unwrap();
    assert_eq!(jobs[0].target, Some(EntryId("target-2".into())));
    let open = store.load_upload_folder_job_tasks(ACCOUNT).unwrap();
    assert_eq!(open.len(), 2);
    assert!(
        open.iter()
            .all(|(_, task)| task.target == Some(EntryId("target-2".into())))
    );
}

/// F12: a foreign account can neither read nor mutate a job by its id.
#[test]
fn lup_f12_foreign_account_statements_touch_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    admit(&store, "req-1", &[job("j1", "req-1", "private/root", 0)]);
    let record = task("j1", "req-1", 0);
    store
        .write_upload_folder_portion(
            ACCOUNT,
            "j1",
            Some("0.bin"),
            0,
            0,
            std::slice::from_ref(&record),
        )
        .unwrap();
    let mut failed = record.clone();
    failed.state = TransferState::Failed;
    failed.error = Some("file_failed".into());
    store
        .save_upload(&failed, TransferState::Queued, 0)
        .unwrap();
    let foreign = "synthetic-b";
    assert_eq!(
        store.count_upload_folder_failures(foreign, "j1").unwrap(),
        0
    );
    assert!(
        store
            .read_upload_folder_failures(foreign, "j1", None, 10)
            .unwrap()
            .is_empty()
    );
    assert!(
        store
            .load_upload_folder_failed_tasks(foreign, "j1")
            .unwrap()
            .is_empty()
    );
    assert!(
        store
            .set_upload_folder_job_state(foreign, "j1", UploadFolderJobState::Stopped, None, None)
            .is_err()
    );
    assert!(store.remove_upload_folder_job(foreign, "j1").is_err());
    assert!(
        store
            .write_upload_folder_portion(foreign, "j1", None, 0, 0, &[])
            .is_err()
    );
    assert!(
        store
            .record_upload_folder_scan(foreign, "j1", 1, 1)
            .is_err()
    );
    assert!(store.mark_upload_folder_resend(foreign, "j1", &[]).is_err());
    assert_eq!(store.load_upload_folder_jobs(ACCOUNT).unwrap().len(), 1);
    assert_eq!(
        store.count_upload_folder_failures(ACCOUNT, "j1").unwrap(),
        1
    );
}

/// F4b/F7: retrying failed rows replaces them with fresh queued rows under
/// the same item key, so ledger keys never collide.
#[test]
fn lupb2_6_retry_marks_paths_and_reopens_job_atomically() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    admit(&store, "req-1", &[job("j1", "req-1", "private/root", 0)]);
    let record = task("j1", "req-1", 0);
    store
        .write_upload_folder_portion(
            ACCOUNT,
            "j1",
            Some("0.bin"),
            0,
            0,
            std::slice::from_ref(&record),
        )
        .unwrap();
    let mut failed = record.clone();
    failed.state = TransferState::Failed;
    failed.error = Some("file_failed".into());
    store
        .save_upload(&failed, TransferState::Queued, 0)
        .unwrap();
    let mut completed = store.load_upload_folder_jobs(ACCOUNT).unwrap().remove(0);
    completed.state = UploadFolderJobState::Done;
    completed.files_total = Some(1);
    completed.bytes_total = Some(6);
    completed.completed_at = Some(1);
    store
        .finish_upload_folder_comparison(&completed, &[("0.bin".into(), "file_failed".into())])
        .unwrap();
    assert!(store.mark_upload_folder_retry(ACCOUNT, "j1").unwrap());
    drop(store);
    let store = open(&dir);
    assert_eq!(
        store.count_upload_folder_failures(ACCOUNT, "j1").unwrap(),
        0
    );
    let running = store.load_upload_folder_jobs(ACCOUNT).unwrap().remove(0);
    assert_eq!(running.state, UploadFolderJobState::Running);
    assert!(running.completed_at.is_none());
    assert!(
        store
            .load_upload_folder_job_tasks(ACCOUNT)
            .unwrap()
            .is_empty()
    );
    let paths = store
        .load_upload_folder_pending(ACCOUNT, "j1", 150)
        .unwrap();
    assert_eq!(paths, ["0.bin"]);
    let mut retried = record;
    retried.transfer_id = TransferId("u-j1-retry".into());
    retried.operation = OperationId("upload-job-j1-retry".into());
    store
        .admit_upload_folder_pending(ACCOUNT, "j1", &paths, &[retried.clone()])
        .unwrap();
    let open = store.load_upload_folder_job_tasks(ACCOUNT).unwrap();
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].1.transfer_id, retried.transfer_id);
}

/// Every LUP query is a SEARCH on one of the migration-0032 indexes (plan §4),
/// checked on a fixture with all migrations and 300 jobs.
#[test]
fn lup_eqp_folder_job_queries_search_the_new_indexes() {
    let mut conn = Connection::open_in_memory().unwrap();
    migrations::apply(&mut conn, migrations::MIGRATIONS).unwrap();
    seed_jobs(&mut conn, 300, 3);
    conn.execute_batch("ANALYZE").unwrap();
    let plans: &[(&str, &str, &[&str])] = &[
        (
            "SELECT job_id FROM upload_folder_jobs WHERE account_scope=?1 ORDER BY position",
            "idx_upload_folder_jobs_account_position",
            &[ACCOUNT],
        ),
        (
            "SELECT COUNT(*) FROM upload_tasks WHERE account_scope=?1 AND folder_job_id=?2 AND state='failed'",
            "idx_upload_tasks_folder_job",
            &[ACCOUNT, "j0"],
        ),
        (
            "SELECT upload_id FROM upload_tasks WHERE folder_job_id=?1 AND state='failed' AND item_key>?2 ORDER BY item_key LIMIT 100",
            "idx_upload_tasks_folder_job",
            &["j0", "j0:0000000000"],
        ),
        (
            "SELECT t.upload_id FROM upload_folder_jobs j JOIN upload_tasks t ON t.folder_job_id = j.job_id \
             WHERE j.account_scope=?1 AND t.state NOT IN ('failed','removed','completed')",
            "idx_upload_tasks_folder_job",
            &[ACCOUNT],
        ),
        (
            "SELECT job_id FROM upload_folder_jobs WHERE account_scope=?1 AND source_root=?2 AND target_folder_id IS ?3 AND state <> 'done' ORDER BY position LIMIT 1",
            "idx_upload_folder_jobs_account_position",
            &[ACCOUNT, "private/root-0", "target-1"],
        ),
        (
            FILE_OF_JOB,
            "idx_upload_tasks_job_item (folder_job_id=? AND item_key=?)",
            &[ACCOUNT, "j0", "j0:0000000000"],
        ),
    ];
    for (sql, index, params) in plans {
        let detail = explain(&mut conn, sql, params);
        assert!(
            detail.contains("SEARCH") && detail.contains(index),
            "query must SEARCH {index}: {sql}\nplan: {detail}"
        );
    }
}

/// The read before the insert of each file of a portion.
const FILE_OF_JOB: &str = "SELECT upload_id, operation_id FROM upload_tasks
             WHERE account_scope=?1 AND folder_job_id=?2 AND item_key=?3";

/// LUPB3-4: one of 1 000 failed rows of a job is found without a step over the others.
#[test]
fn lupb3_4_a_file_of_a_job_is_found_without_visiting_the_other_rows() {
    let mut conn = Connection::open_in_memory().unwrap();
    migrations::apply(&mut conn, migrations::MIGRATIONS).unwrap();
    seed_jobs(&mut conn, 1, 1_000);
    conn.execute("UPDATE upload_tasks SET state='failed'", [])
        .unwrap();
    let mut stmt = conn.prepare(FILE_OF_JOB).unwrap();
    let found: String = stmt
        .query_row([ACCOUNT, "j0", "j0:0000000999"], |row| row.get(0))
        .unwrap();
    assert_eq!(found, "u-j0-999");
    let steps = stmt.get_status(rusqlite::StatementStatus::VmStep);
    assert!(
        (1..200).contains(&steps),
        "{steps} steps; every row visited takes at least one"
    );
}

/// LUPB3-1: marks that a check knows nothing of refuse the end of the job and
/// stay for the next reader.
#[test]
fn lupb3_1_a_job_with_marked_files_cannot_end() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    admit(&store, "req-1", &[job("j1", "req-1", "private/root", 0)]);
    let record = task("j1", "req-1", 0);
    store
        .write_upload_folder_portion(
            ACCOUNT,
            "j1",
            Some("0.bin"),
            0,
            0,
            std::slice::from_ref(&record),
        )
        .unwrap();
    let mut failed = record;
    failed.state = TransferState::Failed;
    failed.error = Some("file_failed".into());
    store
        .save_upload(&failed, TransferState::Queued, 0)
        .unwrap();
    let mut ended = store.load_upload_folder_jobs(ACCOUNT).unwrap().remove(0);
    ended.state = UploadFolderJobState::Done;
    ended.files_total = Some(1);
    ended.bytes_total = Some(6);
    ended.completed_at = Some(1);
    let missing = [("0.bin".into(), "file_failed".into())];
    assert!(store.mark_upload_folder_retry(ACCOUNT, "j1").unwrap());
    assert!(
        store
            .finish_upload_folder_comparison(&ended, &missing)
            .is_err()
    );
    let kept = store.load_upload_folder_jobs(ACCOUNT).unwrap().remove(0);
    assert_eq!(kept.state, UploadFolderJobState::Running);
    assert!(!kept.resent, "the retry of the user is not the re-send");
    assert_eq!(
        store
            .load_upload_folder_pending(ACCOUNT, "j1", 150)
            .unwrap(),
        ["0.bin"]
    );
}

/// LUPB3-3: a job whose count failed is still counting when its last file has
/// ended; it sends lost files again and ends with the totals of the comparison.
#[test]
fn lupb3_3_a_counting_job_resends_and_ends_by_the_comparison() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    let mut counting = job("j1", "req-1", "private/root", 0);
    counting.state = UploadFolderJobState::Counting;
    counting.files_total = None;
    counting.bytes_total = None;
    admit(&store, "req-1", &[counting]);
    let paths = ["0.bin".into()];
    store
        .mark_upload_folder_resend(ACCOUNT, "j1", &paths)
        .unwrap();
    let resent = store.load_upload_folder_jobs(ACCOUNT).unwrap().remove(0);
    assert!(resent.resent);
    assert_eq!(
        resent.state,
        UploadFolderJobState::Counting,
        "a restart counts again"
    );
    store
        .admit_upload_folder_pending(ACCOUNT, "j1", &paths, &[])
        .unwrap();
    let mut ended = resent;
    ended.state = UploadFolderJobState::Done;
    ended.files_total = Some(1);
    ended.bytes_total = Some(6);
    ended.completed_at = Some(1);
    store
        .finish_upload_folder_comparison(&ended, &[("0.bin".into(), "missing_after_retry".into())])
        .unwrap();
    let done = store.load_upload_folder_jobs(ACCOUNT).unwrap().remove(0);
    assert_eq!(done.state, UploadFolderJobState::Done);
    assert_eq!((done.files_total, done.bytes_total), (Some(1), Some(6)));
}

fn explain(conn: &mut Connection, sql: &str, params: &[&str]) -> String {
    let mut stmt = conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
    let rows: Vec<String> = stmt
        .query_map(rusqlite::params_from_iter(params.iter()), |row| {
            row.get::<_, String>(3)
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    rows.join(" | ")
}

fn seed_jobs(conn: &mut Connection, jobs: usize, tasks_per_job: usize) {
    let tx = conn.transaction().unwrap();
    tx.execute(
        "INSERT INTO transfer_requests VALUES (?1,'req-seed','digest',0)",
        [ACCOUNT],
    )
    .unwrap();
    for index in 0..jobs {
        let job_id = format!("j{index}");
        tx.execute(
            "INSERT INTO upload_folder_jobs (job_id, account_scope, request_id, position,
             source_root, display_name, target_folder_id, target_label, state,
             files_done, bytes_done, files_skipped, created_at, updated_at)
             VALUES (?1,?2,'req-seed',?3,?4,'folder','target-1','cloud','running',0,0,0,0,0)",
            rusqlite::params![
                job_id,
                ACCOUNT,
                index as i64,
                format!("private/root-{index}")
            ],
        )
        .unwrap();
        for ordinal in 0..tasks_per_job {
            let upload_id = format!("u-{job_id}-{ordinal}");
            let operation = format!("upload-job-{job_id}-{ordinal}");
            let state = if ordinal == 0 { "failed" } else { "queued" };
            tx.execute(
                "INSERT INTO cloud_operation_ledger (account_scope, operation_id, kind,
                 request_id, operation_key, request_digest, status, attempts, created_at, updated_at)
                 VALUES (?1,?2,'upload','req-seed',?3,'digest','pending',0,0,0)",
                rusqlite::params![ACCOUNT, operation, format!("{job_id}:{ordinal:010}")],
            )
            .unwrap();
            tx.execute(
                "INSERT INTO upload_tasks (upload_id, account_scope, request_id, item_key,
                 source_grant_id, source_path, source_size, source_modified_at, target_label,
                 relative_dir, display_name, total_bytes, state, operation_id, created_at,
                 updated_at, folder_job_id)
                 VALUES (?1,?2,'req-seed',?3,'grant',?4,6,1,'cloud','',?5,6,?6,?7,0,0,?8)",
                rusqlite::params![
                    upload_id,
                    ACCOUNT,
                    format!("{job_id}:{ordinal:010}"),
                    format!("private/root-{index}/{ordinal}.bin"),
                    format!("{ordinal}.bin"),
                    state,
                    operation,
                    job_id
                ],
            )
            .unwrap();
        }
    }
    tx.commit().unwrap();
}

#[path = "../../core/tests/support/budget.rs"]
mod budget_support;

/// Plan §5: the chosen query plans hold at the real scale (300 jobs × 800
/// files). Runs in the perf workflow, not by default.
#[test]
#[ignore = "perf: LUP, builds a 240k-row upload fixture"]
fn perf_lup_folder_job_plans_at_scale() {
    let mut conn = Connection::open_in_memory().unwrap();
    migrations::apply(&mut conn, migrations::MIGRATIONS).unwrap();
    let started = std::time::Instant::now();
    // Without ANALYZE: the app never runs it, and with it SQLite picks other plans.
    seed_jobs(&mut conn, 300, 800);
    eprintln!("perf_lup seed elapsed={:?}", started.elapsed());
    let count = explain(
        &mut conn,
        "SELECT COUNT(*) FROM upload_tasks WHERE account_scope=?1 AND folder_job_id=?2 AND state='failed'",
        &[ACCOUNT, "j0"],
    );
    assert!(
        count.contains("SEARCH") && count.contains("idx_upload_tasks_folder_job"),
        "{count}"
    );
    let started = std::time::Instant::now();
    let failures: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM upload_tasks WHERE account_scope=?1 AND folder_job_id='j0' AND state='failed'",
            [ACCOUNT],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(failures, 1);
    let elapsed = started.elapsed();
    eprintln!("perf_lup count elapsed={elapsed:?}");
    assert!(elapsed < budget_support::budget(std::time::Duration::from_millis(50)));
}
