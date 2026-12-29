use std::sync::Arc;

use mypikpak_core::{
    playback::ports::{MediaBytes, MediaContent},
    search::SearchIndexStore,
    settings::{SettingsFuture, WallpaperImage, WallpaperSource},
};
use mypikpak_domain::{drive::EntryId, error::DomainError};

use super::indexed_image::{IndexedImageLookup, ensure_media_fits, lookup_indexed_image_row};

const UNINDEXED_DISPLAY_NAME: &str = "云盘图片";

pub(crate) struct DesktopWallpaperSource {
    store: Arc<dyn SearchIndexStore>,
    content: Arc<dyn MediaContent>,
}

impl DesktopWallpaperSource {
    pub(crate) fn new(store: Arc<dyn SearchIndexStore>, content: Arc<dyn MediaContent>) -> Self {
        Self { store, content }
    }

    async fn read_once(
        &self,
        account: &str,
        entry: &EntryId,
        max_bytes: usize,
        large: bool,
    ) -> Result<MediaBytes, DomainError> {
        if large {
            self.content.large_thumbnail(account, entry).await
        } else {
            self.content.image_capped(account, entry, max_bytes).await
        }
    }

    async fn read_rendition(
        &self,
        account: &str,
        entry: &EntryId,
        max_bytes: usize,
        large: bool,
    ) -> Result<MediaBytes, DomainError> {
        let first = self.read_once(account, entry, max_bytes, large).await;
        if matches!(first, Err(DomainError::TransferSourceExpired)) {
            self.read_once(account, entry, max_bytes, large).await
        } else {
            first
        }
    }
}

impl WallpaperSource for DesktopWallpaperSource {
    // reuse-ignore: WallpaperSource trait impl; shares indexed_image_row and ensure_media_fits
    fn image<'a>(
        &'a self,
        account: &'a str,
        entry_id: &'a str,
        max_bytes: usize,
    ) -> SettingsFuture<'a, WallpaperImage> {
        Box::pin(async move {
            if max_bytes == 0 {
                return Err(DomainError::InvalidInput);
            }
            let entry = EntryId(entry_id.to_owned());
            let (media, display_name) = match lookup_indexed_image_row(&self.store, account, &entry)
                .await?
            {
                IndexedImageLookup::NotFound => {
                    let media = self
                        .read_rendition(account, &entry, max_bytes, true)
                        .await?;
                    (media, UNINDEXED_DISPLAY_NAME.to_owned())
                }
                IndexedImageLookup::NotImage => return Err(DomainError::SourceUnreadable),
                IndexedImageLookup::Image(row) => {
                    let original_supported = supports_original(&row.display_name);
                    let original_fits = row.size_bytes.is_none_or(|size| size <= max_bytes as u64);
                    let media = if original_supported && original_fits {
                        match self.read_rendition(account, &entry, max_bytes, false).await {
                            Ok(media) if ensure_media_fits(&media, max_bytes).is_ok() => media,
                            Ok(_) | Err(DomainError::SourceUnreadable) => {
                                self.read_rendition(account, &entry, max_bytes, true)
                                    .await?
                            }
                            Err(error) => return Err(error),
                        }
                    } else {
                        self.read_rendition(account, &entry, max_bytes, true)
                            .await?
                    };
                    (media, row.display_name)
                }
            };
            ensure_media_fits(&media, max_bytes)?;
            Ok(WallpaperImage {
                bytes: media.bytes,
                display_name,
            })
        })
    }
}

// reuse-ignore: wallpaper supports only jpg/jpeg/png/webp originals, narrower than media viewer
fn supports_original(display_name: &str) -> bool {
    let Some((_, ext)) = display_name.rsplit_once('.') else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "jpg" | "jpeg" | "png" | "webp"
    )
}

#[cfg(test)]
mod tests {
    use std::{sync::Arc, time::Duration};

    use mypikpak_core::{playback::ports::MediaBytes, settings::WallpaperSource};
    use mypikpak_domain::{drive::EntryCategory, error::DomainError};

    use super::{
        super::indexed_image::test_support::{ScriptedMediaContent, indexed_entry, seed_index},
        DesktopWallpaperSource,
    };

    const ACCOUNT: &str = "synthetic-lc112";
    const SETTLE: Duration = Duration::from_secs(10);

