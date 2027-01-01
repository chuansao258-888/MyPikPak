#![allow(dead_code)]

mod fakes;
pub use fakes::*;

use std::{
    collections::HashMap,
    future::Future,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering},
        mpsc,
    },
    time::Duration,
};

use mypikpak_core::{
    capability::{AdapterKind, CapabilityService},
    session::{
        AuthLaunchTicket, AuthRemote, CredentialStore, LOGIN_OPERATION, LoginStep, PortResult,
        SessionService, StoredCredential, VerifiedAccountTokens,
    },
    settings::{
        BuildInfo, CliSwitch, DirectoryGrantPort, LoadedPreferences, LoginItemPort,
        MagnetProtocolPort, NotificationPort, PreferenceStore, ResolvedDirectory, SecretStore,
        SettingsFuture, SettingsPorts, SettingsService, StoredPreference, StoredPreferenceValue,
        UpdateFeed,
    },
};
use mypikpak_domain::{
    error::DomainError,
    session::{AccountScope, AttemptId, LoginAttemptOutcome},
    settings::{
        LoginItemOutcome, LoginItemState, NotificationPermission, NotificationSummary,
        PreferenceKey, PreferenceScope, SecretText,
    },
    transfers::PrivatePath,
};

pub const CATALOG: &str = include_str!("../../../../specs/providers/pikpak/catalog.json");

pub async fn with_timeout<F: Future>(fut: F) -> F::Output {
    tokio::time::timeout(Duration::from_secs(5), fut)
        .await
        .expect("async operation timed out")
}

#[derive(Default)]
pub struct MemAuth {
    pub next_scope: Mutex<String>,
}

impl AuthRemote for MemAuth {
    fn begin_login<'a>(&'a self, _: &'a AttemptId) -> PortResult<'a, AuthLaunchTicket> {
        Box::pin(async {
            Ok(AuthLaunchTicket {
                browser_return: Box::pin(async {}),
            })
        })
    }

    fn verify_login<'a>(&'a self, _: &'a AttemptId) -> PortResult<'a, VerifiedAccountTokens> {
        Box::pin(async move {
            let scope = self.next_scope.lock().unwrap().clone();
            let scope = if scope.is_empty() {
                "synthetic-a".to_owned()
            } else {
                scope
            };
            Ok(VerifiedAccountTokens {
                account_scope: scope.clone(),
                account_label: format!("Label-{scope}"),
                access_token: format!("acc-{scope}"),
                refresh_token: format!("ref-{scope}"),
            })
        })
    }

    fn refresh_tokens<'a>(
        &'a self,
        scope: &'a AccountScope,
        _: &'a str,
    ) -> PortResult<'a, StoredCredential> {
        Box::pin(async move {
            Ok(StoredCredential {
                account_scope: scope.clone(),
                account_label: format!("Label-{scope}"),
                access_token: format!("acc-{scope}"),
                refresh_token: format!("ref-{scope}"),
            })
        })
    }

    fn cancel_login<'a>(&'a self, _: &'a AttemptId) -> PortResult<'a, ()> {
        Box::pin(async { Ok(()) })
    }

    fn revoke_tokens<'a>(&'a self, _: &'a AccountScope, _: &'a str) -> PortResult<'a, ()> {
        Box::pin(async { Ok(()) })
    }
}

#[derive(Default)]
pub struct MemCredStore {
    pub stored: Mutex<Option<StoredCredential>>,
    pub fail_clear: AtomicBool,
}

impl CredentialStore for MemCredStore {
    fn load(&self) -> PortResult<'_, Option<StoredCredential>> {
        Box::pin(async { Ok(self.stored.lock().unwrap().clone()) })
    }

    fn save<'a>(&'a self, cred: &'a StoredCredential) -> PortResult<'a, ()> {
        Box::pin(async move {
            *self.stored.lock().unwrap() = Some(cred.clone());
            Ok(())
        })
    }

    fn clear(&self) -> PortResult<'_, ()> {
        Box::pin(async move {
            if self.fail_clear.load(Ordering::Relaxed) {
                return Err(DomainError::StorageFailed);
            }
            *self.stored.lock().unwrap() = None;
            Ok(())
        })
    }

    fn read_revocation(&self) -> PortResult<'_, Option<AccountScope>> {
        Box::pin(async { Ok(None) })
    }

    fn write_revocation<'a>(&'a self, _: &'a AccountScope) -> PortResult<'a, ()> {
        Box::pin(async { Ok(()) })
    }

    fn remove_revocation(&self) -> PortResult<'_, ()> {
        Box::pin(async { Ok(()) })
    }
}

