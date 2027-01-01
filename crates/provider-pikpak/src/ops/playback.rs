use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

use mypikpak_core::{
    playback::{
        FilmSource, PlaybackRemote, SiblingSource,
        ports::{MediaDescriptor, PinFuture, ResolvedOpen, SiblingsPage, SoundLink},
    },
    share::TokenSource,
};
use mypikpak_domain::{
    drive::EntryId,
    error::DomainError,
    playback::{MediaCategory, MediaEntryRef, ServerSubtitleMatch, StreamGrant, VariantLabel},
    share::SharedRef,
    time::parse_rfc3339_utc_ms,
};

use crate::{
    auth::{ClockSec, SystemClock},
    ops::{
        client::{Client, filters},
        file_source,
        media_content::ContentGrantResolver,
        shared_files::{SharedFiles, share_detail_files},
        subtitle,
    },
    transport::{ApiTransport, Sleeper, TokioSleeper},
    wire::{FileWire, decode_entry, decode_file, decode_media, links},
};

pub const GRANT_MAP_CAP: usize = crate::transport::tuning::GRANT_MAP_CAP;
pub const STREAM_EXPIRY_MARGIN_SECS: u64 = crate::transport::tuning::STREAM_EXPIRY_MARGIN_SECS;

struct Grant {
    handle: String,
    account: String,
    entry: EntryId,
    variant_id: String,
    link: crate::transport::SecretText,
    expires_at_secs: Option<u64>,
    declared_size: Option<u64>,
}
pub struct PikPakPlayback<T: ApiTransport, S: Sleeper = TokioSleeper> {
    pub(crate) client: Client<T, S>,
    token_source: TokenSource,
    clock: Arc<dyn ClockSec>,
    grants: Mutex<VecDeque<Grant>>,
    shared_files: Arc<SharedFiles>,
}

impl<T: ApiTransport> PikPakPlayback<T, TokioSleeper> {
    pub fn new(transport: T, token_source: TokenSource) -> Self {
        Self {
            client: Client::new(transport),
            token_source,
            clock: Arc::new(SystemClock),
            grants: Mutex::default(),
            shared_files: Arc::new(SharedFiles::new()),
        }
    }
}
impl<T: ApiTransport, S: Sleeper> PikPakPlayback<T, S> {
    pub fn with_sleeper_and_token_source(
        transport: T,
        sleeper: S,
        token_source: TokenSource,
    ) -> Self {
        Self::with_sleeper_token_and_clock(transport, sleeper, token_source, Arc::new(SystemClock))
    }

    pub fn with_sleeper_token_and_clock(
        transport: T,
        sleeper: S,
        token_source: TokenSource,
        clock: Arc<dyn ClockSec>,
    ) -> Self {
        Self {
            client: Client::with_sleeper(transport, sleeper),
            token_source,
            clock,
            grants: Mutex::default(),
            shared_files: Arc::new(SharedFiles::new()),
        }
    }

    pub fn with_shared_files(mut self, shares: Arc<SharedFiles>) -> Self {
        self.shared_files = shares;
        self
    }

    fn is_expiring(&self, expires_at_secs: Option<u64>) -> bool {
        expires_at_secs.is_some_and(|exp| {
            self.clock
                .now_secs()
                .saturating_add(STREAM_EXPIRY_MARGIN_SECS)
                >= exp
        })
    }

    pub fn resolve_grant(
        &self,
        account: &str,
        handle: &StreamGrant,
    ) -> Result<crate::transport::SecretText, DomainError> {
        self.resolve_grant_with_size(account, handle)
            .map(|(link, _)| link)
    }

    pub fn resolve_grant_with_size(
        &self,
        account: &str,
        handle: &StreamGrant,
    ) -> Result<(crate::transport::SecretText, Option<u64>), DomainError> {
        let grants = self.grants.lock().map_err(|_| DomainError::NetworkFailed)?;
        let grant = grants
            .iter()
            .find(|grant| grant.account == account && grant.handle == handle.expose())
            .ok_or(DomainError::SourceUnreadable)?;
        if self.is_expiring(grant.expires_at_secs) {
            return Err(DomainError::TransferSourceExpired);
        }
        Ok((
            crate::transport::SecretText::new(grant.link.expose()),
            grant.declared_size,
        ))
    }

