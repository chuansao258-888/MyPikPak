#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod common;

use std::sync::Arc;

use common::{Fake, clocked, resp, share_open_with, shared_file};
use mypikpak_core::playback::{FilmSource, PlaybackRemote};
use mypikpak_core::share::ShareRemote;
use mypikpak_domain::{
    drive::EntryId,
    error::DomainError,
    playback::MediaCategory,
    session::AccountScope,
    share::{ResolveOutcome, SharedRef},
};
use mypikpak_provider_pikpak::{PikPakDrive, PikPakPlayback, SharedFiles};
use serde_json::json;

const SHARE_ID: &str = "SHAREID1234SHAREID1234";

fn scope() -> AccountScope {
    "acct".into()
}

fn shared_setup(
    fake: Fake,
) -> (
    PikPakDrive<Fake, common::Clock>,
    PikPakPlayback<Fake, common::Clock>,
) {
    let shares = Arc::new(SharedFiles::new());
    let (_, d_clock) = clocked();
    let (_, p_clock) = clocked();
    let drive = PikPakDrive::with_sleeper(fake.clone(), d_clock).with_shared_files(shares.clone());
    let playback = PikPakPlayback::with_sleeper_and_token_source(
        fake,
        p_clock,
        Arc::new(|| Some("g1".into())),
    )
    .with_shared_files(shares);
    (drive, playback)
}

async fn resolve_handle(drive: &PikPakDrive<Fake, common::Clock>) -> String {
    match drive.resolve(&scope(), SHARE_ID, None).await.unwrap() {
        ResolveOutcome::Ok(snapshot) => snapshot.handle.expect("handle"),
        other => panic!("expected Ok, got {other:?}"),
    }
}

#[tokio::test]
async fn lc116_browse_asks_for_the_folder_with_the_token() {
    let fake = Fake::ok(vec![
        share_open_with(
            "OK",
            vec![shared_file("folder-1", "目录", "drive#folder", "")],
            "",
            Some("PT-42"),
        ),
        resp(
            200,
            json!({
                "files": [
                    shared_file("child-1", "sunset.jpg", "drive#file", "2048"),
                    {"id": "", "name": "broken"}
                ],
                "next_page_token": "NEXT-2"
            }),
        ),
    ]);
    let (drive, _) = shared_setup(fake.clone());
    let handle = resolve_handle(&drive).await;
    let parent = SharedRef::new(&handle, "folder-1").unwrap().entry_id();
    let page = drive
        .browse(&scope(), &handle, Some(&parent), Some("CUR-1"))
        .await
        .unwrap();

    assert_eq!(page.next_cursor.as_deref(), Some("NEXT-2"));
    assert_eq!(page.items.len(), 1);
    let parsed = SharedRef::parse(&page.items[0].id).expect("shared item id");
    assert_eq!(parsed.handle, handle);
    assert_eq!(parsed.file_id, "child-1");

    let req = &fake.requests()[1];
    assert_eq!(req.method, "GET");
    assert_eq!(req.path, "/drive/v1/share/detail");
    assert!(req.query.contains(&("share_id".into(), SHARE_ID.into())));
    assert!(req.query.contains(&("parent_id".into(), "folder-1".into())));
    assert!(
        req.query
            .contains(&("pass_code_token".into(), "PT-42".into()))
    );
    assert!(req.query.contains(&("limit".into(), "100".into())));
    assert!(
        req.query
            .contains(&("thumbnail_size".into(), "SIZE_LARGE".into()))
    );
    assert!(req.query.contains(&("with_audit".into(), "true".into())));
    assert!(req.query.iter().any(|(k, _)| k == "filters"));
    assert!(req.query.contains(&("page_token".into(), "CUR-1".into())));
}

