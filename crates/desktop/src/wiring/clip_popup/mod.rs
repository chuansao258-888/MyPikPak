//! CLD-POP: the independent clipboard popup window subsystem (R-CLD1/2).
//! `runtime` holds the shared de-dupe/payload state, `routing` is the single
//! listener entry point, `windows` is the Tauri host and popup creation.

mod routing;
mod runtime;
mod windows;

#[doc(hidden)]
pub use routing::clipboard_now_ms;
pub(crate) use routing::kind_label;
pub(crate) use runtime::ClipPopupRuntime;
#[doc(hidden)]
pub use runtime::ClipboardPopupHost;
pub use runtime::{
    ClipPopupItem, ClipPopupKind, ClipPopupPayload, ClipPopupSaveOrder, ClipPopupShare,
    ShareGrantValue,
};
pub(crate) use windows::install;

pub use mypikpak_core::clipboard::MainPresence;
