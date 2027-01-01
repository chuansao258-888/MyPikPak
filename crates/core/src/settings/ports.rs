use std::{collections::HashMap, fmt, future::Future, pin::Pin, sync::Arc};

use crate::{capability::CapabilityService, session::SessionService};

pub use mypikpak_domain::settings::StoredPreferenceValue;
use mypikpak_domain::{
    error::DomainError,
    settings::{
        LoginItemOutcome, LoginItemState, NotificationPermission, NotificationSummary,
        PreferenceKey, PreferenceScope, ProxyConfig, SecretText, UpdateCheckResult,
    },
    transfers::PrivatePath,
};

pub type SettingsFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, DomainError>> + Send + 'a>>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredPreference {
    pub value: StoredPreferenceValue,
    pub version: u32,
    pub updated_at_ms: i64,
}

#[derive(Clone, Debug, Default)]
pub struct LoadedPreferences {
    pub entries: HashMap<PreferenceKey, StoredPreference>,
    pub corrupted_keys: Vec<PreferenceKey>,
}

#[derive(Clone, Debug)]
pub struct ResolvedDirectory {
    pub path: PrivatePath,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DefaultDownloadDirectory {
    pub path: PrivatePath,
    pub label: String,
    pub fell_back: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PickedWallpaper {
    pub token: String,
    pub display_name: String,
}

#[derive(Clone, PartialEq, Eq)]
pub struct WallpaperImage {
    pub bytes: Vec<u8>,
    pub display_name: String,
}

impl fmt::Debug for WallpaperImage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WallpaperImage")
            .field("bytes_len", &self.bytes.len())
            .finish()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuildInfo {
    pub version: String,
    pub build_channel: String,
}

impl Default for BuildInfo {
    fn default() -> Self {
        Self {
            version: "0.1.0".to_owned(),
            build_channel: "dev".to_owned(),
        }
    }
}

pub trait PreferenceStore: Send + Sync {
    fn load_all(&self, scope: &PreferenceScope) -> Result<LoadedPreferences, DomainError>;

    fn put(
        &self,
        scope: &PreferenceScope,
        key: PreferenceKey,
        value: &StoredPreferenceValue,
        version: u32,
        updated_at_ms: i64,
    ) -> Result<(), DomainError>;

    fn remove(&self, scope: &PreferenceScope, key: PreferenceKey) -> Result<(), DomainError>;
}

pub trait SecretStore: Send + Sync {
    fn set<'a>(&'a self, slot: &'a str, secret: &'a SecretText) -> SettingsFuture<'a, ()>;
    fn get<'a>(&'a self, slot: &'a str) -> SettingsFuture<'a, Option<SecretText>>;
    fn clear<'a>(&'a self, slot: &'a str) -> SettingsFuture<'a, ()>;
}

pub trait LoginItemPort: Send + Sync {
    fn status(&self) -> SettingsFuture<'_, LoginItemState>;
    fn set(&self, enabled: bool) -> SettingsFuture<'_, LoginItemOutcome>;
}

/// MAG-1d: OS-level `magnet:` protocol ownership (HKCU, no elevation). Same
/// shape as `LoginItemPort`: reading status must never mutate, and disabling
/// must only remove what this app owns.
pub trait MagnetProtocolPort: Send + Sync {
    fn status(&self) -> SettingsFuture<'_, LoginItemState>;
    fn set(&self, enabled: bool) -> SettingsFuture<'_, LoginItemOutcome>;
}

/// CLI-R2: writes the HKCU value the command-line client reads. A failure
/// leaves the stored preference as it was.
pub trait CliSwitch: Send + Sync {
    fn set(&self, enabled: bool) -> SettingsFuture<'_, ()>;
}

pub trait NotificationPort: Send + Sync {
    fn permission(&self) -> SettingsFuture<'_, NotificationPermission>;
    fn deliver(&self, kind: NotificationSummary) -> SettingsFuture<'_, ()>;
}

pub trait DirectoryGrantPort: Send + Sync {
    fn resolve<'a>(
        &'a self,
        expected_session_id: &'a str,
        grant_id: &'a str,
    ) -> SettingsFuture<'a, ResolvedDirectory>;

