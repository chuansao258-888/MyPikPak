pub mod fit;
pub mod reveal;
mod service;
mod tauri;

pub use fit::{WindowFitInput, compute_fit_logical_size};
pub use reveal::{RevealTrigger, ViewerReveal, ViewerRevealGate, WindowShower};
pub use service::*;
pub use tauri::TauriViewerWindows;
