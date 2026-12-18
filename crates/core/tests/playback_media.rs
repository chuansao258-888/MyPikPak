#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
#[path = "playback_common/mod.rs"]
mod playback_common;

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use mypikpak_core::{
    capability::{AdapterKind, CapabilityService},
    drive::{DriveFuture, LIST_OPERATION, ThumbnailContentRemote},
    playback::{
        IMAGE_MAX_BYTES, MediaBytes, MediaContent, PinFuture, PlaybackService,
        STREAM_RESOLVE_OPERATION, THUMB_MAX_BYTES,
        ports::{
            DefaultAppOpener, FilmSource, HostActionSink, MediaSessionController, PlaybackRemote,
        },
    },
    session::LOGIN_OPERATION,
    thumbnails::ThumbnailService,
};
use mypikpak_domain::{
    error::DomainError,
    playback::{EntryId, PlaybackAction},
    session::AccountScope,
};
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

fn build_thumbnail_service(
    h: &Harness,
    remote: Arc<dyn ThumbnailContentRemote>,
) -> Arc<ThumbnailService> {
    let cap = Arc::new(
        CapabilityService::new(
            CATALOG,
            &[
                (LOGIN_OPERATION, AdapterKind::Fake),
                (STREAM_RESOLVE_OPERATION, AdapterKind::Fake),
                (LIST_OPERATION, AdapterKind::Fake),
            ],
        )
        .unwrap(),
    );
    Arc::new(ThumbnailService::new(
        cap,
        h.session.clone(),
        Some(remote),
        None,
    ))
}

struct CountingThumbnailRemote {
    calls: AtomicUsize,
}

impl ThumbnailContentRemote for CountingThumbnailRemote {
    fn known_links<'a>(
        &'a self,
        _account: &'a AccountScope,
        _entry_ids: &'a [EntryId],
        _size: mypikpak_core::thumbnails::ThumbnailSize,
    ) -> DriveFuture<'a, Vec<(EntryId, mypikpak_domain::settings::SecretText)>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn report_dead_link<'a>(
        &'a self,
        _account: &'a AccountScope,
        _entry_id: &'a EntryId,
        _dead_url: &'a mypikpak_domain::settings::SecretText,
    ) -> DriveFuture<'a, ()> {
        Box::pin(async { Ok(()) })
    }

    fn thumbnail_bytes<'a>(
        &'a self,
        _account: &'a AccountScope,
        _entry: &'a EntryId,
    ) -> DriveFuture<'a, Vec<u8>> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Box::pin(async { Ok(b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec()) })
    }
}

struct CountingThumbnailMediaContent {
    calls: AtomicUsize,
}

impl MediaContent for CountingThumbnailMediaContent {
    fn image<'a>(
        &'a self,
        _account: &'a str,
        _entry: &'a EntryId,
    ) -> PinFuture<'a, Result<MediaBytes, DomainError>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    fn thumbnail<'a>(
        &'a self,
        _account: &'a str,
        _entry: &'a EntryId,
    ) -> PinFuture<'a, Result<MediaBytes, DomainError>> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Box::pin(async {
            Ok(MediaBytes {
                bytes: b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec(),
                mime: "image/png".to_owned(),
            })
        })
    }
}

fn build_service_with_thumbnail_cache(
    h: &Harness,
    content: Arc<dyn MediaContent>,
    thumbnails: Arc<ThumbnailService>,
) -> Arc<PlaybackService> {
    Arc::new(
        PlaybackService::new(
            Arc::new(
                CapabilityService::new(
                    CATALOG,
                    &[
                        (LOGIN_OPERATION, AdapterKind::Fake),
                        (STREAM_RESOLVE_OPERATION, AdapterKind::Fake),
                    ],
                )
                .unwrap(),
            ),
            h.session.clone(),
            h.ports.clone() as Arc<dyn PlaybackRemote>,
            h.ports.clone() as Arc<dyn FilmSource>,
            h.ports.clone() as Arc<dyn MediaSessionController>,
            h.history.clone(),
            h.ports.clone() as Arc<dyn DefaultAppOpener>,
            h.ports.clone() as Arc<dyn HostActionSink>,
        )
        .with_media_content(content)
        .with_thumbnail_service(thumbnails),
    )
}

