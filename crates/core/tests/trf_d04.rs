#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! TRF-D04 (2026-12-07): 「同时删除本地文件」is always selectable and the
//! backend handles each selected item on its own.

#[path = "transfer_common.rs"]
mod common;

use common::{Fixture, sample_identity, sample_task};
use mypikpak_domain::{
    drive::EntryCategory,
    error::DomainError,
    transfers::{FileIdentity, FinalFile, PrivatePath, StagingFile, TransferId, TransferState},
};

const ACCOUNT: &str = "A";
const DEST: &str = "synthetic-destination";

fn completed_task(
    id: &str,
    name: &str,
    identity: Option<FileIdentity>,
) -> mypikpak_domain::transfers::TransferTask {
    let mut task = sample_task(id, ACCOUNT, 1_000);
    task.display_name = name.into();
    task.state = TransferState::Completed;
    task.final_file = Some(FinalFile {
        path: PrivatePath(format!("{DEST}/{name}")),
        identity,
    });
    task
}

#[tokio::test]
async fn trf_d04_delete_local_mixed_selection_is_per_item() {
    let f = Fixture::new();
    let owned_identity = sample_identity("owned");
    let opaque_identity = sample_identity("foreign");
    let owned = completed_task("owned", "owned.bin", Some(owned_identity.clone()));
    let owned_path = owned.final_file.as_ref().unwrap().path.0.clone();
    let opaque = completed_task("opaque", "opaque.bin", None);
    let opaque_path = opaque.final_file.as_ref().unwrap().path.0.clone();
    let mut paused = sample_task("paused", ACCOUNT, 2_000);
    paused.state = TransferState::Paused;
    paused.staging = Some(StagingFile {
        path: PrivatePath("staging://paused/owner-paused".into()),
        owner: "owner-paused".into(),
        identity: None,
    });
    f.store.put_task(owned);
    f.store.put_task(opaque);
    f.store.put_task(paused);
    f.fs.put_final(&owned_path, 1_000, Some(owned_identity));
    f.fs.put_final(&opaque_path, 1_000, Some(opaque_identity.clone()));
    f.fs.put_staging("staging://paused/owner-paused", "owner-paused", 700, None);

    let sid = f.login(ACCOUNT).await;
    let removed = f
        .service
        .remove(
            &sid,
            vec![
                TransferId("owned".into()),
                TransferId("opaque".into()),
                TransferId("paused".into()),
            ],
            true,
        )
        .await
        .unwrap();

    assert!(removed.missing_local_file_names.is_empty());
    assert_eq!(removed.failed_file_deletes.len(), 1);
    assert_eq!(
        removed.failed_file_deletes[0].transfer_id,
        TransferId("opaque".into())
    );
    assert_eq!(removed.failed_file_deletes[0].code, "ownership_unconfirmed");
    assert_eq!(
        f.fs.final_entry(&owned_path),
        None,
        "an owned completed file is deleted"
    );
    assert_eq!(
        f.fs.final_entry(&opaque_path),
        Some((1_000, Some(opaque_identity))),
        "a completed file without identity is never touched"
    );
    assert_eq!(
        f.fs.staging_count(),
        0,
        "the paused staging file is cleaned"
    );
    assert!(removed.snapshot.tasks.is_empty(), "every record is removed");
    for id in ["owned", "opaque", "paused"] {
        assert_eq!(
            f.store.task(&TransferId(id.into())).unwrap().state,
            TransferState::Removed
        );
    }
}

#[tokio::test]
async fn trf_d04_active_task_still_rejected() {
    let f = Fixture::new();
    f.remote
        .add_file("e1", "busy.bin", EntryCategory::Other, 200_000);
    let (entered, release) = f.remote.gate_first_chunk();
    let sid = f.login(ACCOUNT).await;
    let id = f
        .enqueue(&sid, "req-1", &["e1"])
        .await
        .unwrap()
        .accepted_transfer_ids[0]
        .clone();
    tokio::time::timeout(std::time::Duration::from_secs(20), entered)
        .await
        .expect("the worker never reached its chunk gate")
        .ok();
    f.wait_state(&sid, &id, TransferState::Running).await;

    assert_eq!(
        f.service.remove(&sid, vec![id.clone()], true).await.err(),
        Some(DomainError::InvalidInput)
    );
    let snapshot = f.service.snapshot(&sid).await.unwrap();
    assert!(snapshot.tasks.iter().any(|task| task.transfer_id == id));
    release.send(()).unwrap();
}
