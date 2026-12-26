use std::collections::{BTreeSet, HashMap, VecDeque};
use std::sync::Mutex;

use mypikpak_domain::{
    drive::{DriveEntry, EntryId, EntryKind},
    error::DomainError,
    session::AccountScope,
};

use mypikpak_core::sync::lock;

use crate::ops::client::{Client, ReadWatch, filters, request};
use crate::ops::upload::paced::PacedFile;
use crate::ops::upload::session::{FOLDER_CACHE_CAP, KeyedLocks, insert_bounded};
use crate::transport::{ApiTransport, Sleeper};
use crate::wire::{decode_entry, decode_file};

/// PV-06: directory pages are 100 per page.
const FOLDER_PAGE_SIZE: u32 = mypikpak_domain::limits::API_PAGE_DEFAULT_ITEMS;
/// LUP-B18/F16: job directory listings ask for up to 500 per page.
const JOB_PAGE_SIZE: u32 = mypikpak_domain::limits::API_PAGE_SCAN_ITEMS;
const MAX_FOLDER_PAGES: usize = crate::transport::tuning::MAX_FOLDER_PAGES;

#[derive(Clone, PartialEq, Eq, Hash)]
struct FolderKey {
    account: AccountScope,
    base: Option<EntryId>,
    path: String,
}

struct ResolvedFolder {
    id: String,
    parent: String,
}

#[derive(Default)]
struct FolderCache {
    ids: HashMap<FolderKey, ResolvedFolder>,
    order: VecDeque<FolderKey>,
    generation: u64,
}

#[derive(Default)]
pub(crate) struct FolderPaths {
    cache: Mutex<FolderCache>,
    locks: KeyedLocks<FolderKey>,
}

impl FolderPaths {
    pub fn len(&self) -> usize {
        lock(&self.cache).ids.len()
    }

    pub(crate) fn clear_account(&self, account: &str) {
        Self::retain_locked(&mut lock(&self.cache), |key, _| key.account != account);
    }

    pub(crate) fn forget_id(&self, account: &str, id: &str) {
        let mut cache = lock(&self.cache);
        let missing: Vec<_> = cache
            .ids
            .iter()
            .filter(|(key, value)| key.account == account && value.id == id)
            .map(|(key, _)| key.clone())
            .collect();
        Self::retain_locked(&mut cache, |key, value| {
            key.account != account
                || (value.id != id
                    && value.parent != id
                    && key.base.as_ref().is_none_or(|base| base.0 != id)
                    && !missing.iter().any(|parent| {
                        key.base == parent.base
                            && key
                                .path
                                .strip_prefix(parent.path.as_str())
                                .is_some_and(|suffix| suffix.starts_with('/'))
                    }))
        });
    }

    fn retain_locked(
        cache: &mut FolderCache,
        mut keep: impl FnMut(&FolderKey, &ResolvedFolder) -> bool,
    ) {
        cache.generation = cache.generation.wrapping_add(1);
        cache.ids.retain(|key, value| keep(key, value));
        let FolderCache { ids, order, .. } = cache;
        order.retain(|key| ids.contains_key(key));
    }

    fn check_parent<T>(
        &self,
        account: &str,
        parent: &str,
        result: Result<T, DomainError>,
    ) -> Result<T, DomainError> {
        if matches!(result, Err(DomainError::DriveNotFound)) && !parent.is_empty() {
            self.forget_id(account, parent);
        }
        result
    }

    fn store(&self, generation: u64, key: FolderKey, folder: ResolvedFolder) {
        let mut cache = lock(&self.cache);
        if cache.generation == generation {
            let FolderCache { ids, order, .. } = &mut *cache;
            insert_bounded(ids, order, FOLDER_CACHE_CAP, key, folder);
        }
    }
}

/// Resolves `relative_dir` under `base` (empty id = drive root),
/// returning the final folder id, or `base` when the relative part is
/// empty. Never renames: an exact-name folder hit is reused; a missing
/// segment is created once (DRV-06); an ambiguous create result is
/// re-listed, never re-created (PV-27). Each create belongs to `file` and
/// takes a pass of its own (LUP-B20).
pub(crate) async fn ensure_relative_dir<T: ApiTransport, S: Sleeper>(
    client: &Client<T, S>,
    file: &PacedFile<'_>,
    paths: &FolderPaths,
    account: &AccountScope,
    base: Option<&EntryId>,
    relative_dir: &str,
    is_job: bool,
) -> Result<String, DomainError> {
    resolve_path(
        client,
        paths,
        account,
        base,
        relative_dir,
        is_job,
        Some(file),
        Some(file),
    )
    .await?
    .ok_or(DomainError::OutcomeUnknown)
}

