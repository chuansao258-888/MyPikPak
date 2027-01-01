use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use mypikpak_domain::{
    error::DomainError,
    settings::{
        DirectoryValue, LoginItemState, NotificationPermission, PreferenceKey, PreferenceScope,
        PreferenceValue, ProxyConfig, ProxyValue, SettingsApplyStatus, SettingsEntry,
        SettingsReadonlySummary, SettingsSnapshot, WallpaperSelection,
    },
};
use tokio::sync::Mutex as AsyncMutex;

use crate::{capability::CapabilityService, session::SessionService};

use super::{
    PROXY_PASSWORD_SLOT, UPDATE_OPERATION,
    ports::{
        BuildInfo, CliSwitch, DefaultDownloadDirectory, DirectoryGrantPort, LoadedPreferences,
        LoginItemPort, MagnetProtocolPort, NotificationPort, PreferenceStore, ProxyConsumer,
        ProxyTester, RuntimeConsumers, SearchCachePort, SecretStore, SettingsClock, SettingsPorts,
        StoredPreferenceValue, UpdateFeed, WallpaperSource, WallpaperStore,
    },
    registry::{
        ApplyKind, apply_kind, categories, default_stored, is_subtitle_ai_target, scope_for,
        validate_input,
    },
};

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum LockGroup {
    Notifications,
    TransferConcurrency,
    Single(PreferenceKey),
}

impl LockGroup {
    fn for_key(key: PreferenceKey) -> Self {
        match key {
            PreferenceKey::NotificationsTaskCompleted | PreferenceKey::NotificationsTaskFailed => {
                Self::Notifications
            }
            PreferenceKey::TransferMaxConcurrent | PreferenceKey::TransferMaxConcurrentUploads => {
                Self::TransferConcurrency
            }
            other => Self::Single(other),
        }
    }
}

pub struct SettingsService {
    pub(crate) capability: Arc<CapabilityService>,
    pub(crate) session: Arc<SessionService>,
    pub(crate) store: Arc<dyn PreferenceStore>,
    pub(crate) secrets: Option<Arc<dyn SecretStore>>,
    pub(crate) login_item: Option<Arc<dyn LoginItemPort>>,
    pub(crate) magnet_protocol: Option<Arc<dyn MagnetProtocolPort>>,
    pub(crate) cli_switch: Option<Arc<dyn CliSwitch>>,
    pub(crate) notifications: Option<Arc<dyn NotificationPort>>,
    pub(crate) directory_grants: Option<Arc<dyn DirectoryGrantPort>>,
    pub(crate) wallpaper: Option<Arc<dyn WallpaperStore>>,
    pub(crate) wallpaper_source: Option<Arc<dyn WallpaperSource>>,
    pub(crate) consumers: Option<Arc<dyn RuntimeConsumers>>,
    pub(crate) proxy_tester: Option<Arc<dyn ProxyTester>>,
    pub(crate) proxy_consumer: Option<Arc<dyn ProxyConsumer>>,
    pub(crate) update_feed: Option<Arc<dyn UpdateFeed>>,
    pub(crate) search_cache: Option<Arc<dyn SearchCachePort>>,
    pub(crate) clock: Arc<dyn SettingsClock>,
    pub(crate) build_info: BuildInfo,
    key_locks: Mutex<HashMap<LockGroup, Arc<AsyncMutex<()>>>>,
}

impl SettingsService {
    pub fn new(ports: SettingsPorts) -> Self {
        Self {
            capability: ports.capability,
            session: ports.session,
            store: ports.store,
            secrets: ports.secrets,
            login_item: ports.login_item,
            magnet_protocol: ports.magnet_protocol,
            cli_switch: ports.cli_switch,
            notifications: ports.notifications,
            directory_grants: ports.directory_grants,
            wallpaper: ports.wallpaper,
            wallpaper_source: ports.wallpaper_source,
            consumers: ports.consumers,
            proxy_tester: ports.proxy_tester,
            proxy_consumer: ports.proxy_consumer,
            update_feed: ports.update_feed,
            search_cache: ports.search_cache,
            clock: ports.clock,
            build_info: ports.build_info,
            key_locks: Mutex::new(HashMap::new()),
        }
    }

