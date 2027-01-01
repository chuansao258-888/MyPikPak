use super::*;
use mypikpak_core::transfers::{TransferUpdate, UploadFolderTotalView, UploadPaceView};
use mypikpak_domain::drive::{EntryCategory, EntryKind};
use std::sync::Mutex;

struct Fake {
    tasks: Vec<TransferTaskView>,
    jobs: Vec<UploadFolderJobView>,
    events: Mutex<Option<mpsc::Receiver<TransferEvent>>>,
    calls: Mutex<Vec<String>>,
}
impl Fake {
    fn new(tasks: Vec<TransferTaskView>, events: Vec<TransferEvent>) -> Self {
        let (tx, rx) = mpsc::channel(16);
        for event in events {
            tx.try_send(event).unwrap();
        }
        Self {
            tasks,
            jobs: Vec::new(),
            events: Mutex::new(Some(rx)),
            calls: Mutex::new(Vec::new()),
        }
    }
    fn record(&self, text: String) {
        self.calls.lock().unwrap().push(text);
    }
    fn snap(&self) -> TransferSnapshot {
        TransferSnapshot {
            session_id: "s".into(),
            revision: 1,
            tasks: self.tasks.clone(),
        }
    }
}
impl TransfersContext for Fake {
    fn snapshot(&self, _: &str) -> BoxFuture<'_, Result<TransferSnapshot, DomainError>> {
        self.record("snapshot".into());
        let value = self.snap();
        Box::pin(async move { Ok(value) })
    }
    fn upload_folders(&self, _: &str) -> BoxFuture<'_, Result<UploadFoldersView, DomainError>> {
        self.record("folders".into());
        let jobs = self.jobs.clone();
        Box::pin(async move {
            Ok(UploadFoldersView {
                revision: 1,
                jobs,
                pace: UploadPaceView::default(),
                total: UploadFolderTotalView::default(),
            })
        })
    }
    fn control(
        &self,
        _: &str,
        action: ControlAction,
        ids: Vec<TransferId>,
    ) -> BoxFuture<'_, Result<mypikpak_core::transfers::ControlOutcome, DomainError>> {
        self.record(format!(
            "{action:?}:{:?}",
            ids.iter().map(|id| &id.0).collect::<Vec<_>>()
        ));
        let snapshot = self.snap();
        Box::pin(async move {
            Ok(mypikpak_core::transfers::ControlOutcome {
                snapshot,
                skipped_count: 0,
            })
        })
    }
    fn control_upload_folders(
        &self,
        _: &str,
        _: FolderControlAction,
        ids: Vec<String>,
    ) -> BoxFuture<'_, Result<UploadFoldersView, DomainError>> {
        self.record(format!("folder-control:{ids:?}"));
        let jobs = self.jobs.clone();
        Box::pin(async move {
            Ok(UploadFoldersView {
                revision: 2,
                jobs,
                pace: UploadPaceView::default(),
                total: UploadFolderTotalView::default(),
            })
        })
    }
    fn hold_restored_folders(&self, hold: bool) {
        self.record(format!("hold:{hold}"));
    }
    fn subscribe(
        &self,
        _: &str,
    ) -> BoxFuture<'_, Result<mpsc::Receiver<TransferEvent>, DomainError>> {
        self.record("subscribe".into());
        let rx = self.events.lock().unwrap().take().unwrap();
        Box::pin(async move { Ok(rx) })
    }
    fn list_folder_strict(
        &self,
        _: &str,
        _: Option<EntryId>,
    ) -> BoxFuture<'_, Result<Vec<DriveEntry>, DomainError>> {
        self.record("list".into());
        Box::pin(async { Ok(vec![entry()]) })
    }
    fn get_entry(&self, _: &str, _: EntryId) -> BoxFuture<'_, Result<DriveEntry, DomainError>> {
        self.record("get".into());
        Box::pin(async { Ok(entry()) })
    }
    fn enqueue_download(
        &self,
        _: &str,
        _: String,
        _: Vec<EntryId>,
        _: Destination,
    ) -> BoxFuture<'_, Result<EnqueueOutcome, DomainError>> {
        self.record("enqueue".into());
        Box::pin(async { Err(DomainError::StorageFailed) })
    }
    fn issue_destination(
        &self,
        _: &str,
        _: PathBuf,
        _: String,
    ) -> BoxFuture<'_, Result<Destination, DomainError>> {
        self.record("issue".into());
        Box::pin(async { Err(DomainError::StorageFailed) })
    }
    fn default_download_folder(
        &self,
        _: &str,
    ) -> BoxFuture<'_, Result<(PathBuf, String), DomainError>> {
        Box::pin(async { Err(DomainError::DestinationUnavailable) })
    }
    fn folder_exists(&self, _: PathBuf) -> BoxFuture<'_, bool> {
        self.record("exists".into());
        Box::pin(async { false })
    }
    fn monotonic_ms(&self) -> u64 {
        1000
    }
}
struct Sink {
    rows: Vec<ControlRow>,
    connected: bool,
}
impl EventSink for Sink {
    fn send_rows(&mut self, rows: Vec<ControlRow>) -> BoxFuture<'_, bool> {
        self.rows.extend(rows);
        let connected = self.connected;
        Box::pin(async move { connected })
    }
    fn send_changed(&mut self, row: ControlRow) -> BoxFuture<'_, bool> {
        self.rows.push(row);
        let connected = self.connected;
        Box::pin(async move { connected })
    }
}
fn entry() -> DriveEntry {
    DriveEntry {
        width: None,
        height: None,
        id: EntryId("e".into()),
        name: "file".into(),
        kind: EntryKind::File,
        category: EntryCategory::Video,
        size_bytes: Some(1),
        content_hash: None,
        modified_at: None,
        created_at: None,
        starred: false,
    }
}
fn task(id: &str, state: TransferState) -> TransferTaskView {
    TransferTaskView {
        transfer_id: TransferId(id.into()),
        upload: None,
        source_entry_id: EntryId("e".into()),
        name: "file".into(),
        category: EntryCategory::Video,
        transferred_bytes: 0,
        total_bytes: Some(1),
        speed_bytes_per_sec: None,
        state,
        destination_label: "folder".into(),
        completed_at_ms: None,
        can_delete_local_file: false,
        error_code: None,
    }
}
fn job(id: &str) -> UploadFolderJobView {
    UploadFolderJobView {
        job_id: id.into(),
        position: 0,
        name: "folder".into(),
        target_folder_id: None,
        target_label: "target".into(),
        state: UploadFolderJobViewState::Paused,
        reason: None,
        files_total: Some(1),
        bytes_total: Some(1),
        files_done: 0,
        bytes_done: 0,
        files_failed: 0,
        files_skipped: 0,
        speed_bps: 0,
        sending: false,
        created_at_ms: 0,
        completed_at_ms: None,
    }
}
fn event(id: &str, state: TransferState, revision: u64) -> TransferEvent {
    TransferEvent::Delta {
        session_id: "s".into(),
        revision,
        update: TransferUpdate::Task(task(id, state)),
    }
}
fn sink() -> Sink {
    Sink {
        rows: Vec::new(),
        connected: true,
    }
}
fn call() -> Call<'static> {
    Call {
        session_id: "s",
        account_scope: "a",
    }
}
fn write() -> ControlWrite {
    ControlWrite {
        request_id: "r".into(),
        dry_run: false,
    }
}

