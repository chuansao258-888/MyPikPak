pub use crate::trash_common::*;
use mypikpak_core::trash::EmptyResult;
use mypikpak_domain::trash::{ConfirmationScope, ConfirmationTicket};

#[tokio::test]
async fn confirmation_tokens_bind_scope_single_use_and_evict_fifo() {
    let f = Fixture::new(true);
    let id = f.login("A").await;

    // DeleteSelected binds the sorted, deduplicated selection.
    let ticket = f
        .trash
        .issue_confirmation(
            &id,
            ConfirmationScope::DeleteSelected {
                target_ids: vec![eid("b"), eid("a"), eid("b")],
            },
        )
        .await
        .unwrap();
    assert_eq!(ticket.token, "token-1");
    assert_eq!(
        ticket.scope_binding,
        ConfirmationScope::DeleteSelected {
            target_ids: vec![eid("a"), eid("b")],
        }
    );
    f.spy.queue_page(Ok(page(
        vec![trash_item("a", "a"), trash_item("b", "b")],
        None,
    )));
    f.spy.queue_purge(Ok(vec![
        ok("a", "a", MutationOutcome::Succeeded),
        ok("b", "b", MutationOutcome::Succeeded),
    ]));
    let outcome = f
        .trash
        .delete_permanently(&id, &ticket.token)
        .await
        .unwrap();
    assert_eq!(outcome.results.len(), 2);
    assert_eq!(f.spy.purge_ids(), vec![vec!["a", "b"]]);
    assert_eq!(f.spy.call_count("purge"), 1);

    // Tokens are single-use: the replay is refused without provider calls.
    assert_eq!(
        f.trash.delete_permanently(&id, &ticket.token).await,
        Err(ConfirmationInvalidated)
    );
    assert_eq!(f.spy.call_count("purge"), 1);

    let first_selection = f
        .trash
        .issue_confirmation(
            &id,
            ConfirmationScope::DeleteSelected {
                target_ids: vec![eid("a")],
            },
        )
        .await
        .unwrap();
    f.trash
        .issue_confirmation(
            &id,
            ConfirmationScope::DeleteSelected {
                target_ids: vec![eid("b")],
            },
        )
        .await
        .unwrap();
    assert_eq!(
        f.trash
            .delete_permanently(&id, &first_selection.token)
            .await,
        Err(ConfirmationInvalidated)
    );
    assert_eq!(f.spy.call_count("purge"), 1);

    // The two execution commands refuse each other's tokens.
    let selected = f
        .trash
        .issue_confirmation(
            &id,
            ConfirmationScope::DeleteSelected {
                target_ids: vec![eid("a")],
            },
        )
        .await
        .unwrap();
    assert_eq!(
        f.trash.empty_trash(&id, &selected.token).await,
        Err(ConfirmationInvalidated)
    );
    script_discovery(&f.spy, &[1]);
    let all = f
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
    assert_eq!(
        f.trash.delete_permanently(&id, &all.token).await,
        Err(ConfirmationInvalidated)
    );

    // Any trash-set mutation invalidates outstanding tokens.
    let stale = f
        .trash
        .issue_confirmation(
            &id,
            ConfirmationScope::DeleteSelected {
                target_ids: vec![eid("x")],
            },
        )
        .await
        .unwrap();
    f.drive_spy
        .set_detail("x", drive_detail("x", "x.pdf", None));
    f.spy
        .queue_remove(Ok(vec![ok("x", "x.pdf", MutationOutcome::Succeeded)]));
    f.trash
        .move_to_trash(&id, "r", vec![eid("x")])
        .await
        .unwrap();
    assert_eq!(
        f.trash.delete_permanently(&id, &stale.token).await,
        Err(ConfirmationInvalidated)
    );
    assert_eq!(f.spy.call_count("purge"), 1);

    // Tokens do not survive a session switch.
    let doomed = f
        .trash
        .issue_confirmation(
            &id,
            ConfirmationScope::DeleteSelected {
                target_ids: vec![eid("a")],
            },
        )
        .await
        .unwrap();
    f.logout(&id).await;
    let b = f.login("B").await;
    assert_eq!(
        f.trash.delete_permanently(&b, &doomed.token).await,
        Err(ConfirmationInvalidated)
    );
    assert_eq!(
        f.trash.delete_permanently(&id, &doomed.token).await,
        Err(SessionChanged)
    );

    // The registry holds at most 128 tokens and evicts the oldest.
    let mut tickets: Vec<ConfirmationTicket> = Vec::new();
    for _ in 0..129 {
        tickets.push(
            f.trash
                .issue_confirmation(
                    &b,
                    ConfirmationScope::DeleteSelected {
                        target_ids: vec![eid("a")],
                    },
                )
                .await
                .unwrap(),
        );
    }
    assert_eq!(
        f.trash.delete_permanently(&b, &tickets[0].token).await,
        Err(ConfirmationInvalidated)
    );
    let last = tickets.pop().unwrap();
    f.spy.queue_page(Ok(page(vec![trash_item("a", "a")], None)));
    f.spy
        .queue_purge(Ok(vec![ok("a", "a", MutationOutcome::Succeeded)]));
    assert!(f.trash.delete_permanently(&b, &last.token).await.is_ok());
}

