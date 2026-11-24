use serde::{Deserialize, Serialize};
use specta::Type;
use specta_typescript::Number;

#[derive(Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WindowCloseRequestInput {
    #[specta(type = Number)]
    pub generation: u64,
}

#[derive(Debug, Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CloseRequestedEventDto {
    #[specta(type = Number)]
    pub generation: u64,
    #[specta(type = Number)]
    pub active_count: u64,
}
