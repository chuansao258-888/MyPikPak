pub use crate::session_common::*;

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
async fn logout_propagates_cleanup_result() {
    let fixture = Fixture::default();
    let service = fixture.build("logout-cleanup-failure");
    let id = login(&fixture, &service, "A").await;
    fixture.fail(Step::Clear, StorageFailed);
    fixture.fail(Step::WriteMarker, StorageFailed);
    assert_eq!(
        service.logout(logout_session(&id)).await,
        Err(StorageFailed)
    );
}
