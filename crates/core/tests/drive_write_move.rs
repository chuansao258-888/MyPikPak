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
async fn move_rejects_self_and_subtree_while_copy_allows_subtree() {
    let f = Fixture::new();
    let id = f.login("A").await;
    let ids = vec![eid("a")];
    f.spy.set_detail(
        "a",
        detail("a", "a.pdf", EntryKind::File, false, Some("root")),
    );
    f.spy.set_detail(
        "child",
        detail("child", "child", EntryKind::Folder, false, Some("a")),
    );
    f.spy.set_detail(
        "dest",
        detail("dest", "dest", EntryKind::Folder, false, Some("root")),
    );

    // Moving an entry into itself or into its own subtree is rejected before the provider.
    assert_eq!(
        f.drive
            .move_entries(&id, "r", ids.clone(), Some(eid("a")))
            .await,
        Err(MoveIntoSubtree)
    );
    assert_eq!(
        f.drive
            .move_entries(&id, "r", ids.clone(), Some(eid("child")))
            .await,
        Err(MoveIntoSubtree)
    );
    assert_eq!(f.spy.write_count(), 0);

    // Copying into a subtree is allowed.
    f.spy
        .queue_batch(Ok(vec![ok("a", "a.pdf", MutationOutcome::Succeeded)]));
    assert_eq!(
        f.drive
            .copy_entries(&id, "r", ids.clone(), Some(eid("child")))
            .await,
        Ok(vec![ok("a", "a.pdf", MutationOutcome::Succeeded)])
    );
    assert_eq!(f.spy.write_count(), 1);

    // Moving to a normal folder proceeds.
    f.spy.queue_batch(Ok(vec![]));
    assert_eq!(
        f.drive
            .move_entries(&id, "r2", ids.clone(), Some(eid("dest")))
            .await,
        Ok(vec![])
    );
    assert_eq!(f.spy.write_count(), 2);

    // An unknown move target surfaces the provider error without any write.
    assert_eq!(
        f.drive
            .move_entries(&id, "r3", ids.clone(), Some(eid("missing")))
            .await,
        Err(DriveNotFound)
    );
    assert_eq!(f.spy.write_count(), 2);
}
#[tokio::test]
async fn move_timeout_reconciles_parents_and_final_names() {
    let f = Fixture::new();
    let id = f.login("A").await;
    f.spy
        .set_detail("a", detail("a", "a.pdf", EntryKind::File, false, Some("x")));
    f.spy
        .set_detail("b", detail("b", "b.pdf", EntryKind::File, false, Some("x")));
    f.spy.set_detail(
        "dest",
        detail("dest", "dest", EntryKind::Folder, false, None),
    );
    let ids = vec![eid("a"), eid("b")];
    f.spy.queue_batch(Err(MutationUnknown));
    assert_eq!(
        f.drive
            .move_entries(&id, "mv", ids, Some(eid("dest")))
            .await,
        Err(MutationUnknown)
    );
    let receipt = f.drive.pending_receipt(&id, "mv").await.unwrap();

    // a landed in dest under a numbered name; b never left its original parent.
    f.spy.set_detail(
        "a",
        detail("a", "a(1).pdf", EntryKind::File, false, Some("dest")),
    );
    match f.drive.reconcile_mutation(&id, &receipt).await {
        Ok(ReconcileOutcome::Resolved { results }) => {
            assert_eq!(results[0].entry_id, eid("a"));
            assert_eq!(results[0].outcome, MutationOutcome::Succeeded);
            assert_eq!(results[0].final_name, Some("a(1).pdf".into()));
            assert_eq!(results[1].outcome, MutationOutcome::Failed);
            assert_eq!(results[1].final_name, None);
        }
        other => panic!("expected resolved move reconcile, got {other:?}"),
    }

    // An item whose fate cannot be determined stays unknown.
    f.spy.queue_batch(Err(MutationUnknown));
    assert_eq!(
        f.drive
            .move_entries(&id, "mv2", vec![eid("c")], Some(eid("dest")))
            .await,
        Err(MutationUnknown)
    );
    let receipt2 = f.drive.pending_receipt(&id, "mv2").await.unwrap();
    match f.drive.reconcile_mutation(&id, &receipt2).await {
        Ok(ReconcileOutcome::Unresolved { results }) => {
            assert_eq!(results[0].outcome, MutationOutcome::Unknown);
        }
        other => panic!("expected unresolved move reconcile, got {other:?}"),
    }
}
#[tokio::test]
async fn copy_timeout_reconciles_target_candidates() {
    let f = Fixture::new();
    let id = f.login("A").await;
    f.spy
        .set_detail("a", detail("a", "a.pdf", EntryKind::File, false, Some("x")));
    f.spy.set_detail(
        "dest",
        detail("dest", "dest", EntryKind::Folder, false, None),
    );

    let existing = entry("a.pdf", EntryKind::File);
    // Only a newly observed candidate can settle the copy as successful.
    f.spy.queue_page(Ok(DrivePage {
        items: vec![existing.clone()],
        next_cursor: None,
    }));
    f.spy.queue_batch(Err(MutationUnknown));
    assert_eq!(
        f.drive
            .copy_entries(&id, "cp", vec![eid("a")], Some(eid("dest")))
            .await,
        Err(MutationUnknown)
    );
    let receipt = f.drive.pending_receipt(&id, "cp").await.unwrap();
    f.spy.queue_page(Ok(DrivePage {
        items: vec![existing.clone(), entry("a(1).pdf", EntryKind::File)],
        next_cursor: None,
    }));
    match f.drive.reconcile_mutation(&id, &receipt).await {
        Ok(ReconcileOutcome::Resolved { results }) => {
            assert_eq!(results[0].outcome, MutationOutcome::Succeeded);
            assert_eq!(results[0].final_name, Some("a(1).pdf".into()));
        }
        other => panic!("expected resolved copy reconcile, got {other:?}"),
    }

    // The original candidate existed before the write: the copy failed.
    f.spy.queue_page(Ok(DrivePage {
        items: vec![existing.clone()],
        next_cursor: None,
    }));
    f.spy.queue_batch(Err(MutationUnknown));
    assert_eq!(
        f.drive
            .copy_entries(&id, "cp2", vec![eid("a")], Some(eid("dest")))
            .await,
        Err(MutationUnknown)
    );
    let receipt2 = f.drive.pending_receipt(&id, "cp2").await.unwrap();
    f.spy.queue_page(Ok(DrivePage {
        items: vec![existing],
        next_cursor: None,
    }));
    match f.drive.reconcile_mutation(&id, &receipt2).await {
        Ok(ReconcileOutcome::Resolved { results }) => {
            assert_eq!(results[0].outcome, MutationOutcome::Failed);
        }
        other => panic!("expected resolved copy-failure reconcile, got {other:?}"),
    }

    // The source vanished: unknown and unresolved.
    f.spy.queue_page(Ok(DrivePage {
        items: vec![],
        next_cursor: None,
    }));
    f.spy.queue_batch(Err(MutationUnknown));
    assert_eq!(
        f.drive
            .copy_entries(&id, "cp3", vec![eid("a")], Some(eid("dest")))
            .await,
        Err(MutationUnknown)
    );
    let receipt3 = f.drive.pending_receipt(&id, "cp3").await.unwrap();
    f.spy.remove_detail("a");
    f.spy.queue_page(Ok(DrivePage {
        items: vec![],
        next_cursor: None,
    }));
    match f.drive.reconcile_mutation(&id, &receipt3).await {
        Ok(ReconcileOutcome::Unresolved { results }) => {
            assert_eq!(results[0].outcome, MutationOutcome::Unknown);
        }
        other => panic!("expected unresolved copy reconcile, got {other:?}"),
    }
}
