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
async fn session_switch_during_provider_call_rejects_commit_without_recording() {
    let f = Fixture::new();
    let id = f.login("A").await;
    f.spy
        .set_detail("a", detail("a", "a.pdf", EntryKind::File, false, None));

    let (entered, release) = f.spy.arm_gate();
    f.spy
        .queue_batch(Ok(vec![ok("a", "a.pdf", MutationOutcome::Succeeded)]));
    let drive = f.drive.clone();
    let pending_id = id.clone();
    let ids = vec![eid("a")];
    let pending =
        tokio::spawn(async move { drive.set_starred(&pending_id, "req", ids, true).await });
    entered.await.unwrap();
    f.logout(&id).await;
    let b = f.login("B").await;
    release.send(()).unwrap();
    assert_eq!(pending.await.unwrap(), Err(SessionChanged));
    assert_eq!(f.spy.write_count(), 1);

    // No success record survived the aborted commit: the same requestId in the
    // new session must reach the provider again instead of replaying.
    f.spy.queue_batch(Ok(vec![]));
    assert_eq!(
        f.drive.set_starred(&b, "req", vec![eid("a")], true).await,
        Ok(vec![])
    );
    assert_eq!(f.spy.write_count(), 2);

    // The same fence guards create_folder.
    let (entered, release) = f.spy.arm_gate();
    f.spy.queue_create(Ok(FolderCreateOutcome::Created(entry(
        "new",
        EntryKind::Folder,
    ))));
    let drive = f.drive.clone();
    let pending_b = b.clone();
    let pending = tokio::spawn(async move {
        drive
            .create_folder(&pending_b, "req2", None, "new".into())
            .await
    });
    entered.await.unwrap();
    f.logout(&b).await;
    f.login("A").await;
    release.send(()).unwrap();
    assert_eq!(pending.await.unwrap(), Err(SessionChanged));
    assert_eq!(f.spy.write_count(), 3);
}
#[tokio::test]
async fn concurrent_identical_requests_replay_the_first_settlement() {
    let f = Fixture::new();
    let id = f.login("A").await;
    let (entered, release) = f.spy.arm_gate();
    f.spy.queue_create(Ok(FolderCreateOutcome::Created(entry(
        "new",
        EntryKind::Folder,
    ))));
    let drive = f.drive.clone();
    let pending_id = id.clone();
    let first = tokio::spawn(async move {
        drive
            .create_folder(&pending_id, "same", None, "new".into())
            .await
    });
    entered.await.unwrap();
    let second = f.drive.create_folder(&id, "same", None, "new".into());
    tokio::pin!(second);
    tokio::select! {
        biased;
        _ = &mut second => panic!("the second call must wait for the first settlement"),
        _ = std::future::ready(()) => {}
    }
    release.send(()).unwrap();
    assert_eq!(first.await.unwrap(), second.await);
    assert_eq!(f.spy.write_count(), 1);
    assert_eq!(
        f.drive
            .create_folder(&id, "same", Some(eid("-")), "new".into())
            .await,
        Err(RequestConflict)
    );
}
