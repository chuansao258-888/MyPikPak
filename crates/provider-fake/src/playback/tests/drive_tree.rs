use std::sync::Arc;

use mypikpak_core::{
    drive::DriveRemote,
    playback::{FilmSource, MediaContent, PlaybackRemote},
};
use mypikpak_domain::{
    drive::{DriveEntry, EntryCategory, EntryId as DriveEntryId, EntryKind},
    error::DomainError,
    playback::{EntryId, MediaCategory},
};

use crate::drive::{DriveScenario, FakeDrive, Node};
use crate::playback::{FakePlayback, PlaybackScenario};

const ACCOUNT_A: &str = "synthetic-a";
const ACCOUNT_B: &str = "synthetic-b";

#[tokio::test]
async fn drive_entries_are_playable_in_the_fake() {
    let tree = FakeDrive::new_shared_tree();
    let playback = FakePlayback::with_drive_tree(PlaybackScenario::ImageOk, tree);

    for (id, expected_cat, expected_parent) in [
        ("fixture-video-1", MediaCategory::Video, None),
        ("fixture-image-1", MediaCategory::Image, None),
        ("fixture-audio-1", MediaCategory::Audio, None),
        (
            "travel-img-1",
            MediaCategory::Image,
            Some("fixture-folder-travel"),
        ),
        ("demo-video", MediaCategory::Video, None),
        ("demo-image", MediaCategory::Image, None),
    ] {
        let entry_id = EntryId(id.to_owned());
        let meta = playback.entry(ACCOUNT_A, &entry_id).await.expect(id);
        assert_eq!(meta.category, expected_cat);
        assert_eq!(
            meta.parent_id.as_ref().map(|p| p.0.as_str()),
            expected_parent
        );

        let desc = playback.resolve(ACCOUNT_A, &entry_id).await.expect(id);
        if expected_cat == MediaCategory::Image {
            assert_eq!(desc.duration_ms, 0);
            assert!(desc.variants.is_empty());
            let bytes = playback.image(ACCOUNT_A, &entry_id).await.expect(id);
            assert!(!bytes.bytes.is_empty());
        } else {
            assert!(desc.duration_ms > 0);
            assert!(!desc.variants.is_empty());
            let grant = playback
                .refresh(ACCOUNT_A, &entry_id, "original")
                .await
                .expect(id);
            assert!(!grant.expose().is_empty());
        }
    }

    // LC-57: a document opens without a preview, a folder has no viewer.
    for (non_media, expected) in [
        ("fixture-doc-1", Ok(MediaCategory::NoPreview)),
        ("fixture-folder-travel", Err(DomainError::DriveNotFound)),
    ] {
        let entry_id = EntryId(non_media.to_owned());
        assert_eq!(
            playback
                .resolve(ACCOUNT_A, &entry_id)
                .await
                .map(|media| (media.duration_ms, media.variants.len())),
            expected.map(|_| (0, 0))
        );
        assert_eq!(
            playback
                .entry(ACCOUNT_A, &entry_id)
                .await
                .map(|entry| entry.category),
            expected
        );
    }
}

#[tokio::test]
async fn siblings_stay_in_folder_and_category() {
    let tree = FakeDrive::new_shared_tree();
    // Insert a duplicate of `demo-video` into the drive tree to verify no duplicate ids.
    tree.lock().unwrap().get_mut(ACCOUNT_A).unwrap().insert(
        "demo-video".to_owned(),
        Node {
            entry: DriveEntry {
                width: None,
                height: None,
                id: DriveEntryId("demo-video".to_owned()),
                name: "Duplicate Demo Video".to_owned(),
                kind: EntryKind::File,
                category: EntryCategory::Video,
                size_bytes: Some(1024),
                content_hash: None,
                modified_at: None,
                created_at: None,
                starred: false,
            },
            parent: None,
            pending: false,
        },
    );
    let playback = FakePlayback::with_drive_tree(PlaybackScenario::ImageOk, tree);

    let root_videos = playback
        .siblings(ACCOUNT_A, None, MediaCategory::Video, None)
        .await
        .unwrap();
    let root_video_ids: Vec<&str> = root_videos
        .items
        .iter()
        .map(|e| e.entry_id.0.as_str())
        .collect();
    assert_eq!(
        root_video_ids,
        vec![
            "demo-video",
            "demo-video-2",
            "fixture-video-1",
            "fixture-video-2",
        ]
    );
    assert!(
        root_videos
            .items
            .iter()
            .all(|e| e.category == MediaCategory::Video && e.parent_id.is_none())
    );

    let travel_parent = EntryId("fixture-folder-travel".to_owned());
    let travel_images = playback
        .siblings(ACCOUNT_A, Some(&travel_parent), MediaCategory::Image, None)
        .await
        .unwrap();
    let travel_image_ids: Vec<&str> = travel_images
        .items
        .iter()
        .map(|e| e.entry_id.0.as_str())
        .collect();
    assert_eq!(
        travel_image_ids,
        vec!["travel-img-1", "travel-img-2", "travel-img-3"]
    );
    assert!(travel_images.items.iter().all(|e| {
        e.category == MediaCategory::Image && e.parent_id.as_ref() == Some(&travel_parent)
    }));
}

