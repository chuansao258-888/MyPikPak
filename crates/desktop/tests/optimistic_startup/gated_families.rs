//! Every user-initiated remote family stays gated at the transport while the
//! session is Restoring; the outcome after the refresh gate opens depends on
//! whether the refresh succeeds (fresh token) or fails definitively (auth error).

use std::{
    sync::{Arc, atomic::Ordering},
    time::Duration,
};

use mypikpak_core::{playback::PlaybackService, transfers::Destination};
use mypikpak_domain::{
    drive::{DriveListQuery, EntryId},
    error::DomainError,
    session::SessionPhase,
    share::{ShareListQuery, ShareSort, ShareStatusFilter},
    transfers::PrivatePath,
    trash::TrashListQuery,
};

use crate::kit::{RefreshGate, ScriptedHttp, build_state};

#[tokio::test]
async fn restoring_gates_all_remote_families_and_proceeds_with_fresh_token() {
    let (gate, entered_rx, release_tx) = RefreshGate::pair();
    let http = Arc::new(ScriptedHttp::new(Some(gate)));
    let (state, _dir) = build_state(http.clone());

    let mut commits = state.session.observe_commits();
    let initial = commits.recv().await.unwrap();
    assert_eq!(initial.projection.phase, SessionPhase::SignedOut);

    let proj = state.session.restore_or_get_session().await.unwrap();
    assert_eq!(proj.phase, SessionPhase::Restoring);
    let sid = proj.session.as_ref().unwrap().session_id.clone();

    let restoring = commits.recv().await.unwrap();
    assert_eq!(restoring.projection.phase, SessionPhase::Restoring);

    entered_rx.await.unwrap();

    // Trigger one call on EACH remote family during Restoring.
    let drive = state.drive.clone();
    let s1 = sid.clone();
    let drive_call =
        tokio::spawn(async move { drive.list_directory(&s1, DriveListQuery::default()).await });

    let cloud = state.cloud.clone();
    let s2 = sid.clone();
    let cloud_call = tokio::spawn(async move { cloud.list_tasks(&s2, None).await });

    let share = state.share.clone();
    let s3 = sid.clone();
    let share_call = tokio::spawn(async move {
        share
            .list(
                &s3,
                ShareListQuery {
                    cursor: None,
                    filter: ShareStatusFilter::All,
                    sort: ShareSort::Created,
                },
            )
            .await
    });

    let app_for_trash = state.clone();
    let s4 = sid.clone();
    let trash_call = tokio::spawn(async move {
        app_for_trash
            .trash
            .list_trash(&s4, TrashListQuery::default())
            .await
    });

    let account = state.account.clone();
    let s5 = sid.clone();
    let account_call = tokio::spawn(async move { account.get_security_summary(&s5).await });

    let playback: Arc<PlaybackService> = state.playback.clone();
    let s6 = sid.clone();
    let playback_call = tokio::spawn(async move {
        playback
            .open(&s6, "viewer-1", EntryId("file-1".into()))
            .await
    });

    let transfer = state.transfer.clone();
    let s7 = sid.clone();
    let transfer_call = tokio::spawn(async move {
        transfer
            .enqueue_download(
                &s7,
                "req-1",
                vec![EntryId("file-1".into())],
                Destination {
                    key: "default".into(),
                    label: "下载".into(),
                    path: PrivatePath("dl".into()),
                },
            )
            .await
    });

    tokio::time::sleep(Duration::from_millis(30)).await;
    assert_eq!(http.api_request_count(), 0);
    assert!(!drive_call.is_finished());
    assert!(!cloud_call.is_finished());
    assert!(!share_call.is_finished());
    assert!(!trash_call.is_finished());
    assert!(!account_call.is_finished());
    assert!(!playback_call.is_finished());
    assert!(!transfer_call.is_finished());

    // Open the refresh gate -> transitions to Authenticated, all 7 calls proceed with the new token.
    release_tx.send(()).unwrap();
    let authed = commits.recv().await.unwrap();
    assert_eq!(authed.projection.phase, SessionPhase::Authenticated);

    assert!(drive_call.await.unwrap().is_ok());
    assert!(cloud_call.await.unwrap().is_ok());
    assert!(share_call.await.unwrap().is_ok());
    assert!(trash_call.await.unwrap().is_ok());
    assert!(account_call.await.unwrap().unwrap().summary_available);
    playback_call.await.unwrap().unwrap();
    let enqueue = transfer_call.await.unwrap().unwrap();
    assert_eq!(enqueue.accepted_transfer_ids.len(), 1);

    let captured = http.captured_api_requests();
    assert!(captured.len() >= 7);
    assert!(
        captured
            .iter()
            .all(|req| req.authorization.as_deref() == Some("Bearer fresh-access-token")),
        "every API request after gate opens must use the refreshed token: {:?}",
        captured
            .iter()
            .map(|r| (&r.url, &r.authorization))
            .collect::<Vec<_>>()
    );
}

