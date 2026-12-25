mod download_link;
mod magnet_link;
mod popup;
mod share_link;
mod throttle;
mod tokens;

pub use download_link::{
    ClipboardDownloadLink, ClipboardLinkKind, clipboard_group_digest,
    parse_clipboard_download_link, parse_clipboard_download_links,
};
pub use magnet_link::{MagnetLink, extract_magnet_from_args, parse_magnet_link};
pub use popup::{ClipboardPopupDedup, MAX_POPUP_LINKS, MainPresence, POPUP_DEDUP_WINDOW_MS};
pub use share_link::{MAX_CLIPBOARD_CHARS, ShareLink, normalize_share_code, parse_share_link};
pub use throttle::FocusThrottle;

/// CLIP-1a: window-focus clipboard reads are throttled to at most one per
/// this interval (user ruling 2026-12-02: no faster than every 2 s).
pub use crate::limits::FOCUS_READ_INTERVAL_MS;
