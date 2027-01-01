use super::trash_common::*;

#[tokio::test]
async fn cli_r13_the_trash_tells_its_changes() {
    let fixture = Fixture::new(true);
    let session_id = fixture.login("acct-a").await;
    let mut changes = fixture.trash.subscribe_changes();

    fixture.spy.removes.lock().unwrap().push_back(Ok(vec![ok(
        "e-1",
        "a.mkv",
        MutationOutcome::Succeeded,
    )]));
    let results = fixture
        .trash
        .move_to_trash(&session_id, "req-trash-1", vec![eid("e-1")])
        .await
        .expect("move_to_trash succeeds");
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].outcome, MutationOutcome::Succeeded);

    let change = changes
        .try_recv()
        .expect("subscriber receives trash change");
    assert_eq!(change.account_scope, "acct-a");
}
