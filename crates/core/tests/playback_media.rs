#[path = "playback_common/mod.rs"]
mod playback_common;

use std::sync::Arc;

use mypikpak_core::{
    capability::{AdapterKind, CapabilityService},
    playback::{
        IMAGE_MAX_BYTES, MediaBytes, MediaContent, PinFuture, PlaybackService,
        STREAM_RESOLVE_OPERATION, THUMB_MAX_BYTES,
        ports::{
            DefaultAppOpener, FilmSource, HostActionSink, MediaSessionController, PlaybackRemote,
        },
    },
    session::LOGIN_OPERATION,
};
use mypikpak_domain::{error::DomainError, playback::EntryId};
use playback_common::{Harness, with_timeout};
use tokio::sync::{Notify, oneshot};

const CATALOG: &str = include_str!("../../../specs/providers/pikpak/catalog.json");

struct GatedMediaContent {
    entered: Notify,
    release: tokio::sync::Mutex<Option<oneshot::Receiver<()>>>,
}

impl MediaContent for GatedMediaContent {
    fn image<'a>(
        &'a self,
        _account: &'a str,
        _entry: &'a EntryId,
    ) -> PinFuture<'a, Result<MediaBytes, DomainError>> {
        Box::pin(async move {
            self.entered.notify_one();
            let rx = self.release.lock().await.take();
            if let Some(rx) = rx {
                let _ = rx.await;
            }
            Ok(MediaBytes {
                bytes: b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec(),
                mime: "image/png".to_owned(),
            })
        })
    }

    fn thumbnail<'a>(
        &'a self,
        _account: &'a str,
        _entry: &'a EntryId,
    ) -> PinFuture<'a, Result<MediaBytes, DomainError>> {
        Box::pin(async move {
            Ok(MediaBytes {
                bytes: b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec(),
                mime: "image/png".to_owned(),
            })
        })
    }
}

struct CustomMediaContent {
    bytes: Vec<u8>,
    mime: String,
}

impl MediaContent for CustomMediaContent {
    fn image<'a>(
        &'a self,
        _account: &'a str,
        _entry: &'a EntryId,
    ) -> PinFuture<'a, Result<MediaBytes, DomainError>> {
        let out = MediaBytes {
            bytes: self.bytes.clone(),
            mime: self.mime.clone(),
        };
        Box::pin(async move { Ok(out) })
    }

    fn thumbnail<'a>(
        &'a self,
        _account: &'a str,
        _entry: &'a EntryId,
    ) -> PinFuture<'a, Result<MediaBytes, DomainError>> {
        let out = MediaBytes {
            bytes: self.bytes.clone(),
            mime: self.mime.clone(),
        };
        Box::pin(async move { Ok(out) })
    }
}

fn build_service(h: &Harness, content: Arc<dyn MediaContent>) -> Arc<PlaybackService> {
    let cap = Arc::new(
        CapabilityService::new(
            CATALOG,
            &[
                (LOGIN_OPERATION, AdapterKind::Fake),
                (STREAM_RESOLVE_OPERATION, AdapterKind::Fake),
            ],
        )
        .unwrap(),
    );
    Arc::new(
        PlaybackService::new(
            cap,
            h.session.clone(),
            h.ports.clone() as Arc<dyn PlaybackRemote>,
            h.ports.clone() as Arc<dyn FilmSource>,
            h.ports.clone() as Arc<dyn MediaSessionController>,
            h.history.clone(),
            h.ports.clone() as Arc<dyn DefaultAppOpener>,
            h.ports.clone() as Arc<dyn HostActionSink>,
        )
        .with_media_content(content),
    )
}

