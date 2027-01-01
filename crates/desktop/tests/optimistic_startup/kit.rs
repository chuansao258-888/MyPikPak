#![allow(dead_code)]

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering},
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
        assemble_ports, build_pikpak_state_with_catalog,
    },
};
use mypikpak_provider_fake::auth::Account;
use mypikpak_provider_pikpak::{
    ContentTransport, ObjectStorage, TransportError, UnavailableObjectStorage,
    auth::{LoginBrowser, LoginBrowserEvent, LoginBrowserRequest},
    http_port::{HttpFuture, HttpPort, HttpRequest, HttpResponse},
    identity::Identity,
};
use serde_json::json;
use tokio::sync::{Notify, oneshot};

pub const CATALOG: &str = include_str!("../../../../specs/providers/pikpak/catalog.json");

pub struct RefreshGate {
    entered_tx: Mutex<Option<oneshot::Sender<()>>>,
    release_rx: Mutex<Option<oneshot::Receiver<()>>>,
}

impl RefreshGate {
    pub fn pair() -> (Arc<Self>, oneshot::Receiver<()>, oneshot::Sender<()>) {
        let (entered_tx, entered_rx) = oneshot::channel();
        let (release_tx, release_rx) = oneshot::channel();
        (
            Arc::new(Self {
                entered_tx: Mutex::new(Some(entered_tx)),
                release_rx: Mutex::new(Some(release_rx)),
            }),
            entered_rx,
            release_tx,
        )
    }
}

#[derive(Clone)]
pub struct CapturedRequest {
    pub url: String,
    pub authorization: Option<String>,
}

pub struct ScriptedHttp {
    refresh_gate: Mutex<Option<Arc<RefreshGate>>>,
    pub fail_next_refresh_network: AtomicBool,
    pub fail_refresh_auth: AtomicBool,
    pub refresh_calls: AtomicUsize,
    api_requests: Mutex<Vec<CapturedRequest>>,
    pub api_notify: Notify,
}

impl ScriptedHttp {
    pub fn new(refresh_gate: Option<Arc<RefreshGate>>) -> Self {
        Self {
            refresh_gate: Mutex::new(refresh_gate),
            fail_next_refresh_network: AtomicBool::new(false),
            fail_refresh_auth: AtomicBool::new(false),
            refresh_calls: AtomicUsize::new(0),
            api_requests: Mutex::new(Vec::new()),
            api_notify: Notify::new(),
        }
    }

    pub fn api_request_count(&self) -> usize {
        self.api_requests.lock().unwrap().len()
    }

    pub fn captured_api_requests(&self) -> Vec<CapturedRequest> {
        self.api_requests.lock().unwrap().clone()
    }
}

impl HttpPort for ScriptedHttp {
    fn request<'a>(&'a self, request: HttpRequest) -> HttpFuture<'a> {
        Box::pin(async move {
            let is_refresh = request.url.contains("/v1/auth/token");
            if is_refresh {
                self.refresh_calls.fetch_add(1, Ordering::SeqCst);
                let gate = self.refresh_gate.lock().unwrap().take();
                if let Some(gate) = gate {
                    if let Some(tx) = gate.entered_tx.lock().unwrap().take() {
                        let _ = tx.send(());
                    }
                    let rx = gate.release_rx.lock().unwrap().take();
                    if let Some(rx) = rx {
                        let _ = rx.await;
                    }
                }
                if self.fail_next_refresh_network.swap(false, Ordering::SeqCst) {
                    return Err(TransportError);
                }
                if self.fail_refresh_auth.load(Ordering::SeqCst) {
                    return Ok(HttpResponse {
                        status: 400,
                        body: json!({"error": "invalid_grant", "error_description": "expired"}),
                        content_type: "application/json".into(),
                    });
                }
                return Ok(HttpResponse {
                    status: 200,
                    body: json!({
                        "access_token": "fresh-access-token",
                        "refresh_token": "fresh-refresh-token",
                        "expires_in": 7200,
                        "token_type": "Bearer",
                        "sub": "acct-a"
                    }),
                    content_type: "application/json".into(),
                });
            }

            if request.url.contains("/v1/shield/captcha/init") {
                return Ok(HttpResponse {
                    status: 200,
                    body: json!({"captcha_token": "cap-tok", "expires_in": 300}),
                    content_type: "application/json".into(),
                });
            }

            // Record every non-auth API request (excluding captcha init and /user/me label lookup
            // during refresh itself; Wait: /user/v1/user/me is called both during refresh for label
            // and by account summary — distinguish by whether it's user/me during refresh? No,
            // account_label calls GET /user/v1/userinfo, let's check or record all drive/user calls
            // that are NOT part of refresh).
            let is_refresh_userinfo = request.url.contains("/v1/userinfo");
            if !is_refresh_userinfo {
                let auth = request
                    .headers
                    .iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case("authorization"))
                    .map(|(_, v)| v.expose().to_owned());
                self.api_requests.lock().unwrap().push(CapturedRequest {
                    url: request.url.clone(),
                    authorization: auth,
                });
                self.api_notify.notify_waiters();
            }

            if request.url.contains("/v1/userinfo") || request.url.contains("/user/v1/user/me") {
                return Ok(HttpResponse {
                    status: 200,
                    body: json!({
                        "sub": "acct-a",
                        "name": "User A",
                        "email": "user@example.com",
                        "phone_number": "+8613800138000",
                        "password": "SET"
                    }),
                    content_type: "application/json".into(),
                });
            }
            if request.url.contains("/drive/v1/about") {
                return Ok(HttpResponse {
                    status: 200,
                    body: json!({
                        "kind": "drive#about",
                        "quota": {
                            "limit": "1099511627776",
                            "usage": "1024",
                            "usage_in_trash": "0"
                        }
                    }),
                    content_type: "application/json".into(),
                });
            }
            if request.url.contains("/drive/v1/files/file-1") {
                return Ok(HttpResponse {
                    status: 200,
                    body: json!({
                        "id": "file-1",
                        "kind": "drive#file",
                        "name": "notes.txt",
                        "mime_type": "text/plain",
                        "file_category": "DOCUMENT",
                        "size": "1024",
                        "links": {
                            "application/octet-stream": {"url": "https://cdn.example.invalid/notes.txt"}
                        }
                    }),
                    content_type: "application/json".into(),
                });
            }
            if request.url.contains("/drive/v1/files") {
                return Ok(HttpResponse {
                    status: 200,
                    body: json!({"files": [], "next_page_token": ""}),
                    content_type: "application/json".into(),
                });
            }
            if request.url.contains("/drive/v1/tasks") {
                return Ok(HttpResponse {
                    status: 200,
                    body: json!({"tasks": [], "next_page_token": ""}),
                    content_type: "application/json".into(),
                });
            }
            if request.url.contains("/drive/v1/share/list") {
                return Ok(HttpResponse {
                    status: 200,
                    body: json!({"data": [], "next_page_token": ""}),
                    content_type: "application/json".into(),
                });
            }

            Ok(HttpResponse {
                status: 404,
                body: json!({"error": "not_found"}),
                content_type: "application/json".into(),
            })
        })
    }
}

