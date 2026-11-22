use std::{
    collections::HashMap,
    future::{Future, poll_fn},
    pin::Pin,
    sync::{Arc, Mutex},
    task::Poll,
};

use mypikpak_core::{
    capability::{AdapterKind, CapabilityService},
    session::{
        AuthLaunchTicket, AuthRemote, CredentialStore, LOGIN_OPERATION, LoginStep, LogoutInput,
        PortResult, SessionService, StartedLogin, StoredCredential,
    },
};
use mypikpak_domain::{
    error::DomainError::{self, *},
    session::{AccountScope, AttemptId, LoginAttemptOutcome, SessionPhase::*},
};
use tokio::{sync::oneshot, task::JoinHandle};

const CATALOG: &str = include_str!("../../../specs/providers/pikpak/catalog.json");

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Step {
    Load,
    Save,
    Clear,
    ReadMarker,
    WriteMarker,
    RemoveMarker,
    Launch,
    Browser,
    Verify,
    Refresh,
}

struct Pause {
    entered: oneshot::Receiver<()>,
    release: oneshot::Sender<()>,
}

type Gate = (oneshot::Sender<()>, oneshot::Receiver<()>);

#[derive(Default)]
struct Data {
    calls: Vec<Step>,
    pauses: HashMap<Step, Gate>,
    faults: HashMap<Step, DomainError>,
    stored: Option<StoredCredential>,
    marker: Option<AccountScope>,
    next_account: &'static str,
}

#[derive(Clone, Default)]
struct Fixture(Arc<Mutex<Data>>);

impl Fixture {
    fn build(&self, instance: &str) -> Arc<SessionService> {
        let capability = Arc::new(
            CapabilityService::new(CATALOG, &[(LOGIN_OPERATION, AdapterKind::Fake)]).unwrap(),
        );
        Arc::new(SessionService::new(
            instance.into(),
            capability,
            Some(Arc::new(self.clone())),
            Arc::new(self.clone()),
        ))
    }

    fn calls(&self, step: Step) -> usize {
        self.0
            .lock()
            .unwrap()
            .calls
            .iter()
            .filter(|&&call| call == step)
            .count()
    }

    fn pause(&self, step: Step) -> Pause {
        let (entered_signal, entered) = oneshot::channel();
        let (release, resume) = oneshot::channel();
        self.0
            .lock()
            .unwrap()
            .pauses
            .insert(step, (entered_signal, resume));
        Pause { entered, release }
    }

    fn fail(&self, step: Step, error: DomainError) {
        self.0.lock().unwrap().faults.insert(step, error);
    }

    async fn step(&self, step: Step) -> Result<(), DomainError> {
        let (gate, error) = {
            let mut data = self.0.lock().unwrap();
            data.calls.push(step);
            (data.pauses.remove(&step), data.faults.remove(&step))
        };
        if let Some((entered, resume)) = gate {
            entered.send(()).unwrap();
            resume.await.unwrap();
        }
        error.map_or(Ok(()), Err)
    }

    fn stored_account(&self) -> Option<String> {
        self.0
            .lock()
            .unwrap()
            .stored
            .as_ref()
            .map(|credential| credential.account_scope.clone())
    }
}

fn credential(account: &str) -> StoredCredential {
    StoredCredential {
        account_scope: account.into(),
        account_label: account.into(),
        access_token: "test-access-secret".into(),
        refresh_token: "test-refresh-secret".into(),
    }
}

impl AuthRemote for Fixture {
    fn begin_login<'a>(&'a self, _: &'a AttemptId) -> PortResult<'a, AuthLaunchTicket> {
        Box::pin(async move {
            self.step(Step::Launch).await?;
            let fake = self.clone();
            Ok(AuthLaunchTicket {
                browser_return: Box::pin(async move {
                    fake.step(Step::Browser).await.unwrap();
                }),
            })
        })
    }

