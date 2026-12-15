use std::{
    collections::{HashMap, HashSet},
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering},
    },
};

use mypikpak_core::settings::{
    DirectoryGrantPort, LoginItemPort, MagnetProtocolPort, NotificationPort, PickedWallpaper,
    ProxyConsumer, ProxyTester, ResolvedDirectory, RuntimeConsumers, SecretStore, SettingsClock,
    SettingsFuture, UpdateFeed, WallpaperStore,
};
use mypikpak_domain::{
    error::DomainError,
    settings::{
        LoginItemOutcome, LoginItemState, NotificationKind, NotificationPermission, ProxyConfig,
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
        self.slots
            .lock()
            .unwrap()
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
            self.slots
                .lock()
                .unwrap()
                .insert(slot.to_owned(), secret.clone());
            Ok(())
        })
    }

    fn get<'a>(&'a self, slot: &'a str) -> SettingsFuture<'a, Option<SecretText>> {
        Box::pin(async move {
            if self.fail_get.load(Ordering::Relaxed) {
                return Err(DomainError::StorageFailed);
            }
            Ok(self.slots.lock().unwrap().get(slot).cloned())
        })
    }

    fn clear<'a>(&'a self, slot: &'a str) -> SettingsFuture<'a, ()> {
        Box::pin(async move {
            if self.fail_clear.load(Ordering::Relaxed) {
                return Err(DomainError::StorageFailed);
            }
            self.slots.lock().unwrap().remove(slot);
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
        *self.set_result.lock().unwrap() = outcome;
        *self.status.lock().unwrap() = match outcome {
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
        self.calls.lock().unwrap().clone()
    }
}

impl LoginItemPort for FakeLoginItemPort {
    fn status(&self) -> SettingsFuture<'_, LoginItemState> {
        Box::pin(async move { Ok(*self.status.lock().unwrap()) })
    }

    fn set(&self, enabled: bool) -> SettingsFuture<'_, LoginItemOutcome> {
        Box::pin(async move {
            self.calls.lock().unwrap().push(enabled);
            let outcome = *self.set_result.lock().unwrap();
            if outcome == LoginItemOutcome::Applied {
                self.enabled.store(enabled, Ordering::Relaxed);
                *self.status.lock().unwrap() = if enabled {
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

pub struct FakeNotificationPort {
    permission: Mutex<NotificationPermission>,
    delivered: Mutex<Vec<NotificationKind>>,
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
        *self.permission.lock().unwrap() = perm;
    }

    pub fn delivered(&self) -> Vec<NotificationKind> {
        self.delivered.lock().unwrap().clone()
    }
}

impl NotificationPort for FakeNotificationPort {
    fn permission(&self) -> SettingsFuture<'_, NotificationPermission> {
        Box::pin(async move { Ok(*self.permission.lock().unwrap()) })
    }

    fn deliver(&self, kind: NotificationKind) -> SettingsFuture<'_, ()> {
        Box::pin(async move {
            if *self.permission.lock().unwrap() != NotificationPermission::Granted {
                return Err(DomainError::PermissionDenied);
            }
            self.delivered.lock().unwrap().push(kind);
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
        self.grants.lock().unwrap().insert(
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
            let grants = self.grants.lock().unwrap();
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
            self.grants.lock().unwrap().insert(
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
        self.tokens
            .lock()
            .unwrap()
            .insert(token.to_owned(), display_name.to_owned());
    }

    pub fn set_next_pick(&self, outcome: Result<Option<PickedWallpaper>, DomainError>) {
        *self.next_pick.lock().unwrap() = Some(outcome);
    }

    pub fn discarded(&self) -> Vec<String> {
        self.discarded.lock().unwrap().clone()
    }

    pub fn has_token(&self, token: &str) -> bool {
        self.tokens.lock().unwrap().contains_key(token)
    }
}

impl WallpaperStore for FakeWallpaperStore {
    fn import_picked(&self) -> SettingsFuture<'_, Option<PickedWallpaper>> {
        Box::pin(async move {
            let outcome = self.next_pick.lock().unwrap().take().unwrap_or(Ok(None))?;
            if let Some(picked) = &outcome {
                self.tokens
                    .lock()
                    .unwrap()
                    .insert(picked.token.clone(), picked.display_name.clone());
            }
            Ok(outcome)
        })
    }

    fn resolve<'a>(&'a self, token: &'a str) -> SettingsFuture<'a, Option<String>> {
        Box::pin(async move { Ok(self.tokens.lock().unwrap().get(token).cloned()) })
    }

    fn discard<'a>(&'a self, token: &'a str) -> SettingsFuture<'a, ()> {
        Box::pin(async move {
            self.tokens.lock().unwrap().remove(token);
            self.discarded.lock().unwrap().push(token.to_owned());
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
        let mut set = self.fail_keys.lock().unwrap();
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
            if self.fail_keys.lock().unwrap().contains("max_concurrent") {
                return Err(DomainError::InvalidInput);
            }
            self.max_concurrent.lock().unwrap().push(max);
            Ok(())
        })
    }

    fn set_rate_limit(&self, kib_per_sec: u32) -> SettingsFuture<'_, ()> {
        Box::pin(async move {
            if self.fail_keys.lock().unwrap().contains("rate_limit") {
                return Err(DomainError::InvalidInput);
            }
            self.rate_limits.lock().unwrap().push(kib_per_sec);
            Ok(())
        })
    }

    fn set_prevent_sleep(&self, enabled: bool) -> SettingsFuture<'_, ()> {
        Box::pin(async move {
            if self.fail_keys.lock().unwrap().contains("prevent_sleep") {
                return Err(DomainError::InvalidInput);
            }
            self.prevent_sleep.lock().unwrap().push(enabled);
            Ok(())
        })
    }

    fn set_clipboard_magnet(&self, enabled: bool) -> SettingsFuture<'_, ()> {
        Box::pin(async move {
            if self.fail_keys.lock().unwrap().contains("clipboard_magnet") {
                return Err(DomainError::InvalidInput);
            }
            self.clipboard_magnet.lock().unwrap().push(enabled);
            Ok(())
        })
    }

    fn set_clipboard_share(&self, enabled: bool) -> SettingsFuture<'_, ()> {
        Box::pin(async move {
            if self.fail_keys.lock().unwrap().contains("clipboard_share") {
                return Err(DomainError::InvalidInput);
            }
            self.clipboard_share.lock().unwrap().push(enabled);
            Ok(())
        })
    }

    fn set_link_preview(&self, enabled: bool) -> SettingsFuture<'_, ()> {
        Box::pin(async move {
            if self.fail_keys.lock().unwrap().contains("link_preview") {
                return Err(DomainError::InvalidInput);
            }
            self.link_preview.lock().unwrap().push(enabled);
            Ok(())
        })
    }

    fn set_notifications(&self, completed: bool, failed: bool) -> SettingsFuture<'_, ()> {
        Box::pin(async move {
            if self.fail_keys.lock().unwrap().contains("notifications") {
                return Err(DomainError::InvalidInput);
            }
            self.notifications.lock().unwrap().push((completed, failed));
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
        *self.next_result.lock().unwrap() = result;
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
            Ok(self.next_result.lock().unwrap().clone())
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
        self.applied.lock().unwrap().clone()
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
            self.applied
                .lock()
                .unwrap()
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
        *self.next_result.lock().unwrap() = result;
    }
}

impl UpdateFeed for FakeUpdateFeed {
    fn check<'a>(&'a self, _current_version: &'a str) -> SettingsFuture<'a, UpdateCheckResult> {
        Box::pin(async move { self.next_result.lock().unwrap().clone() })
    }
}
