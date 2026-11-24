pub use crate::session_common::*;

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
