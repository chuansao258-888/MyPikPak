pub mod account;
mod assemblies;
mod assembly;
mod close_guard;
mod development;
pub mod notifications;
pub mod power;
mod search;
pub mod settings;
mod setup;
mod state;
mod streams;

pub use assemblies::{DesktopUploads, SearchAssembly, TransferAssembly};
pub use notifications::NotificationBridge;
pub use settings::{
    SettingsAssembly, UnavailablePreferenceStore, is_valid_wallpaper_token, wallpaper_preview_url,
};
pub use setup::{
    APP_IDENTIFIER, DATABASE_FILE, bootstrap_database_path, data_dir, prune_wallpapers,
    read_boot_render_flags, setup,
};
pub use state::AppState;
pub use streams::{StreamKind, WindowStreams};
