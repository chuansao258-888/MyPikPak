mod download_link;
mod magnet_link;
mod share_link;
mod throttle;

pub use download_link::{ClipboardDownloadLink, ClipboardLinkKind, parse_clipboard_download_link};
pub use magnet_link::{MagnetLink, extract_magnet_from_args, parse_magnet_link};
pub use share_link::{MAX_CLIPBOARD_CHARS, ShareLink, parse_share_link};
pub use throttle::FocusThrottle;

/// CLIP-1a: window-focus clipboard reads are throttled to at most one per
/// this interval (user ruling 2026-12-02: no faster than every 2 s).
pub const FOCUS_READ_INTERVAL_MS: i64 = 2_000;