#[tokio::test]
async fn lc116_a_shared_file_is_read_through_file_info() {
    let fake = Fake::ok(vec![
        share_open_with(
            "OK",
            vec![shared_file("img-1", "pic.jpg", "drive#file", "1234")],
            "",
            Some("PT-9"),
        ),
        resp(
            200,
            json!({
                "file_info": {
                    "id": "img-1",
                    "parent_id": "folder-1",
                    "name": "pic.jpg",
                    "kind": "drive#file",
                    "mime_type": "image/jpeg",
                    "size": "1234",
                    "web_content_link": "https://dl.example.invalid/pic.jpg"
                }
            }),
        ),
    ]);
    let (drive, playback) = shared_setup(fake.clone());
    let handle = resolve_handle(&drive).await;
    let entry_id = SharedRef::new(&handle, "img-1").unwrap().entry_id();
    let opened = playback
        .resolve_open("acct", &entry_id)
        .await
        .unwrap()
        .expect("resolved open");

    assert_eq!(opened.entry.entry_id, entry_id);
    assert_eq!(
        opened.entry.parent_id,
        Some(SharedRef::new(&handle, "folder-1").unwrap().entry_id())
    );
    assert!(opened.initial_grant.is_some());

    let req = &fake.requests()[1];
    assert_eq!(req.method, "GET");
    assert_eq!(req.path, "/drive/v1/share/file_info");
    assert!(req.query.contains(&("share_id".into(), SHARE_ID.into())));
    assert!(req.query.contains(&("file_id".into(), "img-1".into())));
    assert!(
        req.query
            .contains(&("pass_code_token".into(), "PT-9".into()))
    );
}

#[tokio::test]
async fn lc116_an_own_file_is_read_as_before() {
    let fake = Fake::ok(vec![resp(
        200,
        json!({
            "id": "own-1",
            "parent_id": "own-folder",
            "name": "own.jpg",
            "kind": "drive#file",
            "mime_type": "image/jpeg",
            "size": "500",
            "web_content_link": "https://dl.example.invalid/own.jpg"
        }),
    )]);
    let (_, playback) = shared_setup(fake.clone());
    let opened = playback
        .resolve_open("acct", &EntryId("own-1".into()))
        .await
        .unwrap()
        .expect("resolved open");

    assert_eq!(opened.entry.entry_id, EntryId("own-1".into()));
    let req = &fake.requests()[0];
    assert_eq!(req.method, "GET");
    assert_eq!(req.path, "/drive/v1/files");
    assert_eq!(req.segments, vec!["own-1".to_owned()]);
}

#[tokio::test]
async fn lc116_an_unknown_handle_is_a_lost_share() {
    let fake = Fake::ok(vec![]);
    let (drive, playback) = shared_setup(fake.clone());

    assert_eq!(
        drive.browse(&scope(), "missing", None, None).await,
        Err(DomainError::ShareNotFound)
    );
    let shared_entry = SharedRef::new("missing", "f1").unwrap().entry_id();
    assert_eq!(
        playback
            .resolve_open("acct", &shared_entry)
            .await
            .unwrap_err(),
        DomainError::ShareNotFound
    );
    assert_eq!(fake.count(), 0);
}

#[tokio::test]
async fn lc116_the_neighbours_come_from_the_share() {
    let fake = Fake::ok(vec![
        share_open_with(
            "OK",
            vec![shared_file("folder-1", "目录", "drive#folder", "")],
            "",
            Some("PT-7"),
        ),
        resp(
            200,
            json!({
                "files": [
                    {
                        "id": "img-a",
                        "parent_id": "folder-1",
                        "name": "a.jpg",
                        "kind": "drive#file",
                        "mime_type": "image/jpeg",
                        "size": "100"
                    },
                    {
                        "id": "vid-b",
                        "parent_id": "folder-1",
                        "name": "b.mp4",
                        "kind": "drive#file",
                        "mime_type": "video/mp4",
                        "size": "200"
                    }
                ],
                "next_page_token": ""
            }),
        ),
    ]);
    let (drive, playback) = shared_setup(fake.clone());
    let handle = resolve_handle(&drive).await;
    let parent = SharedRef::new(&handle, "folder-1").unwrap().entry_id();
    let page = playback
        .siblings("acct", Some(&parent), MediaCategory::Image, None)
        .await
        .unwrap();

    assert_eq!(page.items.len(), 1);
    assert_eq!(
        page.items[0].entry_id,
        SharedRef::new(&handle, "img-a").unwrap().entry_id()
    );
    assert_eq!(page.items[0].parent_id, Some(parent));

    let req = &fake.requests()[1];
    assert_eq!(req.method, "GET");
    assert_eq!(req.path, "/drive/v1/share/detail");
    assert!(req.query.contains(&("share_id".into(), SHARE_ID.into())));
    assert!(req.query.contains(&("parent_id".into(), "folder-1".into())));
    assert!(
        req.query
            .contains(&("pass_code_token".into(), "PT-7".into()))
    );
}