    pub(crate) fn fence(&self, expected_session_id: &str) -> Result<u64, DomainError> {
        self.fence_account(expected_session_id)
            .map(|(epoch, _)| epoch)
    }

    pub(crate) fn fence_account(
        &self,
        expected_session_id: &str,
    ) -> Result<(u64, String), DomainError> {
        if expected_session_id.trim().is_empty() {
            return Err(DomainError::InvalidInput);
        }
        self.session
            .with_committed_account(expected_session_id, None, |epoch, account| {
                Ok((epoch, account.clone()))
            })
    }

    pub(crate) async fn load_preferences(
        &self,
        scope: PreferenceScope,
    ) -> Result<LoadedPreferences, DomainError> {
        let store = Arc::clone(&self.store);
        crate::tasks::spawn_blocking(move || store.load_all(&scope))
            .await
            .map_err(|_| DomainError::StorageFailed)?
    }

    pub(crate) async fn put_preference(
        &self,
        scope: PreferenceScope,
        key: PreferenceKey,
        value: StoredPreferenceValue,
        updated_at_ms: i64,
    ) -> Result<(), DomainError> {
        let store = Arc::clone(&self.store);
        crate::tasks::spawn_blocking(move || {
            store.put(
                &scope,
                key,
                &value,
                super::registry::PREFERENCE_VERSION,
                updated_at_ms,
            )
        })
        .await
        .map_err(|_| DomainError::StorageFailed)?
    }

    /// The language of the last AI subtitle start. `zh` until the first start.
    pub async fn subtitle_ai_target(
        &self,
        expected_session_id: &str,
    ) -> Result<String, DomainError> {
        self.fence(expected_session_id)?;
        let loaded = self.load_preferences(PreferenceScope::Device).await?;
        Ok(loaded
            .entries
            .get(&PreferenceKey::SubtitleAiTarget)
            .and_then(|entry| match &entry.value {
                StoredPreferenceValue::Text(text) if is_subtitle_ai_target(text) => {
                    Some(text.clone())
                }
                _ => None,
            })
            .unwrap_or_else(|| "zh".to_owned()))
    }

    /// Stores the language of this start. The settings page does not offer it.
    pub async fn remember_subtitle_ai_target(
        &self,
        expected_session_id: &str,
        target: &str,
    ) -> Result<(), DomainError> {
        self.fence(expected_session_id)?;
        if !is_subtitle_ai_target(target) {
            return Err(DomainError::InvalidInput);
        }
        self.put_preference(
            PreferenceScope::Device,
            PreferenceKey::SubtitleAiTarget,
            StoredPreferenceValue::Text(target.to_owned()),
            self.clock.now_ms(),
        )
        .await
    }

    pub(crate) async fn remove_preference(
        &self,
        scope: PreferenceScope,
        key: PreferenceKey,
    ) -> Result<(), DomainError> {
        let store = Arc::clone(&self.store);
        crate::tasks::spawn_blocking(move || store.remove(&scope, key))
            .await
            .map_err(|_| DomainError::StorageFailed)?
    }

    fn key_lock(&self, key: PreferenceKey) -> Arc<AsyncMutex<()>> {
        let group = LockGroup::for_key(key);
        let mut locks = crate::shared::sync::lock(&self.key_locks);
        locks
            .entry(group)
            .or_insert_with(|| Arc::new(AsyncMutex::new(())))
            .clone()
    }

