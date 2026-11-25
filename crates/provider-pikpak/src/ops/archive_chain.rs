//! Archive virtual-directory chain (ARC-B1..B3) shared by listing and
//! extraction: metadata read, virtual-root resolution, a folder scanner that
//! lists each folder at most once per operation, bounded segment walk and
//! the per-(archive, token) in-memory chain cache. The unzip password is
//! passed through per request and never kept in the cache (PV-12/API-I18);
//! `x-global-file-token` travels as a `SecretText` header.
//!
//! Reads report `ChainError::TokenExpired` for `global_file_token_invalid`
//! so the caller can renew the chain once (PV4-10) instead of surfacing a
//! wrong-password answer.

use std::collections::VecDeque;

use mypikpak_domain::error::DomainError;

use crate::ops::client::{Client, request};
use crate::transport::{ApiRequest, ApiTransport, SecretText, Sleeper};
use crate::wire::error::token_invalid;
use crate::wire::{decode_file, decode_page};

/// Named cap of cached archive chains; the oldest entry is evicted first.
pub(crate) const CHAIN_CACHE_CAP: usize = 16;
/// Named cap of walked folder ids inside one chain.
pub(crate) const CHAIN_FOLDER_CAP: usize = 128;
pub(crate) const TOKEN_HEADER: &str = "x-global-file-token";
pub(crate) const PASSWORD_QUERY: &str = "unzip_password";

/// A chain read either fails with a domain error or reports an expired
/// `global_file_token`; the latter is renewed once, never told as a
/// password problem (PV4-10).
pub(crate) enum ChainError {
    Domain(DomainError),
    TokenExpired,
}

impl From<DomainError> for ChainError {
    fn from(error: DomainError) -> Self {
        ChainError::Domain(error)
    }
}

/// Route a `read_detailed` failure: the token-expiry business code outranks
/// its generic 4xx mapping (PV4-10).
pub(crate) fn classify(failure: (DomainError, Option<crate::wire::WireError>)) -> ChainError {
    match failure {
        (_, Some(wire)) if token_invalid(&wire) => ChainError::TokenExpired,
        (error, _) => ChainError::Domain(error),
    }
}

/// ARC-B1 result: everything the chain needs beyond the request itself.
pub(crate) struct ChainMeta {
    pub(crate) archive_name: String,
    pub(crate) token: SecretText,
    pub(crate) root_param: String,
}

/// Lock-free snapshot of one chain for the async walk (std Mutex guards
/// must not be held across awaits in a `Send` future).
#[derive(Clone)]
pub(crate) struct ChainSnapshot {
    pub(crate) root_folder: String,
    pub(crate) archive_name: String,
    /// `inner path -> folder id`; the empty path is the virtual root.
    pub(crate) folders: VecDeque<(String, String)>,
}

/// One cached (archive, token) chain: virtual root plus walked folder ids.
struct CachedChain {
    archive_id: String,
    token: SecretText,
    snapshot: ChainSnapshot,
}

impl std::fmt::Debug for CachedChain {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("CachedChain")
            .field("archive_id", &self.archive_id)
            .field("token", &self.token)
            .field("walked_folders", &self.snapshot.folders.len())
            .finish()
    }
}

/// Insertion-ordered FIFO of chains keyed by `(archive, token)`.
#[derive(Default)]
pub(crate) struct ChainCache {
    chains: VecDeque<CachedChain>,
}

impl std::fmt::Debug for ChainCache {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ChainCache")
            .field("chains", &self.chains.len())
            .finish()
    }
}

impl ChainCache {
    pub(crate) fn snapshot(&self, archive_id: &str, token: &SecretText) -> Option<ChainSnapshot> {
        self.chains
            .iter()
            .find(|chain| chain.archive_id == archive_id && &chain.token == token)
            .map(|chain| ChainSnapshot {
                root_folder: chain.snapshot.root_folder.clone(),
                archive_name: chain.snapshot.archive_name.clone(),
                folders: chain.snapshot.folders.clone(),
            })
    }

    /// Newest chain for the archive regardless of token: a paged listing
    /// (PV4-05) reuses it instead of re-reading ARC-B1 per page.
    pub(crate) fn newest_for(&self, archive_id: &str) -> Option<(SecretText, ChainSnapshot)> {
        self.chains
            .iter()
            .rev()
            .find(|chain| chain.archive_id == archive_id)
            .map(|chain| (chain.token.clone(), chain.snapshot.clone()))
    }

