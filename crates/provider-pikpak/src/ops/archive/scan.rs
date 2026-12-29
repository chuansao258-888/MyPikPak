//! Shared ARC-B3 primitives: folder paging with the `SecretText` token
//! header, the per-operation folder scanner (PV4-04), the bounded segment
//! walk (PV4-02/PV4-03) and the grouped selection-id resolution.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Mutex;

use mypikpak_core::cloud::state::MAX_ARCHIVE_PATHS;
use mypikpak_core::sync::lock;
use mypikpak_domain::error::DomainError;

use crate::ops::archive::chain::{
    ChainCache, ChainError, ChainSnapshot, PASSWORD_QUERY, chain_request, classify,
};
use crate::ops::client::{Client, add_query, filters};
use crate::transport::{ApiTransport, SecretText, Sleeper};
use crate::wire::{FileWire, decode_page};

/// ARC-B3: the official in-archive page width.
pub(crate) const ARCHIVE_PAGE_SIZE: u32 = mypikpak_domain::limits::API_PAGE_SCAN_ITEMS;
/// One folder scan pages at most this many reads per operation.
pub(crate) const WALK_PAGE_CAP: usize = crate::transport::tuning::WALK_PAGE_CAP;
/// A member path deeper than this cannot be walked (bounded recursion).
pub(crate) const WALK_DEPTH_CAP: usize = mypikpak_domain::limits::FOLDER_MAX_DEPTH;

/// One ARC-B3 page.
pub(crate) async fn list_children<T: ApiTransport, S: Sleeper>(
    client: &Client<T, S>,
    folder_id: &str,
    token: &SecretText,
    password: &str,
    cursor: Option<&str>,
) -> Result<(Vec<FileWire>, Option<String>), ChainError> {
    let mut query = vec![
        ("parent_id".to_owned(), folder_id.to_owned()),
        ("limit".to_owned(), ARCHIVE_PAGE_SIZE.to_string()),
        ("with_audit".to_owned(), "true".to_owned()),
        ("filters".to_owned(), filters(Some(false), None, None)?),
        (PASSWORD_QUERY.to_owned(), password.to_owned()),
    ];
    if let Some(token_value) = cursor {
        add_query(&mut query, "page_token", token_value);
    }
    let request = chain_request("GET", "/drive/v1/files", query, token);
    let response = client
        .read_detailed(request, None)
        .await
        .map_err(classify)?;
    let page = decode_page(&response.body)
        .map_err(|_| ChainError::Domain(DomainError::DriveInvalidResponse))?;
    let next = page.next_page_token.filter(|value| !value.is_empty());
    // PV-05: a token that repeats the request cursor is a cycling server.
    if cursor.is_some() && cursor == next.as_deref() {
        return Err(ChainError::Domain(DomainError::DriveInvalidResponse));
    }
    Ok((page.files.unwrap_or_default(), next))
}

/// Per-operation folder scan: every archive folder is listed at most once
/// (PV4-04); pages continue where the previous lookup stopped and stop as
/// soon as all requested names are found.
pub(crate) struct ChainScanner {
    token: SecretText,
    password: String,
    indexes: HashMap<String, FolderIndex>,
}

#[derive(Default)]
struct FolderIndex {
    rows: Vec<FileWire>,
    next: Option<String>,
    done: bool,
    pages: usize,
}

impl ChainScanner {
    pub(crate) fn new(token: &SecretText, password: &str) -> Self {
        Self {
            token: token.clone(),
            password: password.to_owned(),
            indexes: HashMap::new(),
        }
    }

    /// Exact-name lookup for one or many members of the same folder,
    /// paged at most once per folder in total. Unsafe rows (PV4-02) are
    /// never selectable or walkable.
    pub(crate) async fn lookup<T: ApiTransport, S: Sleeper>(
        &mut self,
        client: &Client<T, S>,
        folder_id: &str,
        name: &str,
    ) -> Result<Option<FileWire>, ChainError> {
        let found = self
            .lookup_many(client, folder_id, std::slice::from_ref(&name.to_owned()))
            .await?;
        Ok(found.get(name).cloned())
    }

