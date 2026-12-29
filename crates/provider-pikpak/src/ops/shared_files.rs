//! In-memory store of external share handles (LC-116).
//!
//! Each handle maps to `(share_id, pass_code_token)` for one account so codes,
//! passwords and tokens never leave the host. At most `SHARED_HANDLE_CAP`
//! handles are kept per account; the oldest one is evicted first.

use std::collections::VecDeque;
use std::sync::{
    Mutex,
    atomic::{AtomicU64, Ordering},
};

use mypikpak_core::share::TokenSource;
use mypikpak_core::sync::lock;
use mypikpak_domain::error::DomainError;

use crate::ops::client::{Client, filters, request};
use crate::transport::{ApiTransport, Sleeper};
use crate::wire::{FileWire, decode_page, next_token};

pub use mypikpak_domain::limits::SHARED_HANDLE_CAP;

static FALLBACK_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct SharedTarget {
    pub(crate) share_id: String,
    pub(crate) pass_code_token: String,
}

impl std::fmt::Debug for SharedTarget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SharedTarget")
            .field("share_id", &"[REDACTED]")
            .field("pass_code_token", &"[REDACTED]")
            .finish()
    }
}

struct StoredShare {
    account: String,
    handle: String,
    share_id: String,
    pass_code_token: String,
}

#[derive(Default)]
pub struct SharedFiles {
    token_source: Option<TokenSource>,
    entries: Mutex<VecDeque<StoredShare>>,
}

impl std::fmt::Debug for SharedFiles {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let len = lock(&self.entries).len();
        f.debug_struct("SharedFiles")
            .field("len", &len)
            .finish_non_exhaustive()
    }
}

impl SharedFiles {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_token_source(token_source: TokenSource) -> Self {
        Self {
            token_source: Some(token_source),
            entries: Mutex::default(),
        }
    }

    fn make_handle(&self) -> String {
        if let Some(source) = &self.token_source
            && let Some(token) = source()
            && !token.is_empty()
            && !token.contains(':')
        {
            return token;
        }
        let seq = FALLBACK_SEQ.fetch_add(1, Ordering::Relaxed).to_le_bytes();
        let mut entropy = [0u8; 16];
        if crate::platform::random::fill(&mut entropy[..8]).is_err() {
            entropy[..8].copy_from_slice(&seq);
        }
        entropy[8..].copy_from_slice(&seq);
        mypikpak_domain::ids::format_tag(&entropy, &[])
    }

    pub(crate) fn insert(
        &self,
        account: &str,
        share_id: String,
        pass_code_token: String,
    ) -> String {
        let handle = self.make_handle();
        let mut entries = lock(&self.entries);
        while entries
            .iter()
            .filter(|entry| entry.account == account)
            .count()
            >= SHARED_HANDLE_CAP
        {
            let Some(oldest) = entries.iter().position(|entry| entry.account == account) else {
                break;
            };
            entries.remove(oldest);
        }
        entries.push_back(StoredShare {
            account: account.to_owned(),
            handle: handle.clone(),
            share_id,
            pass_code_token,
        });
        handle
    }

    pub(crate) fn get(&self, account: &str, handle: &str) -> Option<SharedTarget> {
        let entries = lock(&self.entries);
        entries
            .iter()
            .find(|entry| entry.account == account && entry.handle == handle)
            .map(|entry| SharedTarget {
                share_id: entry.share_id.clone(),
                pass_code_token: entry.pass_code_token.clone(),
            })
    }

    pub(crate) fn lookup(&self, handle: &str) -> Option<SharedTarget> {
        let entries = lock(&self.entries);
        entries
            .iter()
            .find(|entry| entry.handle == handle)
            .map(|entry| SharedTarget {
                share_id: entry.share_id.clone(),
                pass_code_token: entry.pass_code_token.clone(),
            })
    }
}

/// Reads one `GET /drive/v1/share/detail` page using the DRV-01 envelope decoder.
/// Used by both `share_browse` and `playback::siblings` for shared folders.
pub(crate) async fn share_detail_files<T: ApiTransport, S: Sleeper>(
    client: &Client<T, S>,
    target: &SharedTarget,
    parent: &str,
    cursor: Option<&str>,
) -> Result<(Vec<FileWire>, Vec<&'static str>, Option<String>), DomainError> {
    let mut query = vec![
        ("share_id".to_owned(), target.share_id.clone()),
        ("parent_id".to_owned(), parent.to_owned()),
        ("pass_code_token".to_owned(), target.pass_code_token.clone()),
        ("limit".to_owned(), "100".to_owned()),
        ("thumbnail_size".to_owned(), "SIZE_LARGE".to_owned()),
        ("with_audit".to_owned(), "true".to_owned()),
        ("filters".to_owned(), filters(Some(false), None, None)?),
    ];
    if let Some(token) = cursor {
        query.push(("page_token".to_owned(), token.to_owned()));
    }
    let response = client
        .read(request("GET", "/drive/v1/share/detail", query, None))
        .await?;
    let page = decode_page(&response.body).map_err(|_| DomainError::DriveInvalidResponse)?;
    let next = next_token(&page);
    if cursor.is_some_and(|c| next.as_deref() == Some(c)) {
        return Err(DomainError::DriveInvalidResponse);
    }
    Ok((page.files.unwrap_or_default(), page.rejected_rows, next))
}

#[cfg(test)]
mod tests {
    use super::{SHARED_HANDLE_CAP, SharedFiles};

    #[test]
    fn lc116_the_oldest_handle_goes() {
        let store = SharedFiles::new();
        let mut handles = Vec::new();
        for index in 0..=SHARED_HANDLE_CAP {
            handles.push(store.insert("acct", format!("share-{index}"), format!("tok-{index}")));
        }
        assert_eq!(store.get("acct", &handles[0]), None);
        assert_eq!(store.lookup(&handles[0]), None);
        for (index, handle) in handles.iter().enumerate().skip(1) {
            let target = store.get("acct", handle).unwrap();
            assert_eq!(target.share_id, format!("share-{index}"));
            assert_eq!(target.pass_code_token, format!("tok-{index}"));
        }
        assert_eq!(store.get("other", &handles[SHARED_HANDLE_CAP]), None);
    }
}
