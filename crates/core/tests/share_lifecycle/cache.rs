pub use crate::share_common::*;

#[tokio::test]
async fn share_detail_and_copy_hit_list_cache_zero_remote_calls() {
    let fixture = Fixture::new();
    let session = fixture.login("first").await;
    let detail = CreatedShare {
        record: record("cached-share", &ShareExpiration::Forever),
        share_url: "https://example.invalid/cached".into(),
        passcode: Some("TEST-code".into()),
    };
    fixture.probe.shares.lock().unwrap().push(detail.clone());
    fixture.share.list(&session, query()).await.unwrap();
    let got = fixture
        .share
        .get(&session, detail.record.id.clone())
        .await
        .unwrap();
    assert_eq!(got, detail);
    assert_eq!(
        fixture.probe.gets.load(SeqCst),
        0,
        "list filled the detail cache"
    );

    // Create and update populate the same account-scoped cache.
    let created = fixture
        .share
        .create(
            &session,
            "create-cache",
            ids(&["one"]),
            ShareExpiration::Forever,
            true,
        )
        .await
        .unwrap();
    let gets = fixture.probe.gets.load(SeqCst);
    assert_eq!(
        fixture
            .share
            .get(&session, created.record.id.clone())
            .await
            .unwrap(),
        created
    );
    assert_eq!(
        fixture.probe.gets.load(SeqCst),
        gets,
        "create filled the cache"
    );
    let updated = fixture
        .share
        .update(
            &session,
            "update-cache",
            created.record.id.clone(),
            preset_14(),
        )
        .await
        .unwrap();
    assert_eq!(
        fixture
            .share
            .get(&session, created.record.id.clone())
            .await
            .unwrap()
            .record
            .expiration_display_label,
        updated.expiration_display_label
    );
    assert_eq!(
        fixture.probe.gets.load(SeqCst),
        gets,
        "update filled the cache"
    );
}

#[tokio::test]
async fn share_cache_clears_on_account_switch_and_revoke_evicts() {
    let fixture = Fixture::new();
    let session = fixture.login("first").await;
    let detail = CreatedShare {
        record: record("cached-switch", &ShareExpiration::Forever),
        share_url: "https://example.invalid/switch".into(),
        passcode: None,
    };
    fixture.probe.shares.lock().unwrap().push(detail.clone());
    fixture.share.list(&session, query()).await.unwrap();
    assert_eq!(
        fixture
            .share
            .get(&session, detail.record.id.clone())
            .await
            .unwrap(),
        detail
    );
    assert_eq!(fixture.probe.gets.load(SeqCst), 0);
    fixture.logout(&session).await;
    let newer = fixture.login("second").await;
    fixture
        .share
        .get(&newer, detail.record.id.clone())
        .await
        .unwrap();
    assert_eq!(
        fixture.probe.gets.load(SeqCst),
        1,
        "account switch cleared the detail cache"
    );

    let fixture = Fixture::new();
    let session = fixture.login("first").await;
    fixture.probe.shares.lock().unwrap().push(detail.clone());
    fixture.share.list(&session, query()).await.unwrap();
    assert_eq!(
        fixture
            .share
            .get(&session, detail.record.id.clone())
            .await
            .unwrap(),
        detail
    );
    assert_eq!(fixture.probe.gets.load(SeqCst), 0);
    let ticket = fixture
        .share
        .issue_revoke_confirmation(&session, vec![detail.record.id.0.clone()])
        .unwrap();
    fixture.share.revoke(&session, &ticket.token).await.unwrap();
    let after = fixture
        .share
        .get(&session, detail.record.id.clone())
        .await
        .unwrap();
    assert_eq!(
        fixture.probe.gets.load(SeqCst),
        1,
        "revoke evicted the cached detail"
    );
    assert_eq!(after.record.status, ShareStatus::Revoked);
}