    fn verify_login<'a>(&'a self, _: &'a AttemptId) -> PortResult<'a, StoredCredential> {
        Box::pin(async move {
            let value = credential(self.0.lock().unwrap().next_account);
            self.step(Step::Verify).await?;
            Ok(value)
        })
    }

    fn cancel_login<'a>(&'a self, _: &'a AttemptId) -> PortResult<'a, ()> {
        Box::pin(async { Ok(()) })
    }

    fn refresh_tokens<'a>(
        &'a self,
        account: &'a AccountScope,
        _: &'a str,
    ) -> PortResult<'a, StoredCredential> {
        Box::pin(async move {
            self.step(Step::Refresh).await?;
            Ok(credential(account))
        })
    }

    fn revoke_tokens<'a>(&'a self, _: &'a AccountScope, _: &'a str) -> PortResult<'a, ()> {
        Box::pin(async { Ok(()) })
    }
}

impl CredentialStore for Fixture {
    fn load(&self) -> PortResult<'_, Option<StoredCredential>> {
        Box::pin(async {
            self.step(Step::Load).await?;
            Ok(self.0.lock().unwrap().stored.clone())
        })
    }

    fn save<'a>(&'a self, value: &'a StoredCredential) -> PortResult<'a, ()> {
        Box::pin(async move {
            self.step(Step::Save).await?;
            self.0.lock().unwrap().stored = Some(value.clone());
            Ok(())
        })
    }

    fn clear(&self) -> PortResult<'_, ()> {
        Box::pin(async {
            self.step(Step::Clear).await?;
            self.0.lock().unwrap().stored = None;
            Ok(())
        })
    }

    fn read_revocation(&self) -> PortResult<'_, Option<AccountScope>> {
        Box::pin(async {
            self.step(Step::ReadMarker).await?;
            Ok(self.0.lock().unwrap().marker.clone())
        })
    }

    fn write_revocation<'a>(&'a self, account: &'a AccountScope) -> PortResult<'a, ()> {
        Box::pin(async move {
            self.step(Step::WriteMarker).await?;
            self.0.lock().unwrap().marker = Some(account.clone());
            Ok(())
        })
    }

    fn remove_revocation(&self) -> PortResult<'_, ()> {
        Box::pin(async {
            self.step(Step::RemoveMarker).await?;
            self.0.lock().unwrap().marker = None;
            Ok(())
        })
    }
}

async fn assert_pending<T>(mut future: Pin<&mut impl Future<Output = T>>) {
    poll_fn(|cx| {
        assert!(future.as_mut().poll(cx).is_pending());
        Poll::Ready(())
    })
    .await;
}

fn logout_session(id: &str) -> LogoutInput {
    LogoutInput {
        expected_session_id: Some(id.into()),
        ..LogoutInput::default()
    }
}

fn logout_attempt(id: AttemptId) -> LogoutInput {
    LogoutInput {
        attempt_id: Some(id),
        ..LogoutInput::default()
    }
}

async fn begin(service: &Arc<SessionService>) -> (StartedLogin, JoinHandle<()>) {
    let attempt = service.start_login().await.unwrap();
    let id = attempt.attempt_id.clone();
    let service = service.clone();
    (
        attempt,
        tokio::spawn(async move { service.run_login(&id).await }),
    )
}

async fn login(fixture: &Fixture, service: &Arc<SessionService>, account: &'static str) -> String {
    fixture.0.lock().unwrap().next_account = account;
    let (mut attempt, task) = begin(service).await;
    task.await.unwrap();
    assert!(matches!(
        attempt.events.recv().await.unwrap().step,
        LoginStep::WaitingBrowser
    ));
    assert!(matches!(
        attempt.events.recv().await.unwrap().step,
        LoginStep::Verifying
    ));
    let terminal = attempt.events.recv().await.unwrap();
    assert_eq!(terminal.seq, 3);
    let LoginStep::Settled(LoginAttemptOutcome::Authenticated(session)) = terminal.step else {
        panic!("expected authenticaton")
    };
    assert_eq!(session.account_scope, account);
    assert!(attempt.events.recv().await.is_none());
    session.session_id
}