    /// Startup hook: loads persisted device preferences (falling back to
    /// defaults for missing/corrupted rows) and applies every runtime consumer
    /// and the proxy consumer. Never fails as a whole; returns any keys whose
    /// consumer returned an error.
    pub async fn apply_persisted(&self) -> Vec<PreferenceKey> {
        let loaded = self
            .load_preferences(PreferenceScope::Device)
            .await
            .unwrap_or_default();
        let mut failed = Vec::new();

        if let Some(consumers) = &self.consumers {
            for key in [
                PreferenceKey::TransferMaxConcurrent,
                PreferenceKey::TransferMaxConcurrentUploads,
            ] {
                if let Some(StoredPreferenceValue::Int(max)) =
                    Self::effective_preference(&loaded.entries, key)
                    && consumers
                        .set_max_concurrent_for(
                            if key == PreferenceKey::TransferMaxConcurrent {
                                crate::transfers::scheduler::TransferKind::Download
                            } else {
                                crate::transfers::scheduler::TransferKind::Upload
                            },
                            max as u32,
                        )
                        .await
                        .is_err()
                {
                    failed.push(key);
                }
            }

            let rate = match loaded
                .entries
                .get(&PreferenceKey::TransferGlobalRateLimitKib)
                .map(|e| e.value.clone())
                .or_else(|| default_stored(PreferenceKey::TransferGlobalRateLimitKib))
            {
                Some(StoredPreferenceValue::Int(v)) => v as u32,
                _ => 0,
            };
            if consumers.set_rate_limit(rate).await.is_err() {
                failed.push(PreferenceKey::TransferGlobalRateLimitKib);
            }

            let prevent_sleep = match loaded
                .entries
                .get(&PreferenceKey::GeneralPreventSleep)
                .map(|e| e.value.clone())
                .or_else(|| default_stored(PreferenceKey::GeneralPreventSleep))
            {
                Some(StoredPreferenceValue::Bool(b)) => b,
                _ => true,
            };
            if consumers.set_prevent_sleep(prevent_sleep).await.is_err() {
                failed.push(PreferenceKey::GeneralPreventSleep);
            }

            let clipboard_magnet = match loaded
                .entries
                .get(&PreferenceKey::GeneralClipboardMagnet)
                .map(|e| e.value.clone())
                .or_else(|| default_stored(PreferenceKey::GeneralClipboardMagnet))
            {
                Some(StoredPreferenceValue::Bool(b)) => b,
                _ => true,
            };
            if consumers
                .set_clipboard_magnet(clipboard_magnet)
                .await
                .is_err()
            {
                failed.push(PreferenceKey::GeneralClipboardMagnet);
            }

            let clipboard_share = match loaded
                .entries
                .get(&PreferenceKey::GeneralClipboardShare)
                .map(|e| e.value.clone())
                .or_else(|| default_stored(PreferenceKey::GeneralClipboardShare))
            {
                Some(StoredPreferenceValue::Bool(b)) => b,
                _ => true,
            };
            if consumers
                .set_clipboard_share(clipboard_share)
                .await
                .is_err()
            {
                failed.push(PreferenceKey::GeneralClipboardShare);
            }

            let link_preview = match loaded
                .entries
                .get(&PreferenceKey::GeneralLinkPreview)
                .map(|e| e.value.clone())
                .or_else(|| default_stored(PreferenceKey::GeneralLinkPreview))
            {
                Some(StoredPreferenceValue::Bool(b)) => b,
                _ => true,
            };
            if consumers.set_link_preview(link_preview).await.is_err() {
                failed.push(PreferenceKey::GeneralLinkPreview);
            }

            let (completed, failed_notif) = Self::notification_pair(&loaded.entries);
            if consumers
                .set_notifications(completed, failed_notif)
                .await
                .is_err()
            {
                failed.push(PreferenceKey::NotificationsTaskCompleted);
                failed.push(PreferenceKey::NotificationsTaskFailed);
            }
        }

        if let Some(proxy_consumer) = &self.proxy_consumer {
            let proxy_cfg = match loaded
                .entries
                .get(&PreferenceKey::NetworkProxy)
                .map(|e| e.value.clone())
                .or_else(|| default_stored(PreferenceKey::NetworkProxy))
            {
                Some(StoredPreferenceValue::Proxy(cfg)) => cfg,
                _ => ProxyConfig::system(),
            };
            let password = match &self.secrets {
                Some(secrets) => secrets.get(PROXY_PASSWORD_SLOT).await.ok().flatten(),
                None => None,
            };
            if proxy_consumer
                .apply(&proxy_cfg, password.as_ref())
                .await
                .is_err()
            {
                failed.push(PreferenceKey::NetworkProxy);
            }
        }

        failed
    }

