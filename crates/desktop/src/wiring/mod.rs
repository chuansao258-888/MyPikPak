pub mod account;
mod assemblies;
mod assembly;
#[cfg(debug_assertions)]
mod auth_browser;
mod close_guard;
#[cfg(any(debug_assertions, feature = "dev-fake"))]
mod development;
mod media_handles;
pub mod notifications;
mod pikpak;
#[cfg(debug_assertions)]
mod pikpak_real;
pub mod playback;
mod playback_disabled;
pub mod power;
mod resolve_timeline;
mod restore_gate;
mod search;
pub mod settings;
mod setup;
mod state;
mod streams;
mod subtitle_link;
mod thumb_assembly;
mod thumbnail_handles;

pub use crate::platform::diag::{playback_timeline_mark, playback_timeline_open_start};
pub use assemblies::{DesktopUploads, SearchAssembly, TransferAssembly, UploadPicker};
pub use media_handles::{
    MEDIA_HANDLE_MAX_BYTES, MEDIA_HANDLE_MAX_ITEMS, MediaHandleRegistry, extract_media_handle,
    is_valid_media_handle, media_handle_url,
};
pub use notifications::NotificationBridge;
pub use pikpak::{PikPakPorts, build_pikpak_state, build_pikpak_state_with_catalog};
#[cfg(debug_assertions)]
#[doc(hidden)]
pub use pikpak_real::{RealPorts, assemble_ports};
pub use playback::{PlaybackAssembly, WorkspaceFeedbackHub, run_event_pump};
pub use settings::{
    SettingsAssembly, UnavailablePreferenceStore, is_valid_wallpaper_token, wallpaper_preview_url,
};
pub use setup::{
    APP_IDENTIFIER, DATABASE_FILE, DEV_APP_IDENTIFIER, HostServices, RELEASE_APP_IDENTIFIER,
    bootstrap_database_path, data_dir, production_host_services, production_state,
    prune_wallpapers, read_boot_render_flags, setup,
};
pub use state::AppState;
pub use streams::{StreamKind, WindowStreams};
pub use thumbnail_handles::{
    ThumbnailHandleRegistry, extract_thumb_handle, sniff_thumbnail_mime, thumb_handle_url,
};
