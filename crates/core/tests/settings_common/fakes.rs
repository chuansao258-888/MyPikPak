use std::{
    collections::{HashMap, HashSet},
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering},
    },
};

use mypikpak_core::settings::{
    PickedWallpaper, ProxyConsumer, ProxyTester, RuntimeConsumers, SettingsClock, SettingsFuture,
    UpdateFeed, WallpaperImage, WallpaperSource, WallpaperStore,
};
use mypikpak_domain::{
    error::DomainError,
    settings::{ProxyConfig, SecretText, UpdateCheckResult},
};
use tokio::sync::oneshot;

#[derive(Default)]
pub struct MemWallpaper {
    pub tokens: Mutex<HashMap<String, String>>,
    pub discarded: Mutex<Vec<String>>,
    pub next_pick: Mutex<Option<Result<Option<PickedWallpaper>, DomainError>>>,
    pub imported_bytes: Mutex<Vec<(usize, String)>>,
}

impl WallpaperStore for MemWallpaper {
    fn import_picked(&self) -> SettingsFuture<'_, Option<PickedWallpaper>> {
        Box::pin(async move {
            let res = self.next_pick.lock().unwrap().take().unwrap_or(Ok(None))?;
            if let Some(p) = &res {
                self.tokens
                    .lock()
                    .unwrap()
                    .insert(p.token.clone(), p.display_name.clone());
            }
            Ok(res)
        })
    }

    fn import_bytes(
        &self,
        bytes: Vec<u8>,
        display_name: String,
    ) -> SettingsFuture<'_, PickedWallpaper> {
        Box::pin(async move {
            let token = format!("wp-bytes-{}", self.imported_bytes.lock().unwrap().len() + 1);
            self.imported_bytes
                .lock()
                .unwrap()
                .push((bytes.len(), display_name.clone()));
            self.tokens
                .lock()
                .unwrap()
                .insert(token.clone(), display_name.clone());
            Ok(PickedWallpaper {
                token,
                display_name,
            })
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

pub struct ReadGate {
    pub entered: oneshot::Sender<()>,
    pub release: oneshot::Receiver<()>,
}

#[derive(Default)]
pub struct MemWallpaperSource {
    pub calls: Mutex<Vec<(String, String, usize)>>,
    pub next_image: Mutex<Option<Result<WallpaperImage, DomainError>>>,
    pub gate: Mutex<Option<ReadGate>>,
}

impl WallpaperSource for MemWallpaperSource {
    fn image<'a>(
        &'a self,
        account: &'a str,
        entry_id: &'a str,
        max_bytes: usize,
    ) -> SettingsFuture<'a, WallpaperImage> {
        Box::pin(async move {
            self.calls
                .lock()
                .unwrap()
                .push((account.to_owned(), entry_id.to_owned(), max_bytes));
            let gate = self.gate.lock().unwrap().take();
            if let Some(gate) = gate {
                let _ = gate.entered.send(());
                let _ = gate.release.await;
            }
            self.next_image
                .lock()
                .unwrap()
                .take()
                .unwrap_or(Err(DomainError::SourceUnreadable))
        })
    }
}

#[derive(Default)]
pub struct MemConsumers {
    pub fail_on: Mutex<HashSet<&'static str>>,
    pub max_concurrent: Mutex<Vec<u32>>,
    pub rate_limits: Mutex<Vec<u32>>,
    pub prevent_sleep: Mutex<Vec<bool>>,
    pub clipboard_magnet: Mutex<Vec<bool>>,
    pub clipboard_share: Mutex<Vec<bool>>,
    pub link_preview: Mutex<Vec<bool>>,
    pub notifications: Mutex<Vec<(bool, bool)>>,
}