#[tokio::test]
async fn read_thumbnail_hits_thumbnail_cache_without_media_content() {
    let h = Harness::new().await;
    let remote = Arc::new(CountingThumbnailRemote {
        calls: AtomicUsize::new(0),
    });
    let thumbnails = build_thumbnail_service(&h, remote.clone());
    let entry = EntryId("p1".into());
    thumbnails
        .fetch_thumbnail(&AccountScope::from("account-a"), &entry, None, None)
        .await
        .unwrap();
    let content = Arc::new(CountingThumbnailMediaContent {
        calls: AtomicUsize::new(0),
    });
    let service = build_service_with_thumbnail_cache(&h, content.clone(), thumbnails);
    let opened = service
        .open(&h.session_id, "viewer-cache", entry.clone())
        .await
        .unwrap();
    service.wait_for_siblings("viewer-cache").await;

    service
        .read_thumbnail(&opened.key, &h.session_id, &entry)
        .await
        .unwrap();

    assert_eq!(
        remote.calls.load(Ordering::SeqCst),
        1,
        "the pre-seeded LRU must satisfy playback"
    );
    assert_eq!(
        content.calls.load(Ordering::SeqCst),
        0,
        "MediaContent is bypassed when ThumbnailService is wired"
    );
}

#[tokio::test]
async fn read_thumbnail_uses_film_modified_at_as_cache_key() {
    let h = Harness::new().await;
    *h.ports.entries.lock().unwrap() = vec![mypikpak_domain::playback::MediaEntryRef {
        width: None,
        height: None,
        entry_id: EntryId("p1".into()),
        entry_name: "movie.mp4".into(),
        category: mypikpak_domain::playback::MediaCategory::Video,
        parent_id: Some(EntryId("root".into())),
        size_bytes: None,
        modified_at: Some("2026-11-29T12:00:00Z".into()),
    }];
    let remote = Arc::new(CountingThumbnailRemote {
        calls: AtomicUsize::new(0),
    });
    let thumbnails = build_thumbnail_service(&h, remote.clone());
    let content = Arc::new(CountingThumbnailMediaContent {
        calls: AtomicUsize::new(0),
    });
    let service = build_service_with_thumbnail_cache(&h, content, thumbnails);
    let opened = service
        .open(&h.session_id, "viewer-modified", EntryId("p1".into()))
        .await
        .unwrap();

    service
        .read_thumbnail(&opened.key, &h.session_id, &EntryId("p1".into()))
        .await
        .unwrap();
    service
        .read_thumbnail(&opened.key, &h.session_id, &EntryId("p1".into()))
        .await
        .unwrap();

    assert_eq!(
        remote.calls.load(Ordering::SeqCst),
        1,
        "the film modified_at value must select one shared cache key"
    );
}