pub async fn login_session(session: &Arc<SessionService>, auth: &MemAuth, scope: &str) -> String {
    *auth.next_scope.lock().unwrap() = scope.to_owned();
    let mut started = with_timeout(session.start_login()).await.unwrap();
    let svc = Arc::clone(session);
    let id = started.attempt_id.clone();
    tokio::spawn(async move { svc.run_login(&id).await });
    while let Some(ev) = with_timeout(started.events.recv()).await {
        if let LoginStep::Settled(LoginAttemptOutcome::Authenticated(snap)) = ev.step {
            return snap.session_id;
        }
    }
    panic!("login did not settle");
}

pub struct PutGate {
    pub entered: mpsc::Sender<()>,
    pub release: mpsc::Receiver<()>,
}

#[derive(Default)]
pub struct MemPrefStore {
    pub entries: Mutex<HashMap<(String, PreferenceKey), StoredPreference>>,
    pub corrupted: Mutex<Vec<PreferenceKey>>,
    pub fail_put: AtomicBool,
    pub fail_load: AtomicBool,
    pub put_gate: Mutex<Option<PutGate>>,
}

impl MemPrefStore {
    pub fn get_stored(&self, key: PreferenceKey) -> Option<StoredPreferenceValue> {
        self.entries
            .lock()
            .unwrap()
            .get(&("device".to_owned(), key))
            .map(|e| e.value.clone())
    }
}

impl PreferenceStore for MemPrefStore {
    fn load_all(&self, scope: &PreferenceScope) -> Result<LoadedPreferences, DomainError> {
        if self.fail_load.load(Ordering::Relaxed) {
            return Err(DomainError::StorageFailed);
        }
        let scope_key = scope.scope_key();
        let entries = self
            .entries
            .lock()
            .unwrap()
            .iter()
            .filter(|((s, _), _)| s == &scope_key)
            .map(|((_, k), v)| (*k, v.clone()))
            .collect();
        Ok(LoadedPreferences {
            entries,
            corrupted_keys: self.corrupted.lock().unwrap().clone(),
        })
    }

    fn put(
        &self,
        scope: &PreferenceScope,
        key: PreferenceKey,
        value: &StoredPreferenceValue,
        version: u32,
        updated_at_ms: i64,
    ) -> Result<(), DomainError> {
        if self.fail_put.load(Ordering::Relaxed) {
            return Err(DomainError::StorageFailed);
        }
        if let Some(gate) = self.put_gate.lock().unwrap().take() {
            let _ = gate.entered.send(());
            let _ = gate.release.recv_timeout(Duration::from_secs(10));
        }
        self.entries.lock().unwrap().insert(
            (scope.scope_key(), key),
            StoredPreference {
                value: value.clone(),
                version,
                updated_at_ms,
            },
        );
        Ok(())
    }

    fn remove(&self, scope: &PreferenceScope, key: PreferenceKey) -> Result<(), DomainError> {
        self.entries
            .lock()
            .unwrap()
            .remove(&(scope.scope_key(), key));
        Ok(())
    }
}

#[derive(Default)]
pub struct MemSecretStore {
    pub slots: Mutex<HashMap<String, SecretText>>,
    pub fail_set: AtomicBool,
}

impl SecretStore for MemSecretStore {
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
        Box::pin(async move { Ok(self.slots.lock().unwrap().get(slot).cloned()) })
    }

    fn clear<'a>(&'a self, slot: &'a str) -> SettingsFuture<'a, ()> {
        Box::pin(async move {
            self.slots.lock().unwrap().remove(slot);
            Ok(())
        })
    }
}

pub struct MemLoginItem {
    pub outcome: Mutex<LoginItemOutcome>,
    pub enabled: AtomicBool,
    pub calls: Mutex<Vec<bool>>,
}

impl Default for MemLoginItem {
    fn default() -> Self {
        Self {
            outcome: Mutex::new(LoginItemOutcome::Applied),
            enabled: AtomicBool::new(false),
            calls: Mutex::new(Vec::new()),
        }
    }
}

impl MemLoginItem {
    pub fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
    }
}

