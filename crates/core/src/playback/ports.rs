use mypikpak_domain::{
    error::DomainError,
    playback::{
        EntryId, FilmQueue, HistoryClearScope, HistoryEntry, HistoryFilter, HistoryWriteVerdict,
        MediaCategory, MediaEntryRef, MediaVariant, PlaybackState, SessionKey, StreamGrant,
        ViewerHostAction,
    },
};
use std::{future::Future, pin::Pin};

pub type PinFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayHistoryStoreError {
    Failed,
}

pub trait PlayHistoryStore: Send + Sync {
    fn epoch(&self, account: &str) -> Result<u64, PlayHistoryStoreError>;
    fn upsert(
        &self,
        account: &str,
        entry: &HistoryEntry,
        session_epoch: u64,
    ) -> Result<HistoryWriteVerdict, PlayHistoryStoreError>;
    fn list(
        &self,
        account: &str,
        filter: HistoryFilter,
    ) -> Result<Vec<HistoryEntry>, PlayHistoryStoreError>;
    fn mark_unavailable(&self, account: &str, entry_id: &str) -> Result<(), PlayHistoryStoreError>;
    fn mark_available(&self, account: &str, entry_id: &str) -> Result<(), PlayHistoryStoreError>;
    fn clear(
        &self,
        account: &str,
        scope: &HistoryClearScope,
    ) -> Result<(u64, u64), PlayHistoryStoreError>;
}

pub trait PlaybackClock: Send + Sync {
    fn now_ms(&self) -> i64;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MediaDescriptor {
    pub duration_ms: u64,
    pub variants: Vec<MediaVariant>,
}

pub trait PlaybackRemote: Send + Sync {
    fn resolve<'a>(
        &'a self,
        account: &'a str,
        entry: &'a EntryId,
    ) -> PinFuture<'a, Result<MediaDescriptor, DomainError>>;
    fn refresh<'a>(
        &'a self,
        account: &'a str,
        entry: &'a EntryId,
        variant_id: &'a str,
    ) -> PinFuture<'a, Result<StreamGrant, DomainError>>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SiblingsPage {
    pub items: Vec<MediaEntryRef>,
    pub next_cursor: Option<String>,
}

pub trait FilmSource: Send + Sync {
    fn entry<'a>(
        &'a self,
        account: &'a str,
        entry: &'a EntryId,
    ) -> PinFuture<'a, Result<MediaEntryRef, DomainError>>;
    fn siblings<'a>(
        &'a self,
        account: &'a str,
        parent: Option<&'a EntryId>,
        category: MediaCategory,
        cursor: Option<&'a str>,
    ) -> PinFuture<'a, Result<SiblingsPage, DomainError>>;
}

pub trait MediaSessionController: Send + Sync {
    fn start<'a>(&'a self, key: &'a SessionKey) -> PinFuture<'a, Result<(), DomainError>>;
    fn play<'a>(&'a self, key: &'a SessionKey) -> PinFuture<'a, Result<(), DomainError>>;
    fn pause<'a>(&'a self, key: &'a SessionKey) -> PinFuture<'a, Result<(), DomainError>>;
    fn release_once<'a>(&'a self, key: &'a SessionKey) -> PinFuture<'a, Result<(), DomainError>>;
}

pub trait DefaultAppOpener: Send + Sync {
    fn open<'a>(&'a self, entry: &'a EntryId) -> PinFuture<'a, Result<(), DomainError>>;
}

pub trait HostActionSink: Send + Sync {
    fn request<'a>(
        &'a self,
        action: &'a ViewerHostAction,
        entry: &'a EntryId,
        session: &'a SessionKey,
    ) -> PinFuture<'a, Result<(), DomainError>>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenedPlayback {
    pub key: SessionKey,
    pub state: PlaybackState,
    pub film: FilmQueue,
    pub variants: Vec<MediaVariant>,
    pub resume_from_ms: Option<u64>,
}
