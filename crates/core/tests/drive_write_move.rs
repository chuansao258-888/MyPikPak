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
async fn move_rejects_self_and_subtree_and_copy_passes_an_unknown_target_on() {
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

    // LC-6: the ancestors of `child` are not known locally, so the copy goes
    // through and the server decides.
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
/// LC-6: a folder never moves or copies into itself or its own subtree. The
/// local index decides, and the provider sees no call at all, not even a read.
#[tokio::test]
async fn move_and_copy_into_a_known_subtree_are_refused_before_any_provider_call() {
    let f = Fixture::new();
    let id = f.login("A").await;
    f.spy.set_local_ancestors("a", &["root"]);
    f.spy.set_local_ancestors("child", &["root", "a"]);
    f.spy
        .set_local_ancestors("grandchild", &["root", "a", "child"]);
    let ids = vec![eid("other"), eid("a")];
    for target in ["a", "child", "grandchild"] {
        assert_eq!(
            f.drive
                .copy_entries(&id, &format!("cp-{target}"), ids.clone(), Some(eid(target)))
                .await,
            Err(MoveIntoSubtree),
            "copy into {target}"
        );
        assert_eq!(
            f.drive
                .move_entries(&id, &format!("mv-{target}"), ids.clone(), Some(eid(target)))
                .await,
            Err(MoveIntoSubtree),
            "move into {target}"
        );
    }
    assert_eq!(f.spy.provider_calls(), Vec::<&str>::new());
}

/// LC-6: only the subtree is refused. A known folder elsewhere and the root are
/// ordinary targets, and an unknown target adds no provider read to a copy.
#[tokio::test]
async fn copy_outside_the_subtree_makes_the_same_provider_calls_as_before() {
    let f = Fixture::new();
    let id = f.login("A").await;
    f.spy.set_local_ancestors("sibling", &["root"]);
    let expected = ["get", "list", "copy"];
    for (request, target) in [
        ("cp-sibling", Some("sibling")),
        ("cp-unknown", Some("unknown")),
        ("cp-root", None),
    ] {
        let before = f.spy.provider_calls().len();
        assert_eq!(
            f.drive
                .copy_entries(&id, request, vec![eid("a")], target.map(eid))
                .await,
            Ok(vec![]),
            "{request}"
        );
        assert_eq!(f.spy.provider_calls()[before..], expected, "{request}");
    }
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

/// LIB-B44: a move captures with the light head read; the live ancestors of
/// the target are read only when a folder moves.
#[tokio::test]
async fn lib_b44_move_reads_light_head_and_ancestors_only_for_folders() {
    let f = Fixture::new();
    let id = f.login("A").await;
    f.spy.set_detail(
        "file",
        detail("file", "a.pdf", EntryKind::File, false, Some("root")),
    );
    f.spy.set_detail(
        "folder",
        detail("folder", "folder", EntryKind::Folder, false, Some("root")),
    );
    f.spy.set_detail(
        "dest",
        detail("dest", "dest", EntryKind::Folder, false, Some("root")),
    );

    let before = f.spy.provider_calls().len();
    f.spy
        .queue_batch(Ok(vec![ok("file", "a.pdf", MutationOutcome::Succeeded)]));
    f.drive
        .move_entries(&id, "mv-file", vec![eid("file")], Some(eid("dest")))
        .await
        .unwrap();
    assert_eq!(
        f.spy.provider_calls()[before..],
        ["head", "head", "move"],
        "a file move uses the light read for itself and its target"
    );

    let before = f.spy.provider_calls().len();
    f.spy
        .queue_batch(Ok(vec![ok("folder", "folder", MutationOutcome::Succeeded)]));
    f.drive
        .move_entries(&id, "mv-folder", vec![eid("folder")], Some(eid("dest")))
        .await
        .unwrap();
    assert_eq!(
        f.spy.provider_calls()[before..],
        ["head", "get", "move"],
        "a folder move reads the live ancestors of its target"
    );
}

/// ORG4-1: a rate limit during move reconciliation stops reading further ids
/// at once, keeps unknown items with the poll rate-limit code, and resolves on
/// a later pass.
#[tokio::test]
async fn org4_1_move_reconcile_stops_on_rate_limit_and_marks_remaining_unknown() {
    let f = Fixture::new();
    let id = f.login("A").await;
    f.spy.set_detail(
        "dest",
        detail("dest", "dest", EntryKind::Folder, false, None),
    );
    let mut ids = Vec::new();
    for i in 0..10 {
        let entry_id = format!("f{i}");
        f.spy.set_detail(
            &entry_id,
            detail(
                &entry_id,
                &format!("{entry_id}.jpg"),
                EntryKind::File,
                false,
                Some("src"),
            ),
        );
        ids.push(eid(&entry_id));
    }
    f.spy.queue_batch(Err(MutationUnknown));
    assert_eq!(
        f.drive
            .move_entries(&id, "mv-rl", ids, Some(eid("dest")))
            .await,
        Err(MutationUnknown)
    );
    let receipt = f.drive.pending_receipt(&id, "mv-rl").await.unwrap();

    f.spy.queue_get_error(RateLimitedFor(7_500));
    let before = f.spy.provider_calls().len();
    match f.drive.reconcile_mutation(&id, &receipt).await {
        Ok(ReconcileOutcome::Unresolved { results }) => {
            assert_eq!(
                f.spy.provider_calls()[before..],
                ["get"],
                "stops reading after the first rate-limited id"
            );
            assert_eq!(results.len(), 10);
            assert!(
                results
                    .iter()
                    .all(|item| item.outcome == MutationOutcome::Unknown
                        && item.code.as_deref() == Some("rate_limited:7500"))
            );
            assert_eq!(
                mypikpak_core::drive::batch_rate_limit(&results),
                Some(RateLimitedFor(7_500))
            );
        }
        other => panic!("expected unresolved rate-limited move reconcile, got {other:?}"),
    }

    for i in 0..10 {
        let entry_id = format!("f{i}");
        f.spy.set_detail(
            &entry_id,
            detail(
                &entry_id,
                &format!("{entry_id}.jpg"),
                EntryKind::File,
                false,
                Some("dest"),
            ),
        );
    }
    match f.drive.reconcile_mutation(&id, &receipt).await {
        Ok(ReconcileOutcome::Resolved { results }) => {
            assert_eq!(results.len(), 10);
            assert!(
                results
                    .iter()
                    .all(|item| item.outcome == MutationOutcome::Succeeded && item.code.is_none())
            );
            assert_eq!(mypikpak_core::drive::batch_rate_limit(&results), None);
        }
        other => panic!("expected resolved move reconcile after wait, got {other:?}"),
    }
}
