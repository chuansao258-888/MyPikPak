use mypikpak_core::transfers::ports::{UploadRemote, UploadTarget, UploadWrite};
use mypikpak_core::trash::TrashRemote;
use mypikpak_domain::{
    drive::{EntryId, EntryPhase, FilterCategory, MutationOutcome},
    error::DomainError,
    trash::{RestoreOutcome, TrashEntry, TrashListQuery},
};

use crate::drive::FakeDrive;
use crate::transfers::{FakeUpload, UploadScenario};

use super::fixtures::{FIXTURE, load_items};
use super::{FakeTrash, TrashScenario};

#[tokio::test]
async fn fake_pending_upload_placeholder_reports_pending_and_is_deleted_by_id() {
    let tree = FakeDrive::new_shared_tree();
    let upload = FakeUpload::new(tree.clone(), UploadScenario::InstantMissWhole);
    let trash = FakeTrash::with_tree(tree.clone(), TrashScenario::Normal);
    let account = "synthetic-a".to_string();
    let operation = mypikpak_domain::transfers::OperationId("pending-op".into());
    let target = UploadTarget {
        folder: None,
        folder_group: "batch".into(),
        relative_dir: String::new(),
        name: "placeholder.bin".into(),
    };
    let hash = "0123456789abcdef0123456789abcdef01234567";
    let write = UploadWrite {
        operation: &operation,
        target: &target,
        size: 4,
        hash,
    };
    upload.probe_instant(&account, &write).await.unwrap();
    let entry = EntryId(operation.0.clone());
    assert_eq!(
        TrashRemote::entry_phase(&trash, &account, &entry)
            .await
            .unwrap(),
        EntryPhase::Pending,
        "an unfinished upload placeholder must be pending"
    );

    let results = TrashRemote::delete_permanently(&trash, &account, std::slice::from_ref(&entry))
        .await
        .unwrap();
    assert_eq!(results[0].outcome, MutationOutcome::Succeeded);
    assert_eq!(
        TrashRemote::entry_phase(&trash, &account, &entry)
            .await
            .unwrap(),
        EntryPhase::Missing
    );

    let complete_op = mypikpak_domain::transfers::OperationId("complete-op".into());
    let complete_target = UploadTarget {
        name: "done.bin".into(),
        ..target
    };
    let complete_write = UploadWrite {
        operation: &complete_op,
        target: &complete_target,
        size: 4,
        hash,
    };
    upload
        .probe_instant(&account, &complete_write)
        .await
        .unwrap();
    let complete_entry = EntryId(complete_op.0.clone());
    assert_eq!(
        TrashRemote::entry_phase(&trash, &account, &complete_entry)
            .await
            .unwrap(),
        EntryPhase::Pending
    );
    upload
        .upload_whole(&account, &complete_write, b"same".to_vec())
        .await
        .unwrap();
    assert_eq!(
        TrashRemote::entry_phase(&trash, &account, &complete_entry)
            .await
            .unwrap(),
        EntryPhase::Complete
    );
}

#[test]
fn trashed_subtree_is_hidden_and_restore_preserves_original_children() {
    let account = "synthetic-a";
    let api = FakeTrash::default();
    let source = EntryId("fixture-folder-travel".into());
    let selection = std::slice::from_ref(&source);
    api.move_to_trash(account, selection).unwrap();
    assert!(!api.tree.lock().unwrap()[account].contains_key("sub-img-1"));
    assert!(matches!(
        api.restore_entries(account, selection, None).unwrap(),
        RestoreOutcome::Restored(_)
    ));
    let tree = api.tree.lock().unwrap();
    assert_eq!(
        tree[account]["sub-img-1"].parent.as_deref(),
        Some("travel-folder-sub")
    );
    assert!(tree[account]["travel-img-1"].entry.starred);
    drop(tree);
    api.move_to_trash(account, selection).unwrap();
    api.delete_permanently(account, selection).unwrap();
    assert!(api.removed.lock().unwrap().is_empty());
}

fn pages(api: &FakeTrash, account: &str) -> Vec<TrashEntry> {
    let mut all = Vec::new();
    let mut query = TrashListQuery::default();
    loop {
        let page = api.list(account, &query).unwrap();
        all.extend(page.items);
        match page.next_cursor {
            Some(cursor) => query.cursor = Some(cursor),
            None => return all,
        }
    }
}

#[test]
fn two_pages_seven_scenario_splits_four_plus_three() {
    let api = FakeTrash::new(TrashScenario::TrashTwoPagesSeven);
    let query = TrashListQuery::default();
    let first = api.list("synthetic-a", &query).unwrap();
    assert_eq!(first.items.len(), 4);
    let second = api
        .list(
            "synthetic-a",
            &TrashListQuery {
                cursor: first.next_cursor,
                ..TrashListQuery::default()
            },
        )
        .unwrap();
    assert_eq!(second.items.len(), 3);
    assert_eq!(second.next_cursor, None);
    assert_eq!(pages(&api, "synthetic-a").len(), 7);
}

