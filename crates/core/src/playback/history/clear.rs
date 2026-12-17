use mypikpak_domain::playback::{HistoryClearScope, HistoryClearToken};

pub use crate::limits::CLEAR_TOKEN_LIMIT;

pub(super) struct TokenRecord {
    pub(super) token: HistoryClearToken,
    pub(super) session_id: String,
    pub(super) account: String,
    pub(super) scope: HistoryClearScope,
}