    pub(crate) async fn lookup_many<T: ApiTransport, S: Sleeper>(
        &mut self,
        client: &Client<T, S>,
        folder_id: &str,
        names: &[String],
    ) -> Result<BTreeMap<String, FileWire>, ChainError> {
        let key = folder_id.to_owned();
        let mut pending: BTreeSet<String> = names.iter().cloned().collect();
        let mut found: BTreeMap<String, FileWire> = BTreeMap::new();
        let mut scanned = 0_usize;
        loop {
            {
                let index = self.indexes.entry(key.clone()).or_default();
                for row in &index.rows[scanned..] {
                    let Some(name) = row.name.as_deref() else {
                        continue;
                    };
                    if pending.contains(name)
                        && is_safe_member_name(name)
                        && row.id.as_deref().is_some_and(|id| !id.is_empty())
                    {
                        // First safe row with the exact name wins.
                        found.insert(name.to_owned(), row.clone());
                        pending.remove(name);
                    }
                }
                scanned = index.rows.len();
            }
            if pending.is_empty() {
                return Ok(found);
            }
            let (next, exhausted) = match self.indexes.get(&key) {
                Some(index) => (
                    index.next.clone(),
                    index.done || index.pages >= WALK_PAGE_CAP,
                ),
                None => return Ok(found),
            };
            if exhausted {
                return Ok(found);
            }
            let (rows, following) =
                list_children(client, &key, &self.token, &self.password, next.as_deref()).await?;
            let index = self.indexes.entry(key.clone()).or_default();
            index.rows.extend(rows);
            index.pages += 1;
            index.done = following.is_none();
            index.next = following;
        }
    }
}

/// Walk `inner_path` one segment at a time from the deepest cached prefix,
/// exact-matching names. Every segment, including the final one, must be a
/// folder (PV4-03): listing a file path is `DriveNotFound`. Returns the
/// final id plus every walked prefix (including the full path) so the
/// caller caches them; a missing segment is `DriveNotFound` as well.
pub(crate) async fn walk_to_folder<T: ApiTransport, S: Sleeper>(
    client: &Client<T, S>,
    scanner: &mut ChainScanner,
    snapshot: &ChainSnapshot,
    inner_path: &str,
) -> Result<(String, Vec<(String, String)>), ChainError> {
    let segments: Vec<&str> = inner_path.split('/').collect();
    if segments.len() > WALK_DEPTH_CAP || segments.iter().any(|segment| segment.is_empty()) {
        return Err(DomainError::InvalidInput.into());
    }
    let mut current = snapshot.root_folder.clone();
    let mut start = 0;
    for end in (1..segments.len()).rev() {
        let prefix = segments[..end].join("/");
        if let Some((_, found)) = snapshot.folders.iter().find(|(path, _)| *path == prefix) {
            current = found.clone();
            start = end;
            break;
        }
    }
    let mut discovered = Vec::new();
    for index in start..segments.len() {
        let child = scanner
            .lookup(client, &current, segments[index])
            .await?
            .filter(|child| child.kind.as_deref() == Some("drive#folder"))
            .ok_or(ChainError::Domain(DomainError::DriveNotFound))?;
        let child_id = child
            .id
            .as_deref()
            .filter(|id| !id.is_empty())
            .ok_or(ChainError::Domain(DomainError::DriveInvalidResponse))?
            .to_owned();
        let prefix = segments[..=index].join("/");
        discovered.push((prefix, child_id.clone()));
        current = child_id;
    }
    Ok((current, discovered))
}

/// Resolve an inner folder path against the snapshot cache, walking what is
/// missing and caching every walked prefix including the final folder.
/// The cache lock is never held across an await (Send-port invariant).
pub(crate) async fn resolve_folder_path<T: ApiTransport, S: Sleeper>(
    client: &Client<T, S>,
    cache: &Mutex<ChainCache>,
    scanner: &mut ChainScanner,
    archive_id: &str,
    token: &SecretText,
    snapshot: &ChainSnapshot,
    inner_path: &str,
) -> Result<String, ChainError> {
    if inner_path.is_empty() {
        return Ok(snapshot.root_folder.clone());
    }
    if let Some((_, cached)) = snapshot.folders.iter().find(|(path, _)| path == inner_path) {
        return Ok(cached.clone());
    }
    let (folder, discovered) = walk_to_folder(client, scanner, snapshot, inner_path).await?;
    if !discovered.is_empty() {
        lock(cache).remember_folders(archive_id, token, discovered);
    }
    Ok(folder)
}

/// Selection paths resolve to concrete ids before any write. Parent folders
/// are grouped and each is listed exactly once per operation (PV4-04);
/// a missing (or unsafe-named) path rejects with `InvalidInput` unsent,
/// and so does a resolved set above `MAX_ARCHIVE_PATHS`.
/// Everything one selection resolution needs after the chain is open.
pub(crate) struct SelectionContext<'a> {
    pub(crate) token: &'a SecretText,
    pub(crate) password: &'a str,
    pub(crate) archive_id: &'a str,
    pub(crate) selected_paths: &'a [String],
}

