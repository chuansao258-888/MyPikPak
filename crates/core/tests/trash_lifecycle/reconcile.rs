pub use crate::trash_common::*;
use mypikpak_core::drive::ReconcileOutcome;
use mypikpak_domain::{drive::MutationReceiptId, trash::ConfirmationScope};

#[tokio::test]
async fn restore_returns_both_branches_and_replays_by_request() {
    let f = Fixture::new(true);
    let id = f.login("A").await;
    script_discovery(&f.spy, &[2]);
    let head = f
        .trash
        .list_trash(&id, TrashListQuery::default())
        .await
        .unwrap();
    assert_eq!(head.scope.discovered_total_count, 2);

    // Normal restore settles scope and replays without new provider calls.
    let restored = vec![
        ok("a", "a.pdf", MutationOutcome::Succeeded),
        ok("b", "b.pdf", MutationOutcome::Succeeded),
    ];
    f.spy
        .queue_restore(Ok(RestoreOutcome::Restored(restored.clone())));
    let outcome = f
        .trash
        .restore_entries(&id, "r1", vec![eid("a"), eid("b")], None)
        .await
        .unwrap();
    assert_eq!(outcome, RestoreOutcome::Restored(restored.clone()));
    assert_eq!(
        f.trash
            .restore_entries(&id, "r1", vec![eid("a"), eid("b")], None)
            .await,
        Ok(outcome.clone())
    );
    assert_eq!(f.spy.call_count("restore"), 1);
    f.spy.queue_page(Ok(page(vec![], None)));
    let after = f
        .trash
        .list_trash(&id, TrashListQuery::default())
        .await
        .unwrap();
    assert_eq!(after.scope.discovered_total_count, 0);
    assert_eq!(after.scope.scope_epoch, 1);

    // The original-parent-missing branch passes through without scope changes.
    let missing = RestoreOutcome::OriginalParentMissing {
        missing_ids: vec![eid("a")],
        original_path_label: "全部文件/旧项目".into(),
    };
    f.spy.queue_page(Ok(page(vec![trash_item("a", "a")], None)));
    f.spy.queue_restore(Ok(missing.clone()));
    let outcome = f
        .trash
        .restore_entries(&id, "r2", vec![eid("a")], None)
        .await
        .unwrap();
    assert_eq!(outcome, missing);
    f.spy.queue_page(Ok(page(vec![], None)));
    let after = f
        .trash
        .list_trash(&id, TrashListQuery::default())
        .await
        .unwrap();
    assert_eq!(after.scope.scope_epoch, 1);
    assert_eq!(after.scope.discovered_total_count, 0);
}

#[tokio::test]
async fn remove_partial_failures_and_timeout_reconcile() {
    let f = Fixture::new(true);
    let id = f.login("A").await;
    script_discovery(&f.spy, &[2]);
    let head = f
        .trash
        .list_trash(&id, TrashListQuery::default())
        .await
        .unwrap();
    assert_eq!(head.scope.discovered_total_count, 2);
    f.drive_spy
        .set_detail("a", drive_detail("a", "a.pdf", None));
    f.drive_spy
        .set_detail("b", drive_detail("b", "b.pdf", None));

    // Per-item outcomes pass through as reported.
    let partial = vec![
        ok("a", "a.pdf", MutationOutcome::Succeeded),
        ok("b", "b.pdf", MutationOutcome::Failed),
    ];
    f.spy.queue_remove(Ok(partial.clone()));
    assert_eq!(
        f.trash
            .move_to_trash(&id, "r1", vec![eid("a"), eid("b")])
            .await,
        Ok(partial.clone())
    );
    assert_eq!(f.spy.remove_ids(), vec![vec!["a", "b"]]);
    assert_eq!(
        f.trash
            .move_to_trash(&id, "r1", vec![eid("a"), eid("b")])
            .await,
        Ok(partial)
    );
    assert_eq!(f.spy.call_count("remove"), 1);
    f.spy.queue_page(Ok(page(vec![], None)));
    let after = f
        .trash
        .list_trash(&id, TrashListQuery::default())
        .await
        .unwrap();
    assert_eq!(after.scope.discovered_total_count, 3);
    assert_eq!(after.scope.scope_epoch, 1);

    // A timeout surfaces MutationUnknown and reconciles per item.
    f.spy.queue_remove(Err(MutationUnknown));
    assert_eq!(
        f.trash
            .move_to_trash(&id, "r2", vec![eid("a"), eid("b")])
            .await,
        Err(MutationUnknown)
    );
    assert_eq!(
        f.trash.pending_receipt(&id, "missing"),
        Err(OperationNotFound)
    );
    let receipt = f.trash.pending_receipt(&id, "r2").unwrap();
    f.spy.queue_page(Ok(page(vec![trash_item("a", "a")], None)));
    match f.trash.reconcile(&id, &receipt).await {
        Ok(ReconcileOutcome::Resolved { results }) => {
            assert_eq!(results[0].outcome, MutationOutcome::Succeeded);
            assert_eq!(results[1].outcome, MutationOutcome::Failed);
        }
        other => panic!("expected resolved remove reconcile, got {other:?}"),
    }

    // An entry that cannot be reobserved stays unknown.
    f.spy.queue_remove(Err(MutationUnknown));
    assert_eq!(
        f.trash.move_to_trash(&id, "r3", vec![eid("c")]).await,
        Err(MutationUnknown)
    );
    let receipt3 = f.trash.pending_receipt(&id, "r3").unwrap();
    f.spy.queue_page(Ok(page(vec![], None)));
    match f.trash.reconcile(&id, &receipt3).await {
        Ok(ReconcileOutcome::Unresolved { results }) => {
            assert_eq!(results[0].outcome, MutationOutcome::Unknown);
        }
        other => panic!("expected unresolved remove reconcile, got {other:?}"),
    }
}

