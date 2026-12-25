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

#[tokio::test]
async fn lc25_resolve_and_save_accept_links_and_reject_foreign_hosts() {
    let fixture = Fixture::new();
    let session = fixture.login("first").await;

    for input in [
        "DEMO-external",
        "https://mypikpak.com/s/DEMO-external",
        "https://www.mypikpak.com/s/DEMO-external?parent_name=test#frag",
        "看看这个 https://stg.mypikpak.cn/s/DEMO-external\n密码: 1234",
    ] {
        let resolved = fixture.share.resolve(&session, input, None).await.unwrap();
        assert_eq!(resolved.share_code, "DEMO-external", "{input}");
        assert!(matches!(resolved.outcome, ResolveOutcome::Ok(_)), "{input}");
    }

    let saved = fixture
        .share
        .save(
            &session,
            "save-link",
            "https://mypikpak.com/s/DEMO-external?x=1",
            None,
            ids(&["first"]),
            None,
        )
        .await
        .unwrap();
    assert_eq!(saved.results[0].outcome, MutationOutcome::Succeeded);
    let writes_before = fixture.probe.writes.load(SeqCst);

    for bad in [
        "https://evil.example/s/DEMO-external",
        "https://mypikpak.com.evil.tld/s/DEMO-external",
        "http://mypikpak.com/s/DEMO-external",
    ] {
        assert_eq!(
            fixture.share.resolve(&session, bad, None).await,
            Err(InvalidInput),
            "{bad}"
        );
        assert!(
            matches!(
                fixture
                    .share
                    .save(&session, "save-bad", bad, None, ids(&["first"]), None,)
                    .await,
                Err(InvalidInput)
            ),
            "{bad}"
        );
    }
    assert_eq!(fixture.probe.writes.load(SeqCst), writes_before);
}