    /// CLI-R2: reads the persisted device-scoped `cliEnabled` preference;
    /// missing rows default to `false`, unreadable storage returns `Err`.
    pub async fn cli_enabled(&self) -> Result<bool, DomainError> {
        let loaded = self.load_preferences(PreferenceScope::Device).await?;
        if loaded.corrupted_keys.contains(&PreferenceKey::CliEnabled) {
            return Err(DomainError::StorageFailed);
        }
        Ok(matches!(
            loaded
                .entries
                .get(&PreferenceKey::CliEnabled)
                .map(|entry| &entry.value),
            Some(StoredPreferenceValue::Bool(true))
        ))
    }

    pub async fn default_download_directory(
        &self,
        expected_session_id: &str,
    ) -> Result<DefaultDownloadDirectory, DomainError> {
        self.fence(expected_session_id)?;
        let loaded = self.load_preferences(PreferenceScope::Device).await?;
        let grants = self
            .directory_grants
            .as_ref()
            .ok_or(DomainError::UnsupportedCapability)?;
        if let Some(StoredPreferenceValue::Directory(dir)) = loaded
            .entries
            .get(&PreferenceKey::DownloadDefaultDirectory)
            .map(|entry| &entry.value)
        {
            if grants.is_usable(&dir.path).await? {
                return Ok(DefaultDownloadDirectory {
                    path: dir.path.clone(),
                    label: dir.label.clone(),
                    fell_back: false,
                });
            }
            let fallback = grants.default_directory().await?;
            return Ok(DefaultDownloadDirectory {
                path: fallback.path,
                label: fallback.label,
                fell_back: true,
            });
        }
        let fell_back = loaded
            .corrupted_keys
            .contains(&PreferenceKey::DownloadDefaultDirectory);
        let default_dir = grants.default_directory().await?;
        Ok(DefaultDownloadDirectory {
            path: default_dir.path,
            label: default_dir.label,
            fell_back,
        })
    }

