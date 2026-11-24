pub use crate::share_common::*;

#[tokio::test]
async fn create_update_replay_normalizes_ids_and_validates_expiration() {
    let fixture = Fixture::new();
    let session = fixture.login("first").await;
    for expiration in [days(0), days(366)] {
        assert_eq!(
            fixture
                .share
                .create(&session, "invalid", ids(&["one"]), expiration.clone(), true)
                .await,
            Err(InvalidInput)
        );
        assert_eq!(
            fixture
                .share
                .update(&session, "invalid", ShareId("x".into()), expiration)
                .await,
            Err(InvalidInput)
        );
    }
    assert_eq!(fixture.probe.writes.load(SeqCst), 0);
    let first = fixture
        .share
        .create(&session, "same", ids(&["one", "two", "one"]), days(1), true);
    let second = fixture
        .share
        .create(&session, "same", ids(&["two", "one"]), days(1), true);
    let (first, second) = tokio::join!(first, second);
    let detail = first.unwrap();
    assert_eq!(detail, second.unwrap());
    assert_eq!(fixture.probe.writes.load(SeqCst), 1);
    assert_eq!(
        fixture
            .share
            .create(&session, "same", ids(&["one"]), days(1), true)
            .await,
        Err(RequestConflict)
    );
    assert_eq!(
        fixture.share.list(&session, query()).await.unwrap().items[0].id,
        detail.record.id
    );
    assert_eq!(
        fixture
            .share
            .get(&session, detail.record.id.clone())
            .await
            .unwrap(),
        detail
    );
    let updated = fixture
        .share
        .update(&session, "update", detail.record.id.clone(), days(365))
        .await
        .unwrap();
    assert_eq!(updated.id, detail.record.id);
    assert_eq!(
        fixture
            .share
            .update(&session, "update", detail.record.id, days(365))
            .await
            .unwrap(),
        updated
    );
    assert_eq!(fixture.probe.writes.load(SeqCst), 2);
    assert_eq!(updated.expiration_display_label.as_deref(), Some("365 天"));
}
