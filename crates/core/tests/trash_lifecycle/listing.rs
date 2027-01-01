pub use crate::trash_common::*;
use mypikpak_domain::trash::ConfirmationScope;

#[tokio::test]
async fn cursor_chain_matches_drive_semantics() {
    let f = Fixture::new(true);
    let id = f.login("A").await;

    // First list lazily discovers the scope, then pages through a chain.
    script_discovery(&f.spy, &[1, 1]);
    f.spy.queue_page(Ok(page(vec![], Some("up-1".into()))));
    let head = f
        .trash
        .list_trash(&id, TrashListQuery::default())
        .await
        .unwrap();
    assert_eq!(head.scope.discovered_total_count, 2);
    let k1 = head.page.next_cursor.unwrap();

    // Repeating the same reference is stable and reaches the same upstream.
    f.spy.queue_page(Ok(page(vec![], Some("up-1".into()))));
    let repeated = f.trash.list_trash(&id, tail(&k1)).await.unwrap();
    assert_eq!(repeated.page.next_cursor, Some(k1.clone()));

    // The chain accepts at most 4096 upstream cursors.
    for n in 2..=4096 {
        f.spy.queue_page(Ok(page(vec![], Some(format!("up-{n}")))));
    }
    let mut k = k1;
    for _ in 2..=4096 {
        k = f
            .trash
            .list_trash(&id, tail(&k))
            .await
            .unwrap()
            .page
            .next_cursor
            .unwrap();
    }
    f.spy.queue_page(Ok(page(vec![], Some("up-4097".into()))));
    assert_eq!(
        f.trash.list_trash(&id, tail(&k)).await,
        Err(DrivePaginationLimit)
    );
    let calls = f.spy.call_count("list");
    assert_eq!(
        f.trash.list_trash(&id, tail(&k)).await,
        Err(DrivePaginationLimit)
    );
    assert_eq!(f.spy.call_count("list"), calls);

    // Switching accounts clears the chain registry.
    f.logout(&id).await;
    let b = f.login("B").await;
    assert_eq!(f.trash.list_trash(&b, tail(&k)).await, Err(InvalidInput));
    assert_eq!(f.spy.call_count("list"), calls);
    script_discovery(&f.spy, &[1]);
    f.spy.queue_page(Ok(page(vec![], None)));
    let fresh = f
        .trash
        .list_trash(&b, TrashListQuery::default())
        .await
        .unwrap();
    assert_eq!(fresh.scope.discovered_total_count, 1);
    assert_eq!(fresh.page.next_cursor, None);
}

#[tokio::test]
async fn discovery_scope_boundaries_raise_trash_scope_limit() {
    let f = Fixture::new(true);
    let id = f.login("A").await;

    // More than 64 pages is refused.
    for n in 0..64 {
        f.spy.queue_page(Ok(page(vec![], Some(format!("c{n}")))));
    }
    assert_eq!(
        f.trash
            .issue_confirmation(
                &id,
                ConfirmationScope::EmptyAll {
                    discovered_total_count: 0,
                    scope_epoch: 0,
                },
            )
            .await,
        Err(TrashScopeLimit)
    );
    assert_eq!(f.spy.call_count("list"), 64);

    // A repeated upstream cursor is refused.
    f.spy.queue_page(Ok(page(vec![], Some("dup".into()))));
    f.spy.queue_page(Ok(page(vec![], Some("dup".into()))));
    assert_eq!(
        f.trash
            .issue_confirmation(
                &id,
                ConfirmationScope::EmptyAll {
                    discovered_total_count: 0,
                    scope_epoch: 0,
                },
            )
            .await,
        Err(TrashScopeLimit)
    );
    assert_eq!(f.spy.call_count("list"), 66);

    // More than 100_000 discovered items is refused.
    for n in 0..64 {
        f.spy.queue_page(Ok(page(
            (0..1563)
                .map(|i| trash_item(&format!("x{n}-{i}"), "x"))
                .collect(),
            Some(format!("c{n}")),
        )));
    }
    assert_eq!(
        f.trash
            .issue_confirmation(
                &id,
                ConfirmationScope::EmptyAll {
                    discovered_total_count: 0,
                    scope_epoch: 0,
                },
            )
            .await,
        Err(TrashScopeLimit)
    );
    assert_eq!(f.spy.call_count("list"), 130);

    // A bounded discovery binds the observed count into the ticket.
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
    assert_eq!(
        ticket.scope_binding,
        ConfirmationScope::EmptyAll {
            discovered_total_count: 7,
            scope_epoch: 0,
        }
    );
}

