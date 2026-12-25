//! LC-35 in the fake: an upload that was given up has a server task and a
//! placeholder, and both can be cleaned up the way the core does it.

use std::sync::{Arc, Mutex};

use mypikpak_core::{
    cloud::CloudRemote,
    drive::DriveRemote,
    transfers::ports::{UploadRemote, UploadTarget, UploadWrite},
    trash::TrashRemote,
};
use mypikpak_domain::{
    cloud::{CloudTaskId, CloudTaskState},
    drive::{
        DriveFacet, DriveFacetQuery, DriveListQuery, EntryId, EntryPhase, FilterCategory,
        MutationOutcome, SortDirection, SortField,
    },
    error::DomainError,
    session::AccountScope,
    transfers::OperationId,
};

use crate::{
    cloud::{CloudScenario, FakeCloud},
    drive::{DriveScenario, FakeDrive, Tree},
    transfers::{FakeUpload, UploadScenario},
    trash::{FakeTrash, TrashScenario},
};

struct Upload {
    api: FakeUpload,
    account: AccountScope,
    operation: OperationId,
    target: UploadTarget,
}

impl Upload {
    fn new(tree: &Arc<Mutex<Tree>>) -> Self {
        Self {
            api: FakeUpload::new(tree.clone(), UploadScenario::InstantMissWhole),
            account: "synthetic-a".into(),
            operation: OperationId("given-up".into()),
            target: UploadTarget {
                folder: None,
                folder_group: "batch".into(),
                relative_dir: String::new(),
                name: "given-up.bin".into(),
            },
        }
    }

    fn write(&self) -> UploadWrite<'_> {
        UploadWrite {
            operation: &self.operation,
            target: &self.target,
            size: 4,
            hash: "0123456789abcdef0123456789abcdef01234567",
        }
    }

    /// Creates the placeholder; returns the task and file id the core records.
    async fn start(&self) -> (CloudTaskId, EntryId) {
        self.api
            .probe_instant(&self.account, &self.write())
            .await
            .unwrap();
        let remote = self
            .api
            .upload_remote_ref(&self.account, &self.operation)
            .await
            .unwrap()
            .unwrap();
        (
            CloudTaskId(remote.task_id.unwrap()),
            EntryId(remote.remote_file_id.unwrap()),
        )
    }

    async fn finish(&self) {
        self.api
            .upload_whole(&self.account, &self.write(), b"same".to_vec())
            .await
            .unwrap();
    }
}

async fn state_of(cloud: &FakeCloud, account: &str, task: &CloudTaskId) -> Option<CloudTaskState> {
    match cloud.get_task(&account.to_owned(), task).await {
        Ok(record) => Some(record.state),
        Err(DomainError::TaskNotFound) => None,
        Err(error) => panic!("unexpected answer {error:?}"),
    }
}

#[tokio::test]
async fn lc35_k6_given_up_upload_reaches_the_permanent_delete() {
    let tree = FakeDrive::new_shared_tree();
    let upload = Upload::new(&tree);
    let cloud = FakeCloud::with_tree(tree.clone(), CloudScenario::Normal);
    let trash = FakeTrash::with_tree(tree, TrashScenario::Normal);
    let account = upload.account.clone();
    let (task, file) = upload.start().await;

    assert_eq!(
        state_of(&cloud, &account, &task).await,
        Some(CloudTaskState::Running)
    );
    assert_eq!(state_of(&cloud, "synthetic-b", &task).await, None);
    cloud
        .remove_task_record(&account, &task, false)
        .await
        .unwrap();
    assert_eq!(state_of(&cloud, &account, &task).await, None);
    assert_eq!(
        cloud.remove_task_record(&account, &task, false).await,
        Err(DomainError::TaskNotFound)
    );
    assert_eq!(
        trash.entry_phase(&account, &file).await.unwrap(),
        EntryPhase::Pending,
        "deleting the task keeps the placeholder"
    );
    let deleted = trash
        .delete_permanently(&account, std::slice::from_ref(&file))
        .await
        .unwrap();
    assert_eq!(deleted[0].outcome, MutationOutcome::Succeeded);
    assert_eq!(
        trash.entry_phase(&account, &file).await.unwrap(),
        EntryPhase::Missing
    );
}

#[tokio::test]
async fn lc35_k6_task_of_a_finished_upload_is_completed() {
    let tree = FakeDrive::new_shared_tree();
    let upload = Upload::new(&tree);
    let cloud = FakeCloud::with_tree(tree, CloudScenario::Normal);
    let (task, _) = upload.start().await;
    upload.finish().await;
    assert_eq!(
        state_of(&cloud, &upload.account, &task).await,
        Some(CloudTaskState::Completed)
    );
}

async fn listed_names(drive: &FakeDrive, account: &AccountScope) -> Vec<String> {
    let mut names = Vec::new();
    let mut query = DriveListQuery::default();
    loop {
        let page = drive.list_directory(account, &query).await.unwrap();
        names.extend(page.items.into_iter().map(|entry| entry.name));
        query.cursor = page.next_cursor;
        if query.cursor.is_none() {
            return names;
        }
    }
}

async fn recent_names(drive: &FakeDrive, account: &AccountScope) -> Vec<String> {
    let mut names = Vec::new();
    let mut query = DriveFacetQuery {
        facet: DriveFacet::Recent,
        filter_category: FilterCategory::All,
        sort_field: SortField::ModifiedAt,
        sort_direction: SortDirection::Desc,
        cursor: None,
    };
    loop {
        let page = drive.list_facet(account, &query).await.unwrap();
        names.extend(page.items.into_iter().map(|entry| entry.name));
        query.cursor = page.next_cursor;
        if query.cursor.is_none() {
            return names;
        }
    }
}

/// K7: the real list asks for complete entries only.
#[tokio::test]
async fn lc35_k7_lists_and_facets_show_a_file_only_after_its_upload() {
    let tree = FakeDrive::new_shared_tree();
    let upload = Upload::new(&tree);
    let drive = FakeDrive::with_tree(tree, DriveScenario::Normal);
    let name = &upload.target.name;
    upload.start().await;
    assert!(!listed_names(&drive, &upload.account).await.contains(name));
    assert!(!recent_names(&drive, &upload.account).await.contains(name));
    upload.finish().await;
    assert!(listed_names(&drive, &upload.account).await.contains(name));
    assert!(recent_names(&drive, &upload.account).await.contains(name));
}