#[tokio::test]
async fn cold_start_restores_once_before_get_subscribe_and_start() {
    let fixture = Fixture::default();
    assert_eq!(
        fixture
            .build("empty")
            .restore_or_get_session()
            .await
            .unwrap()
            .phase,
        SignedOut
    );
    let fixture = Fixture::default();
    fixture.0.lock().unwrap().stored = Some(credential("A"));
    let service = fixture.build("recovery");
    let Pause { entered, release } = fixture.pause(Step::Load);
    let mut get = Box::pin(service.restore_or_get_session());
    let mut other = Box::pin(service.restore_or_get_session());
    let mut sub = Box::pin(service.subscribe());
    let mut start = Box::pin(service.start_login());
    let stale = AttemptId("old".into());
    let mut cancel = Box::pin(service.cancel_login(&stale));
    let mut logout = Box::pin(service.logout(LogoutInput::default()));
    assert_pending(get.as_mut()).await;
    entered.await.unwrap();
    assert_pending(other.as_mut()).await;
    assert_pending(sub.as_mut()).await;
    assert_pending(start.as_mut()).await;
    assert_pending(cancel.as_mut()).await;
    assert_pending(logout.as_mut()).await;
    assert_eq!(fixture.calls(Step::Save), 0);
    assert_eq!(fixture.calls(Step::Launch), 0);
    release.send(()).unwrap();
    let a = get.await.unwrap();
    assert_eq!(a.phase, Authenticated);
    assert_eq!(other.await.unwrap().revision, a.revision);
    let first = sub.await.recv().await.unwrap();
    assert!(first.snapshot);
    assert_eq!(first.projection.revision, a.revision);
    assert!(matches!(start.await, Err(RequestConflict)));
    assert_eq!(cancel.await, Err(SessionChanged));
    assert_eq!(logout.await, Err(InvalidInput));
    assert_eq!(fixture.calls(Step::Load), 1);
    assert_eq!(fixture.calls(Step::Refresh), 1);
    let old_id = a.session.unwrap().session_id;
    service.logout(logout_session(&old_id)).await.unwrap();
    let b = login(&fixture, &service, "B").await;
    assert_eq!(
        service.refresh_active_session(&old_id).await,
        Err(SessionChanged)
    );
    assert_eq!(
        service
            .restore_or_get_session()
            .await
            .unwrap()
            .session
            .unwrap()
            .session_id,
        b
    );
}