#[tokio::test]
async fn read_image_is_fenced_before_and_after() {
    let h = Harness::new().await;
    let (tx, rx) = oneshot::channel();
    let gated = Arc::new(GatedMediaContent {
        entered: Notify::new(),
        release: tokio::sync::Mutex::new(Some(rx)),
    });
    let service = build_service(&h, gated.clone());

    // Before fence: wrong login session fails.
    let opened = service
        .open(&h.session_id, "viewer-1", EntryId("p1".into()))
        .await
        .unwrap();
    service.wait_for_siblings("viewer-1").await;
    assert_eq!(
        service.read_image(&opened.key, "wrong-session").await,
        Err(DomainError::SessionChanged)
    );

    // During read: close the window while awaiting; after-fence rejects.
    let svc_clone = service.clone();
    let key_clone = opened.key.clone();
    let sess_clone = h.session_id.clone();
    let task = tokio::spawn(async move { svc_clone.read_image(&key_clone, &sess_clone).await });
    with_timeout("enter gated image", gated.entered.notified()).await;
    service.close_window("viewer-1").await;
    let _ = tx.send(());
    let result = with_timeout("gated image result", task).await.unwrap();
    assert_eq!(result, Err(DomainError::StaleSession));

    // Login session logout during read: after-fence returns SessionChanged.
    let (tx2, rx2) = oneshot::channel();
    let gated2 = Arc::new(GatedMediaContent {
        entered: Notify::new(),
        release: tokio::sync::Mutex::new(Some(rx2)),
    });
    let service2 = build_service(&h, gated2.clone());
    let opened2 = service2
        .open(&h.session_id, "viewer-2", EntryId("p1".into()))
        .await
        .unwrap();
    let svc2 = service2.clone();
    let key2 = opened2.key.clone();
    let sess2 = h.session_id.clone();
    let task2 = tokio::spawn(async move { svc2.read_image(&key2, &sess2).await });
    with_timeout("enter gated2", gated2.entered.notified()).await;
    h.session
        .logout(mypikpak_core::session::LogoutInput {
            expected_session_id: Some(h.session_id.clone()),
            ..Default::default()
        })
        .await
        .unwrap();
    let _ = tx2.send(());
    let result2 = with_timeout("gated2 result", task2).await.unwrap();
    assert_eq!(result2, Err(DomainError::SessionChanged));
}

#[tokio::test]
async fn read_thumbnail_outside_the_queue_is_rejected() {
    let h = Harness::new().await;
    let content = Arc::new(CustomMediaContent {
        bytes: b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec(),
        mime: "image/png".to_owned(),
    });
    let service = build_service(&h, content);

    let opened = service
        .open(&h.session_id, "viewer-1", EntryId("p1".into()))
        .await
        .unwrap();
    service.wait_for_siblings("viewer-1").await;
    // Entry inside queue succeeds.
    assert!(
        service
            .read_thumbnail(&opened.key, &h.session_id, &EntryId("p2".into()))
            .await
            .is_ok()
    );
    // Entry outside queue is rejected with InvalidInput.
    assert_eq!(
        service
            .read_thumbnail(&opened.key, &h.session_id, &EntryId("not-in-film".into()))
            .await,
        Err(DomainError::InvalidInput)
    );
    // Empty entry id is rejected.
    assert_eq!(
        service
            .read_thumbnail(&opened.key, &h.session_id, &EntryId("".into()))
            .await,
        Err(DomainError::InvalidInput)
    );
}

#[tokio::test]
async fn image_limit_and_mime_mismatch_are_rejected() {
    let h = Harness::new().await;
    let cases: Vec<(&str, Vec<u8>, &str, bool, bool)> = vec![
        (
            "valid_png",
            b"\x89PNG\r\n\x1a\n\x00\x00".to_vec(),
            "image/png",
            true,
            true,
        ),
        (
            "valid_jpeg",
            vec![0xFF, 0xD8, 0xFF, 0xE0],
            "image/jpeg",
            true,
            true,
        ),
        (
            "valid_webp",
            b"RIFF\x24\x00\x00\x00WEBPVP8 ".to_vec(),
            "image/webp",
            true,
            true,
        ),
        (
            "valid_gif",
            b"GIF89a\x01\x00".to_vec(),
            "image/gif",
            true,
            true,
        ),
        (
            "valid_bmp",
            b"BM\x00\x00\x00\x00".to_vec(),
            "image/bmp",
            true,
            true,
        ),
        ("empty", Vec::new(), "image/png", false, false),
        (
            "mime_mismatch_png",
            b"NOT_PNG_BYTES".to_vec(),
            "image/png",
            false,
            false,
        ),
        (
            "mime_mismatch_jpeg",
            b"\x89PNG\r\n\x1a\n".to_vec(),
            "image/jpeg",
            false,
            false,
        ),
        (
            "unsupported_svg",
            b"<svg></svg>".to_vec(),
            "image/svg+xml",
            false,
            false,
        ),
        (
            "over_thumb_limit",
            {
                let mut v = b"\x89PNG\r\n\x1a\n".to_vec();
                v.resize(THUMB_MAX_BYTES + 1, 0);
                v
            },
            "image/png",
            true,
            false,
        ),
        (
            "over_image_limit",
            {
                let mut v = b"\x89PNG\r\n\x1a\n".to_vec();
                v.resize(IMAGE_MAX_BYTES + 1, 0);
                v
            },
            "image/png",
            false,
            false,
        ),
    ];

    for (name, bytes, mime, expect_img_ok, expect_thumb_ok) in cases {
        let content = Arc::new(CustomMediaContent {
            bytes,
            mime: mime.to_owned(),
        });
        let service = build_service(&h, content);
        let opened = service
            .open(&h.session_id, "viewer-1", EntryId("p1".into()))
            .await
            .unwrap();
        let img_res = service.read_image(&opened.key, &h.session_id).await;
        assert_eq!(
            img_res.is_ok(),
            expect_img_ok,
            "image case {name}: {img_res:?}"
        );
        let thumb_res = service
            .read_thumbnail(&opened.key, &h.session_id, &EntryId("p1".into()))
            .await;
        assert_eq!(
            thumb_res.is_ok(),
            expect_thumb_ok,
            "thumb case {name}: {thumb_res:?}"
        );
    }
}

