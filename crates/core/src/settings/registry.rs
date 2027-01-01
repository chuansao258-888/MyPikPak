use mypikpak_domain::{
    error::DomainError,
    settings::{
        PreferenceKey, PreferenceScope, PreferenceValue, ProxyConfig, ProxyMode, SettingsCategory,
        WallpaperSelection,
    },
};

use super::ports::StoredPreferenceValue;

pub const PREFERENCE_VERSION: u32 = 1;
pub use crate::limits::MAX_RATE_LIMIT_KIB;
pub use crate::limits::MAX_VALUE_JSON_BYTES;
pub use crate::limits::{
    DEFAULT_MAX_CONCURRENT_DOWNLOADS, DEFAULT_MAX_CONCURRENT_TRANSFERS,
    DEFAULT_MAX_CONCURRENT_UPLOADS, MAX_CONCURRENT_DOWNLOADS, MAX_CONCURRENT_UPLOADS,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApplyKind {
    Immediate,
    OsBound,
    Restart,
    Proxy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeySpec {
    pub key: PreferenceKey,
    pub category: SettingsCategory,
    pub apply_kind: ApplyKind,
}

pub fn categories(proxy_available: bool) -> Vec<SettingsCategory> {
    let mut list = vec![
        SettingsCategory::Basic,
        SettingsCategory::Appearance,
        SettingsCategory::Transfer,
        SettingsCategory::Download,
        SettingsCategory::Notifications,
    ];
    if proxy_available {
        list.push(SettingsCategory::Proxy);
    }
    list.push(SettingsCategory::About);
    list
}

pub fn scope_for(_key: PreferenceKey) -> PreferenceScope {
    PreferenceScope::Device
}

pub fn apply_kind(key: PreferenceKey) -> ApplyKind {
    match key {
        PreferenceKey::DesktopLaunchAtLogin => ApplyKind::OsBound,
        PreferenceKey::DesktopMagnetProtocol => ApplyKind::OsBound,
        PreferenceKey::CliEnabled => ApplyKind::OsBound,
        PreferenceKey::DesktopGpuAcceleration | PreferenceKey::DesktopCompatRendering => {
            ApplyKind::Restart
        }
        PreferenceKey::NetworkProxy => ApplyKind::Proxy,
        PreferenceKey::GeneralPreventSleep
        | PreferenceKey::GeneralClipboardMagnet
        | PreferenceKey::GeneralClipboardShare
        | PreferenceKey::GeneralLinkPreview
        | PreferenceKey::AppearanceWallpaper
        | PreferenceKey::AppearanceBlur
        | PreferenceKey::AppearanceBrightness
        | PreferenceKey::AppearanceTransparency
        | PreferenceKey::AppearanceSidebarBlur
        | PreferenceKey::TransferMaxConcurrent
        | PreferenceKey::TransferMaxConcurrentUploads
        | PreferenceKey::TransferGlobalRateLimitKib
        | PreferenceKey::DownloadDefaultDirectory
        | PreferenceKey::TransferAskBeforeDownload
        | PreferenceKey::NotificationsTaskCompleted
        | PreferenceKey::NotificationsTaskFailed
        | PreferenceKey::HistoryViewMode
        | PreferenceKey::HistoryFilter
        | PreferenceKey::PlayerVolume
        | PreferenceKey::SubtitleAiTarget => ApplyKind::Immediate,
    }
}

pub fn default_stored(key: PreferenceKey) -> Option<StoredPreferenceValue> {
    match key {
        PreferenceKey::DesktopLaunchAtLogin => Some(StoredPreferenceValue::Bool(false)),
        // MAG-1e: taking over the browser `magnet:` handler is opt-in.
        PreferenceKey::DesktopMagnetProtocol => Some(StoredPreferenceValue::Bool(false)),
        // CLI-R2: the command line stays off until the user allows it.
        PreferenceKey::CliEnabled => Some(StoredPreferenceValue::Bool(false)),
        PreferenceKey::GeneralPreventSleep => Some(StoredPreferenceValue::Bool(true)),
        PreferenceKey::GeneralClipboardMagnet => Some(StoredPreferenceValue::Bool(true)),
        PreferenceKey::GeneralClipboardShare => Some(StoredPreferenceValue::Bool(true)),
        PreferenceKey::GeneralLinkPreview => Some(StoredPreferenceValue::Bool(true)),
        PreferenceKey::DesktopGpuAcceleration => Some(StoredPreferenceValue::Bool(true)),
        PreferenceKey::DesktopCompatRendering => Some(StoredPreferenceValue::Bool(false)),
        PreferenceKey::AppearanceWallpaper => Some(StoredPreferenceValue::Wallpaper(
            WallpaperSelection::Default,
        )),
        PreferenceKey::AppearanceBlur => Some(StoredPreferenceValue::Int(0)),
        PreferenceKey::AppearanceBrightness => Some(StoredPreferenceValue::Int(100)),
        PreferenceKey::AppearanceTransparency => Some(StoredPreferenceValue::Int(50)),
        // Keep the pre-R61 sidebar material unchanged until the user adjusts it.
        PreferenceKey::AppearanceSidebarBlur => Some(StoredPreferenceValue::Int(28)),
        PreferenceKey::TransferMaxConcurrent => {
            Some(StoredPreferenceValue::Int(DEFAULT_MAX_CONCURRENT_DOWNLOADS))
        }
        PreferenceKey::TransferMaxConcurrentUploads => {
            Some(StoredPreferenceValue::Int(DEFAULT_MAX_CONCURRENT_UPLOADS))
        }
        PreferenceKey::TransferGlobalRateLimitKib => Some(StoredPreferenceValue::Int(0)),
        PreferenceKey::DownloadDefaultDirectory => None,
        PreferenceKey::TransferAskBeforeDownload => Some(StoredPreferenceValue::Bool(true)),
        PreferenceKey::NotificationsTaskCompleted => Some(StoredPreferenceValue::Bool(true)),
        PreferenceKey::NotificationsTaskFailed => Some(StoredPreferenceValue::Bool(true)),
        PreferenceKey::NetworkProxy => Some(StoredPreferenceValue::Proxy(ProxyConfig::system())),
        PreferenceKey::HistoryViewMode => Some(StoredPreferenceValue::Text("list".to_owned())),
        PreferenceKey::HistoryFilter => Some(StoredPreferenceValue::Text("all".to_owned())),
        PreferenceKey::PlayerVolume => None,
        PreferenceKey::SubtitleAiTarget => Some(StoredPreferenceValue::Text("zh".to_owned())),
    }
}

pub fn validate_input(key: PreferenceKey, value: &PreferenceValue) -> Result<(), DomainError> {
    match (key, value) {
        (
            PreferenceKey::DesktopLaunchAtLogin
            | PreferenceKey::DesktopMagnetProtocol
            | PreferenceKey::CliEnabled
            | PreferenceKey::GeneralPreventSleep
            | PreferenceKey::GeneralClipboardMagnet
            | PreferenceKey::GeneralClipboardShare
            | PreferenceKey::GeneralLinkPreview
            | PreferenceKey::DesktopGpuAcceleration
            | PreferenceKey::DesktopCompatRendering
            | PreferenceKey::TransferAskBeforeDownload
            | PreferenceKey::NotificationsTaskCompleted
            | PreferenceKey::NotificationsTaskFailed,
            PreferenceValue::Bool(_),
        ) => Ok(()),
        (PreferenceKey::AppearanceBlur, PreferenceValue::Int(v)) if (0..=24).contains(v) => Ok(()),
        (PreferenceKey::AppearanceBrightness, PreferenceValue::Int(v))
            if (60..=120).contains(v) && (v - 60) % 5 == 0 =>
        {
            Ok(())
        }
        (PreferenceKey::AppearanceTransparency, PreferenceValue::Int(v))
            if (0..=100).contains(v) =>
        {
            Ok(())
        }
        (PreferenceKey::AppearanceSidebarBlur, PreferenceValue::Int(v)) if (0..=40).contains(v) => {
            Ok(())
        }
        (PreferenceKey::TransferMaxConcurrent, PreferenceValue::Int(v))
            if (1..=MAX_CONCURRENT_DOWNLOADS).contains(v) =>
        {
            Ok(())
        }
        (PreferenceKey::TransferMaxConcurrentUploads, PreferenceValue::Int(v))
            if (1..=MAX_CONCURRENT_UPLOADS).contains(v) =>
        {
            Ok(())
        }
        (PreferenceKey::TransferGlobalRateLimitKib, PreferenceValue::Int(v))
            if (0..=MAX_RATE_LIMIT_KIB).contains(v) =>
        {
            Ok(())
        }
        (PreferenceKey::AppearanceWallpaper, PreferenceValue::Wallpaper(sel)) => {
            validate_wallpaper(sel)
        }
        (PreferenceKey::DownloadDefaultDirectory, PreferenceValue::Directory(dir)) => {
            if dir
                .grant_id
                .as_deref()
                .is_some_and(|grant| !grant.trim().is_empty())
            {
                Ok(())
            } else {
                Err(DomainError::InvalidInput)
            }
        }
        (PreferenceKey::NetworkProxy, PreferenceValue::Proxy(proxy)) => {
            validate_proxy_config(&proxy.config())
        }
        (PreferenceKey::HistoryViewMode, PreferenceValue::Text(v))
            if matches!(v.as_str(), "list" | "grid") =>
        {
            Ok(())
        }
        (PreferenceKey::HistoryFilter, PreferenceValue::Text(v))
            if matches!(v.as_str(), "all" | "resumable" | "unavailable") =>
        {
            Ok(())
        }
        _ => Err(DomainError::InvalidInput),
    }
}

/// Languages the AI subtitles may translate into in this version.
pub fn is_subtitle_ai_target(target: &str) -> bool {
    mypikpak_domain::settings::subtitle_ai_target_name(target).is_some()
}

pub fn validate_stored(
    key: PreferenceKey,
    value: &StoredPreferenceValue,
) -> Result<(), DomainError> {
    match (key, value) {
        (PreferenceKey::PlayerVolume, StoredPreferenceValue::Text(_)) => Ok(()),
        (PreferenceKey::SubtitleAiTarget, StoredPreferenceValue::Text(value))
            if is_subtitle_ai_target(value) =>
        {
            Ok(())
        }
        (
            PreferenceKey::DesktopLaunchAtLogin
            | PreferenceKey::DesktopMagnetProtocol
            | PreferenceKey::CliEnabled
            | PreferenceKey::GeneralPreventSleep
            | PreferenceKey::GeneralClipboardMagnet
            | PreferenceKey::GeneralClipboardShare
            | PreferenceKey::GeneralLinkPreview
            | PreferenceKey::DesktopGpuAcceleration
            | PreferenceKey::DesktopCompatRendering
            | PreferenceKey::TransferAskBeforeDownload
            | PreferenceKey::NotificationsTaskCompleted
            | PreferenceKey::NotificationsTaskFailed,
            StoredPreferenceValue::Bool(_),
        ) => Ok(()),
        (PreferenceKey::AppearanceBlur, StoredPreferenceValue::Int(v)) if (0..=24).contains(v) => {
            Ok(())
        }
        (PreferenceKey::AppearanceBrightness, StoredPreferenceValue::Int(v))
            if (60..=120).contains(v) && (v - 60) % 5 == 0 =>
        {
            Ok(())
        }
        (PreferenceKey::AppearanceTransparency, StoredPreferenceValue::Int(v))
            if (0..=100).contains(v) =>
        {
            Ok(())
        }
        (PreferenceKey::AppearanceSidebarBlur, StoredPreferenceValue::Int(v))
            if (0..=40).contains(v) =>
        {
            Ok(())
        }
        (PreferenceKey::TransferMaxConcurrent, StoredPreferenceValue::Int(v))
            if (1..=MAX_CONCURRENT_DOWNLOADS).contains(v) =>
        {
            Ok(())
        }
        (PreferenceKey::TransferMaxConcurrentUploads, StoredPreferenceValue::Int(v))
            if (1..=MAX_CONCURRENT_UPLOADS).contains(v) =>
        {
            Ok(())
        }
        (PreferenceKey::TransferGlobalRateLimitKib, StoredPreferenceValue::Int(v))
            if (0..=MAX_RATE_LIMIT_KIB).contains(v) =>
        {
            Ok(())
        }
        (PreferenceKey::AppearanceWallpaper, StoredPreferenceValue::Wallpaper(sel)) => {
            validate_wallpaper(sel)
        }
        (PreferenceKey::DownloadDefaultDirectory, StoredPreferenceValue::Directory(dir)) => {
            if !dir.path.0.trim().is_empty() && !dir.label.trim().is_empty() {
                Ok(())
            } else {
                Err(DomainError::InvalidInput)
            }
        }
        (PreferenceKey::NetworkProxy, StoredPreferenceValue::Proxy(cfg)) => {
            validate_proxy_config(cfg)
        }
        (PreferenceKey::HistoryViewMode, StoredPreferenceValue::Text(v))
            if matches!(v.as_str(), "list" | "grid") =>
        {
            Ok(())
        }
        (PreferenceKey::HistoryFilter, StoredPreferenceValue::Text(v))
            if matches!(v.as_str(), "all" | "resumable" | "unavailable") =>
        {
            Ok(())
        }
        _ => Err(DomainError::InvalidInput),
    }
}

fn validate_wallpaper(selection: &WallpaperSelection) -> Result<(), DomainError> {
    match selection {
        WallpaperSelection::Default => Ok(()),
        WallpaperSelection::Builtin { id } => {
            if id.trim().is_empty() || id.contains("..") || id.contains('/') || id.contains('\\') {
                Err(DomainError::InvalidInput)
            } else {
                Ok(())
            }
        }
        WallpaperSelection::Custom {
            token,
            display_name,
        } => {
            if token.trim().is_empty()
                || display_name.trim().is_empty()
                || token.contains("..")
                || token.contains('/')
                || token.contains('\\')
            {
                Err(DomainError::InvalidInput)
            } else {
                Ok(())
            }
        }
    }
}

pub fn validate_proxy_config(config: &ProxyConfig) -> Result<(), DomainError> {
    match config.mode {
        ProxyMode::None | ProxyMode::System => {
            if config.custom.is_some() {
                return Err(DomainError::InvalidInput);
            }
            Ok(())
        }
        ProxyMode::Custom => {
            let Some(ep) = &config.custom else {
                return Err(DomainError::InvalidInput);
            };
            let host = ep.host.trim();
            if host.is_empty()
                || ep.port == 0
                || matches!(ep.protocol, mypikpak_domain::settings::ProxyProtocol::Https)
                || host.chars().any(|c| c.is_whitespace() || c.is_control())
            {
                return Err(DomainError::InvalidInput);
            }
            if let Some(username) = &ep.username
                && username.chars().any(char::is_control)
            {
                return Err(DomainError::InvalidInput);
            }
            Ok(())
        }
    }
}

pub fn encode_stored(value: &StoredPreferenceValue) -> Result<String, DomainError> {
    let json = serde_json::to_string(value).map_err(|_| DomainError::InvalidInput)?;
    if json.len() > MAX_VALUE_JSON_BYTES {
        return Err(DomainError::InvalidInput);
    }
    Ok(json)
}

pub fn decode_stored(key: PreferenceKey, json: &str) -> Option<StoredPreferenceValue> {
    let parsed: StoredPreferenceValue = serde_json::from_str(json).ok()?;
    validate_stored(key, &parsed).ok()?;
    Some(parsed)
}
