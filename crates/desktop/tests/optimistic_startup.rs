use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

use mypikpak_core::{playback::PlaybackService, transfers::Destination};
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
use mypikpak_domain::{
    drive::{DriveListQuery, EntryId},
    error::DomainError,
    session::SessionPhase,
    share::{ShareListQuery, ShareSort, ShareStatusFilter},
    transfers::PrivatePath,
    trash::TrashListQuery,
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

const CATALOG: &str = include_str!("../../../specs/providers/pikpak/catalog.json");

struct RefreshGate {
    entered_tx: Mutex<Option<oneshot::Sender<()>>>,
    release_rx: Mutex<Option<oneshot::Receiver<()>>>,
}

impl RefreshGate {
    fn pair() -> (Arc<Self>, oneshot::Receiver<()>, oneshot::Sender<()>) {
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
struct CapturedRequest {
    url: String,
    authorization: Option<String>,
}

struct ScriptedHttp {
    refresh_gate: Mutex<Option<Arc<RefreshGate>>>,
    fail_next_refresh_network: AtomicBool,
    fail_refresh_auth: AtomicBool,
    refresh_calls: AtomicUsize,
    api_requests: Mutex<Vec<CapturedRequest>>,
    api_notify: Notify,
}

impl ScriptedHttp {
    fn new(refresh_gate: Option<Arc<RefreshGate>>) -> Self {
        Self {
            refresh_gate: Mutex::new(refresh_gate),
            fail_next_refresh_network: AtomicBool::new(false),
            fail_refresh_auth: AtomicBool::new(false),
            refresh_calls: AtomicUsize::new(0),
            api_requests: Mutex::new(Vec::new()),
            api_notify: Notify::new(),
        }
    }

    fn api_request_count(&self) -> usize {
        self.api_requests.lock().unwrap().len()
    }

    fn captured_api_requests(&self) -> Vec<CapturedRequest> {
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

fn test_identity() -> Arc<Identity> {
    Arc::new(Identity {
        client_id: "cid".into(),
        client_version: "1".into(),
        package_name: "pkg".into(),
        shield_captcha_timestamp: "0".into(),
        user_host: "user.example.invalid".into(),
        drive_host: "api-drive.example.invalid".into(),
        redirect_uri: "https://local.example.invalid/auth".into(),
        captcha_salts: vec!["salt".into()],
    })
}

fn build_state(http: Arc<ScriptedHttp>) -> (Arc<AppState>, tempfile::TempDir) {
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
    );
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
        settings: SettingsAssembly {
            store: Arc::new(UnavailablePreferenceStore),
            secrets: Some(Arc::new(InMemorySecretStore::default())),
            login_item: None,
            notifications: None,
            wallpaper: None,
            proxy_tester: None,
            proxy_consumer: None,
            update_feed: None,
        },
        wallpaper_store: None,
        history_store: Some(db),
        viewer_windows: None,
        subtitle_picker: None,
    };
    let state = Arc::new(
        build_pikpak_state_with_catalog("opt-startup".into(), host, ports, CATALOG).unwrap(),
    );
    (state, dir)
}

#[tokio::test]
async fn restoring_gates_all_remote_families_and_proceeds_with_fresh_token() {
    let (gate, entered_rx, release_tx) = RefreshGate::pair();
    let http = Arc::new(ScriptedHttp::new(Some(gate)));
    let (state, _dir) = build_state(http.clone());

    let mut commits = state.session.observe_commits();
    let initial = commits.recv().await.unwrap();
    assert_eq!(initial.projection.phase, SessionPhase::SignedOut);

    let proj = state.session.restore_or_get_session().await.unwrap();
    assert_eq!(proj.phase, SessionPhase::Restoring);
    let sid = proj.session.as_ref().unwrap().session_id.clone();

    let restoring = commits.recv().await.unwrap();
    assert_eq!(restoring.projection.phase, SessionPhase::Restoring);

    entered_rx.await.unwrap();

    // Trigger one call on EACH remote family during Restoring.
    let drive = state.drive.clone();
    let s1 = sid.clone();
    let drive_call =
        tokio::spawn(async move { drive.list_directory(&s1, DriveListQuery::default()).await });

    let cloud = state.cloud.clone();
    let s2 = sid.clone();
    let cloud_call = tokio::spawn(async move { cloud.list_tasks(&s2, None).await });

    let share = state.share.clone();
    let s3 = sid.clone();
    let share_call = tokio::spawn(async move {
        share
            .list(
                &s3,
                ShareListQuery {
                    cursor: None,
                    filter: ShareStatusFilter::All,
                    sort: ShareSort::Created,
                },
            )
            .await
    });

    let app_for_trash = state.clone();
    let s4 = sid.clone();
    let trash_call = tokio::spawn(async move {
        app_for_trash
            .trash
            .list_trash(&s4, TrashListQuery::default())
            .await
    });

    let account = state.account.clone();
    let s5 = sid.clone();
    let account_call = tokio::spawn(async move { account.get_security_summary(&s5).await });

    let playback: Arc<PlaybackService> = state.playback.clone();
    let s6 = sid.clone();
    let playback_call = tokio::spawn(async move {
        playback
            .open(&s6, "viewer-1", EntryId("file-1".into()))
            .await
    });

    let transfer = state.transfer.clone();
    let s7 = sid.clone();
    let transfer_call = tokio::spawn(async move {
        transfer
            .enqueue_download(
                &s7,
                "req-1",
                vec![EntryId("file-1".into())],
                Destination {
                    key: "default".into(),
                    label: "下载".into(),
                    path: PrivatePath("dl".into()),
                },
            )
            .await
    });

    tokio::time::sleep(Duration::from_millis(30)).await;
    assert_eq!(http.api_request_count(), 0);
    assert!(!drive_call.is_finished());
    assert!(!cloud_call.is_finished());
    assert!(!share_call.is_finished());
    assert!(!trash_call.is_finished());
    assert!(!account_call.is_finished());
    assert!(!playback_call.is_finished());
    assert!(!transfer_call.is_finished());

    // Open the refresh gate -> transitions to Authenticated, all 7 calls proceed with the new token.
    release_tx.send(()).unwrap();
    let authed = commits.recv().await.unwrap();
    assert_eq!(authed.projection.phase, SessionPhase::Authenticated);

    assert!(drive_call.await.unwrap().is_ok());
    assert!(cloud_call.await.unwrap().is_ok());
    assert!(share_call.await.unwrap().is_ok());
    assert!(trash_call.await.unwrap().is_ok());
    assert!(account_call.await.unwrap().unwrap().summary_available);
    playback_call.await.unwrap().unwrap();
    let enqueue = transfer_call.await.unwrap().unwrap();
    assert_eq!(enqueue.accepted_transfer_ids.len(), 1);

    let captured = http.captured_api_requests();
    assert!(captured.len() >= 7);
    assert!(
        captured
            .iter()
            .all(|req| req.authorization.as_deref() == Some("Bearer fresh-access-token")),
        "every API request after gate opens must use the refreshed token: {:?}",
        captured
            .iter()
            .map(|r| (&r.url, &r.authorization))
            .collect::<Vec<_>>()
    );
}

#[tokio::test]
async fn definite_refresh_failure_fails_all_waiting_calls_with_auth_error_and_zero_requests() {
    let (gate, entered_rx, release_tx) = RefreshGate::pair();
    let http = Arc::new(ScriptedHttp::new(Some(gate)));
    http.fail_refresh_auth.store(true, Ordering::SeqCst);
    let (state, _dir) = build_state(http.clone());

    let mut commits = state.session.observe_commits();
    let _ = commits.recv().await.unwrap();

    let proj = state.session.restore_or_get_session().await.unwrap();
    assert_eq!(proj.phase, SessionPhase::Restoring);
    let sid = proj.session.unwrap().session_id;
    let _ = commits.recv().await.unwrap();

    entered_rx.await.unwrap();

    let drive = state.drive.clone();
    let s1 = sid.clone();
    let drive_call =
        tokio::spawn(async move { drive.list_directory(&s1, DriveListQuery::default()).await });

    let cloud = state.cloud.clone();
    let s2 = sid.clone();
    let cloud_call = tokio::spawn(async move { cloud.list_tasks(&s2, None).await });

    let share = state.share.clone();
    let s3 = sid.clone();
    let share_call = tokio::spawn(async move {
        share
            .list(
                &s3,
                ShareListQuery {
                    cursor: None,
                    filter: ShareStatusFilter::All,
                    sort: ShareSort::Created,
                },
            )
            .await
    });

    let app_for_trash = state.clone();
    let s4 = sid.clone();
    let trash_call = tokio::spawn(async move {
        app_for_trash
            .trash
            .list_trash(&s4, TrashListQuery::default())
            .await
    });

    let account = state.account.clone();
    let s5 = sid.clone();
    let account_call = tokio::spawn(async move { account.get_security_summary(&s5).await });

    let playback = state.playback.clone();
    let s6 = sid.clone();
    let playback_call = tokio::spawn(async move {
        playback
            .open(&s6, "viewer-1", EntryId("file-1".into()))
            .await
    });

    let transfer = state.transfer.clone();
    let s7 = sid.clone();
    let transfer_call = tokio::spawn(async move {
        transfer
            .enqueue_download(
                &s7,
                "req-1",
                vec![EntryId("file-1".into())],
                Destination {
                    key: "default".into(),
                    label: "下载".into(),
                    path: PrivatePath("dl".into()),
                },
            )
            .await
    });

    tokio::time::sleep(Duration::from_millis(30)).await;
    assert_eq!(http.api_request_count(), 0);

    release_tx.send(()).unwrap();

    let signed_out = commits.recv().await.unwrap();
    assert_eq!(signed_out.projection.phase, SessionPhase::SignedOut);
    assert!(signed_out.projection.session.is_none());

    let is_auth_failure =
        |err: DomainError| matches!(err, DomainError::AuthExpired | DomainError::SessionChanged);
    assert!(is_auth_failure(drive_call.await.unwrap().unwrap_err()));
    assert!(is_auth_failure(cloud_call.await.unwrap().unwrap_err()));
    assert!(is_auth_failure(share_call.await.unwrap().unwrap_err()));
    assert!(is_auth_failure(trash_call.await.unwrap().unwrap_err()));
    assert!(is_auth_failure(account_call.await.unwrap().unwrap_err()));
    assert!(is_auth_failure(playback_call.await.unwrap().unwrap_err()));
    let transfer_res = transfer_call.await.unwrap();
    assert!(
        matches!(
            transfer_res,
            Err(DomainError::AuthExpired | DomainError::SessionChanged)
        ) || matches!(transfer_res, Ok(ref out) if out.accepted_transfer_ids.is_empty()),
        "expected AuthExpired/SessionChanged or 0 accepted on definite auth failure, got {transfer_res:?}"
    );
    assert_eq!(http.api_request_count(), 0);
}

#[tokio::test]
async fn network_failure_stays_restoring_with_retry_indicator_and_recovers_after_backoff() {
    let http = Arc::new(ScriptedHttp::new(None));
    http.fail_next_refresh_network.store(true, Ordering::SeqCst);
    let (state, _dir) = build_state(http.clone());

    let mut commits = state.session.observe_commits();
    let _ = commits.recv().await.unwrap();

    let proj = state.session.restore_or_get_session().await.unwrap();
    assert_eq!(proj.phase, SessionPhase::Restoring);

    let restoring = commits.recv().await.unwrap();
    assert_eq!(restoring.projection.phase, SessionPhase::Restoring);

    // First refresh attempt fails with NetworkFailed -> stays Restoring with restore_retrying = true.
    let retrying = commits.recv().await.unwrap();
    assert_eq!(retrying.projection.phase, SessionPhase::Restoring);
    assert!(retrying.projection.session.is_some());
    assert!(retrying.projection.restore_retrying);
    assert_eq!(http.api_request_count(), 0);

    // Wait past the 1s backoff -> retry runs and succeeds.
    tokio::time::sleep(Duration::from_millis(1_150)).await;
    let authed = commits.recv().await.unwrap();
    assert_eq!(authed.projection.phase, SessionPhase::Authenticated);
    assert!(!authed.projection.restore_retrying);
    assert_eq!(http.refresh_calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn pollers_cloud_and_index_build_issue_no_request_before_gate_opens() {
    let (gate, entered_rx, release_tx) = RefreshGate::pair();
    let http = Arc::new(ScriptedHttp::new(Some(gate)));
    let (state, _dir) = build_state(http.clone());

    let mut commits = state.session.observe_commits();
    let _ = commits.recv().await.unwrap();

    let proj = state.session.restore_or_get_session().await.unwrap();
    assert_eq!(proj.phase, SessionPhase::Restoring);
    let sid = proj.session.unwrap().session_id;
    let _ = commits.recv().await.unwrap();

    entered_rx.await.unwrap();

    // Schedule both background pollers during Restoring:
    // 1. Cloud polling subscription (with active workspace window)
    state.cloud.set_window_active(true).await;
    let cloud_for_poll = state.cloud.clone();
    let s_poll = sid.clone();
    let cloud_sub_task = tokio::spawn(async move { cloud_for_poll.subscribe(&s_poll).await });
    // 2. Search index build (L3/L4)
    let _index_state = state.search.rebuild(&sid).unwrap();

    tokio::time::sleep(Duration::from_millis(40)).await;
    assert_eq!(
        http.api_request_count(),
        0,
        "pollers must issue zero transport requests while Restoring"
    );

    // Open the gate -> both pollers proceed with the refreshed token.
    release_tx.send(()).unwrap();
    let authed = commits.recv().await.unwrap();
    assert_eq!(authed.projection.phase, SessionPhase::Authenticated);
    let _cloud_sub = cloud_sub_task.await.unwrap().unwrap();

    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    loop {
        let reqs = http.captured_api_requests();
        let saw_tasks = reqs.iter().any(|r| r.url.contains("/drive/v1/tasks"));
        let saw_files = reqs.iter().any(|r| r.url.contains("/drive/v1/files"));
        if saw_tasks && saw_files {
            assert!(
                reqs.iter()
                    .all(|r| r.authorization.as_deref() == Some("Bearer fresh-access-token"))
            );
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for pollers to run after gate opened; seen={:?}",
            reqs.iter().map(|r| &r.url).collect::<Vec<_>>()
        );
        tokio::select! {
            _ = http.api_notify.notified() => {}
            _ = tokio::time::sleep(Duration::from_millis(20)) => {}
        }
    }
}
