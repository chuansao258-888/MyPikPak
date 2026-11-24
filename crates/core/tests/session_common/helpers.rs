use super::*;

pub async fn assert_pending<T>(mut future: Pin<&mut impl Future<Output = T>>) {
    poll_fn(|cx| {
        assert!(future.as_mut().poll(cx).is_pending());
        Poll::Ready(())
    })
    .await;
}

pub fn logout_session(id: &str) -> LogoutInput {
    LogoutInput {
        expected_session_id: Some(id.into()),
        ..LogoutInput::default()
    }
}

pub fn logout_attempt(id: AttemptId) -> LogoutInput {
    LogoutInput {
        attempt_id: Some(id),
        ..LogoutInput::default()
    }
}

pub async fn begin(service: &Arc<SessionService>) -> (StartedLogin, JoinHandle<()>) {
    let attempt = service.start_login().await.unwrap();
    let id = attempt.attempt_id.clone();
    let service = service.clone();
    (
        attempt,
        tokio::spawn(async move { service.run_login(&id).await }),
    )
}

pub async fn login(
    fixture: &Fixture,
    service: &Arc<SessionService>,
    account: &'static str,
) -> String {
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
