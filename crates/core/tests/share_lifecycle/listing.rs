pub use crate::share_common::*;

#[tokio::test]
async fn cursor_is_opaque_and_binds_filter_sort_chain_and_session() {
    let fixture = Fixture::new();
    let session = fixture.login("first").await;
    let first_query = ShareListQuery {
        filter: ShareStatusFilter::Active,
        ..query()
    };
    let token = fixture
        .share
        .list(&session, first_query.clone())
        .await
        .unwrap()
        .next_cursor;
    assert_ne!(token.as_deref(), Some("upstream-fixture"));
    let continuation = ShareListQuery {
        cursor: token.clone(),
        ..first_query.clone()
    };
    let duplicate = fixture
        .share
        .list(&session, continuation.clone())
        .await
        .unwrap();
    assert_eq!(duplicate.next_cursor, token);
    for invalid in [
        ShareListQuery {
            cursor: token.clone(),
            ..query()
        },
        ShareListQuery {
            cursor: token,
            sort: ShareSort::Modified,
            ..first_query.clone()
        },
    ] {
        assert_eq!(
            fixture.share.list(&session, invalid).await,
            Err(InvalidInput)
        );
    }
    for _ in 0..16 {
        fixture
            .share
            .list(&session, first_query.clone())
            .await
            .unwrap();
    }
    assert_eq!(
        fixture.share.list(&session, continuation.clone()).await,
        Err(InvalidInput)
    );
    fixture.logout(&session).await;
    let newer = fixture.login("second").await;
    assert_eq!(
        fixture.share.list(&newer, continuation).await,
        Err(InvalidInput)
    );
}