#[tokio::test]
async fn read_thumbnail_miss_fetches_once_and_caches() {
    let h = Harness::new().await;
    let remote = Arc::new(CountingThumbnailRemote {
        calls: AtomicUsize::new(0),
    });
    let thumbnails = build_thumbnail_service(&h, remote.clone());
    let content = Arc::new(CountingThumbnailMediaContent {
        calls: AtomicUsize::new(0),
    });
    let service = build_service_with_thumbnail_cache(&h, content, thumbnails);
    let opened = service
        .open(&h.session_id, "viewer-miss", EntryId("p1".into()))
        .await
        .unwrap();
    service.wait_for_siblings("viewer-miss").await;

    service
        .read_thumbnail(&opened.key, &h.session_id, &EntryId("p1".into()))
        .await
        .unwrap();
    service
        .read_thumbnail(&opened.key, &h.session_id, &EntryId("p1".into()))
        .await
        .unwrap();

    assert_eq!(remote.calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn read_thumbnail_without_thumbnail_service_uses_media_content() {
    let h = Harness::new().await;
    let content = Arc::new(CountingThumbnailMediaContent {
        calls: AtomicUsize::new(0),
    });
    let service = build_service(&h, content.clone());
    let opened = service
        .open(&h.session_id, "viewer-fallback", EntryId("p1".into()))
        .await
        .unwrap();
    service.wait_for_siblings("viewer-fallback").await;

    service
        .read_thumbnail(&opened.key, &h.session_id, &EntryId("p1".into()))
        .await
        .unwrap();

    assert_eq!(content.calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn read_thumbnail_cache_path_still_rejects_a_stale_key() {
    let h = Harness::new().await;
    let remote = Arc::new(CountingThumbnailRemote {
        calls: AtomicUsize::new(0),
    });
    let thumbnails = build_thumbnail_service(&h, remote);
    let content = Arc::new(CountingThumbnailMediaContent {
        calls: AtomicUsize::new(0),
    });
    let service = build_service_with_thumbnail_cache(&h, content, thumbnails);
    let opened = service
        .open(&h.session_id, "viewer-stale", EntryId("p1".into()))
        .await
        .unwrap();
    service.close_window("viewer-stale").await;

    assert_eq!(
        service
            .read_thumbnail(&opened.key, &h.session_id, &EntryId("p1".into()))
            .await,
        Err(DomainError::StaleSession),
    );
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
            "valid_svg",
            b"<?xml version=\"1.0\"?><svg xmlns=\"http://www.w3.org/2000/svg\"></svg>".to_vec(),
            "image/svg+xml",
            true,
            true,
        ),
        (
            "valid_avif",
            b"\x00\x00\x00\x18ftypavif\x00\x00\x00\x00mif1miaf".to_vec(),
            "image/avif",
            true,
            true,
        ),
        (
            "valid_ico",
            b"\x00\x00\x01\x00\x01\x00\x10\x10".to_vec(),
            "image/x-icon",
            true,
            true,
        ),
        (
            "mime_mismatch_svg",
            b"\x89PNG\r\n\x1a\n".to_vec(),
            "image/svg+xml",
            false,
            false,
        ),
        (
            "mime_mismatch_avif",
            b"\x00\x00\x00\x18ftypheic\x00\x00\x00\x00mif1".to_vec(),
            "image/avif",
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
async fn image_format_routing_table_original_vs_large_thumbnail() {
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

    // R58-D: WebView2-native formats read the original bytes; every other
    // image format reads the server-rendered large thumbnail.
    let original = [
        "a.jpg", "a.jpeg", "a.png", "a.gif", "a.webp", "a.bmp", "a.avif", "a.svg", "a.ico",
        "A.JPG", "A.SVG", "A.WebP", "A.ICO", "a.JpEg",
    ];
    let thumbnail = [
        "a.heic", "a.heif", "a.tif", "a.tiff", "a.dng", "a.cr2", "a.cr3", "a.nef", "a.arw",
        "a.raf", "a.orf", "a.rw2", "a.psd", "a.jxl", "A.HEIC",
    ];

    let h = Harness::new().await;
    let content = Arc::new(CountingMediaContent {
        image_calls: AtomicUsize::new(0),
        large_thumb_calls: AtomicUsize::new(0),
    });
    let service = build_service(&h, content.clone());

    for (idx, (name, expect_thumbnail)) in original
        .iter()
        .map(|name| (*name, false))
        .chain(thumbnail.iter().map(|name| (*name, true)))
        .enumerate()
    {
        let entry_id = format!("e-{idx}");
        let window = format!("viewer-{idx}");
        *h.ports.entries.lock().unwrap() = vec![mypikpak_domain::playback::MediaEntryRef {
            width: None,
            height: None,
            entry_id: EntryId(entry_id.clone()),
            entry_name: name.to_owned(),
            category: mypikpak_domain::playback::MediaCategory::Image,
            parent_id: Some(EntryId("root".into())),
            size_bytes: Some(4096),
            modified_at: None,
        }];
        let before_image = content.image_calls.load(Ordering::SeqCst);
        let before_thumb = content.large_thumb_calls.load(Ordering::SeqCst);
        let opened = service
            .open(&h.session_id, &window, EntryId(entry_id))
            .await
            .unwrap();
        let bytes = service
            .read_image(&opened.key, &h.session_id)
            .await
            .unwrap_or_else(|err| panic!("{name}: {err:?}"));
        assert_eq!(bytes.mime, "image/jpeg", "{name}");
        let image_delta = content.image_calls.load(Ordering::SeqCst) - before_image;
        let thumb_delta = content.large_thumb_calls.load(Ordering::SeqCst) - before_thumb;
        assert_eq!(
            (image_delta, thumb_delta),
            if expect_thumbnail { (0, 1) } else { (1, 0) },
            "{name}: expected thumbnail={expect_thumbnail}"
        );
        service.close_window(&window).await;
    }
}

#[tokio::test]
async fn missing_large_thumbnail_reports_preview_unsupported() {
    struct NoThumbnailContent;

    impl MediaContent for NoThumbnailContent {
        fn image<'a>(
            &'a self,
            _account: &'a str,
            _entry: &'a EntryId,
        ) -> PinFuture<'a, Result<MediaBytes, DomainError>> {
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
            Box::pin(async move { Err(DomainError::PreviewUnsupported) })
        }
    }

    let h = Harness::new().await;
    let service = build_service(&h, Arc::new(NoThumbnailContent));

    // VWR-B05: every server-thumbnail format without a server thumbnail ends in
    // the unsupported code, in either spelling of the extension.
    for (idx, name) in [
        "shoot.heic",
        "photo.heif",
        "scan.tif",
        "scan.tiff",
        "raw.dng",
        "raw.cr2",
        "raw.cr3",
        "raw.nef",
        "raw.arw",
        "raw.raf",
        "raw.orf",
        "raw.rw2",
        "master.psd",
        "pic.jxl",
        "UPPER.HEIC",
        "Upper.TIFF",
        "Master.PSD",
        "PIC.JXL",
    ]
    .into_iter()
    .enumerate()
    {
        *h.ports.entries.lock().unwrap() = vec![mypikpak_domain::playback::MediaEntryRef {
            width: None,
            height: None,
            entry_id: EntryId("raw-1".into()),
            entry_name: name.to_owned(),
            category: mypikpak_domain::playback::MediaCategory::Image,
            parent_id: Some(EntryId("root".into())),
            size_bytes: Some(30_000_000),
            modified_at: None,
        }];
        let window = format!("viewer-nothumb-{idx}");
        let opened = service
            .open(&h.session_id, &window, EntryId("raw-1".into()))
            .await
            .unwrap();
        assert_eq!(
            service.read_image(&opened.key, &h.session_id).await,
            Err(DomainError::PreviewUnsupported),
            "{name} must report the unsupported code when no thumbnail exists"
        );
        service.close_window(&window).await;
    }
}

struct CountingMediaContent {
    image_calls: AtomicUsize,
    large_thumb_calls: AtomicUsize,
    body_size: usize,
}

impl CountingMediaContent {
    fn new(body_size: usize) -> Self {
        Self {
            image_calls: AtomicUsize::new(0),
            large_thumb_calls: AtomicUsize::new(0),
            body_size,
        }
    }

    fn png_bytes(tag: u8, len: usize) -> Vec<u8> {
        let mut bytes = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        bytes.resize(len.max(16), tag);
        bytes
    }
}

impl MediaContent for CountingMediaContent {
    fn image<'a>(
        &'a self,
        _account: &'a str,
        entry: &'a EntryId,
    ) -> PinFuture<'a, Result<MediaBytes, DomainError>> {
        self.image_calls.fetch_add(1, Ordering::SeqCst);
        let tag = entry.0.bytes().last().unwrap_or(1);
        let len = self.body_size;
        Box::pin(async move {
            Ok(MediaBytes {
                bytes: Self::png_bytes(tag, len),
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
                bytes: Self::png_bytes(9, 16),
                mime: "image/png".to_owned(),
            })
        })
    }

    fn large_thumbnail<'a>(
        &'a self,
        _account: &'a str,
        entry: &'a EntryId,
    ) -> PinFuture<'a, Result<MediaBytes, DomainError>> {
        self.large_thumb_calls.fetch_add(1, Ordering::SeqCst);
        let tag = entry.0.bytes().last().unwrap_or(2);
        let len = self.body_size;
        Box::pin(async move {
            Ok(MediaBytes {
                bytes: Self::png_bytes(tag, len),
                mime: "image/png".to_owned(),
            })
        })
    }
}

