use std::{
    collections::{HashMap, HashSet},
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering},
    },
};

use mypikpak_core::settings::{
    CliSwitch, DirectoryGrantPort, LoginItemPort, MagnetProtocolPort, NotificationPort,
    PickedWallpaper, ProxyConsumer, ProxyTester, ResolvedDirectory, RuntimeConsumers, SecretStore,
    SettingsClock, SettingsFuture, UpdateFeed, WallpaperStore,
};
use mypikpak_core::sync;
use mypikpak_domain::{
    error::DomainError,
    settings::{
        LoginItemOutcome, LoginItemState, NotificationPermission, NotificationSummary, ProxyConfig,
        SecretText, UpdateCheckResult,
    },
    transfers::PrivatePath,
};

#[derive(Default)]
pub struct FakeSettingsClock {
    now_ms: AtomicI64,
}

impl FakeSettingsClock {
    pub fn new(initial_ms: i64) -> Self {
        Self {
            now_ms: AtomicI64::new(initial_ms),
        }
    }

    pub fn advance(&self, delta_ms: i64) {
        self.now_ms.fetch_add(delta_ms, Ordering::Relaxed);
    }
}

impl SettingsClock for FakeSettingsClock {
    fn now_ms(&self) -> i64 {
        self.now_ms.load(Ordering::Relaxed)
    }
}

#[derive(Default)]
pub struct FakeSecretStore {
    slots: Mutex<HashMap<String, SecretText>>,
    fail_set: AtomicBool,
    fail_get: AtomicBool,
    fail_clear: AtomicBool,
}

impl FakeSecretStore {
    pub fn set_fail_set(&self, fail: bool) {
        self.fail_set.store(fail, Ordering::Relaxed);
    }

    pub fn set_fail_get(&self, fail: bool) {
        self.fail_get.store(fail, Ordering::Relaxed);
    }

    pub fn set_fail_clear(&self, fail: bool) {
        self.fail_clear.store(fail, Ordering::Relaxed);
    }

    pub fn peek(&self, slot: &str) -> Option<String> {
        sync::lock(&self.slots)
            .get(slot)
            .map(|s| s.expose().to_owned())
    }
}

impl SecretStore for FakeSecretStore {
    fn set<'a>(&'a self, slot: &'a str, secret: &'a SecretText) -> SettingsFuture<'a, ()> {
        Box::pin(async move {
            if self.fail_set.load(Ordering::Relaxed) {
                return Err(DomainError::StorageFailed);
            }
            sync::lock(&self.slots).insert(slot.to_owned(), secret.clone());
            Ok(())
        })
    }

    fn get<'a>(&'a self, slot: &'a str) -> SettingsFuture<'a, Option<SecretText>> {
        Box::pin(async move {
            if self.fail_get.load(Ordering::Relaxed) {
                return Err(DomainError::StorageFailed);
            }
            Ok(sync::lock(&self.slots).get(slot).cloned())
        })
    }

    fn clear<'a>(&'a self, slot: &'a str) -> SettingsFuture<'a, ()> {
        Box::pin(async move {
            if self.fail_clear.load(Ordering::Relaxed) {
                return Err(DomainError::StorageFailed);
            }
            sync::lock(&self.slots).remove(slot);
            Ok(())
        })
    }
}

pub struct FakeLoginItemPort {
    status: Mutex<LoginItemState>,
    enabled: AtomicBool,
    set_result: Mutex<LoginItemOutcome>,
    calls: Mutex<Vec<bool>>,
}

impl Default for FakeLoginItemPort {
    fn default() -> Self {
        Self {
            status: Mutex::new(LoginItemState::Disabled),
            enabled: AtomicBool::new(false),
            set_result: Mutex::new(LoginItemOutcome::Applied),
            calls: Mutex::new(Vec::new()),
        }
    }
}

impl FakeLoginItemPort {
    pub fn set_outcome(&self, outcome: LoginItemOutcome) {
        *sync::lock(&self.set_result) = outcome;
        *sync::lock(&self.status) = match outcome {
            LoginItemOutcome::Applied => {
                if self.enabled.load(Ordering::Relaxed) {
                    LoginItemState::Enabled
                } else {
                    LoginItemState::Disabled
                }
            }
            LoginItemOutcome::Denied => LoginItemState::Disabled,
            LoginItemOutcome::Unknown => LoginItemState::Unknown,
        };
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
    }

    pub fn calls(&self) -> Vec<bool> {
        sync::lock(&self.calls).clone()
    }
}

