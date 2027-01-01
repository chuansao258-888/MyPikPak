use mypikpak_core::sync::lock;
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use mypikpak_core::{
    capability::CapabilityService,
    search::SearchService,
    session::SessionService,
    settings::{
        BuildInfo, CliSwitch, DirectoryGrantPort, LoginItemPort, MagnetProtocolPort,
        NotificationPort, PreferenceStore, ProxyConsumer, ProxyTester, ResolvedDirectory,
        RuntimeConsumers, SearchCachePort, SecretStore, SettingsClock, SettingsFuture,
        SettingsPorts, SettingsService, UpdateFeed, WallpaperSource, WallpaperStore,
    },
    transfers::TransferService,
};
use mypikpak_domain::{error::DomainError, transfers::PrivatePath};

use super::notifications::NotificationBridge;
use crate::limits::SETTINGS_DIRECTORY_USABLE_TIMEOUT;
use crate::platform::pickers::DestinationRegistry;

pub struct SettingsAssembly {
    pub store: Arc<dyn PreferenceStore>,
    pub secrets: Option<Arc<dyn SecretStore>>,
    pub login_item: Option<Arc<dyn LoginItemPort>>,
    /// MAG-1e: `HKCU\Software\Classes\magnet` ownership (Windows host only).
    pub magnet_protocol: Option<Arc<dyn MagnetProtocolPort>>,
    /// CLI-R2: HKCU value the command-line client reads.
    pub cli_switch: Option<Arc<dyn CliSwitch>>,
    pub notifications: Option<Arc<dyn NotificationPort>>,
    pub wallpaper: Option<Arc<dyn WallpaperStore>>,
    pub proxy_tester: Option<Arc<dyn ProxyTester>>,
    pub proxy_consumer: Option<Arc<dyn ProxyConsumer>>,
    pub update_feed: Option<Arc<dyn UpdateFeed>>,
}

impl SettingsAssembly {
    // reuse-ignore: convenience SettingsAssembly constructor for in-memory test/wiring assemblies
    pub(in crate::wiring) fn in_memory() -> Self {
        Self {
            store: Arc::new(InMemoryPreferenceStore::default()),
            secrets: None,
            login_item: None,
            magnet_protocol: None,
            cli_switch: None,
            notifications: Some(Arc::new(
                crate::platform::notifications::WindowsNotificationPort::new(),
            )),
            wallpaper: None,
            proxy_tester: None,
            proxy_consumer: None,
            update_feed: None,
        }
    }
}

pub struct DesktopRuntimeConsumers {
    transfer: Arc<TransferService>,
    clipboard_magnet_enabled: Arc<AtomicBool>,
    clipboard_share_enabled: Arc<AtomicBool>,
    link_preview_enabled: Arc<AtomicBool>,
    notifications: Arc<NotificationBridge>,
}

impl DesktopRuntimeConsumers {
    pub fn new(
        transfer: Arc<TransferService>,
        clipboard_magnet_enabled: Arc<AtomicBool>,
        clipboard_share_enabled: Arc<AtomicBool>,
        link_preview_enabled: Arc<AtomicBool>,
        notifications: Arc<NotificationBridge>,
    ) -> Self {
        Self {
            transfer,
            clipboard_magnet_enabled,
            clipboard_share_enabled,
            link_preview_enabled,
            notifications,
        }
    }
}

impl RuntimeConsumers for DesktopRuntimeConsumers {
    fn set_max_concurrent(&self, max: u32) -> SettingsFuture<'_, ()> {
        Box::pin(async move { self.transfer.set_max_concurrent(max as usize).await })
    }

    fn set_max_concurrent_for(
        &self,
        kind: mypikpak_core::transfers::scheduler::TransferKind,
        max: u32,
    ) -> SettingsFuture<'_, ()> {
        Box::pin(async move {
            self.transfer
                .set_max_concurrent_for(kind, max as usize)
                .await
        })
    }

    fn set_rate_limit(&self, kib_per_sec: u32) -> SettingsFuture<'_, ()> {
        Box::pin(async move {
            self.transfer
                .set_download_rate(u64::from(kib_per_sec).saturating_mul(1024));
            Ok(())
        })
    }

    fn set_prevent_sleep(&self, enabled: bool) -> SettingsFuture<'_, ()> {
        Box::pin(async move {
            self.transfer.set_prevent_sleep(enabled);
            Ok(())
        })
    }

    fn set_clipboard_magnet(&self, enabled: bool) -> SettingsFuture<'_, ()> {
        Box::pin(async move {
            self.clipboard_magnet_enabled
                .store(enabled, Ordering::Relaxed);
            Ok(())
        })
    }

    fn set_clipboard_share(&self, enabled: bool) -> SettingsFuture<'_, ()> {
        Box::pin(async move {
            self.clipboard_share_enabled
                .store(enabled, Ordering::Relaxed);
            Ok(())
        })
    }

    fn set_link_preview(&self, enabled: bool) -> SettingsFuture<'_, ()> {
        Box::pin(async move {
            self.link_preview_enabled.store(enabled, Ordering::Relaxed);
            Ok(())
        })
    }

    fn set_notifications(&self, completed: bool, failed: bool) -> SettingsFuture<'_, ()> {
        Box::pin(async move {
            self.notifications.set_enabled(completed, failed);
            Ok(())
        })
    }
}