#[tokio::test]
async fn cold_revocation_gates_all_commands_and_never_loads_old_record() {
    for fail in [false, true] {
        let fixture = Fixture::default();
        fixture.0.lock().unwrap().stored = Some(credential("A"));
        fixture.0.lock().unwrap().marker = Some("A".into());
        if fail {
            fixture.fail(Step::Clear, StorageFailed);
        }
        let service = fixture.build("marker");
        let Pause { entered, release } = fixture.pause(Step::Clear);
        let mut get = Box::pin(service.restore_or_get_session());
        let mut other = Box::pin(service.restore_or_get_session());
        let mut sub = Box::pin(service.subscribe());
        let mut start = Box::pin(service.start_login());
        assert_pending(get.as_mut()).await;
        entered.await.unwrap();
        assert_pending(other.as_mut()).await;
        assert_pending(sub.as_mut()).await;
        assert_pending(start.as_mut()).await;
        assert_eq!(fixture.calls(Step::Clear), 1);
        assert_eq!(fixture.calls(Step::Load), 0);
        assert_eq!(fixture.calls(Step::Save), 0);
        release.send(()).unwrap();
        let (a, b) = tokio::join!(get, other);
        let mut sub = sub.await;
        let first = sub.recv().await.unwrap().projection;
        assert_eq!(first.phase, SignedOut);
        assert!(first.session.is_none());
        if fail {
            assert!(matches!(a, Err(StorageFailed)) && matches!(b, Err(StorageFailed)));
            assert!(matches!(start.await, Err(StorageFailed)));
            assert_eq!(fixture.calls(Step::RemoveMarker), 0);
            assert_eq!(fixture.0.lock().unwrap().marker.as_deref(), Some("A"));
            let revision = first.logout_failure.unwrap().revision;
            service
                .logout(LogoutInput {
                    retry_revision: Some(revision),
                    ..LogoutInput::default()
                })
                .await
                .unwrap();
        } else {
            assert_eq!(a.unwrap().revision, first.revision);
            assert_eq!(b.unwrap().revision, first.revision);
            let started = start.await.unwrap();
            assert_eq!(sub.recv().await.unwrap().projection.phase, Launching);
            service.cancel_login(&started.attempt_id).await.unwrap();
        }
        assert_eq!(fixture.calls(Step::Load), 0);
        assert_eq!(fixture.calls(Step::RemoveMarker), 1);
        assert_eq!(
            login(&fixture, &service, "B").await,
            service
                .restore_or_get_session()
                .await
                .unwrap()
                .session
                .unwrap()
                .session_id
        );
        assert_eq!(fixture.stored_account().as_deref(), Some("B"));
    }
}

#[tokio::test]
async fn cancels_late_verification_and_preserves_one_active_attempt() {
    let fixture = Fixture::default();
    let service = fixture.build("cancel");
    let Pause { entered, release } = fixture.pause(Step::Verify);
    let (mut attempt, task) = begin(&service).await;
    entered.await.unwrap();
    assert!(matches!(service.start_login().await, Err(RequestConflict)));
    assert_eq!(
        service.cancel_login(&AttemptId("old".into())).await,
        Err(SessionChanged)
    );
    service.cancel_login(&attempt.attempt_id).await.unwrap();
    release.send(()).unwrap();
    task.await.unwrap();
    assert_eq!(
        service.restore_or_get_session().await.unwrap().phase,
        SignedOut
    );
    assert_eq!(fixture.calls(Step::Save), 0);
    assert!(matches!(
        attempt.events.recv().await.unwrap().step,
        LoginStep::WaitingBrowser
    ));
    assert!(matches!(
        attempt.events.recv().await.unwrap().step,
        LoginStep::Verifying
    ));
    assert!(matches!(
        attempt.events.recv().await.unwrap().step,
        LoginStep::Settled(LoginAttemptOutcome::Failed(Cancelled))
    ));
    assert!(attempt.events.recv().await.is_none());
}

#[tokio::test]
async fn logout_revokes_any_attempt_phase() {
    for (step, phase) in [
        (Step::Launch, Launching),
        (Step::Browser, WaitingBrowser),
        (Step::Verify, Verifying),
    ] {
        let fixture = Fixture::default();
        let service = fixture.build("pre-auth-logout");
        let Pause { entered, release } = fixture.pause(step);
        let (mut attempt, task) = begin(&service).await;
        entered.await.unwrap();
        assert_eq!(service.restore_or_get_session().await.unwrap().phase, phase);
        assert_eq!(
            service.logout(LogoutInput::default()).await,
            Err(InvalidInput)
        );
        service
            .logout(logout_attempt(attempt.attempt_id))
            .await
            .unwrap();
        release.send(()).unwrap();
        task.await.unwrap();
        let mut terminal = None;
        while let Some(event) = attempt.events.recv().await {
            terminal = Some(event.step);
        }
        assert!(matches!(
            terminal,
            Some(LoginStep::Settled(LoginAttemptOutcome::Failed(Cancelled)))
        ));
        assert_eq!(fixture.calls(Step::Save), 0);
        assert_eq!(fixture.calls(Step::Clear), 1);
        assert_eq!(
            service.restore_or_get_session().await.unwrap().phase,
            SignedOut
        );
    }
}

