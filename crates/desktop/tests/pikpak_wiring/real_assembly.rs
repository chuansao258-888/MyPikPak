use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use mypikpak_core::session::{PortFuture, PortResult};
use mypikpak_desktop::{
    platform::{
        clock::MonotonicClock,
        credentials::FakeCredentialStore,
        pickers::{FakeDirectoryPicker, FakePick},
        secrets::InMemorySecretStore,
        transfer_fs::DisabledFs,
    },
    wiring::{
        HostServices, PikPakPorts, SettingsAssembly, UnavailablePreferenceStore, UploadPicker,
        assemble_ports, build_pikpak_state_with_catalog,
    },
};
use mypikpak_domain::{error::DomainError, session::AttemptId};
use mypikpak_provider_pikpak::{
    ContentTransport, ObjectStorage, UnavailableObjectStorage,
    auth::{LoginBrowser, LoginBrowserEvent, LoginBrowserRequest},
    http_port::{HttpFuture, HttpPort, HttpRequest, HttpResponse},
    identity::Identity,
};
use serde_json::json;

use crate::kit::{confirm_operations, timed};

struct NoNetworkHttp {
    calls: AtomicUsize,
}

impl HttpPort for NoNetworkHttp {
    fn request<'a>(&'a self, _request: HttpRequest) -> HttpFuture<'a> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Box::pin(async {
            Ok(HttpResponse {
                status: 500,
                body: json!({"error": "tests never touch the network"}),
                content_type: "application/json".into(),
            })
        })
    }
}

struct NeverOpensBrowser;

impl LoginBrowser for NeverOpensBrowser {
    fn open(&self, _request: LoginBrowserRequest) -> PortFuture<'static, LoginBrowserEvent> {
        Box::pin(async { LoginBrowserEvent::Cancelled })
    }
    fn close<'a>(&'a self, _attempt_id: &'a str) -> PortResult<'a, ()> {
        Box::pin(async { Ok(()) })
    }
}

fn identity() -> Arc<Identity> {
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

fn host() -> HostServices {
    let dir = tempfile::tempdir().unwrap();
    let db = Arc::new(
        mypikpak_storage_sqlite::SqliteTransferStore::open(&dir.path().join("test.sqlite3"))
            .unwrap(),
    );
    let upload_picker: UploadPicker =
        Arc::new(|_| Box::pin(async { Ok(Vec::<std::path::PathBuf>::new()) }));
    HostServices {
        credentials: Arc::new(FakeCredentialStore::new(None)),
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
        subtitle_choice_store: None,
        thumbnail_link_store: None,
        viewer_windows: None,
        subtitle_picker: None,
        data_dir: None,
        mpv_proxy_option: None,
        run_store: Some(db),
        proxy_rule: mypikpak_provider_pikpak::transport::proxy::ProxyRule::Direct,
    }
}

#[test]
fn assembled_real_ports_pass_the_capability_gate() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let http = Arc::new(NoNetworkHttp {
            calls: AtomicUsize::new(0),
        });
        let real = assemble_ports(
            http.clone() as Arc<dyn HttpPort>,
            identity(),
            "device-1".into(),
            Arc::new(FakeCredentialStore::new(None)),
            Arc::new(NeverOpensBrowser) as Arc<dyn LoginBrowser>,
            Arc::new(DeadContent) as Arc<dyn ContentTransport>,
            Arc::new(UnavailableObjectStorage) as Arc<dyn ObjectStorage>,
            None,
        )
        .expect("planes");
        let ports: PikPakPorts = real.ports;
        let catalog = confirm_operations(&["auth.session.login", "drive.list.children"]);
        let state = build_pikpak_state_with_catalog(
            "real-assembly-test".into(),
            host(),
            ports.clone(),
            &catalog,
        )
        .unwrap();

        // Login capability survives the gate with the real AuthRemote.
        let started = timed(state.session.start_login()).await.unwrap();
        timed(
            state
                .session
                .cancel_login(&AttemptId(started.attempt_id.0.clone())),
        )
        .await
        .unwrap();

        // Signed out: the real transport must short-circuit with a synthetic
        // 401 (AuthExpired) and never let a request leave.
        let list = state
            .drive
            .list_directory(
                "no-session",
                mypikpak_domain::drive::DriveListQuery {
                    parent_id: None,
                    sort_field: mypikpak_domain::drive::SortField::Name,
                    sort_direction: mypikpak_domain::drive::SortDirection::Asc,
                    folders_first: true,
                    filter_category: mypikpak_domain::drive::FilterCategory::All,
                    cursor: None,
                },
            )
            .await;
        // restore produced the signed-out projection first (no credential in
        // the fake store), so list fails at the session fence, not the network.
        assert!(matches!(
            list.err(),
            Some(DomainError::SessionChanged | DomainError::AuthExpired)
        ));
        assert_eq!(http.calls.load(Ordering::SeqCst), 0);

        // Operations outside the confirmed set stay disabled.
        assert_eq!(
            state.require_capability("share.create"),
            Err(DomainError::UnsupportedCapability)
        );
    });
}

#[test]
fn real_wiring_wires_post_logout_and_clears_local_credentials_when_revoke_fails() {
    use mypikpak_core::session::CredentialStore;
    use mypikpak_provider_fake::auth::Account;

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        // NoNetworkHttp returns HTTP 500 for POST /v1/auth/revoke.
        let http = Arc::new(NoNetworkHttp {
            calls: AtomicUsize::new(0),
        });
        let creds = Arc::new(FakeCredentialStore::new(Some(Account::A.credential())));
        let real = assemble_ports(
            http.clone() as Arc<dyn HttpPort>,
            identity(),
            "device-1".into(),
            creds.clone(),
            Arc::new(NeverOpensBrowser) as Arc<dyn LoginBrowser>,
            Arc::new(DeadContent) as Arc<dyn ContentTransport>,
            Arc::new(UnavailableObjectStorage) as Arc<dyn ObjectStorage>,
            None,
        )
        .expect("planes");
        // Seed the TokenHub so revoke_and_clear attempts the server revoke call
        // before clearing local state.
        real.auth
            .hub()
            .adopt(
                mypikpak_provider_pikpak::auth::Tokens {
                    access: "tok".into(),
                    refresh: "ref".into(),
                    access_expires_at: u64::MAX,
                    refresh_expires_at: None,
                },
                "a".into(),
            )
            .await;
        let catalog = confirm_operations(&["auth.session.login"]);
        let state = build_pikpak_state_with_catalog(
            "real-post-logout-test".into(),
            host(),
            real.ports,
            &catalog,
        )
        .unwrap();

        let hook = state
            .take_post_logout()
            .expect("build_pikpak_state must wire post_logout");
        timed(hook).await;

        assert_eq!(http.calls.load(Ordering::SeqCst), 1);
        assert!(real.auth.hub().snapshot().await.is_none());
        assert!(creds.load().await.unwrap().is_none());
    });
}