#[tokio::test]
async fn definite_refresh_failure_fails_all_waiting_calls_with_auth_error_and_zero_requests() {
    let (gate, entered_rx, release_tx) = RefreshGate::pair();
    let http = Arc::new(ScriptedHttp::new(Some(gate)));
    http.fail_refresh_auth.store(true, Ordering::SeqCst);
    let (state, _dir) = build_state(http.clone());

    let mut commits = state.session.observe_commits();
    let _ = commits.recv().await.unwrap();

    let proj = state.session.restore_or_get_session().await.unwrap();
    assert_eq!(proj.phase, SessionPhase::Restoring);
    let sid = proj.session.unwrap().session_id;
    let _ = commits.recv().await.unwrap();

    entered_rx.await.unwrap();

    let drive = state.drive.clone();
    let s1 = sid.clone();
    let drive_call =
        tokio::spawn(async move { drive.list_directory(&s1, DriveListQuery::default()).await });

    let cloud = state.cloud.clone();
    let s2 = sid.clone();
    let cloud_call = tokio::spawn(async move { cloud.list_tasks(&s2, None).await });

    let share = state.share.clone();
    let s3 = sid.clone();
    let share_call = tokio::spawn(async move {
        share
            .list(
                &s3,
                ShareListQuery {
                    cursor: None,
                    filter: ShareStatusFilter::All,
                    sort: ShareSort::Created,
                },
            )
            .await
    });

    let app_for_trash = state.clone();
    let s4 = sid.clone();
    let trash_call = tokio::spawn(async move {
        app_for_trash
            .trash
            .list_trash(&s4, TrashListQuery::default())
            .await
    });

    let account = state.account.clone();
    let s5 = sid.clone();
    let account_call = tokio::spawn(async move { account.get_security_summary(&s5).await });

    let playback = state.playback.clone();
    let s6 = sid.clone();
    let playback_call = tokio::spawn(async move {
        playback
            .open(&s6, "viewer-1", EntryId("file-1".into()))
            .await
    });

    let transfer = state.transfer.clone();
    let s7 = sid.clone();
    let transfer_call = tokio::spawn(async move {
        transfer
            .enqueue_download(
                &s7,
                "req-1",
                vec![EntryId("file-1".into())],
                Destination {
                    key: "default".into(),
                    label: "下载".into(),
                    path: PrivatePath("dl".into()),
                },
            )
            .await
    });

    tokio::time::sleep(Duration::from_millis(30)).await;
    assert_eq!(http.api_request_count(), 0);

    release_tx.send(()).unwrap();

    let signed_out = commits.recv().await.unwrap();
    assert_eq!(signed_out.projection.phase, SessionPhase::SignedOut);
    assert!(signed_out.projection.session.is_none());

    let is_auth_failure =
        |err: DomainError| matches!(err, DomainError::AuthExpired | DomainError::SessionChanged);
    assert!(is_auth_failure(drive_call.await.unwrap().unwrap_err()));
    assert!(is_auth_failure(cloud_call.await.unwrap().unwrap_err()));
    assert!(is_auth_failure(share_call.await.unwrap().unwrap_err()));
    assert!(is_auth_failure(trash_call.await.unwrap().unwrap_err()));
    assert!(is_auth_failure(account_call.await.unwrap().unwrap_err()));
    assert!(is_auth_failure(playback_call.await.unwrap().unwrap_err()));
    let transfer_res = transfer_call.await.unwrap();
    assert!(
        matches!(
            transfer_res,
            Err(DomainError::AuthExpired | DomainError::SessionChanged)
        ) || matches!(transfer_res, Ok(ref out) if out.accepted_transfer_ids.is_empty()),
        "expected AuthExpired/SessionChanged or 0 accepted on definite auth failure, got {transfer_res:?}"
    );
    assert_eq!(http.api_request_count(), 0);
}
