pub use crate::share_common::*;

#[tokio::test]
async fn save_retains_failed_and_successful_items_and_replays_without_writing() {
    let fixture = Fixture::new();
    let session = fixture.login("first").await;
    fixture.probe.unknown.store(true, SeqCst);
    fixture
        .probe
        .saved
        .lock()
        .unwrap()
        .push(drive_item("preexisting", "second"));
    for _ in 0..2 {
        assert!(matches!(
            fixture
                .share
                .save(
                    &session,
                    "save",
                    "DEMO-external",
                    Some("test-code"),
                    ids(&["first", "second"]),
                    None
                )
                .await,
            Err(MutationUnknown)
        ));
    }
    assert!(matches!(
        fixture
            .share
            .save(
                &session,
                "save",
                "DEMO-external",
                Some("different"),
                ids(&["first", "second"]),
                None
            )
            .await,
        Err(RequestConflict)
    ));
    let receipt = fixture.share.pending_receipt(&session, "save").unwrap();
    let ReconcileOutcome::Resolved { results } =
        fixture.share.reconcile(&session, receipt).await.unwrap()
    else {
        panic!("expected a fully observed directory");
    };
    assert_eq!(results[0].outcome, MutationOutcome::Succeeded);
    assert_eq!(results[1].outcome, MutationOutcome::Failed);
    assert_eq!(fixture.probe.writes.load(SeqCst), 1);
    fixture.probe.unknown.store(false, SeqCst);
    for _ in 0..2 {
        assert!(
            fixture
                .share
                .save(
                    &session,
                    "retry",
                    "DEMO-external",
                    None,
                    ids(&["second"]),
                    None
                )
                .await
                .is_ok()
        );
    }
    assert_eq!(fixture.probe.writes.load(SeqCst), 2);
}

#[tokio::test]
async fn save_fills_blank_result_names() {
    let fixture = Fixture::new();
    let session = fixture.login("first").await;
    // PV3-09: a batch save reply without names (PV-18) is settled with the
    // names the resolve snapshot already holds; the UI never shows blanks.
    fixture.probe.blank_name.store(true, SeqCst);
    let saved = fixture
        .share
        .save(
            &session,
            "save",
            "DEMO-external",
            None,
            ids(&["first", "second"]),
            None,
        )
        .await
        .unwrap();
    let names: Vec<&str> = saved
        .results
        .iter()
        .map(|item| item.name.as_str())
        .collect();
    assert_eq!(names, vec!["first", "second"]);
    assert!(
        saved
            .results
            .iter()
            .all(|item| item.outcome == MutationOutcome::Succeeded)
    );
}
