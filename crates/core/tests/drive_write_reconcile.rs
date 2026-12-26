#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
#[path = "drive_common/mod.rs"]
mod drive_common;

use drive_common::*;
#[tokio::test]
async fn star_timeout_reconciles_to_resolved_or_unresolved() {
    let f = Fixture::new();
    let id = f.login("A").await;
    f.spy
        .set_detail("a", detail("a", "a.pdf", EntryKind::File, false, Some("x")));
    f.spy
        .set_detail("b", detail("b", "b.pdf", EntryKind::File, false, Some("x")));
    let ids = vec![eid("a"), eid("b")];
    f.spy.queue_batch(Err(MutationUnknown));
    assert_eq!(
        f.drive.set_starred(&id, "req", ids, true).await,
        Err(MutationUnknown)
    );
    let receipt = f.drive.pending_receipt(&id, "req").await.unwrap();
    assert_eq!(
        f.drive.pending_receipt(&id, "nope").await,
        Err(OperationNotFound)
    );

    // a reached the requested state, b did not.
    f.spy
        .set_detail("a", detail("a", "a.pdf", EntryKind::File, true, Some("x")));
    match f.drive.reconcile_mutation(&id, &receipt).await {
        Ok(ReconcileOutcome::Resolved { results }) => {
            assert_eq!(results[0].outcome, MutationOutcome::Succeeded);
            assert_eq!(results[1].outcome, MutationOutcome::Failed);
        }
        other => panic!("expected resolved star reconcile, got {other:?}"),
    }

    // An item that cannot be reobserved stays unknown and unresolved.
    f.spy.queue_batch(Err(MutationUnknown));
    assert_eq!(
        f.drive.set_starred(&id, "req2", vec![eid("c")], true).await,
        Err(MutationUnknown)
    );
    let receipt2 = f.drive.pending_receipt(&id, "req2").await.unwrap();
    match f.drive.reconcile_mutation(&id, &receipt2).await {
        Ok(ReconcileOutcome::Unresolved { results }) => {
            assert_eq!(results[0].outcome, MutationOutcome::Unknown);
        }
        other => panic!("expected unresolved star reconcile, got {other:?}"),
    }
}
#[tokio::test]
async fn create_and_rename_timeout_reconcile_paths() {
    let f = Fixture::new();
    let id = f.login("A").await;

    f.spy.queue_create(Err(MutationUnknown));
    assert_eq!(
        f.drive
            .create_folder(&id, "cr", None, "新文件夹".into())
            .await,
        Err(MutationUnknown)
    );
    let receipt = f.drive.pending_receipt(&id, "cr").await.unwrap();
    f.spy.queue_page(Ok(DrivePage {
        items: vec![DriveEntry {
            width: None,
            height: None,
            id: eid("new-1"),
            ..entry("新文件夹", EntryKind::Folder)
        }],
        next_cursor: None,
    }));
    match f.drive.reconcile_mutation(&id, &receipt).await {
        Ok(ReconcileOutcome::Resolved { results }) => {
            assert_eq!(results[0].entry_id, eid("new-1"));
            assert_eq!(results[0].outcome, MutationOutcome::Succeeded);
            assert_eq!(results[0].final_name, Some("新文件夹".into()));
        }
        other => panic!("expected resolved create reconcile, got {other:?}"),
    }

    // A folder absent from the complete fresh listing definitely failed.
    f.spy.queue_create(Err(MutationUnknown));
    assert_eq!(
        f.drive.create_folder(&id, "cr2", None, "缺失".into()).await,
        Err(MutationUnknown)
    );
    let receipt2 = f.drive.pending_receipt(&id, "cr2").await.unwrap();
    f.spy.queue_page(Ok(DrivePage {
        items: vec![],
        next_cursor: None,
    }));
    match f.drive.reconcile_mutation(&id, &receipt2).await {
        Ok(ReconcileOutcome::Resolved { results }) => {
            assert_eq!(results.len(), 1);
            assert_eq!(results[0].entry_id, eid("缺失"));
            assert_eq!(results[0].outcome, MutationOutcome::Failed);
        }
        other => panic!("expected resolved failed create reconcile, got {other:?}"),
    }

    f.spy.set_detail(
        "a",
        detail("a", "renamed.pdf", EntryKind::File, false, Some("x")),
    );
    f.spy.queue_rename(Err(MutationUnknown));
    assert_eq!(
        f.drive
            .rename_entry(&id, "rn", eid("a"), "renamed.pdf".into())
            .await,
        Err(MutationUnknown)
    );
    let receipt3 = f.drive.pending_receipt(&id, "rn").await.unwrap();
    match f.drive.reconcile_mutation(&id, &receipt3).await {
        Ok(ReconcileOutcome::Resolved { results }) => {
            assert_eq!(results[0].entry_id, eid("a"));
            assert_eq!(results[0].name, "renamed.pdf");
            assert_eq!(results[0].outcome, MutationOutcome::Succeeded);
        }
        other => panic!("expected resolved rename reconcile, got {other:?}"),
    }

    // The stored name still differs from the requested one: definitely failed.
    f.spy.queue_rename(Err(MutationUnknown));
    assert_eq!(
        f.drive
            .rename_entry(&id, "rn2", eid("a"), "never.pdf".into())
            .await,
        Err(MutationUnknown)
    );
    let receipt4 = f.drive.pending_receipt(&id, "rn2").await.unwrap();
    match f.drive.reconcile_mutation(&id, &receipt4).await {
        Ok(ReconcileOutcome::Resolved { results }) => {
            assert_eq!(results.len(), 1);
            assert_eq!(results[0].entry_id, eid("a"));
            assert_eq!(results[0].name, "never.pdf");
            assert_eq!(results[0].outcome, MutationOutcome::Failed);
        }
        other => panic!("expected resolved failed rename reconcile, got {other:?}"),
    }
}

