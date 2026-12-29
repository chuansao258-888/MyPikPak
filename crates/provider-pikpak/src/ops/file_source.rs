//! Single entry point for reading one file's metadata JSON (LC-116).
//!
//! Own files go through DRV-04 (`/drive/v1/files/{id}`); shared files go
//! through SHR-13 (`/drive/v1/share/file_info`) and unwrap its `file_info`
//! object so callers decode both identically.

use mypikpak_domain::{drive::EntryId, error::DomainError, share::SharedRef};
use serde_json::Value;

use crate::ops::client::{Client, request};
use crate::ops::shared_files::SharedFiles;
use crate::transport::{ApiTransport, Sleeper};

pub(crate) async fn file_detail<T: ApiTransport, S: Sleeper>(
    client: &Client<T, S>,
    shares: &SharedFiles,
    entry: &EntryId,
    query: Vec<(String, String)>,
) -> Result<Value, DomainError> {
    let Some(shared) = SharedRef::parse(entry) else {
        let mut req = request("GET", "/drive/v1/files", query, None);
        req.push_segment(&entry.0);
        return Ok(client.read(req).await?.body);
    };
    let target = shares
        .lookup(&shared.handle)
        .ok_or(DomainError::ShareNotFound)?;
    let req = request(
        "GET",
        "/drive/v1/share/file_info",
        vec![
            ("share_id".to_owned(), target.share_id),
            ("file_id".to_owned(), shared.file_id),
            ("pass_code_token".to_owned(), target.pass_code_token),
        ],
        None,
    );
    let body = client.read(req).await?.body;
    match body.get("file_info") {
        Some(Value::Object(_)) => Ok(body["file_info"].clone()),
        _ => Err(DomainError::DriveInvalidResponse),
    }
}
