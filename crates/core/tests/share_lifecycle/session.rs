pub use crate::share_common::*;

#[tokio::test]
async fn old_success_cannot_commit_after_session_switch() {
    let fixture = Fixture::new();
    let session = fixture.login("first").await;
    fixture.probe.late.store(true, SeqCst);
    let service = fixture.share.clone();
    let old = session.clone();
    let request = tokio::spawn(async move {
        service
            .create(
                &old,
                "late",
                ids(&["item"]),
                ShareExpiration::Forever,
                false,
            )
            .await
    });
    fixture.probe.entered.notified().await;
    fixture.logout(&session).await;
    let new = fixture.login("second").await;
    fixture.probe.late.store(false, SeqCst);
    fixture.probe.release.notify_one();
    assert_eq!(request.await.unwrap(), Err(SessionChanged));
    assert_eq!(
        fixture.share.pending_receipt(&new, "late"),
        Err(OperationNotFound)
    );
    assert!(
        fixture
            .share
            .create(
                &new,
                "late",
                ids(&["item"]),
                ShareExpiration::Forever,
                false
            )
            .await
            .is_ok()
    );
    assert_eq!(fixture.probe.writes.load(SeqCst), 2);
    assert_eq!(
        fixture
            .share
            .reconcile(&new, MutationReceiptId("unknown".into()))
            .await,
        Err(OperationNotFound)
    );
}