fn make_image_entry(
    id: &str,
    name: &str,
    modified_at: Option<&str>,
) -> mypikpak_domain::playback::MediaEntryRef {
    mypikpak_domain::playback::MediaEntryRef {
        width: None,
        height: None,
        entry_id: EntryId(id.to_owned()),
        entry_name: name.to_owned(),
        category: mypikpak_domain::playback::MediaCategory::Image,
        parent_id: Some(EntryId("root".into())),
        size_bytes: Some(1024),
        modified_at: modified_at.map(str::to_owned),
    }
}

// PERF-R7 read_image hits byte cache on second read
#[tokio::test]
async fn perf_r7_read_image_hits_byte_cache_on_second_read() {
    assert_eq!(
        mypikpak_core::playback::IMAGE_BYTE_CACHE_MAX_BYTES,
        128 * 1024 * 1024
    );
    let h = Harness::new().await;
    *h.ports.entries.lock().unwrap() = vec![
        make_image_entry("img-1", "a.png", Some("2026-12-01T00:00:00Z")),
        make_image_entry("raw-1", "b.heic", Some("2026-12-01T00:00:00Z")),
    ];
    let content = Arc::new(CountingMediaContent::new(32));
    let service = build_service(&h, content.clone());

    let opened = service
        .open(&h.session_id, "viewer-cache-1", EntryId("img-1".into()))
        .await
        .unwrap();
    service.wait_for_siblings("viewer-cache-1").await;
    let first = service
        .read_image(&opened.key, &h.session_id)
        .await
        .unwrap();
    let second = service
        .read_image(&opened.key, &h.session_id)
        .await
        .unwrap();
    let via_entry = service
        .read_image_entry(&opened.key, &h.session_id, &EntryId("img-1".into()))
        .await
        .unwrap();
    assert_eq!(first, second);
    assert_eq!(first, via_entry);
    assert_eq!(content.image_calls.load(Ordering::SeqCst), 1);

    // HEIC large-thumbnail path is also cached separately by kind.
    let heic_first = service
        .read_image_entry(&opened.key, &h.session_id, &EntryId("raw-1".into()))
        .await
        .unwrap();
    let heic_second = service
        .read_image_entry(&opened.key, &h.session_id, &EntryId("raw-1".into()))
        .await
        .unwrap();
    assert_eq!(heic_first, heic_second);
    assert_eq!(content.large_thumb_calls.load(Ordering::SeqCst), 1);
}

