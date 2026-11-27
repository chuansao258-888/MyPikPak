use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The official-client identity tuple is owned by provider-pikpak (CA-2): the
/// probe shares it rather than carrying a second copy.
pub use mypikpak_provider_pikpak::identity::Identity;

pub type Result<T> = std::result::Result<T, Error>;
#[derive(Debug)]
pub struct Error(pub String);
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Error {}
impl From<std::io::Error> for Error {
    fn from(value: std::io::Error) -> Self {
        Self(value.to_string())
    }
}
impl From<serde_json::Error> for Error {
    fn from(value: serde_json::Error) -> Self {
        Self(value.to_string())
    }
}
/// CA-2 error adaptation at the probe boundary: a provider `DomainError` becomes
/// a probe CLI message; provider error types are never surfaced to the probe's
/// evidence or exit-status contract.
impl From<mypikpak_domain::error::DomainError> for Error {
    fn from(error: mypikpak_domain::error::DomainError) -> Self {
        use mypikpak_domain::error::DomainError as E;
        Self(match error {
            E::StorageFailed => "identity config unavailable or incomplete".to_string(),
            E::AuthExpired => "stored refresh token expired; run login again".to_string(),
            E::AuthDenied => "login was denied by the provider".to_string(),
            E::NetworkFailed => "provider network request failed".to_string(),
            E::LaunchFailed => "provider authorization could not be launched".to_string(),
            E::Cancelled => "login was cancelled".to_string(),
            _ => "provider error".to_string(),
        })
    }
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Tokens {
    pub access_token: String,
    pub refresh_token: String,
    pub access_expires_at: u64,
    pub refresh_expires_at: Option<u64>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub schema_version: u32,
    pub source_version: String,
    #[serde(default)]
    pub mode: Option<String>,
    pub budgets: Budgets,
    pub operations: Vec<Operation>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Budgets {
    pub max_requests: u32,
    pub request_timeout_seconds: u64,
    pub max_pages_per_list: u32,
}
#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Operation {
    pub id: String,
    pub method: String,
    /// Which configured host the path is relative to: `user` (auth service) or `drive` (api-drive).
    pub host: String,
    pub path: String,
    #[serde(default)]
    pub query: Option<String>,
    #[serde(default)]
    pub body: Option<Value>,
    /// Collection field the response pages over, e.g. `files`, `tasks`, `shares`, `events`.
    #[serde(default)]
    pub list: Option<String>,
    #[serde(default)]
    pub captures: Vec<String>,
    #[serde(default)]
    pub filter_honoured: Option<String>,
    #[serde(default)]
    pub range: Option<String>,
    pub source: String,
    pub read_only: bool,
}
/// Names a row may declare in `captures` and reference as `{name}` placeholders.
/// `pageToken` is scoped to the exact host+path+query it was captured from.
pub const CAPTURES: &[&str] = &[
    "fileId",
    "nonFolderFileId",
    "folderId",
    "zipFileId",
    "taskId",
    "shareId",
    "syncTime",
    "pageToken",
    "downloadUrl",
    "mediaUrl",
    "createdFolderId",
    "createdSubId",
    "createdShareId",
    "createdEventId",
    "createdTaskId",
    "passCodeToken",
    "eventId",
];

/// Every `{name}` placeholder in `text`, as byte spans (open, end-after-close) plus the name.
/// A JSON body nests its own braces, so a `{` only opens a placeholder when the next `}` comes
/// before any inner `{` and the text between them is a plain capture name.
pub fn spans(text: &str) -> Vec<(usize, usize, String)> {
    let mut found = Vec::new();
    let mut cursor = 0usize;
    while let Some(open) = text[cursor..].find('{') {
        let open_at = cursor + open;
        let body = &text[open_at + 1..];
        let Some(close) = body.find('}') else {
            break;
        };
        match body.find('{') {
            Some(nested) if nested < close => cursor = open_at + 1 + nested,
            _ => {
                let name = &body[..close];
                if !name.is_empty() && name.chars().all(|ch| ch.is_ascii_alphanumeric()) {
                    found.push((open_at, open_at + 1 + close + 1, name.to_string()));
                }
                cursor = open_at + 1 + close + 1;
            }
        }
    }
    found
}
/// Read-semantics POST endpoints (a query expressed as a POST body). Anything else mutating is rejected.
pub const READ_POST_PATHS: &[&str] = &["/drive/v1/share/status/files", "/decompress/v1/list"];
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Evidence {
    pub schema_version: u32,
    pub run_id: String,
    pub source_version: String,
    pub proof_level: &'static str,
    pub records: Vec<EvidenceRecord>,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EvidenceRecord {
    pub operation_id: String,
    pub source: String,
    pub verdict: &'static str,
    pub http_status_class: Option<String>,
    /// Query parameter names actually sent (names only; values can be opaque ids or tokens).
    pub query_params: Vec<String>,
    /// Top-level request body field names actually sent.
    pub body_keys: Vec<String>,
    pub fields: Vec<Field>,
    pub pagination: Option<Pagination>,
    pub filter_honoured: Option<String>,
    pub error: Option<ProviderError>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effect: Option<EffectSummary>,
}
#[derive(Serialize, Default, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct EffectSummary {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item_count: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub same_as_previous: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reversed_from_previous: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overlap_with_previous: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trashed_true_count: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trashed_false_count: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audit_present_count: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_ids_present_count: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub links_non_empty: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub medias_non_empty: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub web_content_link_non_empty: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub http_status: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content_range_present: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bytes_received: Option<usize>,
}
#[derive(Serialize)]
pub struct ProviderError {
    pub error: Option<String>,
    pub error_code: Option<i64>,
    /// Server-side reason text, kept only when it passes the credential-shaped guard in `redact`.
    pub error_description: Option<String>,
}
#[derive(Serialize, PartialEq, Eq, Debug)]
pub struct Field {
    pub path: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub present: bool,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Pagination {
    pub collection_path: String,
    pub next_page_token_present: bool,
}

#[cfg(test)]
mod tests {
    use super::spans;

    #[test]
    fn finds_placeholders_and_skips_nested_json_braces() {
        assert_eq!(
            spans("/files/{fileId}?u={usage}"),
            vec![(7, 15, "fileId".to_string()), (18, 25, "usage".to_string())]
        );
        // The body's own object braces are not placeholders; the token inside them is.
        assert_eq!(
            spans(r#"{"file_ids":["{fileId}"]}"#),
            vec![(14, 22, "fileId".to_string())]
        );
        assert!(spans("").is_empty());
        assert!(spans("filters=%7B%22phase%22%7D").is_empty());
        // Non-name braces (empty, punctuation) are left untouched.
        assert!(spans("a{}b{a-b}c").is_empty());
    }
}
