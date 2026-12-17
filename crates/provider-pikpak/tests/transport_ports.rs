#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod common;
mod tcommon;

use std::sync::Arc;

use common::{Clock as TestSleeper, Fake, clocked, resp, timed};
use mypikpak_core::{
    drive::DriveRemote,
    transfers::ports::{TransferRemote, UploadRemote},
};
use mypikpak_domain::{
    drive::{DriveListQuery, EntryId, FilterCategory, SortDirection, SortField},
    transfers::OperationId,
};
use mypikpak_provider_pikpak::{
    ApiTransport, ContentTransport, ObjectStorage, PikPakDownload, PikPakDrive, PikPakUpload,
};
use serde_json::json;
use tcommon::{
    ContentFake, FixedClock, ObjectEvent, ObjectFake, account, content206, counter_handles,
    drv04_file, entry_body, probe_resumable_body, target, upload_task_body, write,
};

#[tokio::test]
async fn arc_transport_delegates() {
    let fake = Fake::ok(vec![resp(
        200,
        json!({ "files": [], "next_page_token": "" }),
    )]);
    let api: Arc<dyn ApiTransport> = Arc::new(fake.clone());
    let drive = PikPakDrive::new(api);
    let query = DriveListQuery {
        parent_id: None,
        sort_field: SortField::Name,
        sort_direction: SortDirection::Asc,
        folders_first: true,
        filter_category: FilterCategory::All,
        cursor: None,
    };
    let page = timed(drive.list_directory(&account(), &query))
        .await
        .unwrap();
    assert!(page.items.is_empty());
    assert_eq!(fake.count(), 1);
    assert_eq!(fake.requests()[0].path, "/drive/v1/files");
}

#[tokio::test]
async fn unsized_content_and_object_ports_work() {
    let dl_fake = Fake::ok(vec![resp(200, drv04_file(|_| {}))]);
    let dl_api: Arc<dyn ApiTransport> = Arc::new(dl_fake.clone());
    let content_fake = ContentFake::scripts(vec![content206(Some("bytes 0-99/4096"), 100)]);
    let content: Arc<dyn ContentTransport> = Arc::new(content_fake.clone());
    let clock = Arc::new(FixedClock::new(1_000));
    let (handles_dl, _) = counter_handles();
    let dl = PikPakDownload::<Arc<dyn ApiTransport>, dyn ContentTransport>::new(
        dl_api, content, clock, handles_dl,
    );
    let source = timed(dl.resolve_source(&account(), &EntryId("f-1".into())))
        .await
        .unwrap();
    let token = source.token.expect("file resolves to a token");
    let mut stream = timed(dl.open_stream(&account(), &token, 0, 100))
        .await
        .unwrap();
    let chunk = timed(stream.chunks.next_chunk(100)).await.unwrap().unwrap();
    assert_eq!(chunk.len(), 100);
    assert_eq!(content_fake.calls().len(), 1);
    assert_eq!(dl_fake.count(), 1);

    let up_fake = Fake::ok(vec![
        resp(200, probe_resumable_body("task-1")),
        resp(200, upload_task_body("PHASE_TYPE_COMPLETE", "f-9")),
        resp(200, entry_body("f-9", "a.bin")),
    ]);
    let up_api: Arc<dyn ApiTransport> = Arc::new(up_fake.clone());
    let object_fake = ObjectFake::new();
    let object: Arc<dyn ObjectStorage> = Arc::new(object_fake.clone());
    let (handles_up, _) = counter_handles();
    let (_delays, sleeper) = clocked();
    let up = PikPakUpload::<Arc<dyn ApiTransport>, dyn ObjectStorage, TestSleeper>::with_sleeper(
        up_api, object, handles_up, sleeper,
    );
    let tgt = target("");
    let op = OperationId("op-unsized-1".into());
    let req = write(&op, &tgt, 3);
    timed(up.probe_instant(&account(), &req)).await.unwrap();
    let receipt = timed(up.upload_whole(&account(), &req, vec![1, 2, 3]))
        .await
        .unwrap();
    assert_eq!(receipt.remote_entry_id, EntryId("f-9".into()));
    assert_eq!(
        object_fake.events(),
        vec![ObjectEvent::Put {
            bucket: "bucket-1".into(),
            len: 3,
        }]
    );
    assert_eq!(up_fake.count(), 3);
}
