#![allow(dead_code)]

use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use mypikpak_core::session::{
    AuthLaunchTicket, AuthRemote, PortResult, StoredCredential, VerifiedAccountTokens,
};
use mypikpak_desktop::{
    platform::{
        clock::MonotonicClock,
        credentials::FakeCredentialStore,
        pickers::{FakeDirectoryPicker, FakePick},
        secrets::InMemorySecretStore,
        transfer_fs::DisabledFs,
    },
    wiring::{
        AppState, HostServices, PikPakPorts, SettingsAssembly, UnavailablePreferenceStore,
        UploadPicker, build_pikpak_state_with_catalog,
    },
};
use mypikpak_domain::{
    error::DomainError,
    session::{AccountScope, AttemptId},
};
use mypikpak_provider_fake::auth::Account;
use mypikpak_provider_pikpak::{
    ApiRequest, ApiResponse, ApiTransport, ContentBody, ContentBodyFuture, ContentFuture,
    ContentResponse, ContentTransport, ObjectCredentials, ObjectError, ObjectFuture, ObjectPart,
    ObjectStorage, SecretText, TransportError, transport::TransportFuture,
};
use mypikpak_storage_sqlite::SqliteTransferStore;

pub const CATALOG: &str = include_str!("../../../../specs/providers/pikpak/catalog.json");

pub async fn timed<T>(future: impl std::future::Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(5), future)
        .await
        .expect("async operation timed out after 5s")
}

pub struct CountingAuth {
    pub calls: AtomicUsize,
    pub secret: String,
}

impl CountingAuth {
    pub fn new(secret: impl Into<String>) -> Self {
        Self {
            calls: AtomicUsize::new(0),
            secret: secret.into(),
        }
    }

    pub fn count(&self) -> usize {
        self.calls.load(Ordering::Relaxed)
    }
}

impl AuthRemote for CountingAuth {
    fn begin_login<'a>(&'a self, _attempt_id: &'a AttemptId) -> PortResult<'a, AuthLaunchTicket> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        Box::pin(async { Err(DomainError::NetworkFailed) })
    }

    fn verify_login<'a>(
        &'a self,
        _attempt_id: &'a AttemptId,
    ) -> PortResult<'a, VerifiedAccountTokens> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        Box::pin(async { Err(DomainError::NetworkFailed) })
    }

    fn cancel_login<'a>(&'a self, _attempt_id: &'a AttemptId) -> PortResult<'a, ()> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        Box::pin(async { Ok(()) })
    }

    fn refresh_tokens<'a>(
        &'a self,
        _scope: &'a AccountScope,
        _refresh_token: &'a str,
    ) -> PortResult<'a, StoredCredential> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        Box::pin(async { Ok(Account::A.credential()) })
    }

    fn revoke_tokens<'a>(
        &'a self,
        _scope: &'a AccountScope,
        _access_token: &'a str,
    ) -> PortResult<'a, ()> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        Box::pin(async { Ok(()) })
    }
}

pub struct CountingApi {
    pub calls: AtomicUsize,
    pub requests: Mutex<Vec<ApiRequest>>,
    pub responses: Mutex<VecDeque<Result<ApiResponse, TransportError>>>,
    pub secret: String,
}

impl CountingApi {
    pub fn empty(secret: impl Into<String>) -> Self {
        Self {
            calls: AtomicUsize::new(0),
            requests: Mutex::new(Vec::new()),
            responses: Mutex::new(VecDeque::new()),
            secret: secret.into(),
        }
    }

    pub fn with_responses(
        secret: impl Into<String>,
        responses: Vec<Result<ApiResponse, TransportError>>,
    ) -> Self {
        Self {
            calls: AtomicUsize::new(0),
            requests: Mutex::new(Vec::new()),
            responses: Mutex::new(responses.into_iter().collect()),
            secret: secret.into(),
        }
    }

    pub fn count(&self) -> usize {
        self.calls.load(Ordering::Relaxed)
    }

    pub fn recorded(&self) -> Vec<ApiRequest> {
        self.requests.lock().unwrap().clone()
    }
}

impl ApiTransport for CountingApi {
    fn send<'a>(&'a self, request: ApiRequest) -> TransportFuture<'a> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        self.requests.lock().unwrap().push(request);
        let reply = self
            .responses
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(Err(TransportError));
        Box::pin(async move { reply })
    }
}

