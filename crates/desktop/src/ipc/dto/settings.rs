use std::fmt;

use mypikpak_domain::settings::{
    ClearCacheOutcome, CustomProxyEndpoint, DirectoryValue, LoginItemState, NotificationPermission,
    PreferenceKey, PreferenceValue, ProxyMode, ProxyTestOutcome, ProxyValue, SecretText,
    SettingsCategory, SettingsReadonlySummary, SettingsSnapshot, WallpaperSelection,
};
use serde::{Deserialize, Serialize};
use specta::Type;
use specta_typescript::Number;

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SettingsSessionInputDto {
    pub expected_session_id: String,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SettingsWallpaperFromEntryInputDto {
    pub expected_session_id: String,
    pub entry_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ProxyValueDto {
    pub mode: ProxyMode,
    pub custom: Option<CustomProxyEndpoint>,
}

impl From<ProxyValue> for ProxyValueDto {
    fn from(value: ProxyValue) -> Self {
        Self {
            mode: value.mode,
            custom: value.custom,
        }
    }
}

/// Inbound-only proxy input; `password` is redacted in `Debug` and never
/// appears on any outbound DTO.
#[derive(Clone, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProxyInputDto {
    pub mode: ProxyMode,
    pub custom: Option<CustomProxyEndpoint>,
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default)]
    pub clear_password: bool,
}

impl fmt::Debug for ProxyInputDto {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProxyInputDto")
            .field("mode", &self.mode)
            .field("custom", &self.custom)
            .field("password", &self.password.as_ref().map(|_| "[REDACTED]"))
            .field("clear_password", &self.clear_password)
            .finish()
    }
}

