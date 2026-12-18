use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use mypikpak_core::session::{AuthRemote, CredentialStore};
use mypikpak_provider_pikpak::{
    ApiTransport, ContentTransport, HttpApiTransport, HttpContentTransport, ObjectStorage,
    OssHttpPort, OssObjectStorage, ReqwestOssHttpPort,
    auth::{
        CaptchaService, ChallengeSolver, ClockSec, LoginBrowser, PikPakAuth, RefreshContext,
        SystemClock, TokenHub,
    },
    http_port::{HttpPort, ReqwestHttpPort},
    identity::{Identity, web_config::ReqwestWebConfigSource},
};
use tauri::{AppHandle, Runtime};

use super::{
    auth_browser::TauriLoginBrowser, captcha_challenge::TauriChallengeSolver, pikpak::PikPakPorts,
};

/// Constructed only behind `MYPIKPAK_REAL_PORTS=1` (debug) — the production
/// switch happens after the P02 live acceptance.
pub struct RealPorts {
    pub ports: PikPakPorts,
    pub auth: Arc<PikPakAuth>,
    pub rule: mypikpak_provider_pikpak::transport::proxy::ProxyRule,
    pub planes: Arc<mypikpak_provider_pikpak::transport::planes::Planes>,
    pub drive_host: String,
    pub mpv_proxy_option:
        Arc<std::sync::RwLock<crate::platform::mpv::proxy_option::MpvProxyOption>>,
}

pub struct ReleasePorts {
    pub ports: PikPakPorts,
    pub rule: mypikpak_provider_pikpak::transport::proxy::ProxyRule,
    pub planes: Arc<mypikpak_provider_pikpak::transport::planes::Planes>,
    pub drive_host: String,
    pub mpv_proxy_option:
        Arc<std::sync::RwLock<crate::platform::mpv::proxy_option::MpvProxyOption>>,
}

#[derive(Debug)]
pub enum RealPortsError {
    HttpUnavailable,
}

impl std::fmt::Display for RealPortsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::HttpUnavailable => f.write_str("http client initialization failed"),
        }
    }
}

impl std::error::Error for RealPortsError {}

/// Pure assembly of the real provider graph over injected parts, so wiring
/// tests can build the same shapes with scripted ports. `challenge` is the
/// CAP-01 solver window; `None` keeps the headless (pre-AUTH-2) behavior of
/// failing interactive challenges as network errors.
#[allow(clippy::too_many_arguments)]
pub fn assemble_ports(
    http: Arc<dyn HttpPort>,
    identity: Arc<Identity>,
    device_id: String,
    credentials: Arc<dyn CredentialStore>,
    browser: Arc<dyn LoginBrowser>,
    content: Arc<dyn ContentTransport>,
    objects: Arc<dyn ObjectStorage>,
    challenge: Option<Arc<dyn ChallengeSolver>>,
) -> Result<RealPorts, RealPortsError> {
    let clock: Arc<dyn ClockSec> = Arc::new(SystemClock);
    let hub = Arc::new(TokenHub::new(
        RefreshContext {
            http: Arc::clone(&http),
            identity: Arc::clone(&identity),
            device_id: device_id.clone(),
        },
        Some(credentials),
        Arc::clone(&clock),
    ));
    let captcha = Arc::new(CaptchaService::new(
        Arc::clone(&http),
        Arc::clone(&identity),
        device_id.clone(),
        Arc::clone(&clock),
        challenge,
    ));
    let auth = Arc::new(PikPakAuth::new(
        Arc::clone(&http),
        Arc::clone(&identity),
        &device_id,
        Arc::clone(&hub),
        Arc::clone(&clock),
        browser,
        Arc::clone(&captcha),
    ));
    let api: Arc<dyn ApiTransport> = Arc::new(HttpApiTransport::new(
        http, &identity, device_id, hub, captcha,
    ));
    let auth_remote: Arc<dyn AuthRemote> = auth.clone();
    let revoke_auth = Arc::clone(&auth);
    let post_logout: super::state::PostLogoutHook = Arc::new(move || {
        let auth = Arc::clone(&revoke_auth);
        Box::pin(async move { auth.revoke_and_clear().await })
    });
    Ok(RealPorts {
        ports: PikPakPorts {
            auth: auth_remote,
            api,
            content,
            objects,
            post_logout: Some(post_logout),
        },
        auth,
        rule: mypikpak_provider_pikpak::transport::proxy::ProxyRule::System,
        planes: mypikpak_provider_pikpak::transport::planes::Planes::system()
            .map_err(|_| RealPortsError::HttpUnavailable)?,
        drive_host: String::new(),
        mpv_proxy_option: Arc::new(std::sync::RwLock::new(
            crate::platform::mpv::proxy_option::MpvProxyOption::default(),
        )),
    })
}