pub(crate) async fn find_upload_target<T: ApiTransport, S: Sleeper>(
    client: &Client<T, S>,
    file: &PacedFile<'_>,
    paths: &FolderPaths,
    account: &AccountScope,
    base: Option<&EntryId>,
    relative_dir: &str,
    is_job: bool,
) -> Result<Option<String>, DomainError> {
    resolve_path(
        client,
        paths,
        account,
        base,
        relative_dir,
        is_job,
        Some(file),
        None,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn resolve_path<T: ApiTransport, S: Sleeper>(
    client: &Client<T, S>,
    paths: &FolderPaths,
    account: &AccountScope,
    base: Option<&EntryId>,
    relative_dir: &str,
    is_job: bool,
    watch: Option<&dyn ReadWatch>,
    create: Option<&PacedFile<'_>>,
) -> Result<Option<String>, DomainError> {
    let page_size = if is_job {
        JOB_PAGE_SIZE
    } else {
        FOLDER_PAGE_SIZE
    };
    let generation = lock(&paths.cache).generation;
    let mut parent = base.map(|id| id.0.clone()).unwrap_or_default();
    let mut walked = String::new();
    for segment in relative_dir
        .split('/')
        .map(str::trim)
        .filter(|part| !part.is_empty() && *part != ".")
    {
        walked.push('/');
        walked.push_str(segment);
        let key = FolderKey {
            account: account.clone(),
            base: base.cloned(),
            path: walked.clone(),
        };
        let path_lock = paths.locks.get(&key);
        let _guard = path_lock.lock().await;
        let cached = lock(&paths.cache)
            .ids
            .get(&key)
            .filter(|folder| folder.parent == parent)
            .map(|folder| folder.id.clone());
        if let Some(id) = cached {
            parent = id;
            continue;
        }
        let result = async {
            let found = find_folder(client, watch, &parent, segment, page_size).await?;
            match found {
                Some(id) => Ok(Some(id)),
                None => match create {
                    Some(file) => create_folder(client, file, &parent, segment, page_size)
                        .await
                        .map(Some),
                    None => Ok(None),
                },
            }
        }
        .await;
        let Some(id) = paths.check_parent(account, &parent, result)? else {
            return Ok(None);
        };
        paths.store(
            generation,
            key,
            ResolvedFolder {
                id: id.clone(),
                parent,
            },
        );
        parent = id;
    }
    Ok(Some(parent))
}

/// LUP-B14/B18: every child of `base + relative_dir`, read-only. `Ok(None)`
/// when the directory does not exist yet; every page is read so the
/// end-of-job comparison sees the whole folder.
// reuse-ignore: read-only target-directory listing for LUP-B18; expand_entry is download enqueue expansion (different domains)
pub(crate) async fn list_target_children<T: ApiTransport, S: Sleeper>(
    client: &Client<T, S>,
    paths: &FolderPaths,
    account: &AccountScope,
    base: Option<&EntryId>,
    relative_dir: &str,
    watch: Option<&dyn ReadWatch>,
) -> Result<Option<Vec<mypikpak_core::transfers::ports::UploadTargetChild>>, DomainError> {
    use mypikpak_core::transfers::ports::UploadTargetChild;
    let Some(parent) = resolve_path(
        client,
        paths,
        account,
        base,
        relative_dir,
        true,
        watch,
        None,
    )
    .await?
    else {
        return Ok(None);
    };
    let filter_json = filters(Some(false), None, None)?;
    let mut token = None;
    let mut seen = BTreeSet::new();
    let mut children = Vec::new();
    for _ in 0..MAX_FOLDER_PAGES {
        let result = client
            .list_files_for(
                &parent,
                JOB_PAGE_SIZE,
                filter_json.clone(),
                token.as_deref(),
                watch,
            )
            .await;
        let (files, next, _) = paths.check_parent(account, &parent, result)?;
        for file in &files {
            let entry = decode_entry(file).map_err(|_| DomainError::DriveInvalidResponse)?;
            if file.trashed == Some(true) {
                if entry.kind == EntryKind::Folder {
                    paths.forget_id(account, &entry.id.0);
                }
                continue;
            }
            children.push(UploadTargetChild {
                name: entry.name,
                size: file.size.unwrap_or(0),
                folder: entry.kind == EntryKind::Folder,
            });
        }
        match next {
            None => return Ok(Some(children)),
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

async fn find_folder<T: ApiTransport, S: Sleeper>(
    client: &Client<T, S>,
    file: Option<&dyn ReadWatch>,
    parent: &str,
    name: &str,
    page_size: u32,
) -> Result<Option<String>, DomainError> {
    let found = find_child(
        client,
        file,
        parent,
        name,
        MAX_FOLDER_PAGES,
        page_size,
        &|entry, _| entry.kind == EntryKind::Folder,
    )
    .await?;
    Ok(found.map(|(entry, _)| entry.id.0))
}

/// One `DRV-03`-style page walk of `parent` collecting the first non-folder
/// child named `name`. `max_pages` bounds the walk; a repeated page token is
/// a malformed answer, never an infinite loop.
#[allow(clippy::type_complexity)]
pub(crate) async fn find_child<T: ApiTransport, S: Sleeper>(
    client: &Client<T, S>,
    file: Option<&dyn ReadWatch>,
    parent: &str,
    name: &str,
    max_pages: usize,
    page_size: u32,
    accept: &(dyn Fn(&DriveEntry, &crate::wire::FileWire) -> bool + Sync),
) -> Result<Option<(DriveEntry, Option<u64>)>, DomainError> {
    let filter_json = filters(Some(false), None, None)?;
    let mut token = None;
    let mut seen = BTreeSet::new();
    for _ in 0..max_pages {
        let (files, next, _) = client
            .list_files_for(
                parent,
                page_size,
                filter_json.clone(),
                token.as_deref(),
                file,
            )
            .await?;
        for file in &files {
            let entry = decode_entry(file).map_err(|_| DomainError::DriveInvalidResponse)?;
            if file.trashed != Some(true) && entry.name == name && accept(&entry, file) {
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
    file: &PacedFile<'_>,
    parent: &str,
    name: &str,
    page_size: u32,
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
    let pass = file.pass().await?;
    let created = match file.create(client, create, pass).await {
        Ok(response) => created_folder_id(&response.body),
        Err(failure) if failure.error == DomainError::MutationUnknown => None,
        Err(failure) => return Err(failure.error),
    };
    if let Some(id) = created {
        return Ok(id);
    }
    // LUP-B23/B24/B29: do not send a check by name once the gate has closed.
    if file.is_cut() {
        return Err(DomainError::OutcomeUnknown);
    }
    // PV-30: an ambiguous create that the re-list cannot confirm must
    // reach core as the ambiguous outcome it recognizes (the transfer
    // engine does not know `MutationUnknown`), never as a fake failure
    // and never as a second create.
    find_folder(client, Some(file), parent, name, page_size)
        .await?
        .ok_or(DomainError::OutcomeUnknown)
}

/// The DRV-06 200 body nests the full file object; a folder id is only
/// taken from a genuine folder entry.
fn created_folder_id(body: &serde_json::Value) -> Option<String> {
    let file = decode_file(body.get("file")?).ok()?;
    let entry = decode_entry(&file).ok()?;
    (file.trashed != Some(true) && entry.kind == EntryKind::Folder && !entry.id.0.is_empty())
        .then_some(entry.id.0)
}

#[cfg(test)]
mod ba18_tests {
    use super::*;
    use crate::transport::{ApiRequest, ApiResponse, TransportFuture};
    use std::sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    };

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

    #[tokio::test]
    async fn find_folder_rejects_duplicate_cursor() {
        let calls = Arc::new(AtomicUsize::new(0));
        let transport = RepeatingCursor(calls.clone());
        let client = Client::new(transport);
        assert_eq!(
            find_folder(&client, None, "parent", "missing", FOLDER_PAGE_SIZE).await,
            Err(DomainError::DriveInvalidResponse)
        );
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    #[derive(Default)]
    struct FolderServer {
        id: Mutex<Option<String>>,
        creates: AtomicUsize,
        trashed: AtomicBool,
    }

    /// `ensure_relative_dir` for one upload behind a gate of its own.
    // reuse-ignore: test shorthand of ensure_relative_dir with an unbound gate
    async fn ensure_pics(
        client: &Client<Arc<FolderServer>>,
        paths: &FolderPaths,
        account: &AccountScope,
    ) -> Result<String, DomainError> {
        let operation = mypikpak_domain::transfers::OperationId("op".to_owned());
        let file = PacedFile::new(
            Arc::new(mypikpak_core::transfers::UploadPace::unbound()),
            &operation,
        );
        ensure_relative_dir(client, &file, paths, account, None, "pics", true).await
    }

    fn folder_row(id: &str) -> serde_json::Value {
        serde_json::json!({"id": id, "name": "pics", "kind": "drive#folder", "phase": "PHASE_TYPE_COMPLETE"})
    }

    impl ApiTransport for FolderServer {
        fn send<'a>(&'a self, request: ApiRequest) -> TransportFuture<'a> {
            Box::pin(async move {
                if request.method == "POST" {
                    let id = format!("created-{}", self.creates.fetch_add(1, Ordering::SeqCst));
                    *lock(&self.id) = Some(id.clone());
                    return Ok(ApiResponse {
                        status: 200,
                        body: serde_json::json!({"file": folder_row(&id)}),
                    });
                }
                let parent = request.query.iter().find(|(key, _)| key == "parent_id");
                let id = lock(&self.id).clone();
                tokio::task::yield_now().await;
                if let Some((_, parent)) = parent.filter(|(_, value)| !value.is_empty()) {
                    if id.as_deref() != Some(parent.as_str()) {
                        return Ok(ApiResponse {
                            status: 404,
                            body: serde_json::json!({}),
                        });
                    }
                    return Ok(ApiResponse {
                        status: 200,
                        body: serde_json::json!({"files": []}),
                    });
                }
                let files: Vec<_> = id
                    .as_deref()
                    .into_iter()
                    .map(|id| {
                        let mut row = folder_row(id);
                        row["trashed"] = self.trashed.load(Ordering::SeqCst).into();
                        row
                    })
                    .collect();
                Ok(ApiResponse {
                    status: 200,
                    body: serde_json::json!({"files": files}),
                })
            })
        }
    }

    #[tokio::test]
    async fn lup_b2_13_folder_cache_is_account_scoped_and_clears_on_sign_out() {
        let server_a = Arc::new(FolderServer::default());
        let server_b = Arc::new(FolderServer::default());
        *lock(&server_a.id) = Some("folder-a".to_owned());
        *lock(&server_b.id) = Some("folder-b".to_owned());
        let a = Client::new(server_a);
        let b = Client::new(server_b);
        let account_a = "account-a".to_owned();
        let account_b = "account-b".to_owned();
        let paths = FolderPaths::default();
        assert_eq!(
            ensure_pics(&a, &paths, &account_a).await,
            Ok("folder-a".to_owned())
        );
        assert_eq!(
            ensure_pics(&b, &paths, &account_b).await,
            Ok("folder-b".to_owned())
        );
        paths.clear_account(&account_a);
        assert_eq!(paths.len(), 1);
        let key = FolderKey {
            account: account_a,
            base: None,
            path: "/pics".to_owned(),
        };
        assert!(!lock(&paths.cache).ids.contains_key(&key));
    }

    #[tokio::test]
    async fn lup_b2_13_deleted_folder_id_is_forgotten_and_recreated_folder_is_found() {
        let server = Arc::new(FolderServer::default());
        *lock(&server.id) = Some("old".to_owned());
        let client = Client::new(server.clone());
        let account = "account-a".to_owned();
        let paths = FolderPaths::default();
        assert!(
            list_target_children(&client, &paths, &account, None, "pics", None)
                .await
                .is_ok()
        );
        *lock(&server.id) = Some("new".to_owned());
        assert!(matches!(
            list_target_children(&client, &paths, &account, None, "pics", None).await,
            Err(DomainError::DriveNotFound)
        ));
        assert_eq!(
            ensure_pics(&client, &paths, &account).await,
            Ok("new".to_owned())
        );
        assert_eq!(server.creates.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn lup_b2_13_reported_trashed_folder_is_forgotten() {
        let server = Arc::new(FolderServer::default());
        *lock(&server.id) = Some("old".to_owned());
        let client = Client::new(server.clone());
        let account = "account-a".to_owned();
        let paths = FolderPaths::default();
        assert_eq!(
            ensure_pics(&client, &paths, &account).await,
            Ok("old".to_owned())
        );
        server.trashed.store(true, Ordering::SeqCst);
        let children = list_target_children(&client, &paths, &account, None, "", None)
            .await
            .unwrap()
            .unwrap();
        assert!(children.is_empty());
        assert_eq!(paths.len(), 0);
    }

    #[tokio::test]
    async fn lup_b2_14_concurrent_jobs_share_one_folder_create() {
        let server = Arc::new(FolderServer::default());
        let client = Client::new(server.clone());
        let account = "account-a".to_owned();
        let paths = FolderPaths::default();
        let (first, second) = tokio::join!(
            ensure_pics(&client, &paths, &account),
            ensure_pics(&client, &paths, &account),
        );
        assert_eq!(first, Ok("created-0".to_owned()));
        assert_eq!(second, first);
        assert_eq!(server.creates.load(Ordering::SeqCst), 1);
    }
}