impl LoginItemPort for FakeLoginItemPort {
    fn status(&self) -> SettingsFuture<'_, LoginItemState> {
        Box::pin(async move { Ok(*sync::lock(&self.status)) })
    }

    fn set(&self, enabled: bool) -> SettingsFuture<'_, LoginItemOutcome> {
        Box::pin(async move {
            sync::lock(&self.calls).push(enabled);
            let outcome = *sync::lock(&self.set_result);
            if outcome == LoginItemOutcome::Applied {
                self.enabled.store(enabled, Ordering::Relaxed);
                *sync::lock(&self.status) = if enabled {
                    LoginItemState::Enabled
                } else {
                    LoginItemState::Disabled
                };
            }
            Ok(outcome)
        })
    }
}

/// MAG-1e: in-memory `magnet:` protocol handoff; never touches the host
/// registry. Same state machine as the login-item fake (OS-bound apply).
#[derive(Default)]
pub struct FakeMagnetProtocolPort(FakeLoginItemPort);

impl FakeMagnetProtocolPort {
    pub fn set_outcome(&self, outcome: LoginItemOutcome) {
        self.0.set_outcome(outcome);
    }

    pub fn is_enabled(&self) -> bool {
        self.0.is_enabled()
    }

    pub fn calls(&self) -> Vec<bool> {
        self.0.calls()
    }
}

impl MagnetProtocolPort for FakeMagnetProtocolPort {
    fn status(&self) -> SettingsFuture<'_, LoginItemState> {
        self.0.status()
    }

    fn set(&self, enabled: bool) -> SettingsFuture<'_, LoginItemOutcome> {
        self.0.set(enabled)
    }
}

/// CLI-R2: in-memory command-line switch; never touches the host registry.
pub struct FakeCliSwitchPort {
    enabled: AtomicBool,
    fail: AtomicBool,
    calls: Mutex<Vec<bool>>,
}

impl Default for FakeCliSwitchPort {
    fn default() -> Self {
        Self {
            enabled: AtomicBool::new(false),
            fail: AtomicBool::new(false),
            calls: Mutex::new(Vec::new()),
        }
    }
}

impl FakeCliSwitchPort {
    pub fn set_fail(&self, fail: bool) {
        self.fail.store(fail, Ordering::Relaxed);
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
    }

    pub fn calls(&self) -> Vec<bool> {
        sync::lock(&self.calls).clone()
    }
}

impl CliSwitch for FakeCliSwitchPort {
    fn set(&self, enabled: bool) -> SettingsFuture<'_, ()> {
        Box::pin(async move {
            sync::lock(&self.calls).push(enabled);
            if self.fail.load(Ordering::Relaxed) {
                return Err(DomainError::PermissionDenied);
            }
            self.enabled.store(enabled, Ordering::Relaxed);
            Ok(())
        })
    }
}

pub struct FakeNotificationPort {
    permission: Mutex<NotificationPermission>,
    delivered: Mutex<Vec<NotificationSummary>>,
}

impl Default for FakeNotificationPort {
    fn default() -> Self {
        Self {
            permission: Mutex::new(NotificationPermission::Granted),
            delivered: Mutex::new(Vec::new()),
        }
    }
}

impl FakeNotificationPort {
    pub fn set_permission(&self, perm: NotificationPermission) {
        *sync::lock(&self.permission) = perm;
    }

    pub fn delivered(&self) -> Vec<NotificationSummary> {
        sync::lock(&self.delivered).clone()
    }
}

impl NotificationPort for FakeNotificationPort {
    fn permission(&self) -> SettingsFuture<'_, NotificationPermission> {
        Box::pin(async move { Ok(*sync::lock(&self.permission)) })
    }

    fn deliver(&self, kind: NotificationSummary) -> SettingsFuture<'_, ()> {
        Box::pin(async move {
            if *sync::lock(&self.permission) != NotificationPermission::Granted {
                return Err(DomainError::PermissionDenied);
            }
            sync::lock(&self.delivered).push(kind);
            Ok(())
        })
    }
}

pub struct FakeDirectoryGrantPort {
    grants: Mutex<HashMap<String, (String, ResolvedDirectory)>>,
    next_id: AtomicU64,
    default_dir: ResolvedDirectory,
}

impl Default for FakeDirectoryGrantPort {
    fn default() -> Self {
        Self {
            grants: Mutex::new(HashMap::new()),
            next_id: AtomicU64::new(1),
            default_dir: ResolvedDirectory {
                path: PrivatePath("C:/synthetic/Downloads".to_owned()),
                label: "Downloads".to_owned(),
            },
        }
    }
}

impl FakeDirectoryGrantPort {
    pub fn register_grant(&self, session_id: &str, path: &str, label: &str) -> String {
        let id = format!("grant-{}", self.next_id.fetch_add(1, Ordering::Relaxed));
        sync::lock(&self.grants).insert(
            id.clone(),
            (
                session_id.to_owned(),
                ResolvedDirectory {
                    path: PrivatePath(path.to_owned()),
                    label: label.to_owned(),
                },
            ),
        );
        id
    }
}