impl RuntimeConsumers for MemConsumers {
    fn set_max_concurrent(&self, max: u32) -> SettingsFuture<'_, ()> {
        Box::pin(async move {
            if self.fail_on.lock().unwrap().contains("max_concurrent") {
                return Err(DomainError::InvalidInput);
            }
            self.max_concurrent.lock().unwrap().push(max);
            Ok(())
        })
    }

    fn set_rate_limit(&self, kib: u32) -> SettingsFuture<'_, ()> {
        Box::pin(async move {
            if self.fail_on.lock().unwrap().contains("rate_limit") {
                return Err(DomainError::InvalidInput);
            }
            self.rate_limits.lock().unwrap().push(kib);
            Ok(())
        })
    }

    fn set_prevent_sleep(&self, enabled: bool) -> SettingsFuture<'_, ()> {
        Box::pin(async move {
            if self.fail_on.lock().unwrap().contains("prevent_sleep") {
                return Err(DomainError::InvalidInput);
            }
            self.prevent_sleep.lock().unwrap().push(enabled);
            Ok(())
        })
    }

    fn set_clipboard_magnet(&self, enabled: bool) -> SettingsFuture<'_, ()> {
        Box::pin(async move {
            if self.fail_on.lock().unwrap().contains("clipboard_magnet") {
                return Err(DomainError::InvalidInput);
            }
            self.clipboard_magnet.lock().unwrap().push(enabled);
            Ok(())
        })
    }

    fn set_clipboard_share(&self, enabled: bool) -> SettingsFuture<'_, ()> {
        Box::pin(async move {
            if self.fail_on.lock().unwrap().contains("clipboard_share") {
                return Err(DomainError::InvalidInput);
            }
            self.clipboard_share.lock().unwrap().push(enabled);
            Ok(())
        })
    }

    fn set_link_preview(&self, enabled: bool) -> SettingsFuture<'_, ()> {
        Box::pin(async move {
            if self.fail_on.lock().unwrap().contains("link_preview") {
                return Err(DomainError::InvalidInput);
            }
            self.link_preview.lock().unwrap().push(enabled);
            Ok(())
        })
    }

    fn set_notifications(&self, c: bool, f: bool) -> SettingsFuture<'_, ()> {
        Box::pin(async move {
            if self.fail_on.lock().unwrap().contains("notifications") {
                return Err(DomainError::InvalidInput);
            }
            self.notifications.lock().unwrap().push((c, f));
            Ok(())
        })
    }
}

pub struct MemProxyTester {
    pub result: Mutex<Result<(), String>>,
    pub calls: AtomicU64,
    pub last_password: Mutex<Option<String>>,
    pub gate: Mutex<Option<(oneshot::Sender<()>, oneshot::Receiver<()>)>>,
}

impl Default for MemProxyTester {
    fn default() -> Self {
        Self {
            result: Mutex::new(Ok(())),
            calls: AtomicU64::new(0),
            last_password: Mutex::new(None),
            gate: Mutex::new(None),
        }
    }
}

impl ProxyTester for MemProxyTester {
    fn test<'a>(
        &'a self,
        _: &'a ProxyConfig,
        password: Option<&'a SecretText>,
    ) -> SettingsFuture<'a, Result<(), String>> {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::Relaxed);
            *self.last_password.lock().unwrap() = password.map(|s| s.expose().to_owned());
            let gate = self.gate.lock().unwrap().take();
            if let Some((entered, release)) = gate {
                let _ = entered.send(());
                let _ = release.await;
            }
            Ok(self.result.lock().unwrap().clone())
        })
    }
}

#[derive(Default)]
pub struct MemProxyConsumer {
    pub fail: AtomicBool,
    pub applied: Mutex<Vec<(ProxyConfig, Option<String>)>>,
}

impl ProxyConsumer for MemProxyConsumer {
    fn apply<'a>(
        &'a self,
        config: &'a ProxyConfig,
        password: Option<&'a SecretText>,
    ) -> SettingsFuture<'a, ()> {
        Box::pin(async move {
            if self.fail.load(Ordering::Relaxed) {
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

pub struct MemUpdateFeed {
    pub result: Mutex<Result<UpdateCheckResult, DomainError>>,
}

impl Default for MemUpdateFeed {
    fn default() -> Self {
        Self {
            result: Mutex::new(Ok(UpdateCheckResult::UpToDate)),
        }
    }
}

impl UpdateFeed for MemUpdateFeed {
    fn check<'a>(&'a self, _: &'a str) -> SettingsFuture<'a, UpdateCheckResult> {
        Box::pin(async move { self.result.lock().unwrap().clone() })
    }
}

#[derive(Default)]
pub struct MemClock {
    pub now: AtomicI64,
}

impl SettingsClock for MemClock {
    fn now_ms(&self) -> i64 {
        self.now.load(Ordering::Relaxed)
    }
}
