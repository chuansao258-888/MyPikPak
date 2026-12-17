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
async fn name_validation_rejects_dirty_names_and_conflict_suggestions_replay() {
    let f = Fixture::new();
    let id = f.login("A").await;
    for dirty in ["", " ", ".", "..", "a/b", "a\\b", "a\nb", "a\rb", "a\tb"] {
        assert_eq!(
            f.drive.create_folder(&id, "r1", None, dirty.into()).await,
            Err(InvalidInput)
        );
        assert_eq!(
            f.drive
                .rename_entry(&id, "r1", eid("a"), dirty.into())
                .await,
            Err(InvalidInput)
        );
    }
    assert_eq!(f.spy.write_count(), 0);

    f.spy.queue_create(Ok(FolderCreateOutcome::NameConflict {
        suggested_name: "新建文件夹(1)".into(),
    }));
    let conflict = FolderCreateOutcome::NameConflict {
        suggested_name: "新建文件夹(1)".into(),
    };
    assert_eq!(
        f.drive
            .create_folder(&id, "r1", None, "新建文件夹".into())
            .await,
        Ok(conflict.clone())
    );
    assert_eq!(f.spy.write_count(), 1);
    // Same requestId and params replay the recorded outcome with zero extra calls.
    assert_eq!(
        f.drive
            .create_folder(&id, "r1", None, "新建文件夹".into())
            .await,
        Ok(conflict)
    );
    assert_eq!(f.spy.write_count(), 1);

    f.spy.queue_rename(Ok(RenameOutcome::NameConflict {
        suggested_name: "拍摄清单(1).pdf".into(),
    }));
    assert_eq!(
        f.drive
            .rename_entry(&id, "r2", eid("a"), "拍摄清单.pdf".into())
            .await,
        Ok(RenameOutcome::NameConflict {
            suggested_name: "拍摄清单(1).pdf".into(),
        })
    );
    assert_eq!(f.spy.write_count(), 2);
}

#[tokio::test]
async fn request_replay_zero_calls_and_conflicting_params_are_rejected() {
    let f = Fixture::new();
    let id = f.login("A").await;
    let ids = vec![eid("a"), eid("b")];
    let first = vec![
        ok("a", "a.pdf", MutationOutcome::Succeeded),
        ok("b", "b.pdf", MutationOutcome::Failed),
    ];
    f.spy.queue_batch(Ok(first.clone()));
    assert_eq!(
        f.drive.set_starred(&id, "req-1", ids.clone(), true).await,
        Ok(first.clone())
    );
    assert_eq!(f.spy.write_count(), 1);

    // Identical replay: zero new provider calls, identical results.
    assert_eq!(
        f.drive.set_starred(&id, "req-1", ids.clone(), true).await,
        Ok(first)
    );
    assert_eq!(f.spy.write_count(), 1);

    // Same requestId with a different target set or value is a conflict.
    assert_eq!(
        f.drive
            .set_starred(&id, "req-1", vec![eid("a")], true)
            .await,
        Err(RequestConflict)
    );
    assert_eq!(
        f.drive.set_starred(&id, "req-1", ids.clone(), false).await,
        Err(RequestConflict)
    );
    assert_eq!(f.spy.write_count(), 1);

    // A fresh requestId goes to the provider again.
    f.spy.queue_batch(Ok(vec![]));
    assert_eq!(
        f.drive.set_starred(&id, "req-2", ids, true).await,
        Ok(vec![])
    );
    assert_eq!(f.spy.write_count(), 2);

    // create_folder and rename_entry share the same requestId rules.
    f.spy.queue_create(Ok(FolderCreateOutcome::Created(entry(
        "new",
        EntryKind::Folder,
    ))));
    let created = f
        .drive
        .create_folder(&id, "req-3", None, "new".into())
        .await
        .unwrap();
    assert_eq!(f.spy.write_count(), 3);
    assert_eq!(
        f.drive
            .create_folder(&id, "req-3", None, "other".into())
            .await,
        Err(RequestConflict)
    );
    assert_eq!(
        f.drive
            .create_folder(&id, "req-3", None, "new".into())
            .await,
        Ok(created)
    );
    assert_eq!(f.spy.write_count(), 3);
}