impl DirectoryGrantPort for FakeDirectoryGrantPort {
    fn resolve<'a>(
        &'a self,
        expected_session_id: &'a str,
        grant_id: &'a str,
    ) -> SettingsFuture<'a, ResolvedDirectory> {
        Box::pin(async move {
            let grants = sync::lock(&self.grants);
            let Some((session_id, dir)) = grants.get(grant_id) else {
                return Err(DomainError::InvalidInput);
            };
            if session_id != expected_session_id {
                return Err(DomainError::SessionChanged);
            }
            Ok(dir.clone())
        })
    }

    fn mint<'a>(
        &'a self,
        expected_session_id: &'a str,
        path: &'a PrivatePath,
        label: &'a str,
    ) -> SettingsFuture<'a, String> {
        Box::pin(async move {
            let id = format!("grant-{}", self.next_id.fetch_add(1, Ordering::Relaxed));
            sync::lock(&self.grants).insert(
                id.clone(),
                (
                    expected_session_id.to_owned(),
                    ResolvedDirectory {
                        path: path.clone(),
                        label: label.to_owned(),
                    },
                ),
            );
            Ok(id)
        })
    }

    fn default_directory(&self) -> SettingsFuture<'_, ResolvedDirectory> {
        Box::pin(async move { Ok(self.default_dir.clone()) })
    }

    fn is_usable<'a>(&'a self, _path: &'a PrivatePath) -> SettingsFuture<'a, bool> {
        Box::pin(async { Ok(true) })
    }
}

#[derive(Default)]
pub struct FakeWallpaperStore {
    tokens: Mutex<HashMap<String, String>>,
    discarded: Mutex<Vec<String>>,
    next_pick: Mutex<Option<Result<Option<PickedWallpaper>, DomainError>>>,
}

impl FakeWallpaperStore {
    pub fn add_token(&self, token: &str, display_name: &str) {
        sync::lock(&self.tokens).insert(token.to_owned(), display_name.to_owned());
    }

    pub fn set_next_pick(&self, outcome: Result<Option<PickedWallpaper>, DomainError>) {
        *sync::lock(&self.next_pick) = Some(outcome);
    }

    pub fn discarded(&self) -> Vec<String> {
        sync::lock(&self.discarded).clone()
    }

    pub fn has_token(&self, token: &str) -> bool {
        sync::lock(&self.tokens).contains_key(token)
    }
}

impl WallpaperStore for FakeWallpaperStore {
    fn import_picked(&self) -> SettingsFuture<'_, Option<PickedWallpaper>> {
        Box::pin(async move {
            let outcome = sync::lock(&self.next_pick).take().unwrap_or(Ok(None))?;
            if let Some(picked) = &outcome {
                sync::lock(&self.tokens).insert(picked.token.clone(), picked.display_name.clone());
            }
            Ok(outcome)
        })
    }

    fn resolve<'a>(&'a self, token: &'a str) -> SettingsFuture<'a, Option<String>> {
        Box::pin(async move { Ok(sync::lock(&self.tokens).get(token).cloned()) })
    }

    fn discard<'a>(&'a self, token: &'a str) -> SettingsFuture<'a, ()> {
        Box::pin(async move {
            sync::lock(&self.tokens).remove(token);
            sync::lock(&self.discarded).push(token.to_owned());
            Ok(())
        })
    }
}

#[derive(Default)]
pub struct FakeRuntimeConsumers {
    pub max_concurrent: Mutex<Vec<u32>>,
    pub rate_limits: Mutex<Vec<u32>>,
    pub prevent_sleep: Mutex<Vec<bool>>,
    pub clipboard_magnet: Mutex<Vec<bool>>,
    pub clipboard_share: Mutex<Vec<bool>>,
    pub link_preview: Mutex<Vec<bool>>,
    pub notifications: Mutex<Vec<(bool, bool)>>,
    pub fail_keys: Mutex<HashSet<&'static str>>,
}

impl FakeRuntimeConsumers {
    pub fn fail_on(&self, consumer: &'static str, fail: bool) {
        let mut set = sync::lock(&self.fail_keys);
        if fail {
            set.insert(consumer);
        } else {
            set.remove(consumer);
        }
    }
}

