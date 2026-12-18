#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod common;

use common::p6::*;
use mypikpak_core::{
    account::AccountRemote,
    playback::{FilmSource, PlaybackRemote, ports::MediaDescriptor},
};
use mypikpak_domain::{
    error::DomainError,
    playback::{EntryId, MediaCategory, MediaVariant, StreamGrant, VariantLabel},
};
use mypikpak_provider_pikpak::{
    ApiHost, PikPakAccount, PikPakPlayback, SecretText, wire::MediaLink,
};
use serde_json::json;
use std::sync::Arc;

#[tokio::test]
async fn entry_reads_metadata_without_usage() {
    let script = Script::new(vec![media_step(vec![])]);
    let p = PikPakPlayback::with_sleeper_and_token_source(
        script.clone(),
        ZeroSleeper,
        Arc::new(|| Some("synthetic-handle".to_owned())),
    );
    let e = p.entry("a", &EntryId("media-1".into())).await.unwrap();
    assert_eq!(e.entry_id, EntryId("media-1".into()));
    assert_eq!(e.entry_name, "synthetic.mp4");
    assert_eq!(e.category, MediaCategory::Video);
    assert_eq!(e.parent_id, Some(EntryId("folder-1".into())));
    script.done();
}
#[tokio::test]
async fn entry_without_medias_succeeds() {
    let body = json!({"id":"media-1","name":"x","kind":"drive#file","mime_type":"video/mp4","parent_id":""});
    let script = Script::new(vec![media_step_body("media-1", vec![], body)]);
    let p = PikPakPlayback::with_sleeper_and_token_source(
        script.clone(),
        ZeroSleeper,
        Arc::new(|| None),
    );
    let entry = p.entry("a", &EntryId("media-1".into())).await.unwrap();
    assert_eq!(entry.category, MediaCategory::Video);
    assert_eq!(entry.parent_id, None);
    script.done();
}
#[tokio::test]
async fn entry_image_and_audio_are_supported() {
    for (mime_type, category) in [
        ("image/png", MediaCategory::Image),
        ("audio/mpeg", MediaCategory::Audio),
    ] {
        let body = json!({"id":"media-1","name":"x","kind":"drive#file","mime_type":mime_type});
        let script = Script::new(vec![media_step_body("media-1", vec![], body)]);
        let p = PikPakPlayback::with_sleeper_and_token_source(
            script.clone(),
            ZeroSleeper,
            Arc::new(|| None),
        );
        assert_eq!(
            p.entry("a", &EntryId("media-1".into()))
                .await
                .unwrap()
                .category,
            category
        );
        script.done();
    }
}
#[tokio::test]
async fn entry_non_media_is_unsupported() {
    let body = json!({"id":"media-1","name":"x","kind":"drive#file","mime_type":"application/pdf"});
    let script = Script::new(vec![media_step_body("media-1", vec![], body)]);
    let p = PikPakPlayback::with_sleeper_and_token_source(
        script.clone(),
        ZeroSleeper,
        Arc::new(|| None),
    );
    assert_eq!(
        p.entry("a", &EntryId("media-1".into())).await,
        Err(DomainError::UnsupportedCapability)
    );
    script.done();
}
#[tokio::test]
async fn siblings_pages_same_parent_and_category() {
    let body = json!({"files":[{"id":"v","name":"v","kind":"drive#file","mime_type":"video/mp4","parent_id":"p"},{"id":"folder","name":"folder","kind":"drive#folder","parent_id":"p"},{"id":"image","name":"image","kind":"drive#file","mime_type":"image/png","parent_id":"p"},{"name":"bad"}],"next_page_token":"next"});
    let step = Step {
        host: ApiHost::Drive,
        path: "/drive/v1/files",
        segments: vec![],
        query: vec![
            ("parent_id", "p"),
            ("limit", "100"),
            (
                "filters",
                r#"{"trashed":{"eq":false},"phase":{"eq":"PHASE_TYPE_COMPLETE"}}"#,
            ),
            ("thumbnail_size", "SIZE_MEDIUM"),
        ],
        status: 200,
        body,
    };
    let script = Script::new(vec![step]);
    let p = PikPakPlayback::with_sleeper_and_token_source(
        script.clone(),
        ZeroSleeper,
        Arc::new(|| None),
    );
    let page = p
        .siblings("a", Some(&EntryId("p".into())), MediaCategory::Video, None)
        .await
        .unwrap();
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].entry_id, EntryId("v".into()));
    assert_eq!(page.items[0].category, MediaCategory::Video);
    assert_eq!(page.items[0].parent_id, Some(EntryId("p".into())));
    assert_eq!(page.next_cursor.as_deref(), Some("next"));
    script.done();
}
#[tokio::test]
async fn siblings_root_parent() {
    let body = json!({"files":[]});
    let step = Step {
        host: ApiHost::Drive,
        path: "/drive/v1/files",
        segments: vec![],
        query: vec![
            ("parent_id", ""),
            ("limit", "100"),
            (
                "filters",
                r#"{"trashed":{"eq":false},"phase":{"eq":"PHASE_TYPE_COMPLETE"}}"#,
            ),
            ("thumbnail_size", "SIZE_MEDIUM"),
        ],
        status: 200,
        body,
    };
    let script = Script::new(vec![step]);
    let p = PikPakPlayback::with_sleeper_and_token_source(
        script.clone(),
        ZeroSleeper,
        Arc::new(|| None),
    );
    assert!(
        p.siblings("a", None, MediaCategory::Video, None)
            .await
            .unwrap()
            .items
            .is_empty()
    );
    script.done();
}
#[tokio::test]
async fn siblings_duplicate_token_is_invalid() {
    let body = json!({"files":[],"next_page_token":"same"});
    let mk = |cursor: bool| {
        let mut query = vec![
            ("parent_id", "p"),
            ("limit", "100"),
            (
                "filters",
                r#"{"trashed":{"eq":false},"phase":{"eq":"PHASE_TYPE_COMPLETE"}}"#,
            ),
            ("thumbnail_size", "SIZE_MEDIUM"),
        ];
        if cursor {
            query.push(("page_token", "same"));
        }
        Step {
            host: ApiHost::Drive,
            path: "/drive/v1/files",
            segments: vec![],
            query,
            status: 200,
            body: body.clone(),
        }
    };
    let script = Script::new(vec![mk(false), mk(true)]);
    let p = PikPakPlayback::with_sleeper_and_token_source(
        script.clone(),
        ZeroSleeper,
        Arc::new(|| Some("synthetic-handle".to_owned())),
    );
    let c = EntryId("p".into());
    let first = p
        .siblings("a", Some(&c), MediaCategory::Video, None)
        .await
        .unwrap();
    assert_eq!(first.next_cursor.as_deref(), Some("same"));
    assert!(
        p.siblings("a", Some(&c), MediaCategory::Video, Some("same"))
            .await
            .is_err()
    );
    script.done();
}
#[tokio::test]
async fn siblings_bad_row_does_not_fail_the_page() {
    let body =
        json!({"files":[{"name":"bad"},{"id":"v","kind":"drive#file","mime_type":"video/mp4"}]});
    let step = Step {
        host: ApiHost::Drive,
        path: "/drive/v1/files",
        segments: vec![],
        query: vec![
            ("parent_id", ""),
            ("limit", "100"),
            (
                "filters",
                r#"{"trashed":{"eq":false},"phase":{"eq":"PHASE_TYPE_COMPLETE"}}"#,
            ),
            ("thumbnail_size", "SIZE_MEDIUM"),
        ],
        status: 200,
        body,
    };
    let script = Script::new(vec![step]);
    let p = PikPakPlayback::with_sleeper_and_token_source(
        script.clone(),
        ZeroSleeper,
        Arc::new(|| None),
    );
    let page = p
        .siblings("a", None, MediaCategory::Video, None)
        .await
        .unwrap();
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].entry_id, EntryId("v".into()));
    assert_eq!(page.items[0].parent_id, None);
    script.done();
}
#[tokio::test]
async fn secrets_never_in_debug_or_errors() {
    let link_secret = "http://secret.invalid/synthetic";
    let handle_secret = "synthetic-handle";
    let email_secret = "synthetic@example.test";
    let link = MediaLink {
        variant_id: "v".into(),
        label: VariantLabel::Original,
        selectable: true,
        url: SecretText::new(link_secret),
        expires_at_secs: None,
    };
    let descriptor = MediaDescriptor {
        duration_ms: 12,
        variants: vec![MediaVariant {
            variant_id: "v".into(),
            label: VariantLabel::Original,
            selectable: true,
        }],
    };
    let grant = StreamGrant::new(handle_secret.to_owned());
    let summary = mypikpak_core::account::RemoteAccountSummary {
        raw_email: Some(mypikpak_domain::settings::SecretText::new(email_secret)),
        ..Default::default()
    };
    let text = format!("{link:?} {descriptor:?} {grant:?} {summary:?}");
    assert!(
        !text.contains(link_secret)
            && !text.contains(handle_secret)
            && !text.contains(email_secret)
    );
    let body = json!({"id":"media-1","name":"x","kind":"drive#file","mime_type":"video/mp4","medias":[{"media_id":"v","is_origin":true,"link":{"url":link_secret}}]});
    let script = Script::new(vec![media_step_body(
        "media-1",
        vec![("usage", "ALL")],
        body,
    )]);
    let p = PikPakPlayback::with_sleeper_and_token_source(
        script.clone(),
        ZeroSleeper,
        Arc::new(|| Some(handle_secret.to_owned())),
    );
    let error = p
        .resolve("a", &EntryId("media-1".into()))
        .await
        .unwrap_err();
    assert!(!format!("{error:?}").contains(link_secret));
    script.done();
}
#[tokio::test]
async fn reads_never_send_a_write() {
    let script = Script::new(vec![
        media_step(vec![("usage", "ALL")]),
        media_step(vec![]),
        Step {
            host: ApiHost::Drive,
            path: "/drive/v1/files",
            segments: vec![],
            query: vec![
                ("parent_id", ""),
                ("limit", "100"),
                (
                    "filters",
                    r#"{"trashed":{"eq":false},"phase":{"eq":"PHASE_TYPE_COMPLETE"}}"#,
                ),
                ("thumbnail_size", "SIZE_MEDIUM"),
            ],
            status: 200,
            body: json!({"files": []}),
        },
        media_step(vec![("usage", "ALL")]),
    ]);
    let p = PikPakPlayback::with_sleeper_and_token_source(
        script.clone(),
        ZeroSleeper,
        Arc::new(|| Some("synthetic-handle".to_owned())),
    );
    assert!(p.resolve("a", &EntryId("media-1".into())).await.is_ok());
    assert!(p.entry("a", &EntryId("media-1".into())).await.is_ok());
    assert!(
        p.siblings("a", None, MediaCategory::Video, None)
            .await
            .is_ok()
    );
    assert!(
        p.refresh("a", &EntryId("media-1".into()), "orig")
            .await
            .is_ok()
    );
    let account_script = Script::new(account_steps());
    assert!(
        PikPakAccount::with_sleeper(account_script.clone(), ZeroSleeper)
            .get_summary(&"a".into())
            .await
            .is_ok()
    );
    account_script.done();
    script.done();
}

#[tokio::test]
async fn entry_wmv_extension_makes_it_playable_with_octet_stream_mime() {
    // API-I44: metadata for a .wmv whose mime_type is not video/* is Video.
    for mime in ["application/octet-stream", "application/vnd.ms-asf"] {
        let body = json!({"id":"media-1","name":"clip.wmv","kind":"drive#file","mime_type":mime});
        let script = Script::new(vec![media_step_body("media-1", vec![], body)]);
        let p = PikPakPlayback::with_sleeper_and_token_source(
            script.clone(),
            ZeroSleeper,
            Arc::new(|| None),
        );
        let entry = p.entry("a", &EntryId("media-1".into())).await.unwrap();
        assert_eq!(entry.category, MediaCategory::Video, "{mime}");
        script.done();
    }
}