pub struct DesktopDirectoryGrantPort {
    destinations: Arc<DestinationRegistry>,
    default_directory: Option<(PathBuf, String)>,
}

impl DesktopDirectoryGrantPort {
    pub fn new(
        destinations: Arc<DestinationRegistry>,
        default_directory: Option<(PathBuf, String)>,
    ) -> Self {
        Self {
            destinations,
            default_directory,
        }
    }
}

impl DirectoryGrantPort for DesktopDirectoryGrantPort {
    fn resolve<'a>(
        &'a self,
        expected_session_id: &'a str,
        grant_id: &'a str,
    ) -> SettingsFuture<'a, ResolvedDirectory> {
        Box::pin(async move {
            let resolved = self
                .destinations
                .resolve(grant_id, "workspace", expected_session_id)?;
            Ok(ResolvedDirectory {
                path: resolved.path,
                label: resolved.label,
            })
        })
    }

    fn mint<'a>(
        &'a self,
        expected_session_id: &'a str,
        path: &'a PrivatePath,
        label: &'a str,
    ) -> SettingsFuture<'a, String> {
        Box::pin(async move {
            Ok(self.destinations.issue(
                "workspace",
                expected_session_id,
                PathBuf::from(&path.0),
                label.to_owned(),
            ))
        })
    }

    fn default_directory(&self) -> SettingsFuture<'_, ResolvedDirectory> {
        Box::pin(async move {
            let (path, label) = match &self.default_directory {
                Some(dir) => dir.clone(),
                None => crate::platform::pickers::default_download_directory()?,
            };
            Ok(ResolvedDirectory {
                path: PrivatePath(path.to_string_lossy().into_owned()),
                label,
            })
        })
    }

    fn is_usable<'a>(&'a self, path: &'a PrivatePath) -> SettingsFuture<'a, bool> {
        let raw = path.0.clone();
        Box::pin(async move {
            let check = mypikpak_core::tasks::spawn_blocking(move || {
                std::fs::metadata(&raw)
                    .map(|meta| meta.is_dir())
                    .unwrap_or(false)
            });
            match tokio::time::timeout(SETTINGS_DIRECTORY_USABLE_TIMEOUT, check).await {
                Ok(Ok(usable)) => Ok(usable),
                Ok(Err(_)) | Err(_) => Ok(false),
            }
        })
    }
}

pub struct DesktopSearchCachePort {
    search: Arc<SearchService>,
    thumbnails: Arc<mypikpak_core::thumbnails::ThumbnailService>,
}

impl DesktopSearchCachePort {
    pub fn new(
        search: Arc<SearchService>,
        thumbnails: Arc<mypikpak_core::thumbnails::ThumbnailService>,
    ) -> Self {
        Self { search, thumbnails }
    }
}

impl SearchCachePort for DesktopSearchCachePort {
    fn clear_account<'a>(&'a self, expected_session_id: &'a str) -> SettingsFuture<'a, u64> {
        Box::pin(async move {
            // DSP-B06: the settings cache clear is derived data only; display
            // modes survive it and are removed on logout (`session_logout`).
            // THC-B09a: the thumbnail disk work runs on a blocking worker.
            let search = Arc::clone(&self.search);
            let expected = expected_session_id.to_owned();
            let search_remaining =
                crate::ipc::command::run_blocking(move || search.clear_account(&expected)).await?;
            let _ = self
                .thumbnails
                .clear_account_for_session_async(expected_session_id)
                .await?;
            let thumb_remaining = self
                .thumbnails
                .cache_bytes_for_session_async(expected_session_id)
                .await?;
            Ok(search_remaining.saturating_add(thumb_remaining))
        })
    }

