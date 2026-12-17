use std::time::Duration;

pub use crate::session_common::*;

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
    let refresh = fixture.pause(Step::Refresh);
    release.send(()).unwrap();
    let a = get.await.unwrap();
    assert_eq!(a.phase, Restoring);
    assert_eq!(other.await.unwrap().revision, a.revision);
    let mut sub = sub.await;
    let first = sub.recv().await.unwrap();
    assert!(first.snapshot);
    assert_eq!(first.projection.revision, a.revision);
    assert!(matches!(start.await, Err(RequestConflict)));
    assert_eq!(cancel.await, Err(SessionChanged));
    assert_eq!(logout.await, Err(InvalidInput));
    refresh.entered.await.unwrap();
    refresh.release.send(()).unwrap();
    let authenticated = sub.recv().await.unwrap();
    assert_eq!(authenticated.projection.phase, Authenticated);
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

async fn wait_refreshes(fixture: &Fixture, count: usize) {
    for _ in 0..1_000 {
        if fixture.refresh_poll_at_ms().len() >= count {
            return;
        }
        tokio::task::yield_now().await;
    }
    panic!("restore refresh #{count} never ran");
}

#[tokio::test(start_paused = true)]
async fn poller_restore_refresh_timing() {
    let fixture = Fixture::default();
    fixture.0.lock().unwrap().stored = Some(credential("A"));
    fixture.fail_always(Step::Refresh, NetworkFailed);
    fixture.mark_refresh_start();
    let service = fixture.build("restore-timing");
    assert_eq!(
        service.restore_or_get_session().await.unwrap().phase,
        Restoring
    );
    // First tick runs at once; retries back off 1/2/4/8/16/30 s.
    let mut expected = vec![0_u64, 1_000, 3_000, 7_000, 15_000, 31_000, 61_000];
    wait_refreshes(&fixture, 1).await;
    for (index, target) in expected.iter().enumerate().skip(1) {
        assert_eq!(fixture.refresh_poll_at_ms().len(), index);
        let delta = *target - expected[index - 1];
        if delta > 1 {
            tokio::time::advance(Duration::from_millis(delta - 1)).await;
            for _ in 0..50 {
                tokio::task::yield_now().await;
            }
            assert_eq!(
                fixture.refresh_poll_at_ms().len(),
                index,
                "refresh attempt {index} fired before its backoff elapsed"
            );
            tokio::time::advance(Duration::from_millis(1)).await;
        } else {
            tokio::time::advance(Duration::from_millis(delta)).await;
        }
        wait_refreshes(&fixture, index + 1).await;
    }
    assert_eq!(fixture.refresh_poll_at_ms(), expected);

    // Next attempt after the capped 30 s delay succeeds and stops the poller.
    fixture
        .0
        .lock()
        .unwrap()
        .repeat_faults
        .remove(&Step::Refresh);
    tokio::time::advance(Duration::from_secs(30)).await;
    wait_refreshes(&fixture, expected.len() + 1).await;
    expected.push(91_000);
    assert_eq!(fixture.refresh_poll_at_ms(), expected);
    for _ in 0..50 {
        tokio::task::yield_now().await;
    }
    assert_eq!(
        service.restore_or_get_session().await.unwrap().phase,
        Authenticated
    );
}