struct SliceBody {
    bytes: Option<Vec<u8>>,
}

impl ContentBody for SliceBody {
    fn next<'a>(&'a mut self, max_len: usize) -> ContentBodyFuture<'a> {
        let out = self.bytes.take().map(|mut b| {
            if b.len() > max_len {
                let rest = b.split_off(max_len);
                self.bytes = Some(rest);
            }
            b
        });
        Box::pin(async move { Ok(out.map(Into::into)) })
    }
}

pub struct CountingContent {
    pub calls: AtomicUsize,
    pub responses: Mutex<VecDeque<Result<ContentResponse, TransportError>>>,
    pub secret: String,
}

impl CountingContent {
    pub fn new(secret: impl Into<String>) -> Self {
        Self {
            calls: AtomicUsize::new(0),
            responses: Mutex::new(VecDeque::new()),
            secret: secret.into(),
        }
    }

    pub fn push_ok_bytes(&self, bytes: Vec<u8>) {
        let len = bytes.len() as u64;
        self.responses
            .lock()
            .unwrap()
            .push_back(Ok(ContentResponse {
                status: 200,
                content_range: None,
                content_length: Some(len),
                body: Box::new(SliceBody { bytes: Some(bytes) }),
            }));
    }

    pub fn count(&self) -> usize {
        self.calls.load(Ordering::Relaxed)
    }
}

impl ContentTransport for CountingContent {
    fn get_range<'a>(
        &'a self,
        _url: &'a SecretText,
        _offset: u64,
        _max_len: u64,
    ) -> ContentFuture<'a> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        let reply = self
            .responses
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(Err(TransportError));
        Box::pin(async move { reply })
    }
}

pub struct CountingObjects {
    pub calls: AtomicUsize,
    pub secret: String,
}

impl CountingObjects {
    pub fn new(secret: impl Into<String>) -> Self {
        Self {
            calls: AtomicUsize::new(0),
            secret: secret.into(),
        }
    }

    pub fn count(&self) -> usize {
        self.calls.load(Ordering::Relaxed)
    }
}

impl ObjectStorage for CountingObjects {
    fn put<'a>(
        &'a self,
        _credentials: &'a ObjectCredentials,
        _body: mypikpak_provider_pikpak::transport::Bytes,
    ) -> ObjectFuture<'a, ()> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        Box::pin(async { Err(ObjectError::NoResponse) })
    }

    fn initiate<'a>(&'a self, _credentials: &'a ObjectCredentials) -> ObjectFuture<'a, String> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        Box::pin(async { Err(ObjectError::NoResponse) })
    }

    fn put_part<'a>(
        &'a self,
        _credentials: &'a ObjectCredentials,
        _upload_id: &'a str,
        _part_number: u32,
        _body: mypikpak_provider_pikpak::transport::Bytes,
    ) -> ObjectFuture<'a, String> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        Box::pin(async { Err(ObjectError::NoResponse) })
    }

    fn complete<'a>(
        &'a self,
        _credentials: &'a ObjectCredentials,
        _upload_id: &'a str,
        _parts: Vec<ObjectPart>,
    ) -> ObjectFuture<'a, ()> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        Box::pin(async { Err(ObjectError::NoResponse) })
    }

    fn abort<'a>(
        &'a self,
        _credentials: &'a ObjectCredentials,
        _upload_id: &'a str,
    ) -> ObjectFuture<'a, ()> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        Box::pin(async { Err(ObjectError::NoResponse) })
    }
}

pub struct TestHarness {
    pub state: AppState,
    pub auth: Arc<CountingAuth>,
    pub api: Arc<CountingApi>,
    pub content: Arc<CountingContent>,
    pub objects: Arc<CountingObjects>,
    pub db: Arc<SqliteTransferStore>,
    pub ports: PikPakPorts,
    _dir: tempfile::TempDir,
}

pub fn make_ports(
    api: Arc<CountingApi>,
    secret: &str,
) -> (
    PikPakPorts,
    Arc<CountingAuth>,
    Arc<CountingContent>,
    Arc<CountingObjects>,
) {
    let auth = Arc::new(CountingAuth::new(secret));
    let content = Arc::new(CountingContent::new(secret));
    let objects = Arc::new(CountingObjects::new(secret));
    let ports = PikPakPorts {
        auth: auth.clone(),
        api,
        content: content.clone(),
        objects: objects.clone(),
        post_logout: None,
    };
    (ports, auth, content, objects)
}

