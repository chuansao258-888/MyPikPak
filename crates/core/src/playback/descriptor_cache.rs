use super::MediaDescriptor;
use mypikpak_domain::{
    playback::{EntryId, MediaEntryRef, StreamGrant},
    session::AccountScope,
};
use std::{collections::HashMap, time::Duration};

#[derive(Clone)]
pub(super) struct CachedOpen {
    pub entry: MediaEntryRef,
    pub descriptor: MediaDescriptor,
    pub initial_grant: Option<StreamGrant>,
    pub cached_at: tokio::time::Instant,
}

#[derive(Default)]
pub(super) struct DescriptorCache {
    entries: HashMap<(AccountScope, u64, EntryId), CachedOpen>,
}
impl DescriptorCache {
    pub fn get(&mut self, account: &str, epoch: u64, entry: &EntryId) -> Option<CachedOpen> {
        let key = (account.to_owned(), epoch, entry.clone());
        if self.entries.get(&key).is_some_and(|value| {
            value.cached_at.elapsed()
                >= Duration::from_millis(crate::limits::PLAYBACK_DESCRIPTOR_TTL_MS)
        }) {
            self.entries.remove(&key);
        }
        self.entries.get(&key).cloned()
    }
    pub fn insert(&mut self, account: &str, epoch: u64, entry: &EntryId, value: CachedOpen) {
        let key = (account.to_owned(), epoch, entry.clone());
        if !self.entries.contains_key(&key)
            && self.entries.len() >= 64
            && let Some(oldest) = self
                .entries
                .iter()
                .min_by_key(|(_, value)| value.cached_at)
                .map(|(key, _)| key.clone())
        {
            self.entries.remove(&oldest);
        }
        self.entries.insert(key, value);
    }
    pub fn evict(&mut self, account: &str, entry: &EntryId) {
        self.entries
            .retain(|(scope, _, id), _| !(scope == account && id == entry));
    }
    pub fn evict_epoch(&mut self, account: &str, epoch: u64, entry: &EntryId) {
        self.entries
            .remove(&(account.to_owned(), epoch, entry.clone()));
    }
    pub fn clear_account(&mut self, account: &str) {
        self.entries.retain(|(scope, _, _), _| scope != account);
    }
    pub fn clear(&mut self) {
        self.entries.clear();
    }
}
