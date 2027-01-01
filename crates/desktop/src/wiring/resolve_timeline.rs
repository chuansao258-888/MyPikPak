//! M8-R98 step 1: `resolve_done` seam around the core resolve calls.
//!
//! Core owns no clock reads, so the desktop side wraps the injected
//! `PlaybackRemote` in a debug build and marks the moment `resolve_open` /
//! `resolve` returns. A release build hands back the untouched port.

#[cfg(debug_assertions)]
mod enabled {
    use std::sync::Arc;

    use mypikpak_core::playback::{MediaDescriptor, PinFuture, PlaybackRemote, ResolvedOpen};
    use mypikpak_domain::{
        error::DomainError,
        playback::{EntryId, ServerSubtitleMatch, StreamGrant},
    };

    use crate::platform::diag::{PlaybackTimelineOnce, playback_timeline_mark_once};

    pub struct ResolveTimeline(Arc<dyn PlaybackRemote>);

    impl PlaybackRemote for ResolveTimeline {
        fn sound_link<'a>(
            &'a self,
            account: &'a str,
            entry: &'a mypikpak_domain::playback::EntryId,
        ) -> mypikpak_core::playback::PinFuture<
            'a,
            Result<mypikpak_core::playback::SoundLink, mypikpak_domain::error::DomainError>,
        > {
            self.0.sound_link(account, entry)
        }

        fn resolve<'a>(
            &'a self,
            account: &'a str,
            entry: &'a EntryId,
        ) -> PinFuture<'a, Result<MediaDescriptor, DomainError>> {
            let inner = self.0.resolve(account, entry);
            Box::pin(async move {
                let resolved = inner.await;
                playback_timeline_mark_once(PlaybackTimelineOnce::ResolveDone);
                resolved
            })
        }

        fn resolve_open<'a>(
            &'a self,
            account: &'a str,
            entry: &'a EntryId,
        ) -> PinFuture<'a, Result<Option<ResolvedOpen>, DomainError>> {
            let inner = self.0.resolve_open(account, entry);
            Box::pin(async move {
                let resolved = inner.await;
                playback_timeline_mark_once(PlaybackTimelineOnce::ResolveDone);
                resolved
            })
        }

        fn refresh<'a>(
            &'a self,
            account: &'a str,
            entry: &'a EntryId,
            variant_id: &'a str,
        ) -> PinFuture<'a, Result<StreamGrant, DomainError>> {
            self.0.refresh(account, entry, variant_id)
        }

        fn invalidate_grant<'a>(
            &'a self,
            account: &'a str,
            entry: &'a EntryId,
            variant_id: &'a str,
        ) -> PinFuture<'a, ()> {
            self.0.invalidate_grant(account, entry, variant_id)
        }

        fn content_id<'a>(
            &'a self,
            account: &'a str,
            entry: &'a EntryId,
        ) -> PinFuture<'a, Result<String, DomainError>> {
            self.0.content_id(account, entry)
        }

        fn server_subtitles<'a>(
            &'a self,
            account: &'a str,
            gcid: &'a str,
            name: &'a str,
            duration_ms: u64,
        ) -> PinFuture<'a, Result<Vec<ServerSubtitleMatch>, DomainError>> {
            self.0.server_subtitles(account, gcid, name, duration_ms)
        }
    }

    pub fn wrap(remote: Arc<dyn PlaybackRemote>) -> Arc<dyn PlaybackRemote> {
        Arc::new(ResolveTimeline(remote))
    }
}

#[cfg(debug_assertions)]
pub(super) use enabled::wrap;

#[cfg(not(debug_assertions))]
pub(super) fn wrap(
    remote: std::sync::Arc<dyn mypikpak_core::playback::PlaybackRemote>,
) -> std::sync::Arc<dyn mypikpak_core::playback::PlaybackRemote> {
    remote
}
