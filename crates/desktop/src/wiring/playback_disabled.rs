use mypikpak_core::playback::{
    DefaultAppOpener, FilmSource, MediaDescriptor, MediaSessionController, MediaStart, PinFuture,
    PlaybackClock, PlaybackRemote, SiblingsPage, SubtitleSource,
};
use mypikpak_domain::{
    error::DomainError,
    playback::{EntryId, MediaCategory, PlaybackRate, SessionKey, StreamGrant, TrackKind},
};

#[derive(Default)]
pub(super) struct WallPlaybackClock;

impl PlaybackClock for WallPlaybackClock {
    fn now_ms(&self) -> i64 {
        super::wall_clock_now_ms()
    }
}

pub(super) struct DisabledPlaybackPort;

impl PlaybackRemote for DisabledPlaybackPort {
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
        _account: &'a str,
        _entry: &'a EntryId,
    ) -> PinFuture<'a, Result<MediaDescriptor, DomainError>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    fn refresh<'a>(
        &'a self,
        _account: &'a str,
        _entry: &'a EntryId,
        _variant_id: &'a str,
    ) -> PinFuture<'a, Result<StreamGrant, DomainError>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
}

impl FilmSource for DisabledPlaybackPort {
    fn entry<'a>(
        &'a self,
        _account: &'a str,
        _entry: &'a EntryId,
    ) -> PinFuture<'a, Result<mypikpak_domain::playback::MediaEntryRef, DomainError>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    fn siblings<'a>(
        &'a self,
        _account: &'a str,
        _parent: Option<&'a EntryId>,
        _category: MediaCategory,
        _cursor: Option<&'a str>,
    ) -> PinFuture<'a, Result<SiblingsPage, DomainError>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
}

impl MediaSessionController for DisabledPlaybackPort {
    fn start<'a>(
        &'a self,
        _key: &'a SessionKey,
        _start: MediaStart,
    ) -> PinFuture<'a, Result<(), DomainError>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
    fn play<'a>(&'a self, _key: &'a SessionKey) -> PinFuture<'a, Result<(), DomainError>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
    fn pause<'a>(&'a self, _key: &'a SessionKey) -> PinFuture<'a, Result<(), DomainError>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
    fn seek<'a>(
        &'a self,
        _key: &'a SessionKey,
        _position_ms: u64,
    ) -> PinFuture<'a, Result<(), DomainError>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
    fn set_rate<'a>(
        &'a self,
        _key: &'a SessionKey,
        _rate: PlaybackRate,
    ) -> PinFuture<'a, Result<(), DomainError>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
    fn set_volume<'a>(
        &'a self,
        _key: &'a SessionKey,
        _volume: u8,
        _muted: bool,
    ) -> PinFuture<'a, Result<(), DomainError>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
    fn select_track<'a>(
        &'a self,
        _key: &'a SessionKey,
        _kind: TrackKind,
        _track_id: Option<&'a str>,
    ) -> PinFuture<'a, Result<(), DomainError>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
    fn load_subtitle<'a>(
        &'a self,
        _key: &'a SessionKey,
        _source: SubtitleSource,
    ) -> PinFuture<'a, Result<(), DomainError>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
    fn switch_variant<'a>(
        &'a self,
        _key: &'a SessionKey,
        _start: MediaStart,
    ) -> PinFuture<'a, Result<(), DomainError>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
    fn release_once<'a>(&'a self, _key: &'a SessionKey) -> PinFuture<'a, Result<(), DomainError>> {
        Box::pin(async { Ok(()) })
    }
}

#[derive(Default)]
pub(super) struct LocalDefaultAppOpener;

impl DefaultAppOpener for LocalDefaultAppOpener {
    fn open<'a>(&'a self, _entry: &'a EntryId) -> PinFuture<'a, Result<(), DomainError>> {
        Box::pin(async { Err(DomainError::NoDefaultApp) })
    }
}