#[tokio::test]
async fn batch_inputs_are_deduped_ordered_and_capped() {
    let f = Fixture::new();
    let id = f.login("A").await;

    let mut too_many = Vec::new();
    for n in 0..=128 {
        too_many.push(eid(&format!("e{n}")));
    }
    assert_eq!(
        f.drive.set_starred(&id, "r", too_many, true).await,
        Err(InvalidInput)
    );
    assert_eq!(
        f.drive.set_starred(&id, "r", vec![eid(" ")], true).await,
        Err(InvalidInput)
    );
    assert_eq!(f.spy.write_count(), 0);

    f.spy.queue_batch(Ok(vec![]));
    let ids = vec![eid("a"), eid("b"), eid("a"), eid("c"), eid("b")];
    assert_eq!(f.drive.set_starred(&id, "r", ids, true).await, Ok(vec![]));
    assert_eq!(f.spy.batch_ids(), vec![vec!["a", "b", "c"]]);

    f.spy
        .set_detail("d", detail("d", "d", EntryKind::Folder, false, None));
    f.spy.queue_batch(Ok(vec![]));
    f.drive
        .move_entries(&id, "m", vec![eid("a"), eid("a")], Some(eid("d")))
        .await
        .unwrap();
    assert_eq!(f.spy.batch_ids()[1], vec!["a"]);
    f.spy.queue_batch(Ok(vec![]));
    f.drive
        .copy_entries(&id, "c", vec![eid("a"), eid("b")], Some(eid("")))
        .await
        .unwrap_err();
}

#[tokio::test]
async fn batch_result_names_are_filled_from_captures() {
    // PV-18: batch wire responses carry no names; settle must fill the blank
    // display names from the pre-write captures.
    let f = Fixture::new();
    let id = f.login("A").await;
    f.spy
        .set_detail("a", detail("a", "报告.pdf", EntryKind::File, false, None));
    f.spy
        .set_detail("b", detail("b", "数据.csv", EntryKind::File, false, None));
    f.spy.queue_batch(Ok(vec![
        ok("a", "", MutationOutcome::Succeeded),
        ok("b", "", MutationOutcome::Failed),
    ]));
    let results = f
        .drive
        .move_entries(&id, "mv-1", vec![eid("a"), eid("b")], None)
        .await
        .unwrap();
    assert_eq!(results.len(), 2);
    assert_eq!(results[0].name, "报告.pdf");
    assert_eq!(results[1].name, "数据.csv");
}

#[tokio::test]
async fn brn_05_retry_with_new_request_id_resends() {
    // BRN-PR-05: a MutationUnknown request is never replayed under the same
    // request id; a retry must use a fresh id so the remote is called again.
    let f = Fixture::new();
    let id = f.login("A").await;
    f.spy.queue_rename(Err(MutationUnknown));
    assert_eq!(
        f.drive
            .rename_entry(&id, "brn-retry-1", eid("a"), "新名字一.pdf".into())
            .await,
        Err(MutationUnknown)
    );
    assert_eq!(f.spy.write_count(), 1);

    // Same id + params replay the recorded unknown outcome with zero new calls.
    assert_eq!(
        f.drive
            .rename_entry(&id, "brn-retry-1", eid("a"), "新名字一.pdf".into())
            .await,
        Err(MutationUnknown)
    );
    assert_eq!(f.spy.write_count(), 1);

    f.spy.queue_rename(Ok(RenameOutcome::Renamed(entry(
        "新名字二.pdf",
        EntryKind::File,
    ))));
    assert!(matches!(
        f.drive
            .rename_entry(&id, "brn-retry-2", eid("a"), "新名字二.pdf".into())
            .await,
        Ok(RenameOutcome::Renamed(_))
    ));
    assert_eq!(f.spy.write_count(), 2);
}
