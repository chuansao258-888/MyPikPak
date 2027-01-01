// `#[tauri::command]` on async commands with reference arguments expands a
// dead type probe that calls the unreachable macro (tauri-macros wrapper.rs),
// so clippy::unreachable cannot be denied at crate root for these modules. The
// G0 BE-R8 ratchet still fails any raw unreachable/todo/unimplemented macro
// call here (desktop baseline 0).
#![allow(clippy::unreachable)]
pub mod account;
pub mod archive;
pub mod capability;
pub mod clip_share;
pub mod cloud;
pub mod collections;
pub mod diagnostics;
pub mod drive;
pub mod duplicates;
pub mod library;
pub mod page_snapshot;
pub mod pins;
pub mod play_history;
pub mod playback;
pub mod playback_media;
pub mod player;
pub mod search;
pub mod server_subtitle;
pub mod session;
pub mod settings;
pub mod share;
pub mod subtitle_ai;
pub mod transfers;
pub mod trash;
pub mod window;