#[test]
fn fixture_lists_filter_sorts_and_isolates_accounts() {
    let api = FakeTrash::default();
    let all = pages(&api, "synthetic-a");
    assert_eq!(all.len(), 7);
    assert!(
        all.windows(2)
            .all(|pair| pair[0].purge_at >= pair[1].purge_at)
    );
    let folders = api
        .list(
            "synthetic-a",
            &TrashListQuery {
                filter_category: FilterCategory::Folder,
                ..TrashListQuery::default()
            },
        )
        .unwrap();
    assert_eq!(folders.items.len(), 1);
    assert_eq!(folders.items[0].id.0, "trash-folder-1");
    assert_eq!(pages(&api, "synthetic-b").len(), 1);
    let null = all
        .iter()
        .find(|item| item.id.0 == "trash-other-null")
        .unwrap();
    assert!(null.size_bytes.is_none() && null.purge_at.is_none());
}

#[test]
fn move_to_trash_removes_from_drive_and_appears_in_trash() {
    let api = FakeTrash::default();
    let id = EntryId("fixture-doc-1".into());
    let results = api
        .move_to_trash("synthetic-a", std::slice::from_ref(&id))
        .unwrap();
    assert_eq!(results[0].outcome, MutationOutcome::Succeeded);
    assert!(
        api.list("synthetic-a", &TrashListQuery::default())
            .unwrap()
            .items
            .len()
            == 8
    );
    let tree = api.tree.lock().unwrap();
    assert!(!tree["synthetic-a"].contains_key("fixture-doc-1"));
    drop(tree);
    let missing = api.move_to_trash("synthetic-a", &[id]).unwrap();
    assert_eq!(missing[0].code.as_deref(), Some("drive_not_found"));
}

#[test]
fn restore_parent_missing_scenario_reports_missing_without_partial_writes() {
    let api = FakeTrash::new(TrashScenario::TrashRestoreParentMissing);
    let outcome = api
        .restore_entries(
            "synthetic-a",
            &[
                EntryId("trash-video-1".into()),
                EntryId("trash-doc-1".into()),
            ],
            None,
        )
        .unwrap();
    let RestoreOutcome::OriginalParentMissing {
        missing_ids,
        original_path_label,
    } = outcome
    else {
        panic!("expected original parent missing");
    };
    assert_eq!(missing_ids.len(), 2);
    assert_eq!(original_path_label, "全部文件/旅行照片");
    assert_eq!(pages(&api, "synthetic-a").len(), 7);
    let second = api
        .restore_entries("synthetic-a", &[EntryId("trash-doc-1".into())], None)
        .unwrap();
    assert!(matches!(second, RestoreOutcome::Restored(_)));
}

#[test]
fn delete_partial_fail_and_empty_timeout_apply_deterministically() {
    let partial = FakeTrash::new(TrashScenario::TrashDeletePartialFail);
    let results = partial
        .delete_permanently(
            "synthetic-a",
            &[
                EntryId("trash-doc-1".into()),
                EntryId("trash-image-1".into()),
            ],
        )
        .unwrap();
    assert_eq!(results[0].outcome, MutationOutcome::Succeeded);
    assert_eq!(results[1].outcome, MutationOutcome::Failed);
    assert_eq!(results[1].code.as_deref(), Some("network_failed"));
    assert_eq!(pages(&partial, "synthetic-a").len(), 6);

    let timeout = FakeTrash::new(TrashScenario::TrashEmptyTimeout);
    assert_eq!(
        timeout.empty_trash("synthetic-a"),
        Err(DomainError::MutationUnknown)
    );
    assert!(pages(&timeout, "synthetic-a").is_empty());
}

#[test]
fn scope_change_scenario_rejects_first_empty_without_applying() {
    let api = FakeTrash::new(TrashScenario::TrashScopeMutatesDuringConfirm);
    assert_eq!(
        api.empty_trash("synthetic-a"),
        Err(DomainError::ConfirmationInvalidated)
    );
    assert_eq!(pages(&api, "synthetic-a").len(), 8);
    assert_eq!(
        api.empty_trash("synthetic-a").unwrap().deleted_total_count,
        Some(8)
    );
}

#[test]
fn synthetic_trash_fixture_loads_every_row() {
    let items = load_items();
    let count: usize = items.values().map(Vec::len).sum();
    assert_eq!(count, FIXTURE.lines().count(), "every trash row must load");
}