pub fn build_real_state(
    catalog: &str,
    seeded_session: bool,
    api_responses: Vec<Result<ApiResponse, TransportError>>,
) -> TestHarness {
    let dir = tempfile::tempdir().unwrap();
    let db = Arc::new(SqliteTransferStore::open(&dir.path().join("test.sqlite3")).unwrap());
    let seed = seeded_session.then(|| Account::A.credential());
    let upload_picker: UploadPicker = Arc::new(|_| Box::pin(async { Ok(Vec::<PathBuf>::new()) }));
    let host = HostServices {
        credentials: Arc::new(FakeCredentialStore::new(seed)),
        clock: Arc::new(MonotonicClock::new()),
        transfer_store: Some(db.clone()),
        ledger: Some(db.clone()),
        transfer_fs: Arc::new(DisabledFs),
        picker: Arc::new(FakeDirectoryPicker::new(FakePick::Cancel)),
        upload_picker: Some(upload_picker),
        search_store: Some(db.clone()),
        duplicates_store: Some(db.clone()),
        page_snapshots: Some(db.clone() as Arc<dyn mypikpak_core::page_snapshot::PageSnapshotStore>),
        display_store: Some(db.clone()),
        pin_store: Some(db.clone()),
        collection_store: Some(db.clone()),
        library_store: None,
        settings: SettingsAssembly {
            store: Arc::new(UnavailablePreferenceStore),
            secrets: Some(Arc::new(InMemorySecretStore::default())),
            login_item: None,
            magnet_protocol: None,
            cli_switch: None,
            notifications: None,
            wallpaper: None,
            proxy_tester: None,
            proxy_consumer: None,
            update_feed: None,
        },
        wallpaper_store: None,
        subtitle_choice_store: Some(db.clone()),
        thumbnail_link_store: Some(
            db.clone() as Arc<dyn mypikpak_core::thumbnails::ThumbnailLinkStore>
        ),
        viewer_windows: None,
        subtitle_picker: None,
        data_dir: None,
        mpv_proxy_option: None,
        run_store: Some(db.clone()),
        proxy_rule: mypikpak_provider_pikpak::transport::proxy::ProxyRule::Direct,
    };
    let api = Arc::new(CountingApi::with_responses("SENTINEL", api_responses));
    let (ports, auth, content, objects) = make_ports(api.clone(), "SENTINEL");
    let state = build_pikpak_state_with_catalog("pikpak-test".into(), host, ports.clone(), catalog)
        .unwrap();
    TestHarness {
        state,
        auth,
        api,
        content,
        objects,
        db,
        ports,
        _dir: dir,
    }
}

/// A catalog where nothing is confirmed. Used when a test needs to exercise
/// the "all operations disabled" gate independent of the shipped catalog state.
pub fn nothing_confirmed() -> String {
    let mut value: serde_json::Value = serde_json::from_str(CATALOG).unwrap();
    let operations = value["operations"].as_array_mut().unwrap();
    for op in operations {
        op["status"] = serde_json::Value::String("NOT_RUN".into());
    }
    serde_json::to_string(&value).unwrap()
}

/// A catalog where exactly `ids` are CONFIRMED and every other operation is
/// reset to NOT_RUN, so "only these enabled" holds against any shipped catalog.
pub fn confirm_operations(ids: &[&str]) -> String {
    let mut value: serde_json::Value = serde_json::from_str(CATALOG).unwrap();
    let operations = value["operations"].as_array_mut().unwrap();
    for op in operations {
        let id = op["operationId"].as_str().unwrap();
        op["status"] = serde_json::Value::String(
            if ids.contains(&id) {
                "CONFIRMED"
            } else {
                "NOT_RUN"
            }
            .into(),
        );
    }
    serde_json::to_string(&value).unwrap()
}

pub fn confirm_all_operations() -> String {
    let mut value: serde_json::Value = serde_json::from_str(CATALOG).unwrap();
    let operations = value["operations"].as_array_mut().unwrap();
    for op in operations {
        op["status"] = serde_json::Value::String("CONFIRMED".into());
    }
    serde_json::to_string(&value).unwrap()
}