// PERF-R7 byte cache evicts over capacity
#[tokio::test]
async fn perf_r7_byte_cache_evicts_over_capacity() {
    let h = Harness::new().await;
    *h.ports.entries.lock().unwrap() = vec![
        make_image_entry("img-1", "1.png", Some("2026-12-01T00:00:00Z")),
        make_image_entry("img-2", "2.png", Some("2026-12-01T00:00:00Z")),
        make_image_entry("img-3", "3.png", Some("2026-12-01T00:00:00Z")),
    ];
    let content = Arc::new(CountingMediaContent::new(40));
    // Max 2 entries and 80 bytes: 3rd 40-byte image evicts the LRU entry.
    let service = Arc::new(
        Arc::try_unwrap(build_service(&h, content.clone()))
            .unwrap_or_else(|_| unreachable!())
            .with_image_cache_limits(2, 80),
    );

    let opened = service
        .open(&h.session_id, "viewer-evict", EntryId("img-1".into()))
        .await
        .unwrap();
    service.wait_for_siblings("viewer-evict").await;
    // Populate img-1, then img-2.
    service
        .read_image(&opened.key, &h.session_id)
        .await
        .unwrap();
    service
        .read_image_entry(&opened.key, &h.session_id, &EntryId("img-2".into()))
        .await
        .unwrap();
    assert_eq!(content.image_calls.load(Ordering::SeqCst), 2);

    // Touch img-1 so img-2 becomes LRU.
    service
        .read_image(&opened.key, &h.session_id)
        .await
        .unwrap();
    assert_eq!(content.image_calls.load(Ordering::SeqCst), 2);

    // Insert img-3 -> evicts img-2 (LRU), keeps img-1 (MRU) and img-3.
    service
        .read_image_entry(&opened.key, &h.session_id, &EntryId("img-3".into()))
        .await
        .unwrap();
    assert_eq!(content.image_calls.load(Ordering::SeqCst), 3);

    // img-1 is still cached.
    service
        .read_image(&opened.key, &h.session_id)
        .await
        .unwrap();
    assert_eq!(content.image_calls.load(Ordering::SeqCst), 3);

    // img-2 was evicted and must re-fetch.
    service
        .read_image_entry(&opened.key, &h.session_id, &EntryId("img-2".into()))
        .await
        .unwrap();
    assert_eq!(content.image_calls.load(Ordering::SeqCst), 4);
}

