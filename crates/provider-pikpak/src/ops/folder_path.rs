use std::collections::{BTreeSet, HashMap, VecDeque};
use std::sync::{Arc, Mutex, Weak};

use mypikpak_domain::{
    drive::{DriveEntry, EntryId, EntryKind},
    error::DomainError,
};

use crate::ops::client::{Client, filters, request};
use crate::ops::upload::session::{FOLDER_CACHE_CAP, insert_bounded};
use crate::transport::{ApiTransport, Sleeper};
use crate::wire::{decode_entry, decode_file};

/// PV-06: directory pages are 100 per page.
const FOLDER_PAGE_SIZE: u32 = mypikpak_domain::limits::API_PAGE_DEFAULT_ITEMS;
const MAX_FOLDER_PAGES: usize = crate::transport::tuning::MAX_FOLDER_PAGES;

/// PV-27: `relative_dir` segment resolution with a bounded
/// `folder_group + path` cache and per-path async locks so concurrent
/// files of the same group create each missing segment exactly once.
#[derive(Default)]
pub(crate) struct FolderPaths {
    cache: Mutex<(HashMap<String, String>, VecDeque<String>)>,
    locks: Mutex<HashMap<String, Weak<tokio::sync::Mutex<()>>>>,
}

impl FolderPaths {
    pub fn len(&self) -> usize {
        self.cache.lock().unwrap().0.len()
    }

    fn cached(&self, key: &str) -> Option<String> {
        self.cache.lock().unwrap().0.get(key).cloned()
    }

    fn store(&self, key: String, id: String) {
        let mut cache = self.cache.lock().unwrap();
        let (map, order) = &mut *cache;
        insert_bounded(map, order, FOLDER_CACHE_CAP, key, id);
    }

    /// PV-27: same-group concurrency serializes on the per-path async
    /// lock; the `Weak` value is pruned once no resolution holds it, so
    /// the lock map is bounded by the number of in-flight resolutions.
    fn path_lock(&self, key: &str) -> Arc<tokio::sync::Mutex<()>> {
        let mut locks = self.locks.lock().unwrap();
        locks.retain(|_, weak| weak.strong_count() > 0);
        match locks.get(key).and_then(Weak::upgrade) {
            Some(existing) => existing,
            None => {
                let fresh = Arc::new(tokio::sync::Mutex::new(()));
                locks.insert(key.to_owned(), Arc::downgrade(&fresh));
                fresh
            }
        }
    }
}

/// Resolves `relative_dir` under `base` (empty id = drive root),
/// returning the final folder id, or `base` when the relative part is
/// empty. Never renames: an exact-name folder hit is reused; a missing
/// segment is created once (DRV-06); an ambiguous create result is
/// re-listed, never re-created (PV-27).
pub(crate) async fn ensure_relative_dir<T: ApiTransport, S: Sleeper>(
    client: &Client<T, S>,
    paths: &FolderPaths,
    base: Option<&EntryId>,
    folder_group: &str,
    relative_dir: &str,
) -> Result<String, DomainError> {
    let mut parent = base.map(|id| id.0.clone()).unwrap_or_default();
    let mut walked = String::new();
    for segment in relative_dir
        .split('/')
        .map(str::trim)
        .filter(|part| !part.is_empty() && *part != ".")
    {
        walked.push('/');
        walked.push_str(segment);
        let key = format!("{folder_group}\u{1f}{parent}\u{1f}{walked}");
        let path_guard = paths.path_lock(&key);
        let _guard = path_guard.lock().await;
        if let Some(id) = paths.cached(&key) {
            parent = id;
            continue;
        }
        parent = match find_folder(client, &parent, segment).await? {
            Some(id) => {
                paths.store(key, id.clone());
                id
            }
            None => create_folder(client, &parent, segment, &key, paths).await?,
        };
    }
    Ok(parent)
}

async fn find_folder<T: ApiTransport, S: Sleeper>(
    client: &Client<T, S>,
    parent: &str,
    name: &str,
) -> Result<Option<String>, DomainError> {
    let found = find_child(client, parent, name, MAX_FOLDER_PAGES, &|entry, _| {
        entry.kind == EntryKind::Folder
    })
    .await?;
    Ok(found.map(|(entry, _)| entry.id.0))
}