impl From<ProxyInputDto> for ProxyValue {
    fn from(value: ProxyInputDto) -> Self {
        Self {
            mode: value.mode,
            custom: value.custom,
            password: value.password.map(SecretText::new),
            clear_password: value.clear_password,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WallpaperSelectionDto {
    Default,
    Builtin {
        id: String,
    },
    Custom {
        token: String,
        display_name: String,
        #[serde(rename = "previewUrl")]
        preview_url: String,
    },
}

impl From<WallpaperSelection> for WallpaperSelectionDto {
    fn from(value: WallpaperSelection) -> Self {
        match value {
            WallpaperSelection::Default => Self::Default,
            WallpaperSelection::Builtin { id } => Self::Builtin { id },
            WallpaperSelection::Custom {
                token,
                display_name,
            } => {
                let preview_url = crate::wiring::wallpaper_preview_url(&token);
                Self::Custom {
                    token,
                    display_name,
                    preview_url,
                }
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum PreferenceValueDto {
    Bool(bool),
    Int(#[specta(type = Number)] i64),
    Text(String),
    Wallpaper(WallpaperSelectionDto),
    Proxy(ProxyValueDto),
    Directory(DirectoryValue),
}

impl From<PreferenceValue> for PreferenceValueDto {
    fn from(value: PreferenceValue) -> Self {
        match value {
            PreferenceValue::Bool(v) => Self::Bool(v),
            PreferenceValue::Int(v) => Self::Int(v),
            PreferenceValue::Text(v) => Self::Text(v),
            PreferenceValue::Wallpaper(v) => Self::Wallpaper(v.into()),
            PreferenceValue::Proxy(v) => Self::Proxy(v.into()),
            PreferenceValue::Directory(v) => Self::Directory(v),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Type)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum PreferenceValueInputDto {
    Bool(bool),
    Int(#[specta(type = Number)] i64),
    Text(String),
    Wallpaper(WallpaperSelection),
    Proxy(ProxyInputDto),
    Directory(DirectoryValue),
}

impl From<PreferenceValueInputDto> for PreferenceValue {
    fn from(value: PreferenceValueInputDto) -> Self {
        match value {
            PreferenceValueInputDto::Bool(v) => Self::Bool(v),
            PreferenceValueInputDto::Int(v) => Self::Int(v),
            PreferenceValueInputDto::Text(v) => Self::Text(v),
            PreferenceValueInputDto::Wallpaper(v) => Self::Wallpaper(v),
            PreferenceValueInputDto::Proxy(v) => Self::Proxy(v.into()),
            PreferenceValueInputDto::Directory(v) => Self::Directory(v),
        }
    }
}

#[derive(Debug, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SettingsEntryDto {
    pub key: PreferenceKey,
    pub value: PreferenceValueDto,
}

#[derive(Debug, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SettingsReadonlySummaryDto {
    pub version: String,
    pub build_channel: String,
    pub default_directory_label: String,
    pub notification_permission: NotificationPermission,
    pub login_item_state: LoginItemState,
    /// MAG-1e: `desktop.magnet_protocol` OS ownership.
    pub magnet_protocol_state: LoginItemState,
    pub active_proxy_label: String,
    pub proxy_available: bool,
    pub proxy_has_password: bool,
    #[specta(type = Option<Number>)]
    pub search_cache_bytes: Option<u64>,
    pub update_available: bool,
}

impl From<SettingsReadonlySummary> for SettingsReadonlySummaryDto {
    fn from(value: SettingsReadonlySummary) -> Self {
        Self {
            version: value.version,
            build_channel: value.build_channel,
            default_directory_label: value.default_directory_label,
            notification_permission: value.notification_permission,
            login_item_state: value.login_item_state,
            magnet_protocol_state: value.magnet_protocol_state,
            active_proxy_label: value.active_proxy_label,
            proxy_available: value.proxy_available,
            proxy_has_password: value.proxy_has_password,
            search_cache_bytes: value.search_cache_bytes,
            update_available: value.update_available,
        }
    }
}

#[derive(Debug, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SettingsSnapshotDto {
    pub categories: Vec<SettingsCategory>,
    pub entries: Vec<SettingsEntryDto>,
    pub summary: SettingsReadonlySummaryDto,
    pub recovered_keys: Vec<PreferenceKey>,
}

impl From<SettingsSnapshot> for SettingsSnapshotDto {
    fn from(value: SettingsSnapshot) -> Self {
        Self {
            categories: value.categories,
            entries: value
                .entries
                .into_iter()
                .map(|entry| SettingsEntryDto {
                    key: entry.key,
                    value: entry.value.into(),
                })
                .collect(),
            summary: value.summary.into(),
            recovered_keys: value.recovered_keys,
        }
    }
}

#[derive(Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SettingsUpdateInputDto {
    pub expected_session_id: String,
    pub key: PreferenceKey,
    pub value: PreferenceValueInputDto,
}

#[derive(Debug, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PickWallpaperResultDto {
    pub cancelled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preview_url: Option<String>,
}

#[derive(Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SettingsTestProxyInputDto {
    pub expected_session_id: String,
    pub proxy: ProxyInputDto,
}

#[derive(Debug, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ProxyTestResultDto {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_config_label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
}

impl From<ProxyTestOutcome> for ProxyTestResultDto {
    fn from(value: ProxyTestOutcome) -> Self {
        match value {
            ProxyTestOutcome::Ok { label } => Self {
                ok: true,
                label: Some(label),
                active_config_label: None,
                code: None,
            },
            ProxyTestOutcome::Failed {
                active_config_label,
                code,
            } => Self {
                ok: false,
                label: None,
                active_config_label: Some(active_config_label),
                code: Some(code),
            },
        }
    }
}

#[derive(Debug, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ClearCacheResultDto {
    pub cleared: bool,
    #[specta(type = Number)]
    pub cache_bytes: u64,
}

impl From<ClearCacheOutcome> for ClearCacheResultDto {
    fn from(value: ClearCacheOutcome) -> Self {
        Self {
            cleared: value.cleared,
            cache_bytes: value.cache_bytes,
        }
    }
}

#[cfg(test)]
mod tests {
    use mypikpak_domain::settings::{
        LoginItemState, NotificationPermission, SettingsReadonlySummary,
    };

    use super::SettingsReadonlySummaryDto;

    #[test]
    fn settings_readonly_summary_dto_maps_none_search_cache_bytes_to_null() {
        let summary = SettingsReadonlySummary {
            version: "0.7.0".to_owned(),
            build_channel: "dev".to_owned(),
            default_directory_label: "下载".to_owned(),
            notification_permission: NotificationPermission::Unknown,
            login_item_state: LoginItemState::Unknown,
            magnet_protocol_state: LoginItemState::Unknown,
            active_proxy_label: String::new(),
            proxy_available: false,
            proxy_has_password: false,
            search_cache_bytes: None,
            update_available: false,
        };
        let dto = SettingsReadonlySummaryDto::from(summary);
        assert_eq!(dto.search_cache_bytes, None);
        let json = serde_json::to_value(&dto).unwrap();
        assert_eq!(json["searchCacheBytes"], serde_json::Value::Null);
    }
}
