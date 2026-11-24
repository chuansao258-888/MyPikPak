pub use crate::session_common::*;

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
