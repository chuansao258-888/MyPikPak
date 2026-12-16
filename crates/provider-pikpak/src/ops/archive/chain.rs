//! Archive virtual-directory chain (ARC-B1, ARC-B3) shared by listing and
//! extraction: the per-(archive, token) in-memory chain cache, seeded with
//! the unchanged `params.global_file_root` as the virtual root folder id
//! (as the official desktop client does), plus the token-expiry
//! classification and the token-carrying read. The unzip password is
//! passed through per request and never kept in the cache (PV-12/API-I18);
//! `x-global-file-token` travels as a `SecretText` header.
//!
//! Reads report `ChainError::TokenExpired` for `global_file_token_invalid`
//! so the caller can renew the chain once (PV4-10) instead of surfacing a
//! wrong-password answer.

use std::collections::VecDeque;

use mypikpak_domain::error::DomainError;

use crate::ops::client::request;
use crate::transport::{ApiRequest, SecretText};
use crate::wire::error::token_invalid;

/// Named cap of cached archive chains; the oldest entry is evicted first.
pub(crate) const CHAIN_CACHE_CAP: usize = crate::transport::tuning::CHAIN_CACHE_CAP;
/// Named cap of walked folder ids inside one chain.
pub(crate) const CHAIN_FOLDER_CAP: usize = crate::transport::tuning::CHAIN_FOLDER_CAP;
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

/// ARC-B1 result (`archive_route`): everything the chain needs beyond the
/// request itself, read from the object and never constructed.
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