#[tokio::test]
async fn cancel_and_logout_compensate_login_save_after_memory_revoke() {
    for logout in [false, true] {
        let fixture = Fixture::default();
        let service = fixture.build("save-race");
        let Pause { entered, release } = fixture.pause(Step::Save);
        let (mut attempt, task) = begin(&service).await;
        entered.await.unwrap();
        let id = attempt.attempt_id.clone();
        let mut revoke = Box::pin(async {
            if logout {
                service.logout(logout_attempt(id)).await
            } else {
                service.cancel_login(&id).await
            }
        });
        if logout {
            assert_pending(revoke.as_mut()).await;
        } else {
            assert_eq!(revoke.as_mut().await, Ok(()));
        }
        assert_eq!(
            service.restore_or_get_session().await.unwrap().phase,
            SignedOut
        );
        assert!(matches!(service.start_login().await, Err(StorageFailed)));
        release.send(()).unwrap();
        if logout {
            assert_eq!(revoke.await, Ok(()));
        }
        task.await.unwrap();
        let mut terminal = None;
        while let Some(event) = attempt.events.recv().await {
            terminal = Some(event.step);
        }
        assert!(matches!(
            terminal,
            Some(LoginStep::Settled(LoginAttemptOutcome::Failed(Cancelled)))
        ));
        assert_eq!(fixture.stored_account(), None);
        assert_eq!(fixture.calls(Step::Clear), 1);
        assert_eq!(
            service.restore_or_get_session().await.unwrap().phase,
            SignedOut
        );
    }
}

#[tokio::test]
async fn logout_fences_refresh_result_and_compensates_refresh_save() {
    for step in [Step::Refresh, Step::Save] {
        let fixture = Fixture::default();
        let service = fixture.build("refresh-revoke");
        let id = login(&fixture, &service, "A").await;
        let mut sub = service.subscribe().await;
        assert_eq!(sub.recv().await.unwrap().projection.phase, Authenticated);
        let Pause { entered, release } = fixture.pause(step);
        let mut refresh = Box::pin(service.refresh_active_session(&id));
        assert_pending(refresh.as_mut()).await;
        entered.await.unwrap();
        let mut logout = Box::pin(service.logout(logout_session(&id)));
        assert_pending(logout.as_mut()).await;
        assert_eq!(sub.recv().await.unwrap().projection.phase, SignedOut);
        release.send(()).unwrap();
        assert_eq!(logout.await, Ok(()));
        assert_eq!(refresh.await, Err(SessionChanged));
        assert_eq!(
            fixture.calls(Step::Save),
            if step == Step::Save { 2 } else { 1 }
        );
        assert_eq!(fixture.calls(Step::Clear), 1);
        assert_eq!(fixture.stored_account(), None);
        assert!(sub.recv().await.unwrap().projection.session.is_none());
    }
}

#[tokio::test]
async fn five_refreshes_single_flight_and_stale_failure_cannot_revoke_new_identity() {
    let fixture = Fixture::default();
    let service = fixture.build("switch");
    let a1 = login(&fixture, &service, "A").await;
    let Pause { entered, release } = fixture.pause(Step::Refresh);
    let mut refreshes =
        std::array::from_fn::<_, 5, _>(|_| Box::pin(service.refresh_active_session(&a1)));
    for refresh in &mut refreshes {
        assert_pending(refresh.as_mut()).await;
    }
    entered.await.unwrap();
    assert_eq!(fixture.calls(Step::Refresh), 1);
    release.send(()).unwrap();
    for refresh in refreshes {
        assert_eq!(refresh.await, Ok(()));
    }
    assert_eq!(
        service
            .restore_or_get_session()
            .await
            .unwrap()
            .session
            .unwrap()
            .session_id,
        a1
    );

    fixture.fail(Step::Refresh, AuthExpired);
    let Pause { entered, release } = fixture.pause(Step::Refresh);
    let mut stale_refresh = Box::pin(service.refresh_active_session(&a1));
    assert_pending(stale_refresh.as_mut()).await;
    entered.await.unwrap();
    service.logout(logout_session(&a1)).await.unwrap();
    let b = login(&fixture, &service, "B").await;
    release.send(()).unwrap();
    assert_eq!(stale_refresh.await, Err(SessionChanged));
    assert_eq!(
        service.logout(logout_session(&a1)).await,
        Err(SessionChanged)
    );
    assert_eq!(
        service
            .restore_or_get_session()
            .await
            .unwrap()
            .session
            .unwrap()
            .session_id,
        b
    );
    service.logout(logout_session(&b)).await.unwrap();
    let a2 = login(&fixture, &service, "A").await;
    assert_ne!(a1, a2);
    assert_ne!(a2, b);
}