impl LoginItemPort for MemLoginItem {
    fn status(&self) -> SettingsFuture<'_, LoginItemState> {
        Box::pin(async move {
            Ok(match *self.outcome.lock().unwrap() {
                LoginItemOutcome::Applied => {
                    if self.is_enabled() {
                        LoginItemState::Enabled
                    } else {
                        LoginItemState::Disabled
                    }
                }
                LoginItemOutcome::Denied => LoginItemState::Disabled,
                LoginItemOutcome::Unknown => LoginItemState::Unknown,
            })
        })
    }

    fn set(&self, enabled: bool) -> SettingsFuture<'_, LoginItemOutcome> {
        Box::pin(async move {
            self.calls.lock().unwrap().push(enabled);
            let outcome = *self.outcome.lock().unwrap();
            if outcome == LoginItemOutcome::Applied {
                self.enabled.store(enabled, Ordering::Relaxed);
            }
            Ok(outcome)
        })
    }
}

/// MAG-1e: the `magnet:` protocol port shares the login-item state machine.
#[derive(Default)]
pub struct MemMagnetProtocol(MemLoginItem);

impl MemMagnetProtocol {
    pub fn is_enabled(&self) -> bool {
        self.0.is_enabled()
    }

    pub fn set_outcome(&self, outcome: LoginItemOutcome) {
        *self.0.outcome.lock().unwrap() = outcome;
    }

    pub fn calls(&self) -> Vec<bool> {
        self.0.calls.lock().unwrap().clone()
    }
}

impl MagnetProtocolPort for MemMagnetProtocol {
    fn status(&self) -> SettingsFuture<'_, LoginItemState> {
        self.0.status()
    }

    fn set(&self, enabled: bool) -> SettingsFuture<'_, LoginItemOutcome> {
        self.0.set(enabled)
    }
}

/// CLI-R2: in-memory switch; never touches the registry.
pub struct MemCliSwitch {
    pub fail: AtomicBool,
    pub fail_once: AtomicBool,
    pub enabled: AtomicBool,
    pub calls: Mutex<Vec<bool>>,
}

impl Default for MemCliSwitch {
    fn default() -> Self {
        Self {
            fail: AtomicBool::new(false),
            fail_once: AtomicBool::new(false),
            enabled: AtomicBool::new(false),
            calls: Mutex::new(Vec::new()),
        }
    }
}

impl MemCliSwitch {
    pub fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
    }
}

impl CliSwitch for MemCliSwitch {
    fn set(&self, enabled: bool) -> SettingsFuture<'_, ()> {
        Box::pin(async move {
            self.calls.lock().unwrap().push(enabled);
            if self.fail_once.swap(false, Ordering::Relaxed) || self.fail.load(Ordering::Relaxed) {
                return Err(DomainError::PermissionDenied);
            }
            self.enabled.store(enabled, Ordering::Relaxed);
            Ok(())
        })
    }
}

pub struct MemNotifications {
    pub perm: Mutex<NotificationPermission>,
}

impl Default for MemNotifications {
    fn default() -> Self {
        Self {
            perm: Mutex::new(NotificationPermission::Granted),
        }
    }
}

impl NotificationPort for MemNotifications {
    fn permission(&self) -> SettingsFuture<'_, NotificationPermission> {
        Box::pin(async move { Ok(*self.perm.lock().unwrap()) })
    }

    fn deliver(&self, _: NotificationSummary) -> SettingsFuture<'_, ()> {
        Box::pin(async { Ok(()) })
    }
}

pub struct MemDirectoryGrants {
    pub grants: Mutex<HashMap<String, (String, ResolvedDirectory)>>,
    pub next: AtomicU64,
    pub usable: AtomicBool,
}

impl Default for MemDirectoryGrants {
    fn default() -> Self {
        Self {
            grants: Mutex::new(HashMap::new()),
            next: AtomicU64::new(1),
            usable: AtomicBool::new(true),
        }
    }
}