pub(crate) async fn selection_ids<T: ApiTransport, S: Sleeper>(
    client: &Client<T, S>,
    cache: &Mutex<ChainCache>,
    scanner: &mut ChainScanner,
    snapshot: &ChainSnapshot,
    context: &SelectionContext<'_>,
) -> Result<Vec<String>, ChainError> {
    let token = context.token;
    let password = context.password;
    let archive_id = context.archive_id;
    let selected_paths = context.selected_paths;
    let mut ids: Vec<String> = Vec::new();
    if selected_paths.is_empty() {
        // "All": the root's own children, paged to the named bound.
        let mut cursor: Option<String> = None;
        for _ in 0..WALK_PAGE_CAP {
            let (files, next) = list_children(
                client,
                &snapshot.root_folder,
                token,
                password,
                cursor.as_deref(),
            )
            .await?;
            ids.extend(
                files
                    .into_iter()
                    .filter(|file| file.id.as_deref().is_some_and(|id| !id.is_empty()))
                    .filter(|file| is_safe_member_name(file.name.as_deref().unwrap_or_default()))
                    .filter_map(|file| file.id),
            );
            if ids.len() > MAX_ARCHIVE_PATHS {
                return Err(DomainError::InvalidInput.into());
            }
            match next {
                None => {
                    cursor = None;
                    break;
                }
                Some(token_value) => cursor = Some(token_value),
            }
        }
        if cursor.is_some() {
            return Err(DomainError::DrivePaginationLimit.into());
        }
    } else {
        let mut parents: Vec<&str> = Vec::new();
        let mut leaves: Vec<(&str, String)> = Vec::with_capacity(selected_paths.len());
        for path in selected_paths {
            let (parent, leaf) = match path.rsplit_once('/') {
                Some((parent, leaf)) => (parent, leaf),
                None => ("", path.as_str()),
            };
            if leaf.is_empty() || !is_safe_member_name(leaf) {
                return Err(DomainError::InvalidInput.into());
            }
            if !parents.contains(&parent) {
                parents.push(parent);
            }
            leaves.push((parent, leaf.to_owned()));
        }
        let mut folder_of: HashMap<&str, String> = HashMap::with_capacity(parents.len());
        for parent in &parents {
            let folder =
                resolve_folder_path(client, cache, scanner, archive_id, token, snapshot, parent)
                    .await?;
            folder_of.insert(*parent, folder);
        }
        // Folder groups keep first-seen order: the paging sequence is
        // deterministic (CLEAN-01, TEST-01 — no iteration-order flakes).
        let mut names_by_folder: Vec<(String, Vec<String>)> = Vec::new();
        for (parent, leaf) in &leaves {
            let folder = folder_of[parent].clone();
            match names_by_folder
                .iter_mut()
                .find(|(known, _)| *known == folder)
            {
                Some((_, names)) => names.push(leaf.clone()),
                None => names_by_folder.push((folder, vec![leaf.clone()])),
            }
        }
        let mut id_of: BTreeMap<(String, String), String> = BTreeMap::new();
        for (folder, names) in &names_by_folder {
            let found = scanner.lookup_many(client, folder, names).await?;
            for name in names {
                let row = found.get(name).ok_or(DomainError::InvalidInput)?;
                id_of.insert(
                    (folder.clone(), name.clone()),
                    row.id.as_deref().unwrap_or_default().to_owned(),
                );
            }
        }
        for (parent, leaf) in &leaves {
            let folder = &folder_of[parent];
            let id = id_of
                .get(&(folder.clone(), leaf.clone()))
                .cloned()
                .filter(|id| !id.is_empty())
                .ok_or(ChainError::Domain(DomainError::DriveInvalidResponse))?;
            ids.push(id);
        }
    }
    if ids.is_empty() || ids.len() > MAX_ARCHIVE_PATHS {
        return Err(DomainError::InvalidInput.into());
    }
    Ok(ids)
}

/// A member name is unsafe when it is empty, `.` or `..`, or contains a
/// separator, NUL or control character (PV4-02). An unsafe row is skipped
/// in listings — a name merely containing `..` (e.g. `v1..2.zip`) stays a
/// normal selectable member.
pub(crate) fn is_safe_member_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains(['/', '\\'])
        && !name.chars().any(char::is_control)
}