#[tokio::test]
async fn store_failures_remain_visible_and_retry_uses_latest_failure_revision() {
    let fixture = Fixture::default();
    let service = fixture.build("failure");
    fixture.fail(Step::Save, StorageFailed);
    let (mut attempt, task) = begin(&service).await;
    task.await.unwrap();
    let mut last = None;
    while let Some(event) = attempt.events.recv().await {
        last = Some(event.step);
    }
    assert!(matches!(
        last,
        Some(LoginStep::Settled(LoginAttemptOutcome::Failed(
            StorageFailed
        )))
    ));
    assert_eq!(
        service.restore_or_get_session().await.unwrap().phase,
        Failed
    );
    let id = login(&fixture, &service, "A").await;
    fixture.fail(Step::Clear, StorageFailed);
    fixture.fail(Step::WriteMarker, StorageFailed);
    assert_eq!(
        service.logout(logout_session(&id)).await,
        Err(StorageFailed)
    );
    assert!(matches!(service.start_login().await, Err(StorageFailed)));
    assert!(fixture.0.lock().unwrap().marker.is_none());
    let projection = service.restore_or_get_session().await.unwrap();
    assert_eq!(projection.phase, SignedOut);
    let revision = projection.logout_failure.unwrap().revision;
    fixture.fail(Step::Clear, StorageFailed);
    fixture.fail(Step::WriteMarker, StorageFailed);
    let retry = || LogoutInput {
        retry_revision: Some(revision),
        ..LogoutInput::default()
    };
    assert_eq!(service.logout(retry()).await, Err(StorageFailed));
    assert_eq!(service.logout(retry()).await, Err(SessionChanged));
    let current = service
        .restore_or_get_session()
        .await
        .unwrap()
        .logout_failure
        .unwrap()
        .revision;
    fixture.fail(Step::Clear, StorageFailed);
    service
        .logout(LogoutInput {
            retry_revision: Some(current),
            ..LogoutInput::default()
        })
        .await
        .unwrap();
    assert!(
        service
            .restore_or_get_session()
            .await
            .unwrap()
            .logout_failure
            .is_none()
    );
    assert_eq!(fixture.0.lock().unwrap().marker.as_deref(), Some("A"));

    let restart = fixture.build("restart");
    fixture.fail(Step::Clear, StorageFailed);
    let loads = fixture.calls(Step::Load);
    assert!(matches!(
        restart.restore_or_get_session().await,
        Err(StorageFailed)
    ));
    assert_eq!(fixture.calls(Step::Load), loads);
    let mut sub = restart.subscribe().await;
    let pending = sub.recv().await.unwrap().projection.logout_failure.unwrap();
    assert_eq!(fixture.0.lock().unwrap().marker.as_deref(), Some("A"));
    restart
        .logout(LogoutInput {
            retry_revision: Some(pending.revision),
            ..LogoutInput::default()
        })
        .await
        .unwrap();
    assert!(fixture.0.lock().unwrap().marker.is_none());
    assert!(
        restart
            .restore_or_get_session()
            .await
            .unwrap()
            .logout_failure
            .is_none()
    );
    assert_eq!(fixture.stored_account(), None);
    assert!(!format!("{:?}", credential("A")).contains("test-access-secret"));
}

