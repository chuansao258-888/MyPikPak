use serde::{Deserialize, Serialize};
use specta::Type;

#[derive(Clone, Copy, Debug, Deserialize, Type)]
#[serde(rename_all = "lowercase")]
pub enum DiagnosticsLogLevelDto {
    Debug,
    Info,
    Warn,
    Error,
}

#[derive(Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DiagnosticsLogUiInputDto {
    pub level: DiagnosticsLogLevelDto,
    pub source: String,
    pub message: String,
}

#[derive(Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DiagnosticsSetDebugInputDto {
    pub enabled: bool,
}

#[derive(Debug, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticsStatusDto {
    pub debug_enabled: bool,
    pub log_dir_label: String,
}

#[derive(Debug, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticsExportResultDto {
    pub folder_label: String,
}