    fn cache_bytes<'a>(&'a self, expected_session_id: &'a str) -> SettingsFuture<'a, Option<u64>> {
        Box::pin(async move {
            let Some(search_bytes) = self.search.cache_bytes(expected_session_id)? else {
                return Ok(None);
            };
            // THC-B09a: the thumbnail disk size is measured on a blocking worker.
            let thumb_bytes = self
                .thumbnails
                .cache_bytes_for_session_async(expected_session_id)
                .await?;
            Ok(Some(search_bytes.saturating_add(thumb_bytes)))
        })
    }
}

#[derive(Default)]
pub struct DesktopSettingsClock;

impl SettingsClock for DesktopSettingsClock {
    fn now_ms(&self) -> i64 {
        super::wall_clock_now_ms()
    }
}

pub fn is_valid_wallpaper_token(token: &str) -> bool {
    crate::platform::wallpaper::is_valid_token(token)
}

pub fn wallpaper_preview_url(token: &str) -> String {
    #[cfg(windows)]
    {
        format!("http://mypikpak-wallpaper.localhost/{token}")
    }
    #[cfg(not(windows))]
    {
        format!("mypikpak-wallpaper://localhost/{token}")
    }
}

pub fn build_info() -> BuildInfo {
    BuildInfo {
        version: env!("CARGO_PKG_VERSION").to_owned(),
        build_channel: if cfg!(debug_assertions) {
            "dev".to_owned()
        } else {
            "release".to_owned()
        },
    }
}

#[allow(clippy::too_many_arguments)]
pub fn build_settings_service(
    capability: Arc<CapabilityService>,
    session: Arc<SessionService>,
    transfer: Arc<TransferService>,
    search: Arc<SearchService>,
    thumbnails: Arc<mypikpak_core::thumbnails::ThumbnailService>,
    destinations: Arc<DestinationRegistry>,
    default_directory: Option<(PathBuf, String)>,
    clipboard_magnet_enabled: Arc<AtomicBool>,
    clipboard_share_enabled: Arc<AtomicBool>,
    link_preview_enabled: Arc<AtomicBool>,
    notification_bridge: Arc<NotificationBridge>,
    assembly: SettingsAssembly,
    wallpaper_source: Option<Arc<dyn WallpaperSource>>,
    clock: Arc<dyn SettingsClock>,
) -> Arc<SettingsService> {
    let consumers = Arc::new(DesktopRuntimeConsumers::new(
        transfer,
        clipboard_magnet_enabled,
        clipboard_share_enabled,
        link_preview_enabled,
        notification_bridge,
    ));
    let directory_grants = Arc::new(DesktopDirectoryGrantPort::new(
        destinations,
        default_directory,
    ));
    let search_cache = Arc::new(DesktopSearchCachePort::new(search, thumbnails));
    Arc::new(SettingsService::new(SettingsPorts {
        capability,
        session,
        store: assembly.store,
        secrets: assembly.secrets,
        login_item: assembly.login_item,
        magnet_protocol: assembly.magnet_protocol,
        cli_switch: assembly.cli_switch,
        notifications: assembly.notifications,
        directory_grants: Some(directory_grants),
        wallpaper: assembly.wallpaper,
        wallpaper_source,
        consumers: Some(consumers),
        proxy_tester: assembly.proxy_tester,
        proxy_consumer: assembly.proxy_consumer,
        update_feed: assembly.update_feed,
        search_cache: Some(search_cache),
        clock,
        build_info: build_info(),
    }))
}

/// Preference store used when the SQLite store cannot be opened: `load_all`
/// fails so callers fall back to defaults, while `put`/`remove` return
/// `StorageFailed` instead of silently pretending to persist.
#[derive(Default)]
pub struct UnavailablePreferenceStore;

impl PreferenceStore for UnavailablePreferenceStore {
    fn load_all(
        &self,
        _scope: &mypikpak_domain::settings::PreferenceScope,
    ) -> Result<mypikpak_core::settings::LoadedPreferences, DomainError> {
        Err(DomainError::StorageFailed)
    }

    fn put(
        &self,
        _scope: &mypikpak_domain::settings::PreferenceScope,
        _key: mypikpak_domain::settings::PreferenceKey,
        _value: &mypikpak_core::settings::StoredPreferenceValue,
        _version: u32,
        _updated_at_ms: i64,
    ) -> Result<(), DomainError> {
        Err(DomainError::StorageFailed)
    }