    pub async fn get(&self, expected_session_id: &str) -> Result<SettingsSnapshot, DomainError> {
        self.fence(expected_session_id)?;
        let loaded = self.load_preferences(PreferenceScope::Device).await?;
        let mut recovered_keys = loaded.corrupted_keys;
        let mut entries = Vec::with_capacity(PreferenceKey::ALL.len());
        let mut default_dir_label = String::new();
        let mut active_proxy = ProxyConfig::system();

        for key in PreferenceKey::ALL {
            let stored = Self::effective_preference(&loaded.entries, key);

            let value = match (key, stored) {
                (
                    PreferenceKey::DownloadDefaultDirectory,
                    Some(StoredPreferenceValue::Directory(dir)),
                ) => {
                    default_dir_label = dir.label.clone();
                    let grant_id = match &self.directory_grants {
                        Some(grants) => grants
                            .mint(expected_session_id, &dir.path, &dir.label)
                            .await
                            .ok(),
                        None => None,
                    };
                    PreferenceValue::Directory(DirectoryValue {
                        grant_id,
                        label: dir.label,
                    })
                }
                (PreferenceKey::DownloadDefaultDirectory, _) => {
                    if let Some(grants) = &self.directory_grants {
                        if let Ok(default_dir) = grants.default_directory().await {
                            default_dir_label = default_dir.label.clone();
                            let grant_id = grants
                                .mint(expected_session_id, &default_dir.path, &default_dir.label)
                                .await
                                .ok();
                            PreferenceValue::Directory(DirectoryValue {
                                grant_id,
                                label: default_dir.label,
                            })
                        } else {
                            PreferenceValue::Directory(DirectoryValue {
                                grant_id: None,
                                label: String::new(),
                            })
                        }
                    } else {
                        PreferenceValue::Directory(DirectoryValue {
                            grant_id: None,
                            label: String::new(),
                        })
                    }
                }
                (
                    PreferenceKey::AppearanceWallpaper,
                    Some(StoredPreferenceValue::Wallpaper(sel)),
                ) => {
                    let (resolved, fell_back) = self.resolve_wallpaper(sel).await;
                    if fell_back && !recovered_keys.contains(&key) {
                        recovered_keys.push(key);
                    }
                    PreferenceValue::Wallpaper(resolved)
                }
                (PreferenceKey::NetworkProxy, Some(StoredPreferenceValue::Proxy(cfg))) => {
                    active_proxy = cfg.clone();
                    PreferenceValue::Proxy(ProxyValue::from_config(cfg))
                }
                (_, Some(StoredPreferenceValue::Bool(b))) => PreferenceValue::Bool(b),
                (_, Some(StoredPreferenceValue::Int(i))) => PreferenceValue::Int(i),
                (_, Some(StoredPreferenceValue::Text(t))) => PreferenceValue::Text(t),
                (_, Some(StoredPreferenceValue::Wallpaper(w))) => PreferenceValue::Wallpaper(w),
                (_, Some(StoredPreferenceValue::Proxy(p))) => {
                    PreferenceValue::Proxy(ProxyValue::from_config(p))
                }
                (_, Some(StoredPreferenceValue::Directory(dir))) => {
                    PreferenceValue::Directory(DirectoryValue {
                        grant_id: None,
                        label: dir.label,
                    })
                }
                (_, None) => PreferenceValue::Wallpaper(WallpaperSelection::Default),
            };
            entries.push(SettingsEntry { key, value });
        }

        let notification_permission = match &self.notifications {
            Some(port) => port
                .permission()
                .await
                .unwrap_or(NotificationPermission::Unknown),
            None => NotificationPermission::Unknown,
        };
        let login_item_state = match &self.login_item {
            Some(port) => port.status().await.unwrap_or(LoginItemState::Unknown),
            None => LoginItemState::Unknown,
        };
        let magnet_protocol_state = match &self.magnet_protocol {
            Some(port) => port.status().await.unwrap_or(LoginItemState::Unknown),
            None => LoginItemState::Unknown,
        };
        let proxy_has_password = match &self.secrets {
            Some(secrets) => secrets
                .get(PROXY_PASSWORD_SLOT)
                .await
                .ok()
                .flatten()
                .is_some(),
            None => false,
        };
        let search_cache_bytes = match &self.search_cache {
            Some(cache) => cache.cache_bytes(expected_session_id).await.ok().flatten(),
            None => None,
        };
        let update_available =
            self.capability.require_enabled(UPDATE_OPERATION).is_ok() && self.update_feed.is_some();

        self.fence(expected_session_id)?;

        let proxy_available = self.proxy_tester.is_some() && self.proxy_consumer.is_some();

        Ok(SettingsSnapshot {
            categories: categories(proxy_available),
            entries,
            summary: SettingsReadonlySummary {
                version: self.build_info.version.clone(),
                build_channel: self.build_info.build_channel.clone(),
                default_directory_label: default_dir_label,
                notification_permission,
                login_item_state,
                magnet_protocol_state,
                active_proxy_label: active_proxy.label(),
                proxy_available,
                proxy_has_password,
                search_cache_bytes,
                update_available,
            },
            recovered_keys,
        })
    }

