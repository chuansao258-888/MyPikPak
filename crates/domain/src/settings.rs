use std::fmt;

use serde::{Deserialize, Serialize};
use specta::Type;

use crate::{session::AccountScope, transfers::PrivatePath};

/// Transient secret string (e.g. proxy password). Never implements `Serialize`
/// and always redacts itself in `Debug` (SEC-01).
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(transparent)]
pub struct SecretText(String);

impl SecretText {
    pub fn new(raw: impl Into<String>) -> Self {
        Self(raw.into())
    }

    pub fn expose(&self) -> &str {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl fmt::Debug for SecretText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[REDACTED]")
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum PreferenceScope {
    Device,
    Account(AccountScope),
}

impl PreferenceScope {
    pub fn scope_key(&self) -> String {
        match self {
            Self::Device => "device".to_owned(),
            Self::Account(scope) => format!("account:{scope}"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize, Serialize, Type)]
pub enum PreferenceKey {
    #[serde(rename = "desktop.launch_at_login")]
    DesktopLaunchAtLogin,
    #[serde(rename = "general.prevent_sleep")]
    GeneralPreventSleep,
    #[serde(rename = "general.clipboard_magnet")]
    GeneralClipboardMagnet,
    #[serde(rename = "desktop.magnet_protocol")]
    DesktopMagnetProtocol,
    #[serde(rename = "general.clipboard_share")]
    GeneralClipboardShare,
    #[serde(rename = "general.link_preview")]
    GeneralLinkPreview,
    #[serde(rename = "desktop.gpu_acceleration")]
    DesktopGpuAcceleration,
    #[serde(rename = "desktop.compat_rendering")]
    DesktopCompatRendering,
    #[serde(rename = "appearance.wallpaper")]
    AppearanceWallpaper,
    #[serde(rename = "appearance.blur")]
    AppearanceBlur,
    #[serde(rename = "appearance.brightness")]
    AppearanceBrightness,
    #[serde(rename = "appearance.transparency")]
    AppearanceTransparency,
    #[serde(rename = "appearance.sidebar_blur")]
    AppearanceSidebarBlur,
    #[serde(rename = "transfer.max_concurrent")]
    TransferMaxConcurrent,
    #[serde(rename = "transfer.max_concurrent_uploads")]
    TransferMaxConcurrentUploads,
    #[serde(rename = "transfer.global_rate_limit_kib")]
    TransferGlobalRateLimitKib,
    #[serde(rename = "download.default_directory")]
    DownloadDefaultDirectory,
    #[serde(rename = "transfer.ask_before_download")]
    TransferAskBeforeDownload,
    #[serde(rename = "notifications.task_completed")]
    NotificationsTaskCompleted,
    #[serde(rename = "notifications.task_failed")]
    NotificationsTaskFailed,
    #[serde(rename = "network.proxy")]
    NetworkProxy,
    /// CLI-R2: allow the command-line client. Off until the user turns it on.
    #[serde(rename = "cliEnabled")]
    CliEnabled,
    #[serde(rename = "history.view_mode")]
    HistoryViewMode,
    #[serde(rename = "history.filter")]
    HistoryFilter,
    #[serde(rename = "player.volume")]
    PlayerVolume,
    /// The language of the last AI subtitle start. Not a settings-page entry.
    #[serde(rename = "subtitleAiTarget")]
    SubtitleAiTarget,
}

impl PreferenceKey {
    // PlayerVolume is internal playback state, not an entry in the settings UI.
    pub const ALL: [Self; 24] = [
        Self::DesktopLaunchAtLogin,
        Self::GeneralPreventSleep,
        Self::GeneralClipboardMagnet,
        Self::DesktopMagnetProtocol,
        Self::GeneralClipboardShare,
        Self::GeneralLinkPreview,
        Self::DesktopGpuAcceleration,
        Self::DesktopCompatRendering,
        Self::AppearanceWallpaper,
        Self::AppearanceBlur,
        Self::AppearanceBrightness,
        Self::AppearanceTransparency,
        Self::AppearanceSidebarBlur,
        Self::TransferMaxConcurrent,
        Self::TransferMaxConcurrentUploads,
        Self::TransferGlobalRateLimitKib,
        Self::DownloadDefaultDirectory,
        Self::TransferAskBeforeDownload,
        Self::NotificationsTaskCompleted,
        Self::NotificationsTaskFailed,
        Self::NetworkProxy,
        Self::CliEnabled,
        Self::HistoryViewMode,
        Self::HistoryFilter,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::DesktopLaunchAtLogin => "desktop.launch_at_login",
            Self::GeneralPreventSleep => "general.prevent_sleep",
            Self::GeneralClipboardMagnet => "general.clipboard_magnet",
            Self::DesktopMagnetProtocol => "desktop.magnet_protocol",
            Self::GeneralClipboardShare => "general.clipboard_share",
            Self::GeneralLinkPreview => "general.link_preview",
            Self::DesktopGpuAcceleration => "desktop.gpu_acceleration",
            Self::DesktopCompatRendering => "desktop.compat_rendering",
            Self::AppearanceWallpaper => "appearance.wallpaper",
            Self::AppearanceBlur => "appearance.blur",
            Self::AppearanceBrightness => "appearance.brightness",
            Self::AppearanceTransparency => "appearance.transparency",
            Self::AppearanceSidebarBlur => "appearance.sidebar_blur",
            Self::TransferMaxConcurrent => "transfer.max_concurrent",
            Self::TransferMaxConcurrentUploads => "transfer.max_concurrent_uploads",
            Self::TransferGlobalRateLimitKib => "transfer.global_rate_limit_kib",
            Self::DownloadDefaultDirectory => "download.default_directory",
            Self::TransferAskBeforeDownload => "transfer.ask_before_download",
            Self::NotificationsTaskCompleted => "notifications.task_completed",
            Self::NotificationsTaskFailed => "notifications.task_failed",
            Self::NetworkProxy => "network.proxy",
            Self::CliEnabled => "cliEnabled",
            Self::HistoryViewMode => "history.view_mode",
            Self::HistoryFilter => "history.filter",
            Self::PlayerVolume => "player.volume",
            Self::SubtitleAiTarget => "subtitleAiTarget",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .chain([Self::PlayerVolume, Self::SubtitleAiTarget])
            .find(|key| key.as_str() == raw)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WallpaperSelection {
    Default,
    Builtin { id: String },
    Custom { token: String, display_name: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum ProxyMode {
    None,
    System,
    Custom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum ProxyProtocol {
    Http,
    Https,
    Socks5,
}

impl ProxyProtocol {
    pub fn scheme(self) -> &'static str {
        match self {
            Self::Http => "http",
            Self::Https => "https",
            Self::Socks5 => "socks5",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CustomProxyEndpoint {
    pub protocol: ProxyProtocol,
    pub host: String,
    pub port: u16,
    pub username: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ProxyConfig {
    pub mode: ProxyMode,
    pub custom: Option<CustomProxyEndpoint>,
}

impl ProxyConfig {
    pub fn system() -> Self {
        Self {
            mode: ProxyMode::System,
            custom: None,
        }
    }

    pub fn label(&self) -> String {
        match self.mode {
            ProxyMode::None => "none".to_owned(),
            ProxyMode::System => "system".to_owned(),
            ProxyMode::Custom => match &self.custom {
                Some(ep) => format!("{}://{}:{}", ep.protocol.scheme(), ep.host, ep.port),
                None => "custom".to_owned(),
            },
        }
    }
}

/// Proxy preference value. `password` is write-only, never serialized, and
/// redacted in `Debug`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxyValue {
    pub mode: ProxyMode,
    pub custom: Option<CustomProxyEndpoint>,
    #[serde(default, skip_serializing)]
    pub password: Option<SecretText>,
    #[serde(default)]
    pub clear_password: bool,
}

impl ProxyValue {
    pub fn from_config(config: ProxyConfig) -> Self {
        Self {
            mode: config.mode,
            custom: config.custom,
            password: None,
            clear_password: false,
        }
    }

    pub fn config(&self) -> ProxyConfig {
        ProxyConfig {
            mode: self.mode,
            custom: self.custom.clone(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DirectoryValue {
    pub grant_id: Option<String>,
    pub label: String,
}

/// Persisted directory preference inside SQLite; `PrivatePath` is redacted in
/// `Debug` and never leaves `core` except via `DirectoryGrantPort`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct StoredDirectory {
    pub path: PrivatePath,
    pub label: String,
}

impl Serialize for PrivatePath {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for PrivatePath {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer).map(PrivatePath)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum StoredPreferenceValue {
    Bool(bool),
    Int(i64),
    Text(String),
    Wallpaper(WallpaperSelection),
    Proxy(ProxyConfig),
    Directory(StoredDirectory),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum PreferenceValue {
    Bool(bool),
    Int(i64),
    Text(String),
    Wallpaper(WallpaperSelection),
    Proxy(ProxyValue),
    Directory(DirectoryValue),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum SettingsApplyStatus {
    Applied,
    SavedRequiresRestart,
    OsDenied,
    StorageFailed,
    RuntimeApplyFailed,
    ProxyTestFailed {
        #[serde(rename = "activeLabel")]
        active_label: String,
        code: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum LoginItemState {
    Enabled,
    Disabled,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoginItemOutcome {
    Applied,
    Denied,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum NotificationPermission {
    Granted,
    Denied,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotificationKind {
    TaskCompleted,
    TaskFailed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerminalSource {
    Download,
    Upload,
    Cloud,
    LibraryWrite { written: u32, failed: u32 },
    LibrarySubtitle { found: u32, none: u32, failed: u32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NotificationTopic {
    Upload,
    Download,
    Cloud,
    LibraryWrite,
    LibrarySubtitle,
    ShareSave,
    CloudAdd,
}

/// What one system notification says: numbers only, never a name or a path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotificationSummary {
    pub topic: NotificationTopic,
    pub done: u32,
    pub none: u32,
    pub failed: u32,
}

impl NotificationSummary {
    pub fn of(event: &TerminalEvent) -> Self {
        let (topic, done, none, failed) = match event.source {
            TerminalSource::Upload => (
                NotificationTopic::Upload,
                event.files_done,
                0,
                event.files_failed,
            ),
            TerminalSource::Download => (
                NotificationTopic::Download,
                event.files_done,
                0,
                event.files_failed,
            ),
            TerminalSource::Cloud => (
                NotificationTopic::Cloud,
                event.files_done,
                0,
                event.files_failed,
            ),
            TerminalSource::LibraryWrite { written, failed } => {
                (NotificationTopic::LibraryWrite, written, 0, failed)
            }
            TerminalSource::LibrarySubtitle {
                found,
                none,
                failed,
            } => (NotificationTopic::LibrarySubtitle, found, none, failed),
        };
        Self {
            topic,
            done,
            none,
            failed,
        }
    }

    pub fn merge(self, other: Self) -> Self {
        Self {
            topic: self.topic,
            done: self.done.saturating_add(other.done),
            none: self.none.saturating_add(other.none),
            failed: self.failed.saturating_add(other.failed),
        }
    }

    pub fn allowed(mut self, completed: bool, failed: bool) -> Option<Self> {
        if !completed {
            self.done = 0;
            self.none = 0;
        }
        if !failed {
            self.failed = 0;
        }
        (self.done != 0 || self.none != 0 || self.failed != 0).then_some(self)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerminalEvent {
    pub task_id: String,
    pub kind: NotificationKind,
    pub revision: u64,
    pub source: TerminalSource,
    pub files_done: u32,
    pub files_failed: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum UpdateCheckResult {
    UpToDate,
    Available {
        version: String,
        notes: Option<String>,
    },
    Unavailable,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProxyTestOutcome {
    Ok {
        label: String,
    },
    Failed {
        active_config_label: String,
        code: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClearCacheOutcome {
    pub cleared: bool,
    pub cache_bytes: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum SettingsCategory {
    Basic,
    Appearance,
    Transfer,
    Download,
    Notifications,
    Proxy,
    Playback,
    About,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingsReadonlySummary {
    pub version: String,
    pub build_channel: String,
    pub default_directory_label: String,
    pub notification_permission: NotificationPermission,
    pub login_item_state: LoginItemState,
    /// MAG-1e: `HKCU\Software\Classes\magnet` ownership, same shape as the
    /// login-item state (Enabled / Disabled / Unknown).
    pub magnet_protocol_state: LoginItemState,
    pub active_proxy_label: String,
    pub proxy_available: bool,
    pub proxy_has_password: bool,
    pub search_cache_bytes: Option<u64>,
    pub update_available: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingsEntry {
    pub key: PreferenceKey,
    pub value: PreferenceValue,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingsSnapshot {
    pub categories: Vec<SettingsCategory>,
    pub entries: Vec<SettingsEntry>,
    pub summary: SettingsReadonlySummary,
    pub recovered_keys: Vec<PreferenceKey>,
}
/// Languages offered for AI subtitle translation and their prompt names.
pub fn subtitle_ai_target_name(target: &str) -> Option<&'static str> {
    Some(match target {
        "zh" => "简体中文",
        "zh-Hant" => "繁體中文",
        "yue" => "粵語",
        "en" => "English",
        "ja" => "日本語",
        "ko" => "한국어",
        _ => return None,
    })
}