#[tokio::test]
async fn durable_logout_succeeds_and_blocks_saves_until_old_credential_is_cleared() {
    let fixture = Fixture::default();
    let service = fixture.build("durable-logout");
    let id = login(&fixture, &service, "A").await;
    fixture.fail(Step::Clear, StorageFailed);
    assert_eq!(service.logout(logout_session(&id)).await, Ok(()));
    let revoked = service.restore_or_get_session().await.unwrap();
    assert_eq!(revoked.phase, SignedOut);
    assert!(revoked.logout_failure.is_none());
    assert_eq!(fixture.0.lock().unwrap().marker.as_deref(), Some("A"));

    fixture.fail(Step::Clear, StorageFailed);
    fixture.0.lock().unwrap().next_account = "B";
    let (mut attempt, task) = begin(&service).await;
    task.await.unwrap();
    let mut terminal = None;
    while let Some(event) = attempt.events.recv().await {
        terminal = Some(event.step);
    }
    assert!(matches!(
        terminal,
        Some(LoginStep::Settled(LoginAttemptOutcome::Failed(
            StorageFailed
        )))
    ));
    assert_eq!(fixture.calls(Step::Save), 1);
    assert_eq!(fixture.calls(Step::WriteMarker), 1);
    assert_eq!(fixture.0.lock().unwrap().marker.as_deref(), Some("A"));
    let failed = service.restore_or_get_session().await.unwrap();
    assert!(failed.session.is_none());
    assert!(failed.logout_failure.is_none());

    login(&fixture, &service, "B").await;
    let data = fixture.0.lock().unwrap();
    assert!(data.marker.is_none());
    assert_eq!(data.stored.as_ref().unwrap().account_scope, "B");
    assert!(
        data.calls
            .ends_with(&[Step::Verify, Step::Clear, Step::RemoveMarker, Step::Save])
    );
}

#[tokio::test]
async fn distinguishes_transient_refresh_failure_from_confirmed_expiry_and_load_failure() {
    let fixture = Fixture::default();
    fixture.fail(Step::Load, StorageFailed);
    let service = fixture.build("errors");
    assert!(matches!(
        service.restore_or_get_session().await,
        Err(StorageFailed)
    ));
    assert_eq!(
        service
            .subscribe()
            .await
            .recv()
            .await
            .unwrap()
            .projection
            .phase,
        SignedOut
    );
    let id = login(&fixture, &service, "A").await;
    fixture.fail(Step::Refresh, NetworkFailed);
    assert_eq!(
        service.refresh_active_session(&id).await,
        Err(NetworkFailed)
    );
    assert_eq!(
        service.restore_or_get_session().await.unwrap().phase,
        Authenticated
    );
    fixture.fail(Step::Save, StorageFailed);
    assert_eq!(
        service.refresh_active_session(&id).await,
        Err(StorageFailed)
    );
    assert_eq!(
        service.restore_or_get_session().await.unwrap().phase,
        Authenticated
    );
    fixture.fail(Step::Refresh, AuthExpired);
    assert_eq!(service.refresh_active_session(&id).await, Err(AuthExpired));
    assert_eq!(
        service.restore_or_get_session().await.unwrap().phase,
        SignedOut
    );
    assert_eq!(fixture.stored_account(), None);

    fixture.0.lock().unwrap().stored = Some(credential("A"));
    fixture.fail(Step::Refresh, AuthDenied);
    let restart = fixture.build("expired");
    assert_eq!(
        restart.restore_or_get_session().await.unwrap().phase,
        SignedOut
    );
    assert_eq!(fixture.stored_account(), None);
}