#[tokio::test]
async fn restore_timeout_reconciles_through_drive_observations() {
    let f = Fixture::new(true);
    let id = f.login("A").await;

    // Restored into a chosen target under a numbered name: gone from trash,
    // absent from its original parent, but present in the target walk.
    f.spy
        .queue_page(Ok(page(vec![trash_item("a", "a.pdf")], None)));
    f.spy.queue_restore(Err(MutationUnknown));
    assert_eq!(
        f.trash
            .restore_entries(&id, "r1", vec![eid("a")], Some(eid("dest")))
            .await,
        Err(MutationUnknown)
    );
    let receipt = f.trash.pending_receipt(&id, "r1").unwrap();
    f.spy.queue_page(Ok(page(vec![], None)));
    f.drive_spy.queue_page(Ok(DrivePage {
        items: vec![DriveEntry {
            width: None,
            height: None,
            id: eid("a"),
            name: "a(1).pdf".into(),
            kind: EntryKind::File,
            category: EntryCategory::Doc,
            size_bytes: Some(1),
            content_hash: None,
            modified_at: None,
            created_at: None,
            starred: false,
        }],
        next_cursor: None,
    }));
    match f.trash.reconcile(&id, &receipt).await {
        Ok(ReconcileOutcome::Resolved { results }) => {
            assert_eq!(results[0].outcome, MutationOutcome::Succeeded);
            assert_eq!(results[0].final_name, Some("a(1).pdf".into()));
        }
        other => panic!("expected resolved restore-target reconcile, got {other:?}"),
    }

    // Restored into its original parent: gone from trash and present on drive.
    f.spy
        .queue_page(Ok(page(vec![trash_item("d", "d.pdf")], None)));
    f.spy.queue_restore(Err(MutationUnknown));
    assert_eq!(
        f.trash
            .restore_entries(&id, "r2", vec![eid("d")], None)
            .await,
        Err(MutationUnknown)
    );
    let receipt2 = f.trash.pending_receipt(&id, "r2").unwrap();
    f.drive_spy
        .set_detail("d", drive_detail("d", "d.pdf", Some("root")));
    f.spy.queue_page(Ok(page(vec![], None)));
    match f.trash.reconcile(&id, &receipt2).await {
        Ok(ReconcileOutcome::Resolved { results }) => {
            assert_eq!(results[0].outcome, MutationOutcome::Succeeded);
        }
        other => panic!("expected resolved restore reconcile, got {other:?}"),
    }

    // Still in trash: the restore failed.
    f.spy
        .queue_page(Ok(page(vec![trash_item("b", "b.pdf")], None)));
    f.spy.queue_restore(Err(MutationUnknown));
    assert_eq!(
        f.trash
            .restore_entries(&id, "r3", vec![eid("b")], None)
            .await,
        Err(MutationUnknown)
    );
    let receipt3 = f.trash.pending_receipt(&id, "r3").unwrap();
    f.spy
        .queue_page(Ok(page(vec![trash_item("b", "b.pdf")], None)));
    match f.trash.reconcile(&id, &receipt3).await {
        Ok(ReconcileOutcome::Resolved { results }) => {
            assert_eq!(results[0].outcome, MutationOutcome::Failed);
        }
        other => panic!("expected resolved restore-failure reconcile, got {other:?}"),
    }

    // No observation anywhere: unknown.
    f.spy
        .queue_page(Ok(page(vec![trash_item("c", "c.pdf")], None)));
    f.spy.queue_restore(Err(MutationUnknown));
    assert_eq!(
        f.trash
            .restore_entries(&id, "r4", vec![eid("c")], None)
            .await,
        Err(MutationUnknown)
    );
    let receipt4 = f.trash.pending_receipt(&id, "r4").unwrap();
    f.spy.queue_page(Ok(page(vec![], None)));
    match f.trash.reconcile(&id, &receipt4).await {
        Ok(ReconcileOutcome::Unresolved { results }) => {
            assert_eq!(results[0].outcome, MutationOutcome::Unknown);
        }
        other => panic!("expected unresolved restore reconcile, got {other:?}"),
    }
}