    pub(crate) fn put_root(
        &mut self,
        archive_id: &str,
        token: &SecretText,
        root: &str,
        archive_name: &str,
    ) {
        let folders = VecDeque::from([(String::new(), root.to_owned())]);
        let snapshot = ChainSnapshot {
            root_folder: root.to_owned(),
            archive_name: archive_name.to_owned(),
            folders,
        };
        if let Some(chain) = self
            .chains
            .iter_mut()
            .find(|chain| chain.archive_id == archive_id && &chain.token == token)
        {
            chain.snapshot = snapshot;
            return;
        }
        while self.chains.len() >= CHAIN_CACHE_CAP {
            self.chains.pop_front();
        }
        self.chains.push_back(CachedChain {
            archive_id: archive_id.to_owned(),
            token: token.clone(),
            snapshot,
        });
    }

    /// Persist newly walked folder prefixes; the root entry is never evicted.
    pub(crate) fn remember_folders(
        &mut self,
        archive_id: &str,
        token: &SecretText,
        discovered: Vec<(String, String)>,
    ) {
        let Some(chain) = self
            .chains
            .iter_mut()
            .find(|chain| chain.archive_id == archive_id && &chain.token == token)
        else {
            return;
        };
        for (path, folder_id) in discovered {
            if chain
                .snapshot
                .folders
                .iter()
                .any(|(known, _)| *known == path)
            {
                continue;
            }
            while chain.snapshot.folders.len() >= CHAIN_FOLDER_CAP {
                match chain
                    .snapshot
                    .folders
                    .iter()
                    .position(|(known, _)| !known.is_empty())
                {
                    Some(position) => {
                        chain.snapshot.folders.remove(position);
                    }
                    None => break,
                }
            }
            chain.snapshot.folders.push_back((path, folder_id));
        }
    }

    /// Auth/password/token failures invalidate the built chain.
    pub(crate) fn drop_archive(&mut self, archive_id: &str) {
        self.chains.retain(|chain| chain.archive_id != archive_id);
    }
}

/// ARC-B1: metadata read; the chain cannot proceed without the object's own
/// `params.global_file_token` / `params.global_file_root` (never guessed,
/// no `G__` prefix assumption per spec §2.8).
pub(crate) async fn read_chain_meta<T: ApiTransport, S: Sleeper>(
    client: &Client<T, S>,
    archive_id: &str,
    password: &str,
) -> Result<ChainMeta, ChainError> {
    let query = vec![
        ("usage".to_owned(), "ALL".to_owned()),
        (PASSWORD_QUERY.to_owned(), password.to_owned()),
    ];
    let mut request = request("GET", "/drive/v1/files", query, None);
    request.push_segment(archive_id);
    let response = client.read_detailed(request).await.map_err(classify)?;
    let file = decode_file(&response.body)
        .map_err(|_| ChainError::Domain(DomainError::DriveInvalidResponse))?;
    let param = |key: &str| {
        file.params
            .as_ref()
            .and_then(|params| params.get(key))
            .and_then(serde_json::Value::as_str)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
    };
    let token =
        param("global_file_token").ok_or(ChainError::Domain(DomainError::UnsupportedCapability))?;
    let root_param =
        param("global_file_root").ok_or(ChainError::Domain(DomainError::UnsupportedCapability))?;
    Ok(ChainMeta {
        archive_name: file.name.unwrap_or_default(),
        token: SecretText::new(token),
        root_param,
    })
}

/// ARC-B2: resolve the virtual root folder through `filters.id.in` — the id
/// comes from the archive object itself, never from a constructed prefix.
/// The observed request keeps the explicit empty `thumbnail_size=`.
pub(crate) async fn resolve_root_folder<T: ApiTransport, S: Sleeper>(
    client: &Client<T, S>,
    meta: &ChainMeta,
    password: &str,
) -> Result<String, ChainError> {
    let query = vec![
        ("parent_id".to_owned(), "*".to_owned()),
        ("limit".to_owned(), "100".to_owned()),
        ("thumbnail_size".to_owned(), String::new()),
        (
            "filters".to_owned(),
            serde_json::json!({"id": {"in": meta.root_param}}).to_string(),
        ),
        (PASSWORD_QUERY.to_owned(), password.to_owned()),
    ];
    let request = chain_request("GET", "/drive/v1/files", query, &meta.token);
    let response = client.read_detailed(request).await.map_err(classify)?;
    let page = decode_page(&response.body)
        .map_err(|_| ChainError::Domain(DomainError::DriveInvalidResponse))?;
    let root = page
        .files
        .unwrap_or_default()
        .into_iter()
        .find(|file| {
            file.kind.as_deref() == Some("drive#folder")
                && file.id.as_deref().is_some_and(|id| !id.is_empty())
        })
        .ok_or(ChainError::Domain(DomainError::DriveInvalidResponse))?;
    Ok(root.id.unwrap_or_default())
}

/// A drive read carrying the chain's `SecretText` token header (PV-12).
pub(crate) fn chain_request(
    method: &str,
    path: &str,
    query: Vec<(String, String)>,
    token: &SecretText,
) -> ApiRequest {
    let mut request = request(method, path, query, None);
    request
        .headers
        .push((TOKEN_HEADER.to_owned(), token.clone()));
    request
}
