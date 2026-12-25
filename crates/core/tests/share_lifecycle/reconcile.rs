pub use crate::share_common::*;

#[tokio::test]
async fn redacts_debug_and_reconciles_create_without_resubmission() {
    for ambiguous in [false, true] {
        let fixture = Fixture::new();
        let session = fixture.login("first").await;
        fixture.probe.unknown.store(true, SeqCst);
        fixture.probe.ambiguous.store(ambiguous, SeqCst);
        for _ in 0..2 {
            assert_eq!(
                fixture
                    .share
                    .create(
                        &session,
                        "lost",
                        ids(&["one"]),
                        ShareExpiration::Forever,
                        true
                    )
                    .await,
                Err(MutationUnknown)
            );
        }
        let receipt = fixture.share.pending_receipt(&session, "lost").unwrap();
        assert_eq!(fixture.probe.writes.load(SeqCst), 1);
        let outcome = fixture
            .share
            .reconcile(&session, receipt.clone())
            .await
            .unwrap();
        if ambiguous {
            assert!(matches!(outcome, ReconcileOutcome::Unresolved { .. }));
        } else {
            let ReconcileOutcome::Resolved { results } = outcome else {
                panic!("missing resolved result");
            };
            assert_eq!(results[0].outcome, MutationOutcome::Succeeded);
            let detail = fixture
                .share
                .get(&session, ShareId(results[0].entry_id.0.clone()))
                .await
                .unwrap();
            let debug = format!("{detail:?}");
            assert!(!debug.contains("example.invalid") && !debug.contains("TEST-code"));
        }
        let resolved = fixture
            .share
            .resolve(&session, "DEMO-external", None)
            .await
            .unwrap();
        assert_eq!(resolved.share_code, "DEMO-external");
        assert!(!format!("{:?}", resolved.outcome).contains("隐私标题"));
        assert_eq!(fixture.probe.writes.load(SeqCst), 1);
        fixture.logout(&session).await;
        assert_eq!(
            fixture.share.reconcile(&session, receipt).await,
            Err(OperationNotFound)
        );
    }
}