/// One `DRV-03`-style page walk of `parent` collecting the first non-folder
/// child named `name`. `max_pages` bounds the walk; a repeated page token is
/// a malformed answer, never an infinite loop.
#[allow(clippy::type_complexity)]
pub(crate) async fn find_child<T: ApiTransport, S: Sleeper>(
    client: &Client<T, S>,
    parent: &str,
    name: &str,
    max_pages: usize,
    accept: &(dyn Fn(&DriveEntry, &crate::wire::FileWire) -> bool + Sync),
) -> Result<Option<(DriveEntry, Option<u64>)>, DomainError> {
    let filter_json = filters(Some(false), None, None);
    let mut token = None;
    let mut seen = BTreeSet::new();
    for _ in 0..max_pages {
        let (files, next, _) = client
            .list_files(
                parent,
                FOLDER_PAGE_SIZE,
                filter_json.clone(),
                token.as_deref(),
            )
            .await?;
        for file in &files {
            let entry = decode_entry(file).map_err(|_| DomainError::DriveInvalidResponse)?;
            if entry.name == name && accept(&entry, file) {
                return Ok(Some((entry, file.size)));
            }
        }
        match next {
            None => return Ok(None),
            Some(next_token) => {
                if !seen.insert(next_token.clone()) {
                    return Err(DomainError::DriveInvalidResponse);
                }
                token = Some(next_token);
            }
        }
    }
    Err(DomainError::DrivePaginationLimit)
}

/// DRV-06 create. An accepted-but-unreadable or ambiguous answer
/// (`MutationUnknown`) is settled by re-listing, never by a second
/// create (PV-27); a re-list that still shows nothing means the folder
/// cannot be confirmed and the attempt fails definitively.
async fn create_folder<T: ApiTransport, S: Sleeper>(
    client: &Client<T, S>,
    parent: &str,
    name: &str,
    key: &str,
    paths: &FolderPaths,
) -> Result<String, DomainError> {
    let create = request(
        "POST",
        "/drive/v1/files",
        vec![],
        Some(serde_json::json!({
            "kind": "drive#folder",
            "name": name,
            "parent_id": parent,
        })),
    );
    let created = match client.send_write(create).await {
        Ok(response) => created_folder_id(&response.body),
        Err(DomainError::MutationUnknown) => None,
        Err(error) => return Err(error),
    };
    if let Some(id) = created {
        paths.store(key.to_owned(), id.clone());
        return Ok(id);
    }
    // PV-30: an ambiguous create that the re-list cannot confirm must
    // reach core as the ambiguous outcome it recognizes (the transfer
    // engine does not know `MutationUnknown`), never as a fake failure
    // and never as a second create.
    match find_folder(client, parent, name).await? {
        Some(id) => {
            paths.store(key.to_owned(), id.clone());
            Ok(id)
        }
        None => Err(DomainError::OutcomeUnknown),
    }
}

/// The DRV-06 200 body nests the full file object; a folder id is only
/// taken from a genuine folder entry.
fn created_folder_id(body: &serde_json::Value) -> Option<String> {
    let file = decode_file(body.get("file")?).ok()?;
    let entry = decode_entry(&file).ok()?;
    (entry.kind == EntryKind::Folder && !entry.id.0.is_empty()).then_some(entry.id.0)
}

#[cfg(test)]
mod ba18_tests {
    use super::*;
    use crate::transport::{ApiRequest, ApiResponse, TransportFuture};
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct RepeatingCursor(Arc<AtomicUsize>);
    impl ApiTransport for RepeatingCursor {
        fn send<'a>(&'a self, _request: ApiRequest) -> TransportFuture<'a> {
            Box::pin(async move {
                self.0.fetch_add(1, Ordering::SeqCst);
                Ok(ApiResponse {
                    status: 200,
                    body: serde_json::json!({"files": [], "next_page_token": "same"}),
                })
            })
        }
    }

    struct NoWait;
    impl Sleeper for NoWait {
        fn sleep<'a>(
            &'a self,
            _millis: u64,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + 'a>> {
            Box::pin(async {})
        }
    }

    #[tokio::test]
    async fn find_folder_rejects_duplicate_cursor() {
        let calls = Arc::new(AtomicUsize::new(0));
        let transport = RepeatingCursor(calls.clone());
        let client = Client::with_sleeper(transport, NoWait);
        assert_eq!(
            find_folder(&client, "parent", "missing").await,
            Err(DomainError::DriveInvalidResponse)
        );
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }
}
