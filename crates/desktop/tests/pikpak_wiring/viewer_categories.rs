//! LC-57: the fake provider once opened files that the real one refused, so
//! every test was green while no card opened in the installed app. Both
//! adapters must give the same category for the same file.

use std::sync::Arc;

use mypikpak_core::playback::FilmSource;
use mypikpak_domain::{
    drive::{DriveEntry, EntryCategory, EntryId, EntryKind},
    playback::MediaCategory,
};
use mypikpak_provider_fake::{
    drive::{FakeDrive, Node},
    playback::{FakePlayback, PlaybackScenario},
};
use mypikpak_provider_pikpak::{ApiResponse, PikPakPlayback};
use serde_json::json;

use super::kit::{CountingApi, timed};

const ACCOUNT: &str = "synthetic-a";

/// Name, server media type, the category of the row in the list, and what the
/// viewer makes of it.
const FILES: [(&str, &str, EntryCategory, MediaCategory); 10] = [
    (
        "a.mp4",
        "video/mp4",
        EntryCategory::Video,
        MediaCategory::Video,
    ),
    (
        "a.jpg",
        "image/jpeg",
        EntryCategory::Image,
        MediaCategory::Image,
    ),
    (
        "a.mp3",
        "audio/mpeg",
        EntryCategory::Audio,
        MediaCategory::Audio,
    ),
    (
        "a.txt",
        "text/plain",
        EntryCategory::Doc,
        MediaCategory::Text,
    ),
    (
        "a.srt",
        "application/x-subrip",
        EntryCategory::Other,
        MediaCategory::Text,
    ),
    (
        "a.pdf",
        "application/pdf",
        EntryCategory::Doc,
        MediaCategory::NoPreview,
    ),
    (
        "a.tar",
        "application/x-tar",
        EntryCategory::Archive,
        MediaCategory::NoPreview,
    ),
    (
        "a.zip",
        "application/zip",
        EntryCategory::Archive,
        MediaCategory::NoPreview,
    ),
    (
        "a.bin",
        "application/octet-stream",
        EntryCategory::Other,
        MediaCategory::NoPreview,
    ),
    (
        "without extension",
        "",
        EntryCategory::Other,
        MediaCategory::NoPreview,
    ),
];

#[test]
fn lc57_both_adapters_give_a_file_the_same_viewer_category() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        for (name, mime, listed, expected) in FILES {
            let api = CountingApi::with_responses(
                "SENTINEL",
                vec![Ok(ApiResponse {
                    status: 200,
                    body: json!({
                        "id": "file-1", "name": name, "kind": "drive#file", "mime_type": mime
                    }),
                })],
            );
            let real = PikPakPlayback::new(api, Arc::new(|| None));

            let tree = FakeDrive::new_shared_tree();
            tree.lock().unwrap().get_mut(ACCOUNT).unwrap().insert(
                "file-1".to_owned(),
                Node {
                    entry: DriveEntry {
                        width: None,
                        height: None,
                        id: EntryId("file-1".to_owned()),
                        name: name.to_owned(),
                        kind: EntryKind::File,
                        category: listed,
                        size_bytes: None,
                        content_hash: None,
                        modified_at: None,
                        created_at: None,
                        starred: false,
                    },
                    parent: None,
                    pending: false,
                },
            );
            let fake = FakePlayback::with_drive_tree(PlaybackScenario::ImageOk, tree);

            let id = EntryId("file-1".to_owned());
            for (adapter, source) in [
                ("real", &real as &dyn FilmSource),
                ("fake", &fake as &dyn FilmSource),
            ] {
                let seen = timed(source.entry(ACCOUNT, &id)).await;
                assert_eq!(
                    seen.map(|entry| entry.category),
                    Ok(expected),
                    "{adapter} adapter, {name}"
                );
            }
        }
    });
}