struct NeverOpensBrowser;

impl LoginBrowser for NeverOpensBrowser {
    fn open(
        &self,
        _request: LoginBrowserRequest,
    ) -> mypikpak_core::session::PortFuture<'static, LoginBrowserEvent> {
        Box::pin(async { LoginBrowserEvent::Cancelled })
    }
    fn close<'a>(&'a self, _attempt_id: &'a str) -> mypikpak_core::session::PortResult<'a, ()> {
        Box::pin(async { Ok(()) })
    }
}

struct DeadContent;

impl ContentTransport for DeadContent {
    fn get_range<'a>(
        &'a self,
        _url: &'a mypikpak_provider_pikpak::SecretText,
        _offset: u64,
        _max_len: u64,
    ) -> mypikpak_provider_pikpak::ContentFuture<'a> {
        Box::pin(async { Err(mypikpak_provider_pikpak::TransportError) })
    }
}

pub fn test_identity() -> Arc<Identity> {
    Arc::new(Identity {
        client_id: "cid".into(),
        client_version: "1".into(),
        package_name: "pkg".into(),
        shield_captcha_timestamp: "0".into(),
        user_host: "user.example.invalid".into(),
        drive_host: "api-drive.example.invalid".into(),
        redirect_uri: "https://local.example.invalid/auth".into(),
        login_web_origin: None,
        login_web_client_id: None,
        captcha_salts: vec!["salt".into()],
    })
}

pub fn build_state(http: Arc<ScriptedHttp>) -> (Arc<AppState>, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let db = Arc::new(
        mypikpak_storage_sqlite::SqliteTransferStore::open(&dir.path().join("test.sqlite3"))
            .unwrap(),
    );
    let mut cred = Account::A.credential();
    cred.account_scope = "acct-a".to_owned();
    let creds = Arc::new(FakeCredentialStore::new(Some(cred)));
    let real = assemble_ports(
        http as Arc<dyn HttpPort>,
        test_identity(),
        "device-1".into(),
        creds.clone(),
        Arc::new(NeverOpensBrowser) as Arc<dyn LoginBrowser>,
        Arc::new(DeadContent) as Arc<dyn ContentTransport>,
        Arc::new(UnavailableObjectStorage) as Arc<dyn ObjectStorage>,
        None,
    )
    .expect("planes");
    let ports: PikPakPorts = real.ports;
    let host = HostServices {
        credentials: creds,
        clock: Arc::new(MonotonicClock::new()),
        transfer_store: Some(db.clone()),
        ledger: Some(db.clone()),
        transfer_fs: Arc::new(DisabledFs),
        picker: Arc::new(FakeDirectoryPicker::new(FakePick::Cancel)),
        upload_picker: None,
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
        subtitle_choice_store: None,
        thumbnail_link_store: None,
        viewer_windows: None,
        subtitle_picker: None,
        data_dir: None,
        mpv_proxy_option: None,
        run_store: Some(db.clone()),
        proxy_rule: mypikpak_provider_pikpak::transport::proxy::ProxyRule::Direct,
    };
    let state = Arc::new(
        build_pikpak_state_with_catalog("opt-startup".into(), host, ports, CATALOG).unwrap(),
    );
    (state, dir)
}
