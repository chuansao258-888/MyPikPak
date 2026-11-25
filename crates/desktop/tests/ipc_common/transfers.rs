use super::*;

pub use mypikpak_core::transfers::{
    ControlAction, TransferEvent,
    ports::{Clock, TransferFuture, TransferRemote},
};
pub use mypikpak_desktop::{
    ipc::dto::TransferEventDto,
    platform::{
        clock::MonotonicClock,
        pickers::{DESTINATION_GRANT_TTL_MS, DestinationRegistry, FakeDirectoryPicker, FakePick},
        transfer_fs::DisabledFs,
    },
    wiring::TransferAssembly,
};
pub use mypikpak_domain::transfers::TransferId;
pub use mypikpak_provider_fake::transfers::{FakeTransfer, TransferScenario};
pub use std::sync::{
    Mutex,
    atomic::{AtomicU64, Ordering},
};

pub struct StepClock(pub AtomicU64);

impl Clock for StepClock {
    fn now_ms(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }

    fn sleep_until<'a>(&'a self, deadline_ms: u64) -> TransferFuture<'a, ()> {
        self.0.fetch_max(deadline_ms, Ordering::Relaxed);
        Box::pin(std::future::ready(Ok(())))
    }
}

pub fn picker(responses: Vec<FakePick>) -> Arc<FakeDirectoryPicker> {
    let picker = Arc::new(FakeDirectoryPicker::new(FakePick::Cancel));
    for response in responses {
        picker.push(response);
    }
    picker
}

pub fn disabled_assembly(
    clock: Arc<dyn Clock>,
    remote: Option<Arc<dyn TransferRemote>>,
) -> TransferAssembly {
    TransferAssembly {
        remote,
        store: None,
        ledger: None,
        fs: Arc::new(DisabledFs),
        clock,
        picker: picker(vec![]),
        default_directory: None,
    }
}

#[cfg(windows)]
#[derive(Default)]
pub struct RecordingRevealer(pub Mutex<Vec<std::path::PathBuf>>);

#[cfg(windows)]
impl mypikpak_desktop::platform::transfer_fs::Revealer for RecordingRevealer {
    fn reveal(
        &self,
        path: &std::path::Path,
    ) -> Result<mypikpak_core::transfers::ports::RevealOutcome, mypikpak_domain::error::DomainError>
    {
        self.0.lock().unwrap().push(path.to_owned());
        Ok(mypikpak_core::transfers::ports::RevealOutcome::Revealed)
    }
}

#[cfg(windows)]
pub fn transfer_app_in(
    dir: &std::path::Path,
    scenario: TransferScenario,
    enabled: bool,
    picker: Arc<FakeDirectoryPicker>,
) -> (tauri::App<MockRuntime>, Frames, Arc<FakeTransfer>) {
    transfer_app_in_with_revealer(
        dir,
        scenario,
        enabled,
        picker,
        Arc::new(RecordingRevealer::default()),
    )
}

#[cfg(windows)]
pub fn transfer_app_in_with_revealer(
    dir: &std::path::Path,
    scenario: TransferScenario,
    enabled: bool,
    picker: Arc<FakeDirectoryPicker>,
    revealer: Arc<dyn mypikpak_desktop::platform::transfer_fs::Revealer>,
) -> (tauri::App<MockRuntime>, Frames, Arc<FakeTransfer>) {
    use mypikpak_desktop::platform::transfer_fs::WindowsTransferFs;
    use mypikpak_storage_sqlite::SqliteTransferStore;
    let clock: Arc<dyn Clock> = Arc::new(MonotonicClock::new());
    let fake = Arc::new(FakeTransfer::new(scenario, clock.clone()));
    let store = SqliteTransferStore::open(&dir.join("mypikpak.sqlite3")).unwrap();
    let downloads = dir.join("downloads");
    std::fs::create_dir_all(&downloads).unwrap();
    let (send, frames) = mpsc::unbounded_channel();
    let app = mock_builder()
        .manage(
            AppState::with_transfers(
                "transfer-ipc-test".into(),
                Some(Arc::new(FakeAuth::default())),
                Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
                true,
                None,
                TransferAssembly {
                    remote: enabled.then(|| fake.clone() as Arc<dyn TransferRemote>),
                    store: Some(Arc::new(store)),
                    ledger: None,
                    fs: Arc::new(WindowsTransferFs::new(dir.join("staging"), revealer)),
                    clock,
                    picker,
                    default_directory: Some((downloads, "下载".into())),
                },
            )
            .unwrap(),
        )
        .invoke_handler(export::builder().invoke_handler())
        .channel_interceptor(move |window, callback, index, body| {
            let body = body.clone().deserialize().unwrap();
            let _ = send.send((window.label().into(), callback.0, index, body));
            true
        })
        .build(tauri::generate_context!())
        .unwrap();
    (
        app,
        Frames {
            receiver: frames,
            buffered: VecDeque::new(),
        },
        fake,
    )
}

pub async fn session_id(window: &Window) -> Value {
    invoke(window, "session_get", json!({})).await.unwrap()["sessionId"].clone()
}

pub async fn snapshot(window: &Window, sid: &Value) -> Value {
    invoke(
        window,
        "transfer_get_snapshot",
        json!({"input":{"expectedSessionId":sid}}),
    )
    .await
    .unwrap()
}

pub async fn wait_task(window: &Window, sid: &Value, id: &str, state: &str) -> Value {
    loop {
        let current = snapshot(window, sid).await;
        if let Some(task) = current["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|task| task["transferId"] == id)
            && task["state"] == state
        {
            return task.clone();
        }
        tokio::time::sleep(Duration::from_millis(40)).await;
    }
}

pub async fn wait_all_completed(window: &Window, sid: &Value) -> Value {
    loop {
        let current = snapshot(window, sid).await;
        let tasks = current["tasks"].as_array().unwrap();
        if !tasks.is_empty() && tasks.iter().all(|task| task["state"] == "completed") {
            return current;
        }
        tokio::time::sleep(Duration::from_millis(40)).await;
    }
}

pub async fn default_grant(window: &Window, sid: &Value) -> String {
    let picked = invoke(
        window,
        "transfer_pick_directory",
        json!({"input":{"expectedSessionId":sid,"pick":false}}),
    )
    .await
    .unwrap();
    picked["destination"]["destinationGrant"]
        .as_str()
        .unwrap()
        .to_owned()
}

pub async fn enqueue(
    window: &Window,
    sid: &Value,
    request_id: &str,
    entries: &[&str],
    grant: &str,
) -> Result<Value, Value> {
    invoke(
        window,
        "transfer_enqueue_download",
        json!({"input":{
            "entryIds": entries,
            "destinationGrant": grant,
            "expectedSessionId": sid,
            "requestId": request_id,
        }}),
    )
    .await
}

pub fn drain(frames: &mut Frames, callback: u32) -> Vec<Value> {
    let mut drained = Vec::new();
    while let Ok((_, id, _, value)) = frames.try_recv() {
        if id == callback {
            drained.push(value);
        }
    }
    drained
}

pub fn assert_no_local_path(value: &Value, dir: &std::path::Path) {
    let text = value.to_string();
    let raw = dir.to_string_lossy();
    assert!(!text.contains(raw.as_ref()), "{text}");
    assert!(!text.contains(&raw.replace('\\', "\\\\")), "{text}");
}