#[tokio::test]
async fn other_account_entries_are_not_found() {
    let tree = FakeDrive::new_shared_tree();
    tree.lock()
        .unwrap()
        .entry(ACCOUNT_B.to_owned())
        .or_default()
        .insert(
            "b-video-1".to_owned(),
            Node {
                entry: DriveEntry {
                    width: None,
                    height: None,
                    id: DriveEntryId("b-video-1".to_owned()),
                    name: "Account B Video.mp4".to_owned(),
                    kind: EntryKind::File,
                    category: EntryCategory::Video,
                    size_bytes: Some(2048),
                    content_hash: None,
                    modified_at: None,
                    created_at: None,
                    starred: false,
                },
                parent: None,
                pending: false,
            },
        );
    let playback = FakePlayback::with_drive_tree(PlaybackScenario::ImageOk, tree);
    let b_id = EntryId("b-video-1".to_owned());

    assert_eq!(
        playback.resolve(ACCOUNT_A, &b_id).await,
        Err(DomainError::DriveNotFound)
    );
    assert_eq!(
        playback.entry(ACCOUNT_A, &b_id).await,
        Err(DomainError::DriveNotFound)
    );
    assert!(
        playback
            .refresh(ACCOUNT_A, &b_id, "original")
            .await
            .is_err()
    );

    let a_siblings = playback
        .siblings(ACCOUNT_A, None, MediaCategory::Video, None)
        .await
        .unwrap();
    assert!(!a_siblings.items.iter().any(|e| e.entry_id == b_id));

    let b_entry = playback.entry(ACCOUNT_B, &b_id).await.expect("owned by B");
    assert_eq!(b_entry.entry_id, b_id);
}

#[tokio::test]
async fn renamed_entry_keeps_its_id_and_new_name() {
    let tree = FakeDrive::new_shared_tree();
    let drive = Arc::new(FakeDrive::with_tree(tree.clone(), DriveScenario::Normal));
    let playback = FakePlayback::with_drive_tree(PlaybackScenario::ImageOk, tree);

    let account = ACCOUNT_A.to_owned();
    let id = DriveEntryId("fixture-video-1".to_owned());
    let _renamed = drive
        .rename_entry(&account, &id, "海边日记_重命名.mp4")
        .await
        .expect("rename");

    let pb_id = EntryId("fixture-video-1".to_owned());
    let meta = playback.entry(ACCOUNT_A, &pb_id).await.expect("entry");
    assert_eq!(meta.entry_id, pb_id);
    assert_eq!(meta.entry_name, "海边日记_重命名.mp4");

    let target_folder = DriveEntryId("fixture-folder-travel".to_owned());
    drive
        .move_entries(&account, std::slice::from_ref(&id), Some(&target_folder))
        .await
        .expect("move");

    let moved_meta = playback.entry(ACCOUNT_A, &pb_id).await.expect("moved");
    assert_eq!(
        moved_meta.parent_id.as_ref().map(|p| p.0.as_str()),
        Some("fixture-folder-travel")
    );
    let travel_videos = playback
        .siblings(
            ACCOUNT_A,
            Some(&EntryId("fixture-folder-travel".to_owned())),
            MediaCategory::Video,
            None,
        )
        .await
        .unwrap();
    assert!(
        travel_videos
            .items
            .iter()
            .any(|e| e.entry_id == pb_id && e.entry_name == "海边日记_重命名.mp4")
    );
}
