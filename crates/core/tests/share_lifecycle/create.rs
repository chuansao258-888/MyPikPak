pub use crate::share_common::*;

#[tokio::test]
async fn create_update_replay_normalizes_ids_and_validates_expiration() {
    let fixture = Fixture::new();
    let session = fixture.login("first").await;
    for expiration in [custom_date(2026, 11, 26), custom_date(2026, 2, 29)] {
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
    let first = fixture.share.create(
        &session,
        "same",
        ids(&["one", "two", "one"]),
        preset_7(),
        true,
    );
    let second = fixture
        .share
        .create(&session, "same", ids(&["two", "one"]), preset_7(), true);
    let (first, second) = tokio::join!(first, second);
    let detail = first.unwrap();
    assert_eq!(detail, second.unwrap());
    assert_eq!(fixture.probe.writes.load(SeqCst), 1);
    assert_eq!(
        fixture
            .share
            .create(&session, "same", ids(&["one"]), preset_7(), true)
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
        .update(
            &session,
            "update",
            detail.record.id.clone(),
            custom_date(2026, 12, 1),
        )
        .await
        .unwrap();
    assert_eq!(updated.id, detail.record.id);
    assert_eq!(
        fixture
            .share
            .update(
                &session,
                "update",
                detail.record.id,
                custom_date(2026, 12, 1)
            )
            .await
            .unwrap(),
        updated
    );
    assert_eq!(fixture.probe.writes.load(SeqCst), 2);
    assert_eq!(
        updated.expiration_display_label.as_deref(),
        Some("2026年12月1日")
    );
}

#[tokio::test]
async fn create_and_update_round_trip_every_expiration_variant() {
    let fixture = Fixture::new();
    let session = fixture.login("first").await;
    let variants = [
        (ShareExpiration::Forever, "永久有效"),
        (preset_7(), "7 天"),
        (preset_14(), "14 天"),
        (preset_30(), "30 天"),
        (custom_date(2026, 11, 27), "2026年11月27日"),
        (custom_date(2026, 12, 15), "2026年12月15日"),
    ];
    for (idx, (expiration, expected_label)) in variants.iter().enumerate() {
        let created = fixture
            .share
            .create(
                &session,
                &format!("create-{idx}"),
                ids(&["one"]),
                expiration.clone(),
                false,
            )
            .await
            .unwrap();
        assert_eq!(
            created.record.expiration_display_label.as_deref(),
            Some(*expected_label)
        );
        let updated = fixture
            .share
            .update(
                &session,
                &format!("update-{idx}"),
                created.record.id.clone(),
                expiration.clone(),
            )
            .await
            .unwrap();
        assert_eq!(
            updated.expiration_display_label.as_deref(),
            Some(*expected_label)
        );
    }
}

#[tokio::test]
async fn create_fills_blank_record_name() {
    let fixture = Fixture::new();
    let session = fixture.login("first").await;
    fixture.probe.blank_name.store(true, SeqCst);
    let created = fixture
        .share
        .create(&session, "blank", ids(&["two", "one"]), preset_7(), false)
        .await
        .unwrap();
    // PV3-06: the remote record came back blank and core patches in the
    // joined names captured from the drive before the write.
    assert_eq!(created.record.name, "照片、照片");
    assert_eq!(fixture.probe.writes.load(SeqCst), 1);
}