#[tokio::test]
async fn cli_r8_cancel_without_a_yes_does_nothing() {
    let fake = Fake::new(vec![], vec![]);
    let mut out = sink();
    let (result, _) = run(
        &fake,
        &call(),
        &ControlRequest::TransfersCancel {
            write: write(),
            transfers: TransferSelection::All,
            confirmed: false,
        },
        &mut out,
    )
    .await;
    assert!(
        matches!(result, ControlOutcome::Error(e) if e.code == ControlErrorCode::ConfirmationRequired)
    );
    assert!(fake.calls.lock().unwrap().is_empty());
}
#[tokio::test]
async fn cli_r16_resume_lets_only_the_chosen_go_on() {
    let mut fake = Fake::new(vec![], vec![]);
    fake.jobs = vec![job("a"), job("b")];
    let mut out = sink();
    let (result, _) = run(
        &fake,
        &call(),
        &ControlRequest::TransfersResume {
            write: write(),
            transfers: TransferSelection::Ids(vec!["a".into()]),
        },
        &mut out,
    )
    .await;
    assert!(matches!(result, ControlOutcome::Data(_)));
    assert_eq!(
        *fake.calls.lock().unwrap(),
        vec!["snapshot", "folders", "folder-control:[\"a\"]"]
    );
}
#[tokio::test]
async fn cli_wait_ends_when_every_transfer_has_ended() {
    let fake = Fake::new(
        vec![
            task("a", TransferState::Running),
            task("b", TransferState::Running),
        ],
        vec![
            event("a", TransferState::Completed, 2),
            event("b", TransferState::Completed, 3),
        ],
    );
    let mut out = sink();
    let (result, _) = wait::for_transfers(
        &fake,
        &call(),
        &["a".into(), "b".into()],
        ControlWait::Done,
        &mut out,
    )
    .await;
    assert!(matches!(result, ControlOutcome::Data(_)));
    assert_eq!(fake.calls.lock().unwrap()[0], "subscribe");
}
#[tokio::test]
async fn cli_wait_a_client_that_leaves_does_not_end_the_work() {
    let fake = Fake::new(vec![task("a", TransferState::Running)], vec![]);
    let mut out = Sink {
        rows: vec![],
        connected: false,
    };
    let _ = wait::for_transfers(&fake, &call(), &["a".into()], ControlWait::Done, &mut out).await;
    assert_eq!(
        *fake.calls.lock().unwrap(),
        vec!["subscribe", "snapshot", "folders"]
    );
}
#[tokio::test]
async fn cli_wait_a_cancelled_transfer_ends_the_wait() {
    let fake = Fake::new(
        vec![task("a", TransferState::Running)],
        vec![event("a", TransferState::Removed, 2)],
    );
    let mut out = sink();
    let (result, _) =
        wait::for_transfers(&fake, &call(), &["a".into()], ControlWait::Done, &mut out).await;
    assert!(
        matches!(result, ControlOutcome::Error(e) if e.code == ControlErrorCode::Failed && e.details == vec!["a"])
    );
}
#[tokio::test]
async fn cli_download_into_a_missing_folder_is_refused() {
    let fake = Fake::new(vec![], vec![]);
    let mut out = sink();
    let path = std::env::current_dir().unwrap().join("missing-cli-folder");
    let (result, _) = run(
        &fake,
        &call(),
        &ControlRequest::Download {
            write: write(),
            items: vec!["/file".into()],
            local_folder: Some(path.to_string_lossy().into_owned()),
            wait: ControlWait::Queued,
        },
        &mut out,
    )
    .await;
    assert!(matches!(result, ControlOutcome::Error(_)));
    assert_eq!(*fake.calls.lock().unwrap(), vec!["list", "exists"]);
}

