use super::types::*;
use mypikpak_domain::{search::SearchFilter, session::AccountScope};

/// Server-side search seam; injected only when `search.query` has evidence
/// (P01 gate, M7-D01). Never a silent fallback for local failures.
pub trait SearchRemote: Send + Sync {
    fn query_server_files<'a>(
        &'a self,
        account: &'a AccountScope,
        keyword: &'a str,
        filter: Option<SearchFilter>,
        cursor: Option<&'a str>,
    ) -> SearchFuture<'a, mypikpak_domain::search::SearchPage>;
}
