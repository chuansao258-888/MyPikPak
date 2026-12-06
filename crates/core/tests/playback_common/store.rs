use mypikpak_core::playback::{
    PlayHistoryStore, PlayHistoryStoreError,
    ports::{MediaDescriptor, PLAY_HISTORY_PAGE_SIZE},
};
use mypikpak_domain::playback::{
    EntryId, HistoryClearScope, HistoryCursor, HistoryEntry, HistoryFilter, HistoryPage,
    HistoryStatus, HistoryWriteVerdict, MediaCategory, MediaEntryRef,
};
use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

pub fn entry(id: &str, category: MediaCategory, parent: Option<&str>) -> MediaEntryRef {
    MediaEntryRef {
        width: None,
        height: None,
        entry_id: EntryId(id.into()),
        entry_name: format!("name-{id}"),
        category,
        parent_id: parent.map(|value| EntryId(value.into())),
        size_bytes: None,
        modified_at: None,
    }
}

#[derive(Default)]
pub struct MemoryStore {
    pub rows: Mutex<Vec<(String, HistoryEntry, u64)>>,
    pub epoch: Mutex<HashMap<String, u64>>,
    pub fail_writes: AtomicBool,
}

impl MemoryStore {
    pub fn shared() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn seed(&self, account: &str, row: HistoryEntry) {
        self.rows.lock().unwrap().push((account.into(), row, 0));
    }

    pub fn rows_for(&self, account: &str) -> Vec<HistoryEntry> {
        self.rows
            .lock()
            .unwrap()
            .iter()
            .filter(|(scope, _, _)| scope == account)
            .map(|(_, row, _)| row.clone())
            .collect()
    }

    pub fn row(&self, account: &str, entry_id: &str) -> Option<HistoryEntry> {
        self.rows_for(account)
            .into_iter()
            .find(|row| row.entry_id.0 == entry_id)
    }

    pub fn set_fail_writes(&self, fail: bool) {
        self.fail_writes.store(fail, Ordering::Relaxed);
    }
}

impl PlayHistoryStore for MemoryStore {
    fn epoch(&self, account: &str) -> Result<u64, PlayHistoryStoreError> {
        Ok(*self.epoch.lock().unwrap().get(account).unwrap_or(&0))
    }

    fn upsert(
        &self,
        account: &str,
        row: &HistoryEntry,
        session_epoch: u64,
    ) -> Result<HistoryWriteVerdict, PlayHistoryStoreError> {
        if self.fail_writes.load(Ordering::Relaxed) {
            return Err(PlayHistoryStoreError::Failed);
        }
        let current = self.epoch(account)?;
        if session_epoch < current {
            return Ok(HistoryWriteVerdict::StaleEpoch);
        }
        let mut rows = self.rows.lock().unwrap();
        rows.retain(|(scope, old, _)| !(scope == account && old.entry_id == row.entry_id));
        rows.push((account.to_owned(), row.clone(), session_epoch));
        Ok(HistoryWriteVerdict::Recorded)
    }

    fn list(
        &self,
        account: &str,
        filter: HistoryFilter,
    ) -> Result<Vec<HistoryEntry>, PlayHistoryStoreError> {
        Ok(self
            .rows
            .lock()
            .unwrap()
            .iter()
            .filter(|(scope, row, _)| {
                scope == account
                    && match filter {
                        HistoryFilter::All => row.category == MediaCategory::Video,
                        HistoryFilter::Resumable => {
                            row.category == MediaCategory::Video
                                && row.status == HistoryStatus::Resumable
                                && row.position_ms > 0
                        }
                        HistoryFilter::Unavailable => {
                            row.category == MediaCategory::Video
                                && row.status == HistoryStatus::Unavailable
                        }
                    }
            })
            .map(|(_, row, _)| row.clone())
            .collect())
    }

    fn list_page(
        &self,
        account: &str,
        filter: HistoryFilter,
        after: Option<HistoryCursor>,
    ) -> Result<HistoryPage, PlayHistoryStoreError> {
        let mut entries = self.list(account, filter)?;
        entries.sort_by(|a, b| {
            b.updated_at
                .cmp(&a.updated_at)
                .then_with(|| a.entry_id.0.cmp(&b.entry_id.0))
        });
        if let Some(cursor) = after {
            entries.retain(|entry| {
                entry.updated_at < cursor.updated_at
                    || (entry.updated_at == cursor.updated_at
                        && entry.entry_id.0 > cursor.entry_id.0)
            });
        }
        let has_more = entries.len() > PLAY_HISTORY_PAGE_SIZE;
        entries.truncate(PLAY_HISTORY_PAGE_SIZE);
        let next_cursor = has_more.then(|| {
            let last = entries.last().expect("page size is nonzero");
            HistoryCursor {
                updated_at: last.updated_at,
                entry_id: last.entry_id.clone(),
            }
        });
        Ok(HistoryPage {
            entries,
            next_cursor,
        })
    }

    fn count(
        &self,
        account: &str,
        scope: &HistoryClearScope,
    ) -> Result<u64, PlayHistoryStoreError> {
        Ok(self
            .list(account, HistoryFilter::All)?
            .iter()
            .filter(|entry| match scope {
                HistoryClearScope::All => true,
                HistoryClearScope::Entry(id) => id == &entry.entry_id,
            })
            .count() as u64)
    }

    fn mark_unavailable(&self, account: &str, entry_id: &str) -> Result<(), PlayHistoryStoreError> {
        for (scope, row, _) in self.rows.lock().unwrap().iter_mut() {
            if scope == account && row.entry_id.0 == entry_id {
                row.status = HistoryStatus::Unavailable;
            }
        }
        Ok(())
    }

    fn mark_available(&self, account: &str, entry_id: &str) -> Result<(), PlayHistoryStoreError> {
        for (scope, row, _) in self.rows.lock().unwrap().iter_mut() {
            if scope == account && row.entry_id.0 == entry_id && row.duration_ms > 0 {
                row.status = HistoryStatus::Resumable;
            }
        }
        Ok(())
    }

    fn clear(
        &self,
        account: &str,
        scope: &HistoryClearScope,
    ) -> Result<(u64, u64), PlayHistoryStoreError> {
        if self.fail_writes.load(Ordering::Relaxed) {
            return Err(PlayHistoryStoreError::Failed);
        }
        let mut rows = self.rows.lock().unwrap();
        let before = rows.len();
        rows.retain(|(row_scope, row, _)| {
            !(row_scope == account
                && match scope {
                    HistoryClearScope::All => true,
                    HistoryClearScope::Entry(id) => row.entry_id == *id,
                })
        });
        let epoch = {
            let mut epochs = self.epoch.lock().unwrap();
            let value = epochs.entry(account.to_owned()).or_default();
            *value += 1;
            *value
        };
        Ok(((before - rows.len()) as u64, epoch))
    }
}

pub fn descriptor() -> MediaDescriptor {
    MediaDescriptor {
        duration_ms: 60_000,
        variants: Vec::new(),
    }
}

pub fn resumable_row(entry_id: &str, position_ms: u64) -> HistoryEntry {
    HistoryEntry {
        entry_id: EntryId(entry_id.into()),
        entry_name: format!("name-{entry_id}"),
        category: MediaCategory::Video,
        position_ms,
        duration_ms: 60_000,
        status: HistoryStatus::Resumable,
        updated_at: 1,
    }
}