impl RuntimeConsumers for FakeRuntimeConsumers {
    fn set_max_concurrent(&self, max: u32) -> SettingsFuture<'_, ()> {
        Box::pin(async move {
            if sync::lock(&self.fail_keys).contains("max_concurrent") {
                return Err(DomainError::InvalidInput);
            }
            sync::lock(&self.max_concurrent).push(max);
            Ok(())
        })
    }

    fn set_rate_limit(&self, kib_per_sec: u32) -> SettingsFuture<'_, ()> {
        Box::pin(async move {
            if sync::lock(&self.fail_keys).contains("rate_limit") {
                return Err(DomainError::InvalidInput);
            }
            sync::lock(&self.rate_limits).push(kib_per_sec);
            Ok(())
        })
    }

    fn set_prevent_sleep(&self, enabled: bool) -> SettingsFuture<'_, ()> {
        Box::pin(async move {
            if sync::lock(&self.fail_keys).contains("prevent_sleep") {
                return Err(DomainError::InvalidInput);
            }
            sync::lock(&self.prevent_sleep).push(enabled);
            Ok(())
        })
    }

    fn set_clipboard_magnet(&self, enabled: bool) -> SettingsFuture<'_, ()> {
        Box::pin(async move {
            if sync::lock(&self.fail_keys).contains("clipboard_magnet") {
                return Err(DomainError::InvalidInput);
            }
            sync::lock(&self.clipboard_magnet).push(enabled);
            Ok(())
        })
    }

    fn set_clipboard_share(&self, enabled: bool) -> SettingsFuture<'_, ()> {
        Box::pin(async move {
            if sync::lock(&self.fail_keys).contains("clipboard_share") {
                return Err(DomainError::InvalidInput);
            }
            sync::lock(&self.clipboard_share).push(enabled);
            Ok(())
        })
    }

    fn set_link_preview(&self, enabled: bool) -> SettingsFuture<'_, ()> {
        Box::pin(async move {
            if sync::lock(&self.fail_keys).contains("link_preview") {
                return Err(DomainError::InvalidInput);
            }
            sync::lock(&self.link_preview).push(enabled);
            Ok(())
        })
    }

    fn set_notifications(&self, completed: bool, failed: bool) -> SettingsFuture<'_, ()> {
        Box::pin(async move {
            if sync::lock(&self.fail_keys).contains("notifications") {
                return Err(DomainError::InvalidInput);
            }
            sync::lock(&self.notifications).push((completed, failed));
            Ok(())
        })
    }
}

pub struct FakeProxyTester {
    next_result: Mutex<Result<(), String>>,
    calls: AtomicU64,
}

impl Default for FakeProxyTester {
    fn default() -> Self {
        Self {
            next_result: Mutex::new(Ok(())),
            calls: AtomicU64::new(0),
        }
    }
}

impl FakeProxyTester {
    pub fn set_result(&self, result: Result<(), String>) {
        *sync::lock(&self.next_result) = result;
    }

    pub fn calls(&self) -> u64 {
        self.calls.load(Ordering::Relaxed)
    }
}

impl ProxyTester for FakeProxyTester {
    fn test<'a>(
        &'a self,
        _config: &'a ProxyConfig,
        _password: Option<&'a SecretText>,
    ) -> SettingsFuture<'a, Result<(), String>> {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::Relaxed);
            Ok(sync::lock(&self.next_result).clone())
        })
    }
}

#[derive(Default)]
pub struct FakeProxyConsumer {
    applied: Mutex<Vec<(ProxyConfig, Option<String>)>>,
    fail_apply: AtomicBool,
}

impl FakeProxyConsumer {
    pub fn set_fail(&self, fail: bool) {
        self.fail_apply.store(fail, Ordering::Relaxed);
    }

    pub fn applied(&self) -> Vec<(ProxyConfig, Option<String>)> {
        sync::lock(&self.applied).clone()
    }
}

impl ProxyConsumer for FakeProxyConsumer {
    fn apply<'a>(
        &'a self,
        config: &'a ProxyConfig,
        password: Option<&'a SecretText>,
    ) -> SettingsFuture<'a, ()> {
        Box::pin(async move {
            if self.fail_apply.load(Ordering::Relaxed) {
                return Err(DomainError::NetworkFailed);
            }
            sync::lock(&self.applied)
                .push((config.clone(), password.map(|s| s.expose().to_owned())));
            Ok(())
        })
    }
}

pub struct FakeUpdateFeed {
    next_result: Mutex<Result<UpdateCheckResult, DomainError>>,
}

impl Default for FakeUpdateFeed {
    fn default() -> Self {
        Self {
            next_result: Mutex::new(Ok(UpdateCheckResult::UpToDate)),
        }
    }
}

impl FakeUpdateFeed {
    pub fn set_result(&self, result: Result<UpdateCheckResult, DomainError>) {
        *sync::lock(&self.next_result) = result;
    }
}

impl UpdateFeed for FakeUpdateFeed {
    fn check<'a>(&'a self, _current_version: &'a str) -> SettingsFuture<'a, UpdateCheckResult> {
        Box::pin(async move { sync::lock(&self.next_result).clone() })
    }
}
