pub mod account;
mod assemblies;
mod assembly;
mod auth_browser;
mod close_guard;
mod development;
mod media_handles;
pub mod notifications;
mod pikpak;
mod pikpak_real;
pub mod playback;
mod playback_disabled;
pub mod power;
mod search;
pub mod settings;
mod setup;
mod state;
mod streams;

pub use assemblies::{DesktopUploads, SearchAssembly, TransferAssembly, UploadPicker};
pub use media_handles::{
    MEDIA_HANDLE_MAX_BYTES, MEDIA_HANDLE_MAX_ITEMS, MediaHandleRegistry, extract_media_handle,
    is_valid_media_handle, media_handle_url,
};
pub use notifications::NotificationBridge;
pub use pikpak::{PikPakPorts, build_pikpak_state, build_pikpak_state_with_catalog};
#[doc(hidden)]
pub use pikpak_real::{RealPorts, assemble_ports};
pub use playback::{PlaybackAssembly, WorkspaceFeedbackHub};
pub use settings::{
    SettingsAssembly, UnavailablePreferenceStore, is_valid_wallpaper_token, wallpaper_preview_url,
};
pub use setup::{
    APP_IDENTIFIER, DATABASE_FILE, HostServices, bootstrap_database_path, data_dir,
    production_host_services, production_state, prune_wallpapers, read_boot_render_flags, setup,
};
pub use state::AppState;
pub use streams::{StreamKind, WindowStreams};