#[tokio::test]
async fn heic_entry_uses_large_thumbnail_while_jpeg_uses_original_image() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct CountingMediaContent {
        image_calls: AtomicUsize,
        large_thumb_calls: AtomicUsize,
    }

    impl MediaContent for CountingMediaContent {
        fn image<'a>(
            &'a self,
            _account: &'a str,
            _entry: &'a EntryId,
        ) -> PinFuture<'a, Result<MediaBytes, DomainError>> {
            self.image_calls.fetch_add(1, Ordering::SeqCst);
            Box::pin(async move {
                Ok(MediaBytes {
                    bytes: vec![0xFF, 0xD8, 0xFF, 0xE0],
                    mime: "image/jpeg".to_owned(),
                })
            })
        }

        fn thumbnail<'a>(
            &'a self,
            _account: &'a str,
            _entry: &'a EntryId,
        ) -> PinFuture<'a, Result<MediaBytes, DomainError>> {
            Box::pin(async move {
                Ok(MediaBytes {
                    bytes: b"\x89PNG\r\n\x1a\n".to_vec(),
                    mime: "image/png".to_owned(),
                })
            })
        }

        fn large_thumbnail<'a>(
            &'a self,
            _account: &'a str,
            _entry: &'a EntryId,
        ) -> PinFuture<'a, Result<MediaBytes, DomainError>> {
            self.large_thumb_calls.fetch_add(1, Ordering::SeqCst);
            Box::pin(async move {
                Ok(MediaBytes {
                    bytes: vec![0xFF, 0xD8, 0xFF, 0xE0],
                    mime: "image/jpeg".to_owned(),
                })
            })
        }
    }

    let h = Harness::new().await;
    let content = Arc::new(CountingMediaContent {
        image_calls: AtomicUsize::new(0),
        large_thumb_calls: AtomicUsize::new(0),
    });
    let service = build_service(&h, content.clone());
    *h.ports.entries.lock().unwrap() = vec![
        mypikpak_domain::playback::MediaEntryRef {
            entry_id: EntryId("heic-1".into()),
            entry_name: "IMG_0001.HEIC".into(),
            category: mypikpak_domain::playback::MediaCategory::Image,
            parent_id: Some(EntryId("root".into())),
        },
        mypikpak_domain::playback::MediaEntryRef {
            entry_id: EntryId("jpg-1".into()),
            entry_name: "IMG_0002.jpg".into(),
            category: mypikpak_domain::playback::MediaCategory::Image,
            parent_id: Some(EntryId("root".into())),
        },
    ];

    let opened_heic = service
        .open(&h.session_id, "viewer-heic", EntryId("heic-1".into()))
        .await
        .unwrap();
    let heic_bytes = service
        .read_image(&opened_heic.key, &h.session_id)
        .await
        .unwrap();
    assert_eq!(heic_bytes.mime, "image/jpeg");
    assert_eq!(content.large_thumb_calls.load(Ordering::SeqCst), 1);
    assert_eq!(content.image_calls.load(Ordering::SeqCst), 0);

    let opened_jpg = service
        .open(&h.session_id, "viewer-jpg", EntryId("jpg-1".into()))
        .await
        .unwrap();
    let jpg_bytes = service
        .read_image(&opened_jpg.key, &h.session_id)
        .await
        .unwrap();
    assert_eq!(jpg_bytes.mime, "image/jpeg");
    assert_eq!(content.image_calls.load(Ordering::SeqCst), 1);
    assert_eq!(content.large_thumb_calls.load(Ordering::SeqCst), 1);
}