impl MemDirectoryGrants {
    pub fn seed(&self, session_id: &str, path: &str, label: &str) -> String {
        let id = format!("g-{}", self.next.fetch_add(1, Ordering::Relaxed));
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

impl DirectoryGrantPort for MemDirectoryGrants {
    fn resolve<'a>(
        &'a self,
        expected_session_id: &'a str,
        grant_id: &'a str,
    ) -> SettingsFuture<'a, ResolvedDirectory> {
        Box::pin(async move {
            let map = self.grants.lock().unwrap();
            let Some((sid, dir)) = map.get(grant_id) else {
                return Err(DomainError::InvalidInput);
            };
            if sid != expected_session_id {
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
            let id = format!("g-{}", self.next.fetch_add(1, Ordering::Relaxed));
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
        Box::pin(async {
            Ok(ResolvedDirectory {
                path: PrivatePath("C:/synthetic/Downloads".to_owned()),
                label: "Downloads".to_owned(),
            })
        })
    }

    fn is_usable<'a>(&'a self, _path: &'a PrivatePath) -> SettingsFuture<'a, bool> {
        let ok = self.usable.load(Ordering::Relaxed);
        Box::pin(async move { Ok(ok) })
    }
}

pub struct SettingsFixture {
    pub auth: Arc<MemAuth>,
    pub creds: Arc<MemCredStore>,
    pub session: Arc<SessionService>,
    pub store: Arc<MemPrefStore>,
    pub secrets: Arc<MemSecretStore>,
    pub login_item: Arc<MemLoginItem>,
    pub magnet_protocol: Arc<MemMagnetProtocol>,
    pub cli_switch: Arc<MemCliSwitch>,
    pub notifications: Arc<MemNotifications>,
    pub grants: Arc<MemDirectoryGrants>,
    pub wallpaper: Arc<MemWallpaper>,
    pub wallpaper_source: Arc<MemWallpaperSource>,
    pub consumers: Arc<MemConsumers>,
    pub proxy_tester: Arc<MemProxyTester>,
    pub proxy_consumer: Arc<MemProxyConsumer>,
    pub update_feed: Arc<MemUpdateFeed>,
    pub clock: Arc<MemClock>,
    pub service: SettingsService,
}

impl SettingsFixture {
    pub fn new(with_update: bool) -> Self {
        let mut wired = vec![(LOGIN_OPERATION, AdapterKind::Fake)];
        if with_update {
            wired.push((mypikpak_core::settings::UPDATE_OPERATION, AdapterKind::Fake));
        }
        let capability = Arc::new(CapabilityService::new(CATALOG, &wired).unwrap());
        let auth = Arc::new(MemAuth::default());
        let creds = Arc::new(MemCredStore::default());
        let session = Arc::new(SessionService::new(
            "test".into(),
            Arc::clone(&capability),
            Some(auth.clone()),
            creds.clone(),
        ));
        let store = Arc::new(MemPrefStore::default());
        let secrets = Arc::new(MemSecretStore::default());
        let login_item = Arc::new(MemLoginItem::default());
        let magnet_protocol = Arc::new(MemMagnetProtocol::default());
        let cli_switch = Arc::new(MemCliSwitch::default());
        let notifications = Arc::new(MemNotifications::default());
        let grants = Arc::new(MemDirectoryGrants::default());
        let wallpaper = Arc::new(MemWallpaper::default());
        let wallpaper_source = Arc::new(MemWallpaperSource::default());
        let consumers = Arc::new(MemConsumers::default());
        let proxy_tester = Arc::new(MemProxyTester::default());
        let proxy_consumer = Arc::new(MemProxyConsumer::default());
        let update_feed = Arc::new(MemUpdateFeed::default());
        let clock = Arc::new(MemClock {
            now: AtomicI64::new(1_000),
        });
        let service = SettingsService::new(SettingsPorts {
            capability,
            session: Arc::clone(&session),
            store: store.clone(),
            secrets: Some(secrets.clone()),
            login_item: Some(login_item.clone()),
            magnet_protocol: Some(magnet_protocol.clone()),
            cli_switch: Some(cli_switch.clone()),
            notifications: Some(notifications.clone()),
            directory_grants: Some(grants.clone()),
            wallpaper: Some(wallpaper.clone()),
            wallpaper_source: Some(wallpaper_source.clone()),
            consumers: Some(consumers.clone()),
            proxy_tester: Some(proxy_tester.clone()),
            proxy_consumer: Some(proxy_consumer.clone()),
            update_feed: with_update.then(|| update_feed.clone() as Arc<dyn UpdateFeed>),
            search_cache: None,
            clock: clock.clone(),
            build_info: BuildInfo::default(),
        });
        Self {
            auth,
            creds,
            session,
            store,
            secrets,
            login_item,
            magnet_protocol,
            cli_switch,
            notifications,
            grants,
            wallpaper,
            wallpaper_source,
            consumers,
            proxy_tester,
            proxy_consumer,
            update_feed,
            clock,
            service,
        }
    }

    pub async fn login(&self, scope: &str) -> String {
        login_session(&self.session, &self.auth, scope).await
    }
}