/// Stable pseudonymous device id (not account data): a plain file in the app
/// data directory, never in the credential store, never in Git.
fn device_id(data_dir: &Path) -> String {
    let file = device_file(data_dir);
    if let Ok(stored) = std::fs::read_to_string(&file) {
        let normalized = mypikpak_provider_pikpak::auth::normalize_device_id(stored.trim());
        if !normalized.is_empty() {
            return normalized;
        }
    }
    let value = match random_hex() {
        Some(value) => value,
        None => format!(
            "{:x}{:x}",
            std::process::id(),
            std::time::UNIX_EPOCH
                .elapsed()
                .map(|elapsed| elapsed.subsec_nanos())
                .unwrap_or_default()
        ),
    };
    let _ = std::fs::create_dir_all(data_dir);
    let _ = std::fs::write(&file, &value);
    value
}

fn device_file(data_dir: &Path) -> PathBuf {
    data_dir.join("device-id")
}

fn random_hex() -> Option<String> {
    let mut bytes = [0u8; 16];
    mypikpak_provider_pikpak::platform::random::fill(&mut bytes).ok()?;
    Some(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

pub fn real_ports<R: Runtime>(
    handle: &AppHandle<R>,
    data_dir: &Path,
    identity: Identity,
    config: mypikpak_domain::settings::ProxyConfig,
) -> Result<RealPorts, RealPortsError> {
    let drive_host = identity.drive_host.clone();
    let identity = Arc::new(identity);
    #[cfg(windows)]
    let secret_read =
        crate::platform::secrets::WindowsSecretStore::new().get_blocking("network.proxy.password");
    #[cfg(windows)]
    let password = match secret_read {
        Ok(password) => password,
        Err(_) => {
            crate::platform::diag::record("proxy_boot_secret", "read_failed", 0);
            None
        }
    };
    #[cfg(not(windows))]
    let password = None;
    let rule = mypikpak_provider_pikpak::transport::proxy::ProxyRule::from_config(
        &config,
        password.as_ref(),
    );
    let planes = mypikpak_provider_pikpak::transport::planes::Planes::new(&rule)
        .map_err(|_| RealPortsError::HttpUnavailable)?;
    let mpv_proxy_option = Arc::new(std::sync::RwLock::new(
        crate::platform::mpv::proxy_option::compute(&config, password.as_ref()),
    ));
    let http: Arc<dyn HttpPort> = Arc::new(ReqwestHttpPort::with_planes(planes.clone()));
    #[cfg(windows)]
    let credentials: Arc<dyn CredentialStore> = Arc::new(
        crate::platform::credentials::WindowsCredentialStore::new(data_dir.to_path_buf()),
    );
    #[cfg(not(windows))]
    let credentials: Arc<dyn CredentialStore> =
        Arc::new(crate::platform::credentials::FakeCredentialStore::default());
    let browser: Arc<dyn LoginBrowser> = Arc::new(TauriLoginBrowser::new(handle.clone()));
    let challenge: Arc<dyn ChallengeSolver> = Arc::new(TauriChallengeSolver::new(handle.clone()));
    let content: Arc<dyn ContentTransport> =
        Arc::new(HttpContentTransport::with_planes(planes.clone()));
    // PV-23: the real object plane is the Aliyun OSS V1 storage over its own
    // raw-byte port; it replaces the pre-real `UnavailableObjectStorage` stub.
    let oss_http: Arc<dyn OssHttpPort> = Arc::new(ReqwestOssHttpPort::with_planes(planes.clone()));
    let objects: Arc<dyn ObjectStorage> = Arc::new(OssObjectStorage::new(oss_http));
    let web_config = ReqwestWebConfigSource::with_planes(planes.clone());
    let real = assemble_ports(
        http,
        identity,
        device_id(data_dir),
        credentials,
        browser,
        content,
        objects,
        Some(challenge),
    )?;
    real.auth.set_web_config(Arc::new(web_config));
    Ok(RealPorts {
        ports: real.ports,
        auth: real.auth,
        rule,
        planes,
        drive_host,
        mpv_proxy_option,
    })
}

#[cfg_attr(debug_assertions, allow(dead_code))]
pub fn release_ports<R: Runtime>(
    handle: &AppHandle<R>,
    data_dir: &Path,
    config: mypikpak_domain::settings::ProxyConfig,
) -> Option<ReleasePorts> {
    let identity = super::identity_source::resolve_identity(data_dir).ok()?;
    real_ports(handle, data_dir, identity, config)
        .ok()
        .map(|real| ReleasePorts {
            ports: real.ports,
            rule: real.rule,
            planes: real.planes,
            drive_host: real.drive_host,
            mpv_proxy_option: real.mpv_proxy_option,
        })
}