    /// Refreshes the grant through the MED-03 path when it is within 60 s of
    /// its earlier expiry instant; returns the existing handle otherwise.
    pub async fn refresh_if_expired(
        &self,
        account: &str,
        handle: &StreamGrant,
    ) -> Result<StreamGrant, DomainError> {
        let target = {
            let grants = self.grants.lock().map_err(|_| DomainError::NetworkFailed)?;
            let grant = grants
                .iter()
                .find(|grant| grant.account == account && grant.handle == handle.expose())
                .ok_or(DomainError::SourceUnreadable)?;
            if !self.is_expiring(grant.expires_at_secs) {
                return Ok(handle.clone());
            }
            (grant.entry.clone(), grant.variant_id.clone())
        };
        self.refresh_inner(account, &target.0, &target.1).await
    }

    async fn fetch(
        &self,
        entry: &EntryId,
        usage: Option<&str>,
    ) -> Result<serde_json::Value, DomainError> {
        let query = usage
            .map(|value| vec![("usage".into(), value.into())])
            .unwrap_or_default();
        file_source::file_detail(&self.client, &self.shared_files, entry, query).await
    }

    fn decode_file_entry(
        value: &serde_json::Value,
    ) -> Result<(FileWire, mypikpak_domain::drive::DriveEntry), DomainError> {
        let file = decode_file(value).map_err(|_| DomainError::DriveInvalidResponse)?;
        let drive = decode_entry(&file).map_err(|_| DomainError::DriveInvalidResponse)?;
        Ok((file, drive))
    }

    fn metadata_from_decoded(
        entry: &EntryId,
        file: &FileWire,
        drive: &mypikpak_domain::drive::DriveEntry,
    ) -> Result<MediaEntryRef, DomainError> {
        let category = MediaCategory::of_entry(drive.category, &drive.name)
            .ok_or(DomainError::UnsupportedCapability)?;
        let shared = SharedRef::parse(entry);
        let entry_id = if shared.is_some() {
            entry.clone()
        } else {
            drive.id.clone()
        };
        let parent_id = file.parent_id.as_ref().filter(|v| !v.is_empty()).map(|v| {
            shared
                .as_ref()
                .and_then(|s| SharedRef::new(&s.handle, v.as_str()))
                .map(|r| r.entry_id())
                .unwrap_or_else(|| EntryId(v.clone()))
        });
        let item = MediaEntryRef {
            width: drive.width,
            height: drive.height,
            entry_id,
            entry_name: drive.name.clone(),
            category,
            parent_id,
            size_bytes: drive.size_bytes,
            modified_at: drive.modified_at.clone(),
        };
        Ok(item)
    }

    async fn metadata(&self, entry: &EntryId) -> Result<MediaEntryRef, DomainError> {
        let value = self.fetch(entry, None).await?;
        let (file, drive) = Self::decode_file_entry(&value)?;
        Self::metadata_from_decoded(entry, &file, &drive)
    }

    async fn media(
        &self,
        entry: &EntryId,
    ) -> Result<(MediaEntryRef, MediaDescriptor, Vec<crate::wire::MediaLink>), DomainError> {
        let value = self.fetch(entry, Some("ALL")).await?;
        let (file, drive) = Self::decode_file_entry(&value)?;
        let item = Self::metadata_from_decoded(entry, &file, &drive)?;
        let (descriptor, links) = decode_media(&value, drive.category)?;
        Ok((item, descriptor, links))
    }
    fn store_grant(
        &self,
        account: &str,
        entry: &EntryId,
        variant: &str,
        url: &str,
        expires_at_secs: Option<u64>,
        declared_size: Option<u64>,
    ) -> Result<StreamGrant, DomainError> {
        let handle = (self.token_source)()
            .filter(|v| !v.is_empty())
            .ok_or(DomainError::OutcomeUnknown)?;
        let mut grants = self.grants.lock().map_err(|_| DomainError::NetworkFailed)?;
        grants.retain(|grant| !(grant.account == account && grant.entry == *entry));
        if grants.len() == GRANT_MAP_CAP {
            grants.pop_front();
        }
        grants.push_back(Grant {
            handle: handle.clone(),
            account: account.to_owned(),
            entry: entry.clone(),
            variant_id: variant.to_owned(),
            link: crate::transport::SecretText::new(url),
            expires_at_secs,
            declared_size,
        });
        Ok(StreamGrant::new(handle))
    }