#[tokio::test]
async fn cli_transfers_list_shows_the_open_ones_first() {
    let mut done = task("t-done", TransferState::Completed);
    done.total_bytes = Some(487_900);
    done.transferred_bytes = 0;
    done.completed_at_ms = Some(100);
    let mut running = task("t-run", TransferState::Running);
    running.total_bytes = Some(1_000);
    running.transferred_bytes = 500;
    let fake = Fake::new(vec![done, running], vec![]);
    let mut out = sink();
    let (result, count) = run(
        &fake,
        &call(),
        &ControlRequest::TransfersList {
            state: None,
            limit: None,
        },
        &mut out,
    )
    .await;
    assert_eq!(count, 2);
    assert!(matches!(
        result,
        ControlOutcome::Data(ControlData::Listed {
            rows: 2,
            more: false
        })
    ));
    match (&out.rows[0], &out.rows[1]) {
        (ControlRow::Transfer(first), ControlRow::Transfer(second)) => {
            assert_eq!(first.id, "t-run");
            assert_eq!(first.done_bytes, 500);
            assert_eq!(second.id, "t-done");
            // L9: completed transfer shows done = total.
            assert_eq!(second.done_bytes, 487_900);
            assert_eq!(second.total_bytes, Some(487_900));
        }
        _ => panic!("expected transfer rows"),
    }

    // --state open filters out completed rows.
    let mut open_out = sink();
    let (_, open_count) = run(
        &fake,
        &call(),
        &ControlRequest::TransfersList {
            state: Some("open".into()),
            limit: Some(1),
        },
        &mut open_out,
    )
    .await;
    assert_eq!(open_count, 1);
    assert!(matches!(
        &open_out.rows[0],
        ControlRow::Transfer(row) if row.id == "t-run"
    ));
}

#[tokio::test]
async fn cli_wait_tells_each_item_once() {
    let fake = Fake::new(
        vec![task("a", TransferState::Running)],
        vec![event("a", TransferState::Completed, 2)],
    );
    let mut out = sink();
    let (result, count) =
        wait::for_transfers(&fake, &call(), &["a".into()], ControlWait::Done, &mut out).await;
    assert!(matches!(
        result,
        ControlOutcome::Data(ControlData::Written {
            rows: 1,
            dry_run: false
        })
    ));
    assert_eq!(count, 1);
    assert_eq!(out.rows.len(), 1);
    assert!(matches!(
        &out.rows[0],
        ControlRow::Transfer(row) if row.id == "a" && row.state == TransferState::Completed
    ));
}
