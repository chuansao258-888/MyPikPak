//! Windowing of a folder's source files and its live task snapshot.

use std::collections::{BTreeMap, HashMap};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderFileSource {
    pub path: String,
    pub size_bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderFileOpen {
    pub path: String,
    pub size_bytes: u64,
    pub running: bool,
    pub bytes_done: u64,
    pub speed_bps: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderFileFailure {
    pub path: String,
    pub reason: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct FolderFilesSnapshot {
    pub cursor: Option<String>,
    pub open: Vec<FolderFileOpen>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FolderFileFilter {
    All,
    Sending,
    Waiting,
    Done,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FolderFileState {
    Sending,
    Waiting,
    Done,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderFileRow {
    pub path: String,
    pub size_bytes: u64,
    pub state: FolderFileState,
    pub bytes_done: u64,
    pub speed_bps: u64,
    pub reason: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FolderFileCounts {
    pub sending: usize,
    pub waiting: usize,
    pub done: usize,
    pub failed: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderFilesWindow {
    pub source_readable: bool,
    pub counts: FolderFileCounts,
    pub items: Vec<FolderFileRow>,
}

/// `list` is sorted by the UTF-8 bytes of its relative paths. None means the
/// source could not be read. Only the requested rows are copied.
pub fn folder_files_window(
    list: Option<&[FolderFileSource]>,
    snapshot: &FolderFilesSnapshot,
    failures: &[FolderFileFailure],
    filter: FolderFileFilter,
    offset: usize,
    limit: usize,
) -> Result<FolderFilesWindow, &'static str> {
    if !(1..=200).contains(&limit) {
        return Err("invalid_limit");
    }
    let source = list.unwrap_or_default();
    let open: HashMap<&str, &FolderFileOpen> =
        snapshot.open.iter().map(|f| (f.path.as_str(), f)).collect();
    let failed: HashMap<&str, &FolderFileFailure> =
        failures.iter().map(|f| (f.path.as_str(), f)).collect();
    let mut extra = BTreeMap::new();
    for path in open.keys().chain(failed.keys()) {
        if source
            .binary_search_by(|f| f.path.as_str().cmp(path))
            .is_err()
        {
            extra.insert(*path, ());
        }
    }
    let cursor_index = snapshot
        .cursor
        .as_deref()
        .map(|cursor| source.partition_point(|f| f.path.as_str() <= cursor))
        .unwrap_or(0);
    let classify = |path: &str, index: Option<usize>| {
        if let Some(task) = open.get(path) {
            if task.running {
                FolderFileState::Sending
            } else {
                FolderFileState::Waiting
            }
        } else if failed.contains_key(path) {
            FolderFileState::Failed
        } else if index.is_some_and(|i| i < cursor_index) {
            FolderFileState::Done
        } else {
            FolderFileState::Waiting
        }
    };
    let mut counts = FolderFileCounts {
        done: cursor_index,
        waiting: source.len() - cursor_index,
        ..FolderFileCounts::default()
    };
    for path in open
        .keys()
        .chain(failed.keys().filter(|path| !open.contains_key(**path)))
    {
        let index = source
            .binary_search_by(|file| file.path.as_str().cmp(path))
            .ok();
        if let Some(index) = index {
            if index < cursor_index {
                counts.done -= 1;
            } else {
                counts.waiting -= 1;
            }
        }
        match classify(path, index) {
            FolderFileState::Sending => counts.sending += 1,
            FolderFileState::Waiting => counts.waiting += 1,
            FolderFileState::Done => counts.done += 1,
            FolderFileState::Failed => counts.failed += 1,
        }
    }
    let mut items = Vec::with_capacity(limit);
    let mut seen = 0usize;
    for state in [
        FolderFileState::Sending,
        FolderFileState::Failed,
        FolderFileState::Waiting,
        FolderFileState::Done,
    ] {
        let selected = match filter {
            FolderFileFilter::All => true,
            FolderFileFilter::Sending => state == FolderFileState::Sending,
            FolderFileFilter::Waiting => state == FolderFileState::Waiting,
            FolderFileFilter::Done => state == FolderFileState::Done,
            FolderFileFilter::Failed => state == FolderFileState::Failed,
        };
        if !selected {
            continue;
        }
        let count = match state {
            FolderFileState::Sending => counts.sending,
            FolderFileState::Waiting => counts.waiting,
            FolderFileState::Done => counts.done,
            FolderFileState::Failed => counts.failed,
        };
        if seen.saturating_add(count) <= offset {
            seen += count;
            continue;
        }
        let mut add = |path: &str, size: u64, index: Option<usize>| {
            if classify(path, index) != state {
                return false;
            }
            if seen >= offset && items.len() < limit {
                let task = open.get(path);
                items.push(FolderFileRow {
                    path: path.to_owned(),
                    size_bytes: task.map_or(size, |f| f.size_bytes),
                    state,
                    bytes_done: task.map_or(
                        if state == FolderFileState::Done {
                            size
                        } else {
                            0
                        },
                        |f| f.bytes_done,
                    ),
                    speed_bps: task.map_or(0, |f| f.speed_bps),
                    reason: failed.get(path).and_then(|f| f.reason.clone()),
                });
            }
            seen = seen.saturating_add(1);
            items.len() == limit
        };
        if state == FolderFileState::Done {
            for (i, file) in source[..cursor_index].iter().enumerate().rev() {
                if add(&file.path, file.size_bytes, Some(i)) {
                    break;
                }
            }
        } else {
            let mut extras = extra.keys().copied().peekable();
            'source: for (i, file) in source.iter().enumerate() {
                while extras.peek().is_some_and(|path| *path < file.path.as_str()) {
                    if let Some(path) = extras.next()
                        && add(path, 0, None)
                    {
                        break 'source;
                    }
                }
                if add(&file.path, file.size_bytes, Some(i)) {
                    break 'source;
                }
            }
            for path in extras {
                if add(path, 0, None) {
                    break;
                }
            }
        }
        if items.len() == limit {
            break;
        }
    }
    Ok(FolderFilesWindow {
        source_readable: list.is_some(),
        counts,
        items,
    })
}

#[derive(Clone, Debug)]
pub struct FolderFilesQuery {
    pub job_id: String,
    pub filter: FolderFileFilter,
    pub offset: usize,
    pub limit: usize,
    pub fresh: bool,
}

pub(in crate::transfers) struct FolderFilesEngineSnapshot {
    record: mypikpak_domain::transfers::UploadFolderJobRecord,
    snapshot: FolderFilesSnapshot,
    epoch: u64,
}

pub(in crate::transfers) struct FolderFilesCache {
    session: String,
    account: mypikpak_domain::session::AccountScope,
    job_id: String,
    list: Option<Vec<FolderFileSource>>,
}

impl crate::transfers::engine::core::Engine {
    // reuse-ignore: snapshots open tasks and cursor for folder file windowing; does not build a new UploadTaskRecord like job_task_record
    pub(in crate::transfers) async fn folder_files_snapshot(
        &mut self,
        expected: &str,
        job_id: &str,
    ) -> Result<Option<FolderFilesEngineSnapshot>, mypikpak_domain::error::DomainError> {
        use mypikpak_domain::transfers::TransferState;
        self.ensure_session(expected).await?;
        let (epoch, account) = self.fence(expected, None)?;
        let Some(job) = self
            .folder_jobs
            .get(job_id)
            .filter(|job| job.record.account == account)
        else {
            return Ok(None);
        };
        let record = job.record.clone();
        let mut open = Vec::new();
        let prefix = format!("{}/", record.display_name);
        for id in self
            .job_of_task
            .iter()
            .filter_map(|(id, owner)| (owner.as_str() == job_id).then_some(id))
        {
            let Some(runtime) = self.tasks.get(id) else {
                continue;
            };
            let Some(upload) = runtime.upload.as_ref() else {
                continue;
            };
            let dir = if upload.relative_dir == record.display_name {
                ""
            } else if let Some(dir) = upload.relative_dir.strip_prefix(prefix.as_str()) {
                dir
            } else {
                continue;
            };
            let running = runtime.task.state == TransferState::Running && record.state.feedable();
            open.push(FolderFileOpen {
                path: super::feeder::path_of(dir, &upload.name),
                size_bytes: upload.fingerprint.size_bytes,
                running,
                bytes_done: runtime.task.transferred_bytes,
                speed_bps: if running {
                    runtime.speed.unwrap_or(0)
                } else {
                    0
                },
            });
        }
        Ok(Some(FolderFilesEngineSnapshot {
            snapshot: FolderFilesSnapshot {
                cursor: record.cursor.clone(),
                open,
            },
            record,
            epoch,
        }))
    }
}

impl crate::transfers::service::facade::TransferService {
    // reuse-ignore: serves cached windowed folder files view on TransferService; distinct from cursor-paged folder_failures on Engine
    pub async fn folder_files(
        &self,
        expected_session_id: &str,
        query: FolderFilesQuery,
    ) -> Result<FolderFilesWindow, mypikpak_domain::error::DomainError> {
        use crate::transfers::{
            engine::core::EngineCommand, state::valid_key, store_call::store_call,
        };
        use mypikpak_domain::error::DomainError;
        if !(1..=200).contains(&query.limit) || !valid_key(&query.job_id) {
            return Err(DomainError::InvalidInput);
        }
        let expected = self.local_session(expected_session_id)?;
        let mut cache = self.folder_files_cache.lock().await;
        if cache
            .as_ref()
            .is_some_and(|entry| entry.session != expected)
        {
            *cache = None;
        }
        let answer = self
            .request(|reply| EngineCommand::UploadFolderFiles {
                expected: expected.clone(),
                job_id: query.job_id.clone(),
                reply,
            })
            .await;
        let Some(engine) = (match answer {
            Ok(value) => value,
            Err(error) => {
                *cache = None;
                return Err(error);
            }
        }) else {
            *cache = None;
            return folder_files_window(
                Some(&[]),
                &FolderFilesSnapshot::default(),
                &[],
                query.filter,
                query.offset,
                query.limit,
            )
            .map_err(|_| DomainError::InvalidInput);
        };
        let record = &engine.record;
        let refresh = query.fresh
            || cache.as_ref().is_none_or(|entry| {
                entry.session != expected
                    || entry.account != record.account
                    || entry.job_id != query.job_id
            });
        if refresh {
            let source = self
                .upload
                .as_ref()
                .ok_or(DomainError::UnsupportedCapability)?
                .source
                .clone();
            let list = read_source(source.as_ref(), &record.source_root).await.ok();
            *cache = Some(FolderFilesCache {
                session: expected.clone(),
                account: record.account.clone(),
                job_id: query.job_id.clone(),
                list,
            });
        }
        let mut failures = Vec::new();
        let mut cursor = None;
        let store = self.store()?;
        loop {
            let page = store_call(&store, {
                let account = record.account.clone();
                let job_id = query.job_id.clone();
                let cursor = cursor.clone();
                move |store| {
                    store.read_upload_folder_failures(
                        &account,
                        &job_id,
                        cursor.as_deref(),
                        crate::limits::UPLOAD_FOLDER_FAILURES_PAGE,
                    )
                }
            })
            .await?;
            let next = if page.len() as u32 == crate::limits::UPLOAD_FOLDER_FAILURES_PAGE {
                page.last().map(|row| row.item_key.clone())
            } else {
                None
            };
            failures.extend(page.into_iter().map(|row| FolderFileFailure {
                path: row.relative_path,
                reason: row.reason,
            }));
            match next {
                Some(next) if cursor.as_ref() != Some(&next) => cursor = Some(next),
                _ => break,
            }
        }
        if let Err(error) =
            self.session
                .with_committed_account(&expected, Some(engine.epoch), |_, _| Ok(()))
        {
            *cache = None;
            return Err(error);
        }
        let list = cache.as_ref().and_then(|entry| entry.list.as_deref());
        folder_files_window(
            list,
            &engine.snapshot,
            &failures,
            query.filter,
            query.offset,
            query.limit,
        )
        .map_err(|_| DomainError::InvalidInput)
    }
}

// reuse-ignore: collects source entries via SourceGrants in core; distinct from desktop filesystem walk folder_dir_entries_walk
async fn read_source(
    source: &dyn crate::transfers::upload::SourceGrants,
    root: &mypikpak_domain::transfers::PrivatePath,
) -> Result<Vec<FolderFileSource>, mypikpak_domain::error::DomainError> {
    let mut list = Vec::new();
    for dir in source.folder_dirs(root).await? {
        let entries = match source.folder_dir_entries(root, &dir).await {
            Ok(entries) => entries,
            Err(mypikpak_domain::error::DomainError::SourceUnreadable) if !dir.is_empty() => {
                if !source.folder_dirs(root).await?.contains(&dir) {
                    continue;
                }
                return Err(mypikpak_domain::error::DomainError::SourceUnreadable);
            }
            Err(error) => return Err(error),
        };
        for entry in entries {
            list.push(FolderFileSource {
                path: super::feeder::path_of(&dir, &entry.name),
                size_bytes: entry.size,
            });
        }
    }
    list.sort_unstable_by(|a, b| a.path.cmp(&b.path));
    Ok(list)
}