    async fn refresh_inner(
        &self,
        account: &str,
        entry: &EntryId,
        variant: &str,
    ) -> Result<StreamGrant, DomainError> {
        let (_, _, links) = self.media(entry).await?;
        let link = links
            .iter()
            .find(|l| l.variant_id == variant && l.selectable)
            .ok_or(DomainError::SourceUnreadable)?;
        self.store_grant(
            account,
            entry,
            variant,
            link.url.expose(),
            link.expires_at_secs,
            None,
        )
    }

    async fn resolve_open_inner(
        &self,
        account: &str,
        entry: &EntryId,
    ) -> Result<Option<ResolvedOpen>, DomainError> {
        let value = self.fetch(entry, Some("ALL")).await?;
        let (file, drive) = Self::decode_file_entry(&value)?;
        let item = Self::metadata_from_decoded(entry, &file, &drive)?;
        match item.category {
            // LC-57: the window shows a card only, so no link is kept for it.
            MediaCategory::NoPreview => Ok(Some(ResolvedOpen {
                entry: item,
                descriptor: MediaDescriptor {
                    duration_ms: 0,
                    variants: Vec::new(),
                },
                initial_grant: None,
            })),
            MediaCategory::Image | MediaCategory::Text => {
                let descriptor = MediaDescriptor {
                    duration_ms: 0,
                    variants: Vec::new(),
                };
                let initial_grant = links::parse_download(&value).ok().and_then(|dl| {
                    let url = dl.link_url?;
                    if !links::is_downloadable(url.expose()) {
                        return None;
                    }
                    let expires_at_secs = parse_rfc3339_utc_ms(dl.expire.as_deref())
                        .map(|ms| (ms.max(0) as u64) / 1_000);
                    self.store_grant(
                        account,
                        entry,
                        "download",
                        url.expose(),
                        expires_at_secs,
                        dl.size,
                    )
                    .ok()
                });
                Ok(Some(ResolvedOpen {
                    entry: item,
                    descriptor,
                    initial_grant,
                }))
            }
            MediaCategory::Video | MediaCategory::Audio => {
                let (descriptor, media_links) = decode_media(&value, drive.category)?;
                let priority = [
                    VariantLabel::Original,
                    VariantLabel::P720,
                    VariantLabel::P480,
                ];
                let chosen = priority.into_iter().find_map(|wanted| {
                    media_links
                        .iter()
                        .find(|l| l.selectable && l.label == wanted)
                });
                let initial_grant = chosen.and_then(|link| {
                    self.store_grant(
                        account,
                        entry,
                        &link.variant_id,
                        link.url.expose(),
                        link.expires_at_secs,
                        None,
                    )
                    .ok()
                });
                Ok(Some(ResolvedOpen {
                    entry: item,
                    descriptor,
                    initial_grant,
                }))
            }
        }
    }
}

impl<T: ApiTransport, S: Sleeper> ContentGrantResolver for PikPakPlayback<T, S> {
    fn resolve_content_grant(
        &self,
        account: &str,
        grant: &StreamGrant,
    ) -> Result<(crate::transport::SecretText, Option<u64>), DomainError> {
        self.resolve_grant_with_size(account, grant)
    }
}

impl<T: ApiTransport, S: Sleeper> PlaybackRemote for PikPakPlayback<T, S> {
    fn sound_link<'a>(
        &'a self,
        _account: &'a str,
        entry: &'a EntryId,
    ) -> PinFuture<'a, Result<SoundLink, DomainError>> {
        Box::pin(async move {
            let (_, _, links) = self.media(entry).await?;
            let link = [
                VariantLabel::P480,
                VariantLabel::P720,
                VariantLabel::Original,
            ]
            .into_iter()
            .find_map(|label| {
                links
                    .iter()
                    .find(|link| link.selectable && link.label == label)
            })
            .ok_or(DomainError::SourceUnreadable)?;
            Ok(SoundLink {
                url: link.url.expose().to_owned(),
                expires_at_secs: link.expires_at_secs,
            })
        })
    }

    fn resolve<'a>(
        &'a self,
        _account: &'a str,
        entry: &'a EntryId,
    ) -> PinFuture<'a, Result<MediaDescriptor, DomainError>> {
        Box::pin(async move {
            let (_, descriptor, _) = self.media(entry).await?;
            Ok(descriptor)
        })
    }
    fn resolve_open<'a>(
        &'a self,
        account: &'a str,
        entry: &'a EntryId,
    ) -> PinFuture<'a, Result<Option<ResolvedOpen>, DomainError>> {
        Box::pin(async move { self.resolve_open_inner(account, entry).await })
    }
    fn refresh<'a>(
        &'a self,
        account: &'a str,
        entry: &'a EntryId,
        variant_id: &'a str,
    ) -> PinFuture<'a, Result<StreamGrant, DomainError>> {
        Box::pin(async move { self.refresh_inner(account, entry, variant_id).await })
    }
    fn content_id<'a>(
        &'a self,
        _account: &'a str,
        entry: &'a EntryId,
    ) -> PinFuture<'a, Result<String, DomainError>> {
        Box::pin(async move {
            let value = self.fetch(entry, None).await?;
            // A file without a content hash has nothing to match against.
            links::content_id(&value).ok_or(DomainError::SubtitleUnavailable)
        })
    }
    fn server_subtitles<'a>(
        &'a self,
        _account: &'a str,
        gcid: &'a str,
        name: &'a str,
        duration_ms: u64,
    ) -> PinFuture<'a, Result<Vec<ServerSubtitleMatch>, DomainError>> {
        Box::pin(subtitle::query(&self.client, gcid, name, duration_ms))
    }
}

