#![allow(dead_code)]

use mypikpak_core::cloud::ports::{ArchiveListRequest, ExtractRequest};
use mypikpak_domain::{cloud::SecretPassword, transfers::OperationId};
use mypikpak_provider_pikpak::{ApiResponse, SecretText};
use serde_json::{Value, json};

pub const ARCHIVE_ID: &str = "zip-1";
pub const TOKEN: &str = "gtok+secret/one";
pub const PASSWORD: &str = "synthetic-unzip-pw";
pub const ROOT_PARAM: &str = "root-param-9";

/// ARC-B1 metadata answer with the chain parameters.
pub fn meta() -> ApiResponse {
    meta_with_token(TOKEN)
}

pub fn meta_with_token(token: &str) -> ApiResponse {
    ApiResponse {
        status: 200,
        body: json!({
            "id": ARCHIVE_ID,
            "kind": "drive#file",
            "name": "synthetic-archive.zip",
            "params": { "global_file_token": token, "global_file_root": ROOT_PARAM },
        }),
    }
}

/// ARC-B2 answer: the virtual root folder resolved from `filters.id.in`.
pub fn root_page() -> ApiResponse {
    ApiResponse {
        status: 200,
        body: json!({ "files": [folder("virt-root", "virtual")], "next_page_token": "" }),
    }
}

pub fn folder(id: &str, name: &str) -> Value {
    json!({ "id": id, "kind": "drive#folder", "name": name })
}

pub fn file(id: &str, name: &str, size: &str, modified: &str) -> Value {
    json!({
        "id": id, "kind": "drive#file", "name": name, "size": size,
        "modified_time": modified,
        "audit": { "status": "PASS", "title": "", "message": "" },
    })
}

pub fn page(rows: Vec<Value>, next: &str) -> ApiResponse {
    ApiResponse {
        status: 200,
        body: json!({ "files": rows, "next_page_token": next }),
    }
}

pub fn list_request(inner_path: &str, cursor: Option<&str>, password: bool) -> ArchiveListRequest {
    ArchiveListRequest {
        archive_file_id: ARCHIVE_ID.to_owned(),
        inner_path: inner_path.to_owned(),
        cursor: cursor.map(str::to_owned),
        password: password.then(|| SecretPassword::new(PASSWORD.to_owned())),
    }
}

pub fn extract_request(operation: &str, paths: &[&str], password: bool) -> ExtractRequest {
    ExtractRequest {
        operation: OperationId(operation.to_owned()),
        archive_file_id: ARCHIVE_ID.to_owned(),
        target_folder_id: "folder-7".to_owned(),
        selected_paths: paths.iter().map(|path| (*path).to_owned()).collect(),
        password: password.then(|| SecretPassword::new(PASSWORD.to_owned())),
    }
}

pub fn batch(task_id: &str) -> ApiResponse {
    ApiResponse {
        status: 200,
        body: json!({ "task_id": task_id }),
    }
}

pub fn task(status: u16, body: Value) -> ApiResponse {
    ApiResponse { status, body }
}

/// The token header the chain must always carry (PV-12: `SecretText`).
pub fn token_header(token: &str) -> Vec<(String, SecretText)> {
    vec![("x-global-file-token".to_owned(), SecretText::new(token))]
}

pub fn password_query(request: &mypikpak_provider_pikpak::ApiRequest) -> Option<&str> {
    request
        .query
        .iter()
        .find(|(key, _)| key == "unzip_password")
        .map(|(_, value)| value.as_str())
}

pub fn parent_id(request: &mypikpak_provider_pikpak::ApiRequest) -> Option<&str> {
    request
        .query
        .iter()
        .find(|(key, _)| key == "parent_id")
        .map(|(_, value)| value.as_str())
}
