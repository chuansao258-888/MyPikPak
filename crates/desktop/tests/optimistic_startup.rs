use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use mypikpak_core::{
    account::{AccountRemote, AccountSummaryRemote},
    capability::AdapterKind,
    drive::{DriveFuture, DriveRemote},
    session::{AuthRemote, CredentialStore},
};
use mypikpak_desktop::{
    platform::credentials::FakeCredentialStore,
    wiring::{
        AppState, PlaybackAssembly, SearchAssembly, ServiceAssemblies, TransferAssembly,
        UnavailablePreferenceStore,
    },
};
use mypikpak_domain::{
    account::AccountIntegrations,
    drive::{DriveEntryDetail, DriveListQuery, DrivePage, EntryId},
    error::DomainError,
    session::{AccountScope, SessionPhase},
};
use mypikpak_provider_fake::auth::{Account, AuthStep, FakeAuth};

const CATALOG: &str = include_str!("../../../specs/providers/pikpak/catalog.json");

struct CountingDriveRemote {
    calls: AtomicUsize,
}

impl DriveRemote for CountingDriveRemote {
    fn list_directory<'a>(
        &'a self,
        _account: &'a AccountScope,
        _query: &'a DriveListQuery,
    ) -> DriveFuture<'a, DrivePage> {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Ok(DrivePage {
                entries: Vec::new(),
                next_cursor: None,
            })
        })
    }

    fn get_entry<'a>(
        &'a self,
        _account: &'a AccountScope,
        _id: &'a EntryId,
    ) -> DriveFuture<'a, DriveEntryDetail> {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Err(DomainError::NotFound)
        })
    }
}

struct CountingAccountRemote {
    calls: AtomicUsize,
}

impl AccountRemote for CountingAccountRemote {
    fn get_summary<'a>(
        &'a self,
        _account: &'a AccountScope,
    ) -> mypikpak_core::account::AccountFuture<'a, AccountSummaryRemote> {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Ok(AccountSummaryRemote {
                tier_label: Some("Pro".into()),
                password_set: Some(true),
                raw_phone: None,
                raw_email: None,
                facebook_label: None,
                integrations: AccountIntegrations::default(),
                quota: None,
            })
        })
    }
}

fn build_app_state(
    auth: Arc<dyn AuthRemote>,
    store: Arc<dyn CredentialStore>,
    drive: Arc<CountingDriveRemote>,
    account: Arc<CountingAccountRemote>,
) -> AppState {
    AppState::with_all_services_with_catalog(
        "opt-startup".into(),
        Some(auth),
        store,
        true,
        Some(drive),
        TransferAssembly {
            remote: None,
            store: None,
            ledger: None,
            fs: None,
            clock: Arc::new(mypikpak_core::transfers::SystemClock),
            picker: None,
            default_directory: None,
        },
        ServiceAssemblies {
            adapter_kind: AdapterKind::Fake,
            trash: None,
            token_source: None,
            share: None,
            uploads: None,
            cloud: None,
            archive: None,
            search: SearchAssembly::default(),
            settings: mypikpak_desktop::wiring::SettingsAssembly {
                store: Arc::new(UnavailablePreferenceStore),
                ..Default::default()
            },
            wallpaper_store: None,
            account_remote: Some(account),
            playback: PlaybackAssembly::default(),
        },
        CATALOG,
    )
    .unwrap()
}