// PERF-R7 modifiedAt change invalidates byte cache
#[tokio::test]
async fn perf_r7_modified_at_change_invalidates_byte_cache() {
    let h = Harness::new().await;
    *h.ports.entries.lock().unwrap() = vec![make_image_entry(
        "img-1",
        "1.png",
        Some("2026-12-01T00:00:00Z"),
    )];
    let content = Arc::new(CountingMediaContent::new(32));
    let service = build_service(&h, content.clone());

    let opened = service
        .open(&h.session_id, "viewer-mod-1", EntryId("img-1".into()))
        .await
        .unwrap();
    service
        .read_image(&opened.key, &h.session_id)
        .await
        .unwrap();
    service
        .read_image(&opened.key, &h.session_id)
        .await
        .unwrap();
    assert_eq!(content.image_calls.load(Ordering::SeqCst), 1);
    service.close_window("viewer-mod-1").await;

    // modifiedAt changed -> cache miss.
    *h.ports.entries.lock().unwrap() = vec![make_image_entry(
        "img-1",
        "1.png",
        Some("2026-12-02T00:00:00Z"),
    )];
    let opened2 = service
        .open(&h.session_id, "viewer-mod-2", EntryId("img-1".into()))
        .await
        .unwrap();
    service
        .read_image(&opened2.key, &h.session_id)
        .await
        .unwrap();
    assert_eq!(content.image_calls.load(Ordering::SeqCst), 2);
}

/// PERF-R8: an expired grant refreshes once and retries instead of surfacing
/// a preview-read failure to the viewer.
#[tokio::test]
async fn perf_r8_expired_grant_retries_once_with_fresh_grant() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct ExpiryMedia {
        calls: AtomicUsize,
        always_expired: bool,
    }
    impl MediaContent for ExpiryMedia {
        fn image<'a>(
            &'a self,
            _account: &'a str,
            _entry: &'a EntryId,
        ) -> PinFuture<'a, Result<MediaBytes, DomainError>> {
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
            Box::pin(async move {
                Ok(MediaBytes {
                    bytes: vec![0xFF, 0xD8, 0xFF, 0xE0],
                    mime: "image/jpeg".to_owned(),
                })
            })
        }
        fn image_with_grant<'a>(
            &'a self,
            _account: &'a str,
            _entry: &'a EntryId,
            _grant: Option<&'a mypikpak_domain::playback::StreamGrant>,
        ) -> PinFuture<'a, Result<MediaBytes, DomainError>> {
            let call = self.calls.fetch_add(1, Ordering::SeqCst);
            let expired = self.always_expired || call == 0;
            Box::pin(async move {
                if expired {
                    Err(DomainError::TransferSourceExpired)
                } else {
                    Ok(MediaBytes {
                        bytes: vec![0xFF, 0xD8, 0xFF, 0xE0],
                        mime: "image/jpeg".to_owned(),
                    })
                }
            })
        }
    }

    let h = Harness::new().await;
    let content = Arc::new(ExpiryMedia {
        calls: AtomicUsize::new(0),
        always_expired: false,
    });
    let service = build_service(&h, content.clone());
    *h.ports.entries.lock().unwrap() = vec![make_image_entry("img-r8", "1.png", None)];
    let opened = service
        .open(&h.session_id, "viewer-r8", EntryId("img-r8".into()))
        .await
        .unwrap();
    service
        .read_image(&opened.key, &h.session_id)
        .await
        .unwrap();
    assert_eq!(content.calls.load(Ordering::SeqCst), 2);
    service.close_window("viewer-r8").await;

    let h2 = Harness::new().await;
    let content2 = Arc::new(ExpiryMedia {
        calls: AtomicUsize::new(0),
        always_expired: true,
    });
    let service2 = build_service(&h2, content2.clone());
    *h2.ports.entries.lock().unwrap() = vec![make_image_entry("img-r8b", "1.png", None)];
    let opened2 = service2
        .open(&h2.session_id, "viewer-r8b", EntryId("img-r8b".into()))
        .await
        .unwrap();
    let err = service2
        .read_image(&opened2.key, &h2.session_id)
        .await
        .unwrap_err();
    assert!(matches!(err, DomainError::TransferSourceExpired));
    assert_eq!(content2.calls.load(Ordering::SeqCst), 2);
}

