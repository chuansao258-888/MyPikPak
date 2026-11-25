use serde::Deserialize;
use serde_json::Value;

use super::WireDecodeError;
use super::file::{FileWire, decode_entry};

#[derive(Clone, Debug, Deserialize)]
pub struct PageWire {
    #[serde(default)]
    pub files: Option<Vec<FileWire>>,
    #[serde(default)]
    pub next_page_token: Option<String>,
    #[serde(default)]
    pub sync_time: Option<String>,
}

pub fn decode_page(value: &Value) -> Result<PageWire, WireDecodeError> {
    serde_json::from_value(value.clone()).map_err(|_| WireDecodeError::Invalid)
}

pub fn next_token(page: &PageWire) -> Option<String> {
    page.next_page_token.clone().filter(|s| !s.is_empty())
}

pub fn decode_files(
    page: &PageWire,
) -> Result<Vec<mypikpak_domain::drive::DriveEntry>, WireDecodeError> {
    page.files
        .as_deref()
        .unwrap_or_default()
        .iter()
        .map(decode_entry)
        .collect()
}