#[tokio::test]
async fn two_token_cycle_is_rejected() {
    // PV2-08: an upstream T1 -> T2 -> T1 cycle stops the interactive chain;
    // re-reading a page with the same cursor keeps working.
    let f = Fixture::new(true);
    let id = f.login("A").await;
    script_discovery(&f.spy, &[1]);
    f.spy.queue_page(Ok(page(vec![], Some("T1".into()))));
    let head = f
        .trash
        .list_trash(&id, TrashListQuery::default())
        .await
        .unwrap();
    let k1 = head.page.next_cursor.unwrap();
    f.spy.queue_page(Ok(page(vec![], Some("T2".into()))));
    let second = f.trash.list_trash(&id, tail(&k1)).await.unwrap();
    let k2 = second.page.next_cursor.unwrap();
    f.spy.queue_page(Ok(page(vec![], Some("T2".into()))));
    let repeated = f.trash.list_trash(&id, tail(&k1)).await.unwrap();
    assert_eq!(repeated.page.next_cursor, Some(k2.clone()));
    f.spy.queue_page(Ok(page(vec![], Some("T1".into()))));
    assert_eq!(
        f.trash.list_trash(&id, tail(&k2)).await,
        Err(DriveInvalidResponse)
    );
}

#[tokio::test]
async fn trash_count_rediscovers_on_page_one_refresh() {
    // TRH-B02: the page-1 reads triggered by TRH-B01 or the refresh button
    // rediscover the count; plain reads keep the cached one.
    let f = Fixture::new(true);
    let id = f.login("A").await;
    script_discovery(&f.spy, &[1]);
    f.spy
        .queue_page(Ok(page(vec![trash_item("t0-0", "t0-0")], None)));
    let head = f
        .trash
        .list_trash(&id, TrashListQuery::default())
        .await
        .unwrap();
    assert_eq!(head.scope.discovered_total_count, 1);

    // The remote gained an item; a plain page-1 read still reports the cached count.
    f.spy
        .queue_page(Ok(page(vec![trash_item("t0-0", "t0-0")], None)));
    let cached = f
        .trash
        .list_trash(&id, TrashListQuery::default())
        .await
        .unwrap();
    assert_eq!(cached.scope.discovered_total_count, 1);

    // The refresh-flagged page-1 read rediscovers and reports the new count.
    script_discovery(&f.spy, &[1, 1]);
    f.spy
        .queue_page(Ok(page(vec![trash_item("t0-0", "t0-0")], None)));
    let refreshed = f
        .trash
        .list_trash(
            &id,
            TrashListQuery {
                rediscover: true,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(refreshed.scope.discovered_total_count, 2);
}

#[tokio::test]
async fn uncertain_move_invalidates_trash_count() {
    // TRH-B02: an unknown outcome clears the discovered count, so the next
    // page-1 read cannot report the stale zero.
    let f = Fixture::new(true);
    let id = f.login("A").await;
    script_discovery(&f.spy, &[0]);
    f.spy.queue_page(Ok(page(vec![], None)));
    let head = f
        .trash
        .list_trash(&id, TrashListQuery::default())
        .await
        .unwrap();
    assert_eq!(head.scope.discovered_total_count, 0);

    f.drive_spy
        .set_detail("a", drive_detail("a", "a.pdf", None));
    f.spy.queue_remove(Err(MutationUnknown));
    assert_eq!(
        f.trash.move_to_trash(&id, "r1", vec![eid("a")]).await,
        Err(MutationUnknown)
    );

    script_discovery(&f.spy, &[1]);
    f.spy
        .queue_page(Ok(page(vec![trash_item("a", "a.pdf")], None)));
    let after = f
        .trash
        .list_trash(&id, TrashListQuery::default())
        .await
        .unwrap();
    assert_eq!(after.scope.discovered_total_count, 1);
}