    fn mint<'a>(
        &'a self,
        expected_session_id: &'a str,
        path: &'a PrivatePath,
        label: &'a str,
    ) -> SettingsFuture<'a, String>;

    fn default_directory(&self) -> SettingsFuture<'_, ResolvedDirectory>;

    fn is_usable<'a>(&'a self, path: &'a PrivatePath) -> SettingsFuture<'a, bool>;
}

pub trait WallpaperStore: Send + Sync {
    fn import_picked(&self) -> SettingsFuture<'_, Option<PickedWallpaper>>;
    fn import_bytes(
        &self,
        _bytes: Vec<u8>,
        _display_name: String,
    ) -> SettingsFuture<'_, PickedWallpaper> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
    fn resolve<'a>(&'a self, token: &'a str) -> SettingsFuture<'a, Option<String>>;
    fn discard<'a>(&'a self, token: &'a str) -> SettingsFuture<'a, ()>;
}

pub trait WallpaperSource: Send + Sync {
    fn image<'a>(
        &'a self,
        account: &'a str,
        entry_id: &'a str,
        max_bytes: usize,
    ) -> SettingsFuture<'a, WallpaperImage>;
}

pub trait RuntimeConsumers: Send + Sync {
    fn set_max_concurrent(&self, max: u32) -> SettingsFuture<'_, ()>;
    fn set_max_concurrent_for(
        &self,
        _kind: crate::transfers::scheduler::TransferKind,
        max: u32,
    ) -> SettingsFuture<'_, ()> {
        self.set_max_concurrent(max)
    }
    fn set_rate_limit(&self, kib_per_sec: u32) -> SettingsFuture<'_, ()>;
    fn set_prevent_sleep(&self, enabled: bool) -> SettingsFuture<'_, ()>;
    fn set_clipboard_magnet(&self, enabled: bool) -> SettingsFuture<'_, ()>;
    fn set_clipboard_share(&self, enabled: bool) -> SettingsFuture<'_, ()>;
    fn set_link_preview(&self, enabled: bool) -> SettingsFuture<'_, ()>;
    fn set_notifications(&self, completed: bool, failed: bool) -> SettingsFuture<'_, ()>;
}

pub trait ProxyTester: Send + Sync {
    fn test<'a>(
        &'a self,
        config: &'a ProxyConfig,
        password: Option<&'a SecretText>,
    ) -> SettingsFuture<'a, Result<(), String>>;
}

pub trait ProxyConsumer: Send + Sync {
    fn apply<'a>(
        &'a self,
        config: &'a ProxyConfig,
        password: Option<&'a SecretText>,
    ) -> SettingsFuture<'a, ()>;
}

pub trait UpdateFeed: Send + Sync {
    fn check<'a>(&'a self, current_version: &'a str) -> SettingsFuture<'a, UpdateCheckResult>;
}

pub trait SearchCachePort: Send + Sync {
    fn clear_account<'a>(&'a self, expected_session_id: &'a str) -> SettingsFuture<'a, u64>;
    fn cache_bytes<'a>(&'a self, expected_session_id: &'a str) -> SettingsFuture<'a, Option<u64>>;
}

pub trait SettingsClock: Send + Sync {
    fn now_ms(&self) -> i64;
}

pub struct SettingsPorts {
    pub capability: Arc<CapabilityService>,
    pub session: Arc<SessionService>,
    pub store: Arc<dyn PreferenceStore>,
    pub secrets: Option<Arc<dyn SecretStore>>,
    pub login_item: Option<Arc<dyn LoginItemPort>>,
    pub magnet_protocol: Option<Arc<dyn MagnetProtocolPort>>,
    pub cli_switch: Option<Arc<dyn CliSwitch>>,
    pub notifications: Option<Arc<dyn NotificationPort>>,
    pub directory_grants: Option<Arc<dyn DirectoryGrantPort>>,
    pub wallpaper: Option<Arc<dyn WallpaperStore>>,
    pub wallpaper_source: Option<Arc<dyn WallpaperSource>>,
    pub consumers: Option<Arc<dyn RuntimeConsumers>>,
    pub proxy_tester: Option<Arc<dyn ProxyTester>>,
    pub proxy_consumer: Option<Arc<dyn ProxyConsumer>>,
    pub update_feed: Option<Arc<dyn UpdateFeed>>,
    pub search_cache: Option<Arc<dyn SearchCachePort>>,
    pub clock: Arc<dyn SettingsClock>,
    pub build_info: BuildInfo,
}