#[tokio::test]
async fn purge_and_empty_timeouts_reconcile_by_token() {
    let f = Fixture::new(true);
    let id = f.login("A").await;

    let ticket = f
        .trash
        .issue_confirmation(
            &id,
            ConfirmationScope::DeleteSelected {
                target_ids: vec![eid("a"), eid("b"), eid("c")],
            },
        )
        .await
        .unwrap();
    f.spy.queue_page(Ok(page(
        vec![
            trash_item("a", "a"),
            trash_item("b", "b"),
            trash_item("c", "c"),
        ],
        None,
    )));
    f.spy.queue_purge(Err(MutationUnknown));
    assert_eq!(
        f.trash.delete_permanently(&id, &ticket.token).await,
        Err(MutationUnknown)
    );
    let receipt = f.trash.pending_receipt(&id, &ticket.token).unwrap();
    f.drive_spy
        .set_detail("c", drive_detail("c", "c.pdf", None));
    f.spy.queue_page(Ok(page(vec![trash_item("a", "a")], None)));
    match f.trash.reconcile(&id, &receipt).await {
        Ok(ReconcileOutcome::Unresolved { results }) => {
            assert_eq!(results[0].outcome, MutationOutcome::Failed);
            assert_eq!(results[1].outcome, MutationOutcome::Succeeded);
            assert_eq!(results[2].outcome, MutationOutcome::Unknown);
        }
        other => panic!("expected unresolved purge reconcile, got {other:?}"),
    }

    // Empty reconcile resolves when the trash is observed empty.
    script_discovery(&f.spy, &[2, 1]);
    let ticket = f
        .trash
        .issue_confirmation(
            &id,
            ConfirmationScope::EmptyAll {
                discovered_total_count: 0,
                scope_epoch: 0,
            },
        )
        .await
        .unwrap();
    script_discovery(&f.spy, &[2, 1]);
    f.spy.queue_empty(Err(MutationUnknown));
    assert_eq!(
        f.trash.empty_trash(&id, &ticket.token).await,
        Err(MutationUnknown)
    );
    let receipt = f.trash.pending_receipt(&id, &ticket.token).unwrap();
    f.spy.queue_page(Ok(page(vec![], None)));
    match f.trash.reconcile(&id, &receipt).await {
        Ok(ReconcileOutcome::Resolved { results }) => assert!(results.is_empty()),
        other => panic!("expected resolved empty reconcile, got {other:?}"),
    }
    f.spy.queue_page(Ok(page(vec![], None)));
    let after = f
        .trash
        .list_trash(&id, TrashListQuery::default())
        .await
        .unwrap();
    assert_eq!(after.scope.discovered_total_count, 0);

    // An empty reconcile stays unresolved while items remain.
    script_discovery(&f.spy, &[1]);
    let ticket = f
        .trash
        .issue_confirmation(
            &id,
            ConfirmationScope::EmptyAll {
                discovered_total_count: 0,
                scope_epoch: 0,
            },
        )
        .await
        .unwrap();
    script_discovery(&f.spy, &[1]);
    f.spy.queue_empty(Err(MutationUnknown));
    assert_eq!(
        f.trash.empty_trash(&id, &ticket.token).await,
        Err(MutationUnknown)
    );
    let receipt = f.trash.pending_receipt(&id, &ticket.token).unwrap();
    f.spy.queue_page(Ok(page(vec![trash_item("x", "x")], None)));
    match f.trash.reconcile(&id, &receipt).await {
        Ok(ReconcileOutcome::Unresolved { results }) => assert!(results.is_empty()),
        other => panic!("expected unresolved empty reconcile, got {other:?}"),
    }
}