    #[tokio::test]
    async fn lc112_a_large_or_foreign_format_uses_the_large_rendition() {
        let (_dir, store) = seed_index(
            ACCOUNT,
            "lc112.sqlite",
            &[
                indexed_entry("small-jpg", "photo.jpg", EntryCategory::Image, 512),
                indexed_entry("huge-jpg", "huge.jpg", EntryCategory::Image, 4096),
                indexed_entry("heic-img", "shot.heic", EntryCategory::Image, 512),
                indexed_entry("gif-img", "anim.gif", EntryCategory::Image, 512),
            ],
            0,
        );
        let content = Arc::new(ScriptedMediaContent::default());
        let source = DesktopWallpaperSource::new(store, content.clone());

        let small = tokio::time::timeout(SETTLE, source.image(ACCOUNT, "small-jpg", 1024))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(small.display_name, "photo.jpg");
        assert_eq!(small.bytes, vec![0xFF, 0xD8, 0xFF, 0xE0]);

        for id in ["huge-jpg", "heic-img", "gif-img"] {
            let img = tokio::time::timeout(SETTLE, source.image(ACCOUNT, id, 1024))
                .await
                .unwrap()
                .unwrap();
            assert_eq!(img.bytes, vec![0xFF, 0xD8, 0xFF, 0xE1], "{id}");
        }

        assert_eq!(
            content.original_calls.lock().unwrap().as_slice(),
            ["small-jpg"]
        );
        assert_eq!(
            content.large_calls.lock().unwrap().as_slice(),
            ["huge-jpg", "heic-img", "gif-img"]
        );
    }

    #[tokio::test]
    async fn lc112_an_expired_link_is_asked_for_once_more() {
        let (_dir, store) = seed_index(
            ACCOUNT,
            "lc112.sqlite",
            &[
                indexed_entry("orig-retry", "retry.jpg", EntryCategory::Image, 256),
                indexed_entry("orig-fail", "fail.jpg", EntryCategory::Image, 256),
                indexed_entry("heic-retry", "retry.heic", EntryCategory::Image, 256),
            ],
            0,
        );
        let content = Arc::new(ScriptedMediaContent::default());
        content.original_replies.lock().unwrap().extend([
            Err(DomainError::TransferSourceExpired),
            Ok(MediaBytes {
                bytes: vec![0xFF, 0xD8, 0xFF, 0xAA],
                mime: "image/jpeg".to_owned(),
            }),
            Err(DomainError::TransferSourceExpired),
            Err(DomainError::TransferSourceExpired),
        ]);
        content.large_replies.lock().unwrap().extend([
            Err(DomainError::TransferSourceExpired),
            Ok(MediaBytes {
                bytes: vec![0xFF, 0xD8, 0xFF, 0xBB],
                mime: "image/jpeg".to_owned(),
            }),
        ]);
        let source = DesktopWallpaperSource::new(store, content.clone());

        let retried = tokio::time::timeout(SETTLE, source.image(ACCOUNT, "orig-retry", 1024))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(retried.bytes, vec![0xFF, 0xD8, 0xFF, 0xAA]);

        let failed = tokio::time::timeout(SETTLE, source.image(ACCOUNT, "orig-fail", 1024))
            .await
            .unwrap();
        assert_eq!(failed.unwrap_err(), DomainError::TransferSourceExpired);

        let heic = tokio::time::timeout(SETTLE, source.image(ACCOUNT, "heic-retry", 1024))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(heic.bytes, vec![0xFF, 0xD8, 0xFF, 0xBB]);

        assert_eq!(
            content.original_calls.lock().unwrap().as_slice(),
            ["orig-retry", "orig-retry", "orig-fail", "orig-fail"]
        );
        assert_eq!(
            content.large_calls.lock().unwrap().as_slice(),
            ["heic-retry", "heic-retry"]
        );
    }

    #[tokio::test]
    async fn lc112_a_picture_without_a_row_uses_the_large_rendition() {
        let (_dir, store) = seed_index(
            ACCOUNT,
            "lc112.sqlite",
            &[indexed_entry("clip", "clip.mp4", EntryCategory::Video, 512)],
            0,
        );
        let content = Arc::new(ScriptedMediaContent::default());
        let source = DesktopWallpaperSource::new(store, content.clone());

        let missing = tokio::time::timeout(SETTLE, source.image(ACCOUNT, "not-indexed-yet", 1024))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(missing.display_name, "云盘图片");
        assert_eq!(missing.bytes, vec![0xFF, 0xD8, 0xFF, 0xE1]);

        let video = tokio::time::timeout(SETTLE, source.image(ACCOUNT, "clip", 1024))
            .await
            .unwrap();
        assert_eq!(video.unwrap_err(), DomainError::SourceUnreadable);

        assert!(content.original_calls.lock().unwrap().is_empty());
        assert_eq!(
            content.large_calls.lock().unwrap().as_slice(),
            ["not-indexed-yet"]
        );
    }
}