#[tokio::test]
async fn empty_all_binds_cross_page_count_and_rescans_before_execution() {
    let f = Fixture::new(true);
    let id = f.login("A").await;

    // Issue binds 7 items across two pages; execution re-scans and matches.
    script_discovery(&f.spy, &[4, 3]);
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
    assert_eq!(ticket.token, "token-1");
    script_discovery(&f.spy, &[4, 3]);
    f.spy.queue_empty(Ok(EmptyOutcome {
        deleted_total_count: Some(7),
    }));
    let result = f.trash.empty_trash(&id, &ticket.token).await.unwrap();
    assert_eq!(
        result,
        EmptyResult {
            deleted_total_count: 7,
            new_scope_epoch: 1,
        }
    );
    assert_eq!(f.spy.call_count("empty"), 1);
    assert_eq!(
        f.trash.empty_trash(&id, &ticket.token).await,
        Err(ConfirmationInvalidated)
    );
    assert_eq!(f.spy.call_count("empty"), 1);

    // A scope change between issue and execution aborts with zero deletions.
    script_discovery(&f.spy, &[4, 3]);
    let changed = f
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
    script_discovery(&f.spy, &[4, 4]);
    assert_eq!(
        f.trash.empty_trash(&id, &changed.token).await,
        Err(ConfirmationInvalidated)
    );
    assert_eq!(f.spy.call_count("empty"), 1);

    // A mutation after issue invalidates the bound epoch.
    script_discovery(&f.spy, &[2]);
    let same_count = f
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
    f.spy.queue_page(Ok(page(
        vec![trash_item("t0-0", "same"), trash_item("other", "new")],
        None,
    )));
    assert_eq!(
        f.trash.empty_trash(&id, &same_count.token).await,
        Err(ConfirmationInvalidated)
    );
    assert_eq!(f.spy.call_count("empty"), 1);

    script_discovery(&f.spy, &[2]);
    let doomed = f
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
    f.drive_spy
        .set_detail("x", drive_detail("x", "x.pdf", None));
    f.spy
        .queue_remove(Ok(vec![ok("x", "x.pdf", MutationOutcome::Succeeded)]));
    f.trash
        .move_to_trash(&id, "r", vec![eid("x")])
        .await
        .unwrap();
    assert_eq!(
        f.trash.empty_trash(&id, &doomed.token).await,
        Err(ConfirmationInvalidated)
    );
    assert_eq!(f.spy.call_count("empty"), 1);
}

#[tokio::test]
async fn empty_after_external_change_uses_fresh_scope() {
    // TRH-B04: an item landing in the trash after discovery must not make the
    // empty a silent no-op: issue re-observes the membership and the empty
    // succeeds against that fresh scope.
    let f = Fixture::new(true);
    let id = f.login("A").await;
    script_discovery(&f.spy, &[1]);
    f.spy.queue_page(Ok(page(vec![trash_item("a", "a")], None)));
    let head = f
        .trash
        .list_trash(&id, TrashListQuery::default())
        .await
        .unwrap();
    assert_eq!(head.scope.discovered_total_count, 1);

    // The remote gained an item outside this client after the discovery read.
    script_discovery(&f.spy, &[1, 1]);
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
    assert_eq!(
        ticket.scope_binding,
        ConfirmationScope::EmptyAll {
            discovered_total_count: 2,
            scope_epoch: 1,
        }
    );

    script_discovery(&f.spy, &[1, 1]);
    f.spy.queue_empty(Ok(EmptyOutcome {
        deleted_total_count: Some(2),
    }));
    let result = f.trash.empty_trash(&id, &ticket.token).await.unwrap();
    assert_eq!(result.deleted_total_count, 2);
}

#[tokio::test]
async fn batch_result_names_are_filled_from_captures() {
    // PV-18: trash move and restore settle must fill blank per-item names
    // from the pre-write captures.
    let f = Fixture::new(true);
    let id = f.login("A").await;

    f.drive_spy
        .set_detail("a", drive_detail("a", "第一季.mp4", None));
    f.spy
        .queue_remove(Ok(vec![ok("a", "", MutationOutcome::Succeeded)]));
    let removed = f
        .trash
        .move_to_trash(&id, "rm-1", vec![eid("a")])
        .await
        .unwrap();
    assert_eq!(removed[0].name, "第一季.mp4");

    f.spy
        .queue_page(Ok(page(vec![trash_item("b", "笔记.md")], None)));
    f.spy.queue_restore(Ok(RestoreOutcome::Restored(vec![ok(
        "b",
        "",
        MutationOutcome::Unknown,
    )])));
    let restored = f
        .trash
        .restore_entries(&id, "rs-1", vec![eid("b")], None)
        .await
        .unwrap();
    match restored {
        RestoreOutcome::Restored(items) => {
            assert_eq!(items[0].name, "笔记.md");
            assert!(items[0].receipt.is_some(), "unknown keeps its receipt");
        }
        RestoreOutcome::OriginalParentMissing { .. } => panic!("restored"),
    }
}

#[tokio::test]
async fn empty_with_unknown_count_reports_the_bound_count_and_bumps() {
    // PV-13: a provider that cannot report a count falls back to the bound
    // scope count, and emptying a non-empty trash bumps the scope epoch.
    let f = Fixture::new(true);
    let id = f.login("A").await;
    script_discovery(&f.spy, &[4, 3]);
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
    script_discovery(&f.spy, &[4, 3]);
    f.spy.queue_empty(Ok(EmptyOutcome {
        deleted_total_count: None,
    }));
    let result = f.trash.empty_trash(&id, &ticket.token).await.unwrap();
    assert_eq!(
        result,
        EmptyResult {
            deleted_total_count: 7,
            new_scope_epoch: 1,
        }
    );
}
