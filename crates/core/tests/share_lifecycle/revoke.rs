pub use crate::share_common::*;

#[tokio::test]
async fn revoke_is_session_bound_and_consumed_for_success_and_failure() {
    let fixture = Fixture::new();
    let session = fixture.login("first").await;
    let detail = fixture
        .share
        .create(
            &session,
            "new",
            ids(&["one"]),
            ShareExpiration::Forever,
            false,
        )
        .await
        .unwrap();
    let id = detail.record.id.0.clone();
    let first = fixture
        .share
        .issue_revoke_confirmation(&session, vec![id.clone(), id.clone()])
        .unwrap();
    assert_eq!(first.share_ids, vec![detail.record.id.clone()]);
    let other = fixture
        .share
        .issue_revoke_confirmation(&session, ids(&["missing"]))
        .unwrap();
    assert_eq!(
        fixture.share.revoke(&session, &first.token).await,
        Err(ConfirmationInvalidated)
    );
    assert_eq!(
        fixture.share.revoke(&session, &other.token).await,
        Err(ShareNotFound)
    );
    assert_eq!(
        fixture.share.revoke(&session, &other.token).await,
        Err(ConfirmationInvalidated)
    );
    let token = fixture
        .share
        .issue_revoke_confirmation(&session, vec![id.clone()])
        .unwrap()
        .token;
    assert_eq!(
        fixture.share.revoke(&session, &token).await.unwrap()[0].outcome,
        MutationOutcome::Succeeded
    );
    assert_eq!(
        fixture.share.revoke(&session, &token).await,
        Err(ConfirmationInvalidated)
    );
    assert_eq!(
        fixture
            .share
            .update(&session, "cannot-update", detail.record.id, preset_14())
            .await,
        Err(ShareNotFound)
    );
    let old = fixture
        .share
        .issue_revoke_confirmation(&session, vec![id])
        .unwrap();
    fixture.logout(&session).await;
    let newer = fixture.login("second").await;
    assert_eq!(
        fixture.share.revoke(&newer, &old.token).await,
        Err(ConfirmationInvalidated)
    );
    assert_eq!(fixture.probe.writes.load(SeqCst), 4);
}
