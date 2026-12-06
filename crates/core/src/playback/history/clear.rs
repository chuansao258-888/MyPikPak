use mypikpak_domain::playback::{HistoryClearScope, HistoryClearToken};

pub const CLEAR_TOKEN_LIMIT: usize = 64;

pub(super) struct TokenRecord {
    pub(super) token: HistoryClearToken,
    pub(super) session_id: String,
    pub(super) account: String,
    pub(super) scope: HistoryClearScope,
}