#[tokio::test]
async fn lc77_b_failed_listing_stays_an_error() {
    let f = Fixture::new();
    let id = f.login("A").await;
    f.spy.queue_create(Err(MutationUnknown));
    assert_eq!(
        f.drive
            .create_folder(&id, "cr-list", None, "缺失".into())
            .await,
        Err(MutationUnknown)
    );
    let receipt = f.drive.pending_receipt(&id, "cr-list").await.unwrap();
    f.spy.queue_page(Err(NetworkFailed));
    assert_eq!(
        f.drive.reconcile_mutation(&id, &receipt).await,
        Err(NetworkFailed)
    );
}

#[tokio::test]
async fn lc77_b_rename_failed_read_stays_unresolved() {
    let f = Fixture::new();
    let id = f.login("A").await;
    f.spy.set_detail(
        "a",
        detail("a", "renamed.pdf", EntryKind::File, false, Some("x")),
    );
    f.spy.queue_rename(Err(MutationUnknown));
    assert_eq!(
        f.drive
            .rename_entry(&id, "rn-read", eid("a"), "never.pdf".into())
            .await,
        Err(MutationUnknown)
    );
    let receipt = f.drive.pending_receipt(&id, "rn-read").await.unwrap();
    f.spy.queue_get_error(NetworkFailed);
    match f.drive.reconcile_mutation(&id, &receipt).await {
        Ok(ReconcileOutcome::Unresolved { results }) => assert!(results.is_empty()),
        other => panic!("expected unresolved rename read failure, got {other:?}"),
    }
}
#[tokio::test]
async fn reconcile_rejects_missing_and_foreign_receipts() {
    let f = Fixture::new();
    let id = f.login("A").await;

    assert_eq!(
        f.drive
            .reconcile_mutation(&id, &MutationReceiptId("malformed".into()))
            .await,
        Err(InvalidInput)
    );
    assert_eq!(
        f.drive
            .reconcile_mutation(&id, &MutationReceiptId("x:not-a-number".into()))
            .await,
        Err(InvalidInput)
    );
    assert_eq!(
        f.drive
            .reconcile_mutation(&id, &MutationReceiptId("foreign:1".into()))
            .await,
        Err(OperationNotFound)
    );
    // The receipt format binds to the issuing session.
    assert_eq!(
        f.drive
            .reconcile_mutation(&id, &MutationReceiptId(format!("{id}:99")))
            .await,
        Err(OperationNotFound)
    );
    // Reconciling while nobody is logged in is a session error, not a lookup miss.
    f.logout(&id).await;
    assert_eq!(
        f.drive
            .reconcile_mutation(&id, &MutationReceiptId(format!("{id}:1")))
            .await,
        Err(SessionChanged)
    );
}
