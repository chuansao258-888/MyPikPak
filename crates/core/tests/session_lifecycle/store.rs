pub use crate::session_common::*;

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