impl<T: ApiTransport, S: Sleeper> FilmSource for PikPakPlayback<T, S> {
    fn entry<'a>(
        &'a self,
        _account: &'a str,
        entry: &'a EntryId,
    ) -> PinFuture<'a, Result<MediaEntryRef, DomainError>> {
        Box::pin(async move { self.metadata(entry).await })
    }
    fn siblings<'a>(
        &'a self,
        _account: &'a str,
        parent: Option<&'a EntryId>,
        category: MediaCategory,
        cursor: Option<&'a str>,
    ) -> PinFuture<'a, Result<SiblingsPage, DomainError>> {
        Box::pin(async move {
            let (files, next, shared_handle) =
                if let Some(shared) = parent.and_then(SharedRef::parse) {
                    let target = self
                        .shared_files
                        .lookup(&shared.handle)
                        .ok_or(DomainError::ShareNotFound)?;
                    let (files, _, next) =
                        share_detail_files(&self.client, &target, &shared.file_id, cursor).await?;
                    (files, next, Some(shared.handle))
                } else {
                    let parent_id = parent.map_or("", |id| id.0.as_str());
                    let (files, next, _) = self
                        .client
                        .list_files(parent_id, 100, filters(Some(false), None, None)?, cursor)
                        .await?;
                    (files, next, None)
                };
            if cursor.is_some_and(|cursor| next.as_deref() == Some(cursor)) {
                return Err(DomainError::DriveInvalidResponse);
            }
            let wanted = category;
            let items = files
                .iter()
                .filter_map(|file| {
                    let entry = decode_entry(file).ok()?;
                    (Some(wanted) == MediaCategory::of_entry(entry.category, &entry.name)).then(
                        || {
                            let entry_id = shared_handle
                                .as_deref()
                                .and_then(|handle| SharedRef::new(handle, entry.id.0.as_str()))
                                .map(|r| r.entry_id())
                                .unwrap_or(entry.id);
                            let parent_id =
                                file.parent_id.clone().filter(|v| !v.is_empty()).map(|v| {
                                    shared_handle
                                        .as_deref()
                                        .and_then(|handle| SharedRef::new(handle, v.as_str()))
                                        .map(|r| r.entry_id())
                                        .unwrap_or_else(|| EntryId(v))
                                });
                            MediaEntryRef {
                                width: entry.width,
                                height: entry.height,
                                entry_id,
                                entry_name: entry.name,
                                category: wanted,
                                parent_id,
                                size_bytes: entry.size_bytes,
                                modified_at: entry.modified_at,
                            }
                        },
                    )
                })
                .collect();
            Ok(SiblingsPage {
                items,
                next_cursor: next,
            })
        })
    }
}

impl<T: ApiTransport, S: Sleeper> SiblingSource for PikPakPlayback<T, S> {
    fn siblings_page<'a>(
        &'a self,
        account: &'a str,
        parent: Option<&'a EntryId>,
        category: MediaCategory,
        cursor: Option<&'a str>,
    ) -> PinFuture<'a, Result<SiblingsPage, DomainError>> {
        FilmSource::siblings(self, account, parent, category, cursor)
    }
}
