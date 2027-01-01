//! Builds `SubtitleAiService` from its adapters and implements `SubtitleUpload`
//! over the library.

pub mod listener;
#[cfg(windows)]
pub mod grants;
#[cfg(windows)]
pub mod http;
#[cfg(windows)]
pub mod llama;
pub mod sound;
pub mod upload;
pub mod view;
