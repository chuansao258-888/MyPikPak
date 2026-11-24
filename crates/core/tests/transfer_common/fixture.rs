use std::sync::Arc;

use mypikpak_core::{
    capability::{AdapterKind, CapabilityService},
    session::{LOGIN_OPERATION, LogoutInput, SessionService},
    transfers::{
        ControlAction, Destination, ENQUEUE_OPERATION, EnqueueOutcome, TransferEvent,
        TransferService, TransferSnapshot, TransferTaskView, ports::TransferStore,
    },
};
use mypikpak_domain::{
    drive::{EntryCategory, EntryId},
    error::DomainError,
    transfers::{
        FileIdentity, PrivatePath, RequestItem, StagingState, TransferId, TransferState,
        TransferTask,
    },
};
use tokio::sync::mpsc;

use super::{FakeFs, FakeRemote, Identity, MemStore, TestClock};

pub fn pattern(offset: u64, len: u64) -> Vec<u8> {
    (0..len)
        .map(|index| (((offset + index) * 31 + 7) % 256) as u8)
        .collect()
}

pub(crate) struct Fixture {
    pub identity: Arc<Identity>,
    pub session: Arc<SessionService>,
    pub capability: Arc<CapabilityService>,
    pub clock: Arc<TestClock>,
    pub remote: Arc<FakeRemote>,
    pub store: Arc<MemStore>,
    pub fs: FakeFs,
    pub service: Arc<TransferService>,
}

impl Fixture {
    pub fn new() -> Self {
        Self::build(true, true, TestClock::auto(), 0)
    }

    pub fn build(
        transfer_enabled: bool,
        store_enabled: bool,
        clock: Arc<TestClock>,
        rate_bytes_per_sec: u64,
    ) -> Self {
        let mut wired = vec![(LOGIN_OPERATION, AdapterKind::Fake)];
        if transfer_enabled {
            wired.push((ENQUEUE_OPERATION, AdapterKind::Fake));
        }
        let capability = Arc::new(
            CapabilityService::new(
                include_str!("../../../../specs/providers/pikpak/catalog.json"),
                &wired,
            )
            .unwrap(),
        );
        let identity = Arc::new(Identity::default());
        let session = Arc::new(SessionService::new(
            "transfer-test".into(),
            capability.clone(),
            Some(identity.clone()),
            identity.clone(),
        ));
        let remote = Arc::new(FakeRemote::new(clock.clone()));
        let store = Arc::new(MemStore::default());
        let fs = FakeFs::default();
        let service = TransferService::new(
            capability.clone(),
            session.clone(),
            Some(remote.clone()),
            store_enabled.then(|| store.clone() as Arc<dyn TransferStore>),
            Arc::new(fs.clone()),
            clock.clone(),
            rate_bytes_per_sec,
        );
        Self {
            identity,
            session,
            capability,
            clock,
            remote,
            store,
            fs,
            service,
        }
    }

    pub async fn login(&self, account: &str) -> String {
        *self.identity.account.lock().unwrap() = account.into();
        let login = self.session.start_login().await.unwrap();
        self.session.run_login(&login.attempt_id).await;
        self.session
            .restore_or_get_session()
            .await
            .unwrap()
            .session
            .unwrap()
            .session_id
    }

    pub async fn logout(&self, id: &str) {
        self.session
            .logout(LogoutInput {
                expected_session_id: Some(id.into()),
                ..Default::default()
            })
            .await
            .unwrap();
    }

    pub fn destination(&self) -> Destination {
        Destination {
            label: "下载".into(),
            path: PrivatePath("synthetic-destination".into()),
            key: "grant-synthetic".into(),
        }
    }

    pub async fn enqueue(
        &self,
        session_id: &str,
        request_id: &str,
        entries: &[&str],
    ) -> Result<EnqueueOutcome, DomainError> {
        self.service
            .enqueue_download(
                session_id,
                request_id,
                entries.iter().map(|id| EntryId((*id).into())).collect(),
                self.destination(),
            )
            .await
    }

    pub async fn wait_for(
        &self,
        session_id: &str,
        predicate: impl Fn(&TransferSnapshot) -> bool,
    ) -> TransferSnapshot {
        let mut last_error = None;
        for _ in 0..50_000 {
            match self.service.snapshot(session_id).await {
                Ok(snapshot) => {
                    if predicate(&snapshot) {
                        return snapshot;
                    }
                }
                Err(error) => last_error = Some(error),
            }
            tokio::task::yield_now().await;
        }
        panic!("condition not reached; last error: {last_error:?}");
    }

    pub async fn wait_state(
        &self,
        session_id: &str,
        id: &TransferId,
        state: TransferState,
    ) -> TransferSnapshot {
        self.wait_for(session_id, |snapshot| {
            snapshot
                .tasks
                .iter()
                .any(|task| task.transfer_id == *id && task.state == state)
        })
        .await
    }

    pub async fn control(
        &self,
        session_id: &str,
        action: ControlAction,
        ids: &[TransferId],
    ) -> Result<mypikpak_core::transfers::ControlOutcome, DomainError> {
        self.service.control(session_id, action, ids.to_vec()).await
    }
}

pub fn view_of<'a>(snapshot: &'a TransferSnapshot, id: &TransferId) -> &'a TransferTaskView {
    snapshot
        .tasks
        .iter()
        .find(|task| task.transfer_id == *id)
        .expect("task present in snapshot")
}

pub fn drain_events(receiver: &mut mpsc::Receiver<TransferEvent>) -> Vec<TransferEvent> {
    let mut events = Vec::new();
    while let Ok(event) = receiver.try_recv() {
        events.push(event);
    }
    events
}

pub fn sample_task(id: &str, account: &str, total: u64) -> TransferTask {
    TransferTask {
        transfer_id: TransferId(id.into()),
        account_scope: account.into(),
        request_id: "req-sample".into(),
        source_entry_id: EntryId(format!("entry-{id}")),
        source_identity: format!("identity:entry-{id}"),
        display_name: format!("{id}.bin"),
        category: EntryCategory::Other,
        relative_dir: String::new(),
        total_bytes: Some(total),
        transferred_bytes: 0,
        state: TransferState::Queued,
        staging_state: StagingState::None,
        staging: None,
        destination_path: PrivatePath("synthetic-destination".into()),
        destination_label: "下载".into(),
        commit: None,
        final_file: None,
        removal_intent: false,
        error_code: None,
        created_at_ms: 1_700_000_000_000,
        updated_at_ms: 1_700_000_000_000,
        completed_at_ms: None,
    }
}

pub fn sample_identity(index: &str) -> FileIdentity {
    FileIdentity {
        volume_serial: "vol-synthetic".into(),
        file_index: format!("index:{index}"),
    }
}

pub fn accepted_item(entry: &str, transfer: &str) -> RequestItem {
    RequestItem {
        item_key: format!("{entry}\u{1f}"),
        source_entry_id: EntryId(entry.into()),
        outcome: mypikpak_domain::transfers::RequestItemOutcome::Accepted,
        transfer_id: Some(TransferId(transfer.into())),
        error_code: None,
    }
}
