use std::{future::Future, pin::Pin};

use mypikpak_domain::{
    error::DomainError,
    playback::{MediaCategory, MediaEntryRef, SessionKey, StreamGrant},
};
use tokio::time::Sleep;

use super::{
    MediaDescriptor, MediaStart, PlaybackService, descriptor_cache::CachedOpen,
    open::select_initial_variant, session::SessionRecord,
};

pub(super) struct ReopenContext<'a> {
    pub(super) key: &'a SessionKey,
    pub(super) expected_session_id: &'a str,
    pub(super) account: &'a str,
    pub(super) epoch: u64,
}

pub(super) struct ReopenMedia {
    pub(super) descriptor: MediaDescriptor,
    pub(super) variant: Option<String>,
    pub(super) start: Option<MediaStart>,
    pub(super) cached_grant: Option<StreamGrant>,
}

pub(super) async fn before_deadline<T>(
    deadline: Pin<&mut Sleep>,
    step: impl Future<Output = T>,
) -> Result<T, DomainError> {
    tokio::select! {
        biased;
        _ = deadline => Err(DomainError::PlaybackOpenTimeout),
        result = step => Ok(result),
    }
}

pub(super) fn provisional_start_error(error: &DomainError) -> bool {
    matches!(
        error,
        DomainError::TransferSourceExpired | DomainError::SourceUnreadable
    )
}

impl PlaybackService {
    pub(super) fn check_reopen_owner(
        &self,
        record: &SessionRecord,
        ctx: &ReopenContext<'_>,
    ) -> Result<(), DomainError> {
        self.session.with_committed_account(
            ctx.expected_session_id,
            Some(ctx.epoch),
            |_, committed| {
                if committed == ctx.account {
                    Ok(())
                } else {
                    Err(DomainError::SessionChanged)
                }
            },
        )?;
        if !record.holds(ctx.key) || record.account != ctx.account {
            return Err(DomainError::StaleSession);
        }
        Ok(())
    }

    pub(super) async fn resolve_reopen(
        &self,
        ctx: &ReopenContext<'_>,
        record: &SessionRecord,
        entry: &MediaEntryRef,
        cached: Option<CachedOpen>,
        resume_from_ms: Option<u64>,
        deadline: Pin<&mut Sleep>,
    ) -> Result<ReopenMedia, DomainError> {
        before_deadline(deadline, async {
            let (descriptor, grant, source) = if let Some(cached) = cached {
                (cached.descriptor, cached.initial_grant, "cache")
            } else {
                let (descriptor, grant) = self.resolve_reopen_network(ctx.account, entry).await?;
                (descriptor, grant, "network")
            };
            self.diag
                .switch_resolve_done(&ctx.key.window_label.0, source);
            let variant = select_initial_variant(entry.category, &descriptor.variants)?;
            let Some(variant_id) = variant else {
                return Ok(ReopenMedia {
                    descriptor,
                    variant,
                    start: None,
                    cached_grant: grant,
                });
            };
            self.check_reopen_owner(record, ctx)?;
            let previous = record.current_state();
            let (volume, muted) = self.volume_preference.get();
            let grant = match grant {
                Some(grant) => grant,
                None => {
                    self.remote
                        .refresh(ctx.account, &entry.entry_id, &variant_id)
                        .await?
                }
            };
            let start = MediaStart {
                account: ctx.account.to_owned(),
                grant,
                variant_id: variant_id.clone(),
                position_ms: resume_from_ms.unwrap_or(0),
                rate: previous.rate,
                volume,
                muted,
                paused: false,
                audio_track: None,
                subtitle: None,
            };
            Ok(ReopenMedia {
                descriptor,
                variant: Some(variant_id),
                start: Some(start),
                cached_grant: None,
            })
        })
        .await?
    }

    async fn resolve_reopen_network(
        &self,
        account: &str,
        entry: &MediaEntryRef,
    ) -> Result<(MediaDescriptor, Option<StreamGrant>), DomainError> {
        if let Some(resolved) = self.remote.resolve_open(account, &entry.entry_id).await? {
            return Ok((resolved.descriptor, resolved.initial_grant));
        }
        let descriptor = if matches!(
            entry.category,
            MediaCategory::Text | MediaCategory::NoPreview
        ) {
            MediaDescriptor {
                duration_ms: 0,
                variants: Vec::new(),
            }
        } else {
            self.remote.resolve(account, &entry.entry_id).await?
        };
        Ok((descriptor, None))
    }
}