    pub async fn update(
        &self,
        expected_session_id: &str,
        key: PreferenceKey,
        value: PreferenceValue,
    ) -> Result<SettingsApplyStatus, DomainError> {
        self.fence(expected_session_id)?;
        validate_input(key, &value)?;

        let lock = self.key_lock(key);
        let _guard = lock.lock().await;
        self.fence(expected_session_id)?;

        let scope = scope_for(key);
        let loaded = match self.load_preferences(scope.clone()).await {
            Ok(loaded) => loaded,
            Err(_) => return Ok(SettingsApplyStatus::StorageFailed),
        };
        let old_stored = loaded.entries.get(&key).map(|entry| entry.value.clone());

        if key == PreferenceKey::TransferMaxConcurrent
            && !loaded
                .entries
                .contains_key(&PreferenceKey::TransferMaxConcurrentUploads)
        {
            let upload_key = PreferenceKey::TransferMaxConcurrentUploads;
            if let Some(upload_value) = Self::effective_preference(&loaded.entries, upload_key)
                && self
                    .put_preference(scope.clone(), upload_key, upload_value, self.clock.now_ms())
                    .await
                    .is_err()
            {
                return Ok(SettingsApplyStatus::StorageFailed);
            }
        }

        match apply_kind(key) {
            ApplyKind::OsBound => {
                let PreferenceValue::Bool(enabled) = value else {
                    return Err(DomainError::InvalidInput);
                };
                let old_enabled = match old_stored {
                    Some(StoredPreferenceValue::Bool(b)) => b,
                    _ => false,
                };
                self.apply_os_bound(key, enabled, old_enabled).await
            }
            ApplyKind::Restart => {
                let stored = Self::to_stored_simple(value)?;
                self.apply_restart(key, stored).await
            }
            ApplyKind::Proxy => {
                let PreferenceValue::Proxy(proxy) = value else {
                    return Err(DomainError::InvalidInput);
                };
                let old_config = match old_stored {
                    Some(StoredPreferenceValue::Proxy(cfg)) => cfg,
                    _ => ProxyConfig::system(),
                };
                self.apply_proxy(proxy, old_config).await
            }
            ApplyKind::Immediate => {
                let new_stored = match (key, value) {
                    (PreferenceKey::DownloadDefaultDirectory, PreferenceValue::Directory(dir)) => {
                        let grant_id = dir.grant_id.ok_or(DomainError::InvalidInput)?;
                        let grants = self
                            .directory_grants
                            .as_ref()
                            .ok_or(DomainError::UnsupportedCapability)?;
                        let resolved = grants.resolve(expected_session_id, &grant_id).await?;
                        self.fence(expected_session_id)?;
                        StoredPreferenceValue::Directory(
                            mypikpak_domain::settings::StoredDirectory {
                                path: resolved.path,
                                label: resolved.label,
                            },
                        )
                    }
                    (PreferenceKey::AppearanceWallpaper, PreferenceValue::Wallpaper(sel)) => {
                        self.verify_wallpaper_for_save(&sel).await?;
                        self.fence(expected_session_id)?;
                        StoredPreferenceValue::Wallpaper(sel)
                    }
                    (_, other) => Self::to_stored_simple(other)?,
                };
                let notifications = Self::notification_pair(&loaded.entries);
                let status = self
                    .apply_immediate(key, new_stored.clone(), old_stored.clone(), notifications)
                    .await?;
                if Self::is_wallpaper_key(key) {
                    if status == SettingsApplyStatus::Applied {
                        self.discard_replaced_wallpaper(old_stored.as_ref(), &new_stored)
                            .await;
                    } else {
                        self.cleanup_failed_wallpaper_token(old_stored.as_ref(), &new_stored)
                            .await;
                    }
                }
                Ok(status)
            }
        }
    }

    fn to_stored_simple(value: PreferenceValue) -> Result<StoredPreferenceValue, DomainError> {
        match value {
            PreferenceValue::Bool(b) => Ok(StoredPreferenceValue::Bool(b)),
            PreferenceValue::Int(i) => Ok(StoredPreferenceValue::Int(i)),
            PreferenceValue::Text(t) => Ok(StoredPreferenceValue::Text(t)),
            PreferenceValue::Wallpaper(w) => Ok(StoredPreferenceValue::Wallpaper(w)),
            _ => Err(DomainError::InvalidInput),
        }
    }

    fn effective_preference(
        entries: &HashMap<PreferenceKey, super::ports::StoredPreference>,
        key: PreferenceKey,
    ) -> Option<StoredPreferenceValue> {
        entries
            .get(&key)
            .or_else(|| {
                if key == PreferenceKey::TransferMaxConcurrentUploads {
                    entries.get(&PreferenceKey::TransferMaxConcurrent)
                } else {
                    None
                }
            })
            .map(|entry| entry.value.clone())
            .or_else(|| default_stored(key))
    }

    fn notification_pair(
        entries: &HashMap<PreferenceKey, super::ports::StoredPreference>,
    ) -> (bool, bool) {
        let completed = match entries
            .get(&PreferenceKey::NotificationsTaskCompleted)
            .map(|e| &e.value)
        {
            Some(StoredPreferenceValue::Bool(b)) => *b,
            _ => true,
        };
        let failed = match entries
            .get(&PreferenceKey::NotificationsTaskFailed)
            .map(|e| &e.value)
        {
            Some(StoredPreferenceValue::Bool(b)) => *b,
            _ => true,
        };
        (completed, failed)
    }
}