    fn remove(
        &self,
        _scope: &mypikpak_domain::settings::PreferenceScope,
        _key: mypikpak_domain::settings::PreferenceKey,
    ) -> Result<(), DomainError> {
        Err(DomainError::StorageFailed)
    }
}

#[derive(Default)]
pub struct InMemoryPreferenceStore {
    entries: std::sync::Mutex<
        std::collections::HashMap<
            (String, mypikpak_domain::settings::PreferenceKey),
            mypikpak_core::settings::StoredPreference,
        >,
    >,
}

impl PreferenceStore for InMemoryPreferenceStore {
    fn load_all(
        &self,
        scope: &mypikpak_domain::settings::PreferenceScope,
    ) -> Result<mypikpak_core::settings::LoadedPreferences, DomainError> {
        let prefix = scope.scope_key();
        let guard = lock(&self.entries);
        let mut loaded = mypikpak_core::settings::LoadedPreferences::default();
        for ((entry_scope, key), pref) in guard.iter() {
            if entry_scope == &prefix {
                loaded.entries.insert(*key, pref.clone());
            }
        }
        Ok(loaded)
    }

    fn put(
        &self,
        scope: &mypikpak_domain::settings::PreferenceScope,
        key: mypikpak_domain::settings::PreferenceKey,
        value: &mypikpak_core::settings::StoredPreferenceValue,
        version: u32,
        updated_at_ms: i64,
    ) -> Result<(), DomainError> {
        lock(&self.entries).insert(
            (scope.scope_key(), key),
            mypikpak_core::settings::StoredPreference {
                value: value.clone(),
                version,
                updated_at_ms,
            },
        );
        Ok(())
    }

    fn remove(
        &self,
        scope: &mypikpak_domain::settings::PreferenceScope,
        key: mypikpak_domain::settings::PreferenceKey,
    ) -> Result<(), DomainError> {
        lock(&self.entries).remove(&(scope.scope_key(), key));
        Ok(())
    }
}

impl super::state::AppState {
    #[allow(clippy::too_many_arguments)]
    pub fn with_settings_services(
        instance: String,
        store: Arc<dyn mypikpak_core::session::CredentialStore>,
        search: super::assemblies::SearchAssembly,
        settings: SettingsAssembly,
        wallpaper_store: Option<Arc<crate::platform::wallpaper::WindowsWallpaperStore>>,
        account_remote: Option<Arc<dyn mypikpak_core::account::AccountRemote>>,
    ) -> Result<Self, mypikpak_core::capability::CatalogError> {
        Self::with_settings_and_default_directory(
            instance,
            store,
            search,
            settings,
            wallpaper_store,
            account_remote,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn with_settings_and_default_directory(
        instance: String,
        store: Arc<dyn mypikpak_core::session::CredentialStore>,
        search: super::assemblies::SearchAssembly,
        settings: SettingsAssembly,
        wallpaper_store: Option<Arc<crate::platform::wallpaper::WindowsWallpaperStore>>,
        account_remote: Option<Arc<dyn mypikpak_core::account::AccountRemote>>,
        default_directory: Option<(PathBuf, String)>,
    ) -> Result<Self, mypikpak_core::capability::CatalogError> {
        let mut transfers = super::assemblies::TransferAssembly::disabled();
        transfers.default_directory = default_directory;
        #[cfg(any(debug_assertions, feature = "dev-fake"))]
        let auth: Option<Arc<dyn mypikpak_core::session::AuthRemote>> =
            Some(Arc::new(mypikpak_provider_fake::auth::FakeAuth::default()));
        #[cfg(not(any(debug_assertions, feature = "dev-fake")))]
        let auth = None;
        Self::with_all_services(
            instance,
            auth,
            store,
            true,
            None,
            transfers,
            super::assembly::ServiceAssemblies {
                adapter_kind: mypikpak_core::capability::AdapterKind::Fake,
                trash: None,
                token_source: None,
                share: None,
                uploads: None,
                cloud: None,
                archive: None,
                search,
                page_snapshots: None,
                settings,
                wallpaper_store,
                account_remote,
                playback: super::playback::PlaybackAssembly::disabled(None),
                display_store: None,
                pin_store: None,
                collection_store: None,
                library_store: None,
                thumbnail_remote: None,
                thumbnail_link_store: None,
                thumbnail_data_dir: None,
            },
        )
    }
}