#[tokio::test]
async fn validation_fences_guard_all_ports() {
    let f = Fixture::new(true);
    assert_eq!(
        f.trash.list_trash("", TrashListQuery::default()).await,
        Err(InvalidInput)
    );
    assert_eq!(
        f.trash
            .list_trash("no-session", TrashListQuery::default())
            .await,
        Err(SessionChanged)
    );
    let id = f.login("A").await;
    assert_eq!(
        f.trash
            .list_trash(
                &id,
                TrashListQuery {
                    cursor: Some(" ".into()),
                    ..Default::default()
                },
            )
            .await,
        Err(InvalidInput)
    );
    let calls = f.spy.call_count("list");
    assert_eq!(
        f.trash.list_trash(&id, tail("bogus")).await,
        Err(InvalidInput)
    );
    assert_eq!(f.spy.call_count("list"), calls);
    assert_eq!(
        f.trash.move_to_trash(&id, " ", vec![eid("a")]).await,
        Err(InvalidInput)
    );
    assert_eq!(
        f.trash.move_to_trash(&id, "r", vec![eid("")]).await,
        Err(InvalidInput)
    );
    let mut many = Vec::new();
    for n in 0..=128 {
        many.push(eid(&format!("e{n}")));
    }
    assert_eq!(
        f.trash.move_to_trash(&id, "r", many).await,
        Err(InvalidInput)
    );
    assert_eq!(
        f.trash
            .restore_entries(&id, "r", vec![eid("a")], Some(eid("")))
            .await,
        Err(InvalidInput)
    );
    assert_eq!(
        f.trash.delete_permanently(&id, " ").await,
        Err(InvalidInput)
    );
    assert_eq!(f.trash.empty_trash(&id, " ").await, Err(InvalidInput));
    assert_eq!(f.trash.pending_receipt(&id, " "), Err(InvalidInput));
    assert_eq!(f.trash.pending_receipt(&id, "nope"), Err(OperationNotFound));
    assert_eq!(
        f.trash
            .reconcile(&id, &MutationReceiptId("malformed".into()))
            .await,
        Err(InvalidInput)
    );
    assert_eq!(
        f.trash
            .reconcile(&id, &MutationReceiptId(format!("{id}:99")))
            .await,
        Err(OperationNotFound)
    );
    assert_eq!(
        f.trash
            .reconcile(&id, &MutationReceiptId("foreign:1".into()))
            .await,
        Err(OperationNotFound)
    );

    // Without wired trash capabilities the ports refuse before any call.
    let disabled = Fixture::new(false);
    assert_eq!(
        disabled
            .trash
            .list_trash("x", TrashListQuery::default())
            .await,
        Err(UnsupportedCapability)
    );
    assert_eq!(
        disabled.trash.move_to_trash("x", "r", vec![eid("a")]).await,
        Err(UnsupportedCapability)
    );
    assert_eq!(
        disabled
            .trash
            .issue_confirmation(
                "x",
                ConfirmationScope::DeleteSelected {
                    target_ids: vec![eid("a")],
                },
            )
            .await,
        Err(UnsupportedCapability)
    );
    assert_eq!(
        disabled.trash.delete_permanently("x", "t").await,
        Err(UnsupportedCapability)
    );
    assert_eq!(
        disabled.trash.empty_trash("x", "t").await,
        Err(UnsupportedCapability)
    );
    assert_eq!(disabled.spy.call_count("list"), 0);
    assert_eq!(disabled.spy.call_count("remove"), 0);
    assert_eq!(disabled.spy.call_count("purge"), 0);
    assert_eq!(disabled.spy.call_count("empty"), 0);
}
