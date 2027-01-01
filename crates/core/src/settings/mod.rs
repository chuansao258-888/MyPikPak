pub mod apply;
pub mod cache;
pub mod ports;
pub mod proxy;
pub mod registry;
pub mod service;
pub mod update;
pub mod wallpaper;

pub use ports::{
    BuildInfo, CliSwitch, DefaultDownloadDirectory, DirectoryGrantPort, LoadedPreferences,
    LoginItemPort, MagnetProtocolPort, NotificationPort, PickedWallpaper, PreferenceStore,
    ProxyConsumer, ProxyTester, ResolvedDirectory, RuntimeConsumers, SearchCachePort, SecretStore,
    SettingsClock, SettingsFuture, SettingsPorts, StoredPreference, StoredPreferenceValue,
    UpdateFeed, WallpaperImage, WallpaperSource, WallpaperStore,
};
pub use service::SettingsService;

pub const PROXY_PASSWORD_SLOT: &str = "network.proxy.password";
pub const UPDATE_OPERATION: &str = "desktop.update.check";