/// VWR-FS-02: a prefetch download that completes after the generation advanced
/// keeps the generation-fence rejection but caches its validated bytes for the
/// same login session, so the fallback read_image hits memory without a second
/// remote download.
#[tokio::test]
async fn read_image_entry_caches_bytes_when_generation_advances_same_session() {
    struct GatedCountingMediaContent {
        image_calls: AtomicUsize,
        entered: Notify,
        release: tokio::sync::Mutex<Option<oneshot::Receiver<()>>>,
    }

    impl MediaContent for GatedCountingMediaContent {
        fn image<'a>(
            &'a self,
            _account: &'a str,
            entry: &'a EntryId,
        ) -> PinFuture<'a, Result<MediaBytes, DomainError>> {
            self.image_calls.fetch_add(1, Ordering::SeqCst);
            let tag = entry.0.bytes().last().unwrap_or(1);
            Box::pin(async move {
                self.entered.notify_one();
                let rx = self.release.lock().await.take();
                if let Some(rx) = rx {
                    let _ = rx.await;
                }
                Ok(MediaBytes {
                    bytes: CountingMediaContent::png_bytes(tag, 32),
                    mime: "image/png".to_owned(),
                })
            })
        }

        fn thumbnail<'a>(
            &'a self,
            _account: &'a str,
            _entry: &'a EntryId,
        ) -> PinFuture<'a, Result<MediaBytes, DomainError>> {
            Box::pin(async {
                Ok(MediaBytes {
                    bytes: CountingMediaContent::png_bytes(9, 16),
                    mime: "image/png".to_owned(),
                })
            })
        }
    }

    let h = Harness::new().await;
    *h.ports.entries.lock().unwrap() = vec![
        make_image_entry("img-1", "1.png", Some("2026-12-01T00:00:00Z")),
        make_image_entry("img-2", "2.png", Some("2026-12-01T00:00:00Z")),
    ];
    let (tx, rx) = oneshot::channel();
    let content = Arc::new(GatedCountingMediaContent {
        image_calls: AtomicUsize::new(0),
        entered: Notify::new(),
        release: tokio::sync::Mutex::new(Some(rx)),
    });
    let service = build_service(&h, content.clone());
    let opened = service
        .open(&h.session_id, "viewer-fast-step", EntryId("img-1".into()))
        .await
        .unwrap();
    service.wait_for_siblings("viewer-fast-step").await;

    let svc = service.clone();
    let key = opened.key.clone();
    let sess = h.session_id.clone();
    let prefetch = tokio::spawn(async move {
        svc.read_image_entry(&key, &sess, &EntryId("img-2".into()))
            .await
    });
    with_timeout("enter gated prefetch", content.entered.notified()).await;

    // Step to img-2 while the gen-1 prefetch download is still in flight.
    let stepped = service
        .control(&opened.key, &h.session_id, PlaybackAction::StepNext)
        .await
        .unwrap();
    assert_eq!(stepped.key.generation, opened.key.generation + 1);
    let _ = tx.send(());
    let prefetch_result = with_timeout("gated prefetch result", prefetch)
        .await
        .unwrap();
    assert_eq!(prefetch_result, Err(DomainError::StaleSession));

    // The fallback read on the new generation hits the byte cache: no second download.
    let bytes = service
        .read_image(&stepped.key, &h.session_id)
        .await
        .unwrap();
    assert_eq!(bytes.bytes, CountingMediaContent::png_bytes(b'2', 32));
    assert_eq!(content.image_calls.load(Ordering::SeqCst), 1);
}

