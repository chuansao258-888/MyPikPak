pub use crate::share_common::*;

#[tokio::test]
async fn clipboard_settlement_is_stable_and_unknown_revoke_is_read_only() {
    let fixture = Fixture::new();
    let session = fixture.login("first").await;
    let created = fixture
        .share
        .create(
            &session,
            "create",
            ids(&["one"]),
            ShareExpiration::Forever,
            false,
        )
        .await
        .unwrap();
    assert!(
        !fixture
            .share
            .copy_creation_once(&session, "create", || false)
            .unwrap()
    );
    assert!(
        !fixture
            .share
            .copy_creation_once(&session, "create", || panic!("clipboard already attempted"))
            .unwrap()
    );
    let ticket = fixture
        .share
        .issue_revoke_confirmation(&session, vec![created.record.id.0])
        .unwrap();
    fixture.probe.unknown.store(true, SeqCst);
    let result = fixture.share.revoke(&session, &ticket.token).await.unwrap();
    assert_eq!(result[0].outcome, MutationOutcome::Unknown);
    let receipt = result[0].receipt.clone().unwrap();
    let ReconcileOutcome::Resolved { results } =
        fixture.share.reconcile(&session, receipt).await.unwrap()
    else {
        panic!("expected read-only observation of revoked share");
    };
    assert_eq!(results[0].outcome, MutationOutcome::Succeeded);
    assert_eq!(
        fixture.share.revoke(&session, &ticket.token).await,
        Err(ConfirmationInvalidated)
    );
    assert_eq!(fixture.probe.writes.load(SeqCst), 2);
}