#[tokio::test]
async fn restoring_shows_workspace_gates_concurrent_remote_calls_and_opens_on_refresh_success() {
    let auth = Arc::new(FakeAuth::default());
    let refresh_gate = auth.pause_next(AuthStep::Refresh);
    let store = Arc::new(FakeCredentialStore::new(Some(Account::A.credential())));
    let drive_remote = Arc::new(CountingDriveRemote {
        calls: AtomicUsize::new(0),
    });
    let account_remote = Arc::new(CountingAccountRemote {
        calls: AtomicUsize::new(0),
    });
    let state = build_app_state(
        auth.clone(),
        store,
        drive_remote.clone(),
        account_remote.clone(),
    );

    let mut commits = state.session.observe_commits();
    let initial = commits.recv().await.unwrap();
    assert_eq!(initial.projection.phase, SessionPhase::SignedOut);

    // Startup restore returns immediately in Restoring phase with an active session
    // while refresh is still blocked on the network gate.
    let proj = state.session.restore_or_get_session().await.unwrap();
    assert_eq!(proj.phase, SessionPhase::Restoring);
    let session_id = proj.session.as_ref().unwrap().session_id.clone();

    let restoring_event = commits.recv().await.unwrap();
    assert_eq!(restoring_event.projection.phase, SessionPhase::Restoring);
    assert!(restoring_event.projection.session.is_some());

    refresh_gate.entered.await.unwrap();

    // Launch concurrent remote calls during Restoring: they must wait on the gate
    // and issue zero remote requests before the gate opens.
    let drive_svc = state.drive.clone();
    let sid1 = session_id.clone();
    let drive_call = tokio::spawn(async move {
        drive_svc
            .list_directory(&sid1, DriveListQuery::default())
            .await
    });

    let account_svc = state.account.clone();
    let sid2 = session_id.clone();
    let account_call =
        tokio::spawn(async move { account_svc.get_security_summary(&sid2).await });

    tokio::time::sleep(Duration::from_millis(20)).await;
    assert_eq!(drive_remote.calls.load(Ordering::SeqCst), 0);
    assert_eq!(account_remote.calls.load(Ordering::SeqCst), 0);
    assert!(!drive_call.is_finished());
    assert!(!account_call.is_finished());

    // Open the refresh gate -> transitions to Authenticated, pending calls proceed.
    refresh_gate.release.send(()).unwrap();
    let authed_event = commits.recv().await.unwrap();
    assert_eq!(authed_event.projection.phase, SessionPhase::Authenticated);
    assert_eq!(
        authed_event.projection.session.as_ref().unwrap().session_id,
        session_id
    );

    assert!(drive_call.await.unwrap().is_ok());
    assert!(account_call.await.unwrap().unwrap().summary_available);
    assert_eq!(drive_remote.calls.load(Ordering::SeqCst), 1);
    assert_eq!(account_remote.calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn definite_auth_failure_closes_gate_transitions_to_signed_out_with_zero_remote_calls() {
    let auth = Arc::new(FakeAuth::default());
    auth.fail_next_refresh(DomainError::AuthExpired);
    let refresh_gate = auth.pause_next(AuthStep::Refresh);
    let store = Arc::new(FakeCredentialStore::new(Some(Account::A.credential())));
    let drive_remote = Arc::new(CountingDriveRemote {
        calls: AtomicUsize::new(0),
    });
    let account_remote = Arc::new(CountingAccountRemote {
        calls: AtomicUsize::new(0),
    });
    let state = build_app_state(
        auth,
        store,
        drive_remote.clone(),
        account_remote.clone(),
    );

    let mut commits = state.session.observe_commits();
    let _ = commits.recv().await.unwrap();

    let proj = state.session.restore_or_get_session().await.unwrap();
    assert_eq!(proj.phase, SessionPhase::Restoring);
    let session_id = proj.session.unwrap().session_id;
    let _ = commits.recv().await.unwrap();

    refresh_gate.entered.await.unwrap();

    let drive_svc = state.drive.clone();
    let sid1 = session_id.clone();
    let drive_call = tokio::spawn(async move {
        drive_svc
            .list_directory(&sid1, DriveListQuery::default())
            .await
    });
    let account_svc = state.account.clone();
    let account_call =
        tokio::spawn(async move { account_svc.get_security_summary(&session_id).await });

    tokio::time::sleep(Duration::from_millis(20)).await;
    assert_eq!(drive_remote.calls.load(Ordering::SeqCst), 0);
    assert_eq!(account_remote.calls.load(Ordering::SeqCst), 0);

    refresh_gate.release.send(()).unwrap();

    // Transitions back to SignedOut (login window) and both pending calls fail without hitting remote.
    let signed_out = commits.recv().await.unwrap();
    assert_eq!(signed_out.projection.phase, SessionPhase::SignedOut);
    assert!(signed_out.projection.session.is_none());

    assert!(drive_call.await.unwrap().is_err());
    assert!(account_call.await.unwrap().is_err());
    assert_eq!(drive_remote.calls.load(Ordering::SeqCst), 0);
    assert_eq!(account_remote.calls.load(Ordering::SeqCst), 0);
}

#[tokio::test(start_paused = true)]
async fn network_failure_stays_restoring_with_retry_indicator_and_recovers_after_backoff() {
    let auth = Arc::new(FakeAuth::default());
    auth.fail_next_refresh(DomainError::NetworkFailed);
    let store = Arc::new(FakeCredentialStore::new(Some(Account::A.credential())));
    let drive_remote = Arc::new(CountingDriveRemote {
        calls: AtomicUsize::new(0),
    });
    let account_remote = Arc::new(CountingAccountRemote {
        calls: AtomicUsize::new(0),
    });
    let state = build_app_state(
        auth.clone(),
        store,
        drive_remote.clone(),
        account_remote,
    );

    let mut commits = state.session.observe_commits();
    let _ = commits.recv().await.unwrap();

    let proj = state.session.restore_or_get_session().await.unwrap();
    assert_eq!(proj.phase, SessionPhase::Restoring);
    assert!(!proj.restore_retrying);

    let restoring = commits.recv().await.unwrap();
    assert_eq!(restoring.projection.phase, SessionPhase::Restoring);

    // First refresh attempt fails with NetworkFailed -> stays Restoring with restore_retrying = true.
    let retrying = commits.recv().await.unwrap();
    assert_eq!(retrying.projection.phase, SessionPhase::Restoring);
    assert!(retrying.projection.session.is_some());
    assert!(retrying.projection.restore_retrying);
    assert_eq!(drive_remote.calls.load(Ordering::SeqCst), 0);

    // Advance virtual clock past the 1s backoff -> retry runs and succeeds.
    tokio::time::advance(Duration::from_millis(1_100)).await;
    let authed = commits.recv().await.unwrap();
    assert_eq!(authed.projection.phase, SessionPhase::Authenticated);
    assert!(!authed.projection.restore_retrying);
    assert_eq!(auth.calls(AuthStep::Refresh), 2);
}
