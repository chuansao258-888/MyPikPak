#![cfg(windows)]

use std::path::PathBuf;

use mypikpak_core::playback::{
    DefaultAppOpener, FilmSource, HostActionSink, MediaDescriptor, PinFuture, PlaybackClock,
    PlaybackRemote, SiblingsPage,
};
use mypikpak_desktop::platform::mpv::{GrantResolver, SecretText};
use mypikpak_domain::error::DomainError;
use mypikpak_domain::playback::{
    EntryId, MediaCategory, MediaEntryRef, MediaVariant, SessionKey, StreamGrant, VariantLabel,
    ViewerHostAction,
};

pub struct SmokeResolver;
impl GrantResolver for SmokeResolver {
    fn resolve(&self, _account: &str, grant: &StreamGrant) -> Result<SecretText, DomainError> {
        Ok(SecretText::new(grant.expose().to_string()))
    }
}

pub struct SmokeRemote {
    pub samples: PathBuf,
    pub missing: PathBuf,
    pub corrupt: PathBuf,
}

impl PlaybackRemote for SmokeRemote {
    fn sound_link<'a>(
        &'a self,
        _account: &'a str,
        _entry: &'a mypikpak_domain::playback::EntryId,
    ) -> mypikpak_core::playback::PinFuture<
        'a,
        Result<mypikpak_core::playback::SoundLink, mypikpak_domain::error::DomainError>,
    > {
        Box::pin(async { Err(mypikpak_domain::error::DomainError::UnsupportedCapability) })
    }

    fn resolve<'a>(
        &'a self,
        _: &'a str,
        _: &'a EntryId,
    ) -> PinFuture<'a, Result<MediaDescriptor, DomainError>> {
        Box::pin(async move {
            Ok(MediaDescriptor {
                duration_ms: 15_000,
                variants: vec![
                    MediaVariant {
                        variant_id: "primary".into(),
                        label: VariantLabel::Original,
                        selectable: true,
                    },
                    MediaVariant {
                        variant_id: "second".into(),
                        label: VariantLabel::P720,
                        selectable: true,
                    },
                    MediaVariant {
                        variant_id: "missing".into(),
                        label: VariantLabel::P480,
                        selectable: true,
                    },
                    MediaVariant {
                        variant_id: "corrupt".into(),
                        label: VariantLabel::P480,
                        selectable: true,
                    },
                ],
            })
        })
    }

    fn refresh<'a>(
        &'a self,
        _: &'a str,
        e: &'a EntryId,
        v: &'a str,
    ) -> PinFuture<'a, Result<StreamGrant, DomainError>> {
        let p = match v {
            "missing" => self.missing.clone(),
            "corrupt" => self.corrupt.clone(),
            _ => self.samples.join(if e.0 == "e2" {
                "h264_1080p60_tracks.mkv"
            } else {
                "h264_1080p60.mp4"
            }),
        };
        Box::pin(async move { Ok(StreamGrant::new(p.to_string_lossy().into_owned())) })
    }
}

pub struct SmokeFilms;
impl FilmSource for SmokeFilms {
    fn entry<'a>(
        &'a self,
        _: &'a str,
        id: &'a EntryId,
    ) -> PinFuture<'a, Result<MediaEntryRef, DomainError>> {
        let id = id.clone();
        let name = if id.0 == "e2" {
            "h264_1080p60_tracks.mkv"
        } else {
            "h264_1080p60.mp4"
        };
        Box::pin(async move {
            Ok(MediaEntryRef {
                width: None,
                height: None,
                entry_id: id,
                entry_name: name.into(),
                category: MediaCategory::Video,
                parent_id: None,
                size_bytes: None,
                modified_at: None,
            })
        })
    }
    fn siblings<'a>(
        &'a self,
        _: &'a str,
        _: Option<&'a EntryId>,
        _: MediaCategory,
        _: Option<&'a str>,
    ) -> PinFuture<'a, Result<SiblingsPage, DomainError>> {
        let make = |id: &str, name: &str| MediaEntryRef {
            width: None,
            height: None,
            entry_id: EntryId(id.into()),
            entry_name: name.into(),
            category: MediaCategory::Video,
            parent_id: None,
            size_bytes: None,
            modified_at: None,
        };
        Box::pin(async move {
            Ok(SiblingsPage {
                items: vec![
                    make("e1", "h264_1080p60.mp4"),
                    make("e2", "h264_1080p60_tracks.mkv"),
                ],
                next_cursor: None,
            })
        })
    }
}

pub struct SmokeHost;
impl HostActionSink for SmokeHost {
    fn request<'a>(
        &'a self,
        _: &'a ViewerHostAction,
        _: &'a MediaEntryRef,
        _: &'a SessionKey,
    ) -> PinFuture<'a, Result<bool, DomainError>> {
        Box::pin(async move { Ok(true) })
    }
}

pub struct SmokeOpener;
impl DefaultAppOpener for SmokeOpener {
    fn open<'a>(&'a self, _: &'a EntryId) -> PinFuture<'a, Result<(), DomainError>> {
        Box::pin(async move { Ok(()) })
    }
}

pub struct RealClock;
impl PlaybackClock for RealClock {
    fn now_ms(&self) -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0)
    }
}
