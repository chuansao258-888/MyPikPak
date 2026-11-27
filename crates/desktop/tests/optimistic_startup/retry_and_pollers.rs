//! Background traffic during Restoring: a transient refresh network failure must
//! keep the session Restoring (with the retry indicator) and recover on backoff,
//! and the cloud/history pollers must stay silent until the refresh gate opens.

use std::{
    sync::{Arc, atomic::Ordering},
    time::Duration,
};

use mypikpak_domain::session::SessionPhase;

use crate::kit::{RefreshGate, ScriptedHttp, build_state};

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