/// COL-3g: the workspace cover read reuses the image-viewer original pipeline
/// (capped at 32 MiB) and falls back to the server SIZE_LARGE rendition when
/// the original fails, is oversized, or cannot be validated.
#[tokio::test]
async fn col3g_cover_image_reuses_original_pipeline_and_falls_back_to_large() {
    use mypikpak_core::playback::WORK_COVER_ORIGINAL_MAX_BYTES;
    use tokio::sync::Mutex as AsyncMutex;

    struct CoverContent {
        image_calls: AtomicUsize,
        large_calls: AtomicUsize,
        original: AsyncMutex<Result<(Vec<u8>, String), DomainError>>,
        large_ok: bool,
    }

    impl CoverContent {
        fn png(fill: u8, len: usize) -> Vec<u8> {
            let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
            bytes.resize(len.max(8), fill);
            bytes
        }
    }

    impl MediaContent for CoverContent {
        fn image<'a>(
            &'a self,
            _account: &'a str,
            _entry: &'a EntryId,
        ) -> PinFuture<'a, Result<MediaBytes, DomainError>> {
            self.image_calls.fetch_add(1, Ordering::SeqCst);
            Box::pin(async move {
                match &*self.original.lock().await {
                    Ok((bytes, mime)) => Ok(MediaBytes {
                        bytes: bytes.clone(),
                        mime: mime.clone(),
                    }),
                    Err(error) => Err(*error),
                }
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

        fn image_capped<'a>(
            &'a self,
            account: &'a str,
            entry: &'a EntryId,
            max_bytes: usize,
        ) -> PinFuture<'a, Result<MediaBytes, DomainError>> {
            // The cap must be the COL-3g constant and the read must go through
            // the same original-image leg the viewer uses.
            assert_eq!(max_bytes, WORK_COVER_ORIGINAL_MAX_BYTES);
            self.image(account, entry)
        }

        fn large_thumbnail<'a>(
            &'a self,
            _account: &'a str,
            _entry: &'a EntryId,
        ) -> PinFuture<'a, Result<MediaBytes, DomainError>> {
            self.large_calls.fetch_add(1, Ordering::SeqCst);
            Box::pin(async move {
                if self.large_ok {
                    Ok(MediaBytes {
                        bytes: vec![0xFF, 0xD8, 0xFF, 0xE0],
                        mime: "image/jpeg".to_owned(),
                    })
                } else {
                    Err(DomainError::PreviewUnsupported)
                }
            })
        }
    }

    let counters = |c: &Arc<CoverContent>| {
        (
            c.image_calls.load(Ordering::SeqCst),
            c.large_calls.load(Ordering::SeqCst),
        )
    };

    // 1. Decodable, size-fit original: no large call; the byte cache serves
    //    the second read (COL-3g-5 revisit).
    let h = Harness::new().await;
    let content = Arc::new(CoverContent {
        image_calls: AtomicUsize::new(0),
        large_calls: AtomicUsize::new(0),
        original: AsyncMutex::new(Ok((
            CoverContent::png(b'1', 3 << 20),
            "image/png".to_owned(),
        ))),
        large_ok: true,
    });
    let service = build_service(&h, content.clone());
    let media = service
        .read_work_cover_image(&h.session_id, &EntryId("cover-1".into()), None)
        .await
        .unwrap();
    assert_eq!(media.mime, "image/png");
    assert_eq!(counters(&content), (1, 0));
    service
        .read_work_cover_image(&h.session_id, &EntryId("cover-1".into()), None)
        .await
        .unwrap();
    assert_eq!(
        counters(&content),
        (1, 0),
        "original is served from the byte cache"
    );

    // 2. Undecodable original (HEIC/RAW class) → SIZE_LARGE.
    let content = Arc::new(CoverContent {
        image_calls: AtomicUsize::new(0),
        large_calls: AtomicUsize::new(0),
        original: AsyncMutex::new(Err(DomainError::SourceUnreadable)),
        large_ok: true,
    });
    let service = build_service(&h, content.clone());
    let media = service
        .read_work_cover_image(&h.session_id, &EntryId("cover-2".into()), None)
        .await
        .unwrap();
    assert_eq!(media.mime, "image/jpeg");
    assert_eq!(counters(&content), (1, 1));

    // 3. Original above the 32 MiB cap → SIZE_LARGE.
    let content = Arc::new(CoverContent {
        image_calls: AtomicUsize::new(0),
        large_calls: AtomicUsize::new(0),
        original: AsyncMutex::new(Ok((
            CoverContent::png(b'3', WORK_COVER_ORIGINAL_MAX_BYTES + 1),
            "image/png".to_owned(),
        ))),
        large_ok: true,
    });
    let service = build_service(&h, content.clone());
    let media = service
        .read_work_cover_image(&h.session_id, &EntryId("cover-3".into()), None)
        .await
        .unwrap();
    assert_eq!(media.mime, "image/jpeg");
    assert_eq!(counters(&content), (1, 1));

    // 4. Both legs fail → the error surfaces so the UI keeps the grid image.
    let content = Arc::new(CoverContent {
        image_calls: AtomicUsize::new(0),
        large_calls: AtomicUsize::new(0),
        original: AsyncMutex::new(Err(DomainError::SourceUnreadable)),
        large_ok: false,
    });
    let service = build_service(&h, content.clone());
    assert!(
        service
            .read_work_cover_image(&h.session_id, &EntryId("cover-4".into()), None)
            .await
            .is_err()
    );
    assert_eq!(counters(&content), (1, 1));
}
