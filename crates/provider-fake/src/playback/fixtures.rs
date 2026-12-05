use mypikpak_domain::playback::{
    EntryId, HistoryClearScope, HistoryCursor, HistoryEntry, HistoryFilter, HistoryPage,
    HistoryStatus, HistoryWriteVerdict, MediaCategory, MediaEntryRef,
};

/// Synthetic media manifest from `specs/fixtures/playback/media.tsv`
/// (TEST-01: tracked fixture, no environment or wall clock reads).
#[derive(Clone)]
pub struct PlaybackFixture {
    pub entries: Vec<MediaEntryRef>,
}

const TSV: &str = include_str!("../../../../specs/fixtures/playback/media.tsv");

fn category_of(value: &str) -> Option<MediaCategory> {
    match value {
        "video" => Some(MediaCategory::Video),
        "image" => Some(MediaCategory::Image),
        "audio" => Some(MediaCategory::Audio),
        _ => None,
    }
}

impl PlaybackFixture {
    /// Parses the fixture table; the header line is skipped, `root` is the
    /// account root, every other parent column is a folder id.
    pub fn load() -> Vec<MediaEntryRef> {
        TSV.lines()
            .skip(1)
            .filter(|line| !line.trim().is_empty())
            .filter_map(|line| {
                let mut columns = line.split('\t');
                let entry_id = columns.next()?;
                let name = columns.next()?;
                let category = category_of(columns.next()?)?;
                let parent = columns.next()?;
                Some(MediaEntryRef {
                    width: (category == MediaCategory::Image).then_some(1920),
                    height: (category == MediaCategory::Image).then_some(1080),
                    entry_id: EntryId(entry_id.to_owned()),
                    entry_name: name.to_owned(),
                    category,
                    parent_id: (parent != "root").then(|| EntryId(parent.to_owned())),
                    size_bytes: None,
                    modified_at: None,
                })
            })
            .collect()
    }
}

impl Default for PlaybackFixture {
    fn default() -> Self {
        Self {
            entries: Self::load(),
        }
    }
}

/// The in-memory history surface shared with the store port; seeded rows are
/// scenario-specific (M8A-21).
#[derive(Default)]
pub struct FixtureHistory {
    pub rows: std::sync::Mutex<Vec<(String, HistoryEntry)>>,
    pub epoch: std::sync::Mutex<std::collections::HashMap<String, u64>>,
}

fn row(entry: &MediaEntryRef, position_ms: u64, status: HistoryStatus) -> HistoryEntry {
    HistoryEntry {
        entry_id: entry.entry_id.clone(),
        entry_name: entry.entry_name.clone(),
        category: entry.category,
        position_ms,
        duration_ms: if matches!(entry.category, MediaCategory::Image | MediaCategory::Text) {
            0
        } else {
            60_000
        },
        status,
        updated_at: 1,
    }
}

impl FixtureHistory {
    pub fn seed(
        &self,
        account: &str,
        entry: &MediaEntryRef,
        status: HistoryStatus,
        position_ms: u64,
    ) {
        self.rows
            .lock()
            .unwrap()
            .push((account.to_owned(), row(entry, position_ms, status)));
    }

    pub fn rows_for(&self, account: &str) -> Vec<HistoryEntry> {
        self.rows
            .lock()
            .unwrap()
            .iter()
            .filter(|(scope, _)| scope == account)
            .map(|(_, value)| value.clone())
            .collect()
    }
}

impl mypikpak_core::playback::PlayHistoryStore for FixtureHistory {
    fn epoch(&self, account: &str) -> Result<u64, mypikpak_core::playback::PlayHistoryStoreError> {
        Ok(*self.epoch.lock().unwrap().get(account).unwrap_or(&0))
    }

    fn upsert(
        &self,
        account: &str,
        entry: &HistoryEntry,
        session_epoch: u64,
    ) -> Result<HistoryWriteVerdict, mypikpak_core::playback::PlayHistoryStoreError> {
        let current = self.epoch(account)?;
        if session_epoch < current {
            return Ok(HistoryWriteVerdict::StaleEpoch);
        }
        let mut rows = self.rows.lock().unwrap();
        rows.retain(|(scope, old)| !(scope == account && old.entry_id == entry.entry_id));
        rows.push((account.to_owned(), entry.clone()));
        Ok(HistoryWriteVerdict::Recorded)
    }

    fn list(
        &self,
        account: &str,
        filter: HistoryFilter,
    ) -> Result<Vec<HistoryEntry>, mypikpak_core::playback::PlayHistoryStoreError> {
        Ok(self
            .rows
            .lock()
            .unwrap()
            .iter()
            .filter(|(scope, entry)| {
                scope == account
                    && match filter {
                        HistoryFilter::All => true,
                        // M8-R27 mirrors the sqlite filter.
                        HistoryFilter::Resumable => {
                            entry.status == HistoryStatus::Resumable
                                && !matches!(
                                    entry.category,
                                    MediaCategory::Image | MediaCategory::Text
                                )
                                && entry.position_ms > 0
                        }
                        HistoryFilter::Unavailable => entry.status == HistoryStatus::Unavailable,
                    }
            })
            .map(|(_, entry)| entry.clone())
            .collect())
    }

    fn list_page(
        &self,
        account: &str,
        filter: HistoryFilter,
        after: Option<HistoryCursor>,
    ) -> Result<HistoryPage, mypikpak_core::playback::PlayHistoryStoreError> {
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
        let has_more = entries.len() > mypikpak_core::playback::ports::PLAY_HISTORY_PAGE_SIZE;
        entries.truncate(mypikpak_core::playback::ports::PLAY_HISTORY_PAGE_SIZE);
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
    ) -> Result<u64, mypikpak_core::playback::PlayHistoryStoreError> {
        Ok(self
            .rows_for(account)
            .iter()
            .filter(|entry| match scope {
                HistoryClearScope::All => true,
                HistoryClearScope::Entry(id) => id == &entry.entry_id,
            })
            .count() as u64)
    }

    fn mark_unavailable(
        &self,
        account: &str,
        entry_id: &str,
    ) -> Result<(), mypikpak_core::playback::PlayHistoryStoreError> {
        for (scope, entry) in self.rows.lock().unwrap().iter_mut() {
            if scope == account && entry.entry_id == EntryId(entry_id.into()) {
                entry.status = HistoryStatus::Unavailable;
            }
        }
        Ok(())
    }

    fn mark_available(
        &self,
        account: &str,
        entry_id: &str,
    ) -> Result<(), mypikpak_core::playback::PlayHistoryStoreError> {
        for (scope, entry) in self.rows.lock().unwrap().iter_mut() {
            if scope == account
                && entry.entry_id == EntryId(entry_id.into())
                && entry.duration_ms > 0
            {
                entry.status = HistoryStatus::Resumable;
            }
        }
        Ok(())
    }

    fn clear(
        &self,
        account: &str,
        scope: &HistoryClearScope,
    ) -> Result<(u64, u64), mypikpak_core::playback::PlayHistoryStoreError> {
        let mut rows = self.rows.lock().unwrap();
        let before = rows.len();
        rows.retain(|(row_scope, entry)| {
            !(row_scope == account
                && match scope {
                    HistoryClearScope::All => true,
                    HistoryClearScope::Entry(id) => entry.entry_id == *id,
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
