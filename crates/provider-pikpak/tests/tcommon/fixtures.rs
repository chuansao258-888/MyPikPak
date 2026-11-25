#![allow(dead_code)]

use serde_json::{Value, json};

pub const OCTET_URL: &str = "https://cdn.example/p?token=OCTET-SECRET";
pub const WEB_URL: &str = "https://web.example/wc?sig=WEB-SIG";
pub const MEDIA_URL: &str = "https://media.example/m?sig=MEDIA-SECRET";

/// Synthetic DRV-04 `usage=ALL` file body (TRN-01 keys; every value is a
/// synthetic marker string, never real material).
pub fn drv04_file(mutation: impl FnOnce(&mut Value)) -> Value {
    let mut body = json!({
        "id": "f-1",
        "kind": "drive#file",
        "name": "a.bin",
        "size": "4096",
        "hash": "HASH-1",
        "modified_time": "2026-11-01T00:00:00Z",
        "params": {"gcid": "GCID-1"},
        "web_content_link": WEB_URL,
        "links": {
            "application/octet-stream": {
                "url": OCTET_URL,
                "token": "LINK-TOKEN",
                "expire": "2026-11-01T00:10:00Z",
                "type": "CLOUD",
                "fallbacks": [],
                "mirrors": []
            }
        },
        "medias": [
            {"media_id": "m1", "link": {"url": MEDIA_URL}}
        ]
    });
    mutation(&mut body);
    body
}

pub fn file_row(id: &str, name: &str) -> Value {
    json!({"id": id, "kind": "drive#file", "name": name, "size": "10", "phase": "PHASE_TYPE_COMPLETE"})
}

pub fn folder_body(id: &str, name: &str) -> Value {
    json!({"id": id, "kind": "drive#folder", "name": name, "phase": "PHASE_TYPE_COMPLETE"})
}

pub fn page_body(rows: Vec<Value>, next: &str) -> Value {
    json!({"files": rows, "next_page_token": next})
}

/// TRN-10 non-instant answer (WEB_OBSERVED shape).
pub fn probe_resumable_body(task_id: &str) -> Value {
    json!({
        "upload_type": "UPLOAD_TYPE_RESUMABLE",
        "resumable": {
            "kind": "drive#resumable",
            "provider": "PROVIDER_ALIYUN",
            "params": {
                "access_key_id": "AKID-SECRET",
                "access_key_secret": "SEC-KEY-SECRET",
                "security_token": "STS-TOKEN-SECRET",
                "expiration": "2026-11-01T01:00:00Z",
                "bucket": "bucket-1",
                "cname": "cn-node.mypikpak.com",
                "endpoint": "oss-cn-beijing.aliyuncs.com",
                "key": "upload_tmp/OBJECT-KEY-SECRET"
            }
        },
        "file": {"id": "entry-1", "kind": "drive#file", "name": "a.bin", "phase": "PHASE_TYPE_PENDING"},
        "task": {"id": task_id, "type": "upload", "phase": "PHASE_TYPE_PENDING"}
    })
}

pub fn probe_instant_body() -> Value {
    json!({
        "upload_type": "UPLOAD_TYPE_RESUMABLE",
        "file": {"id": "f-hit", "kind": "drive#file", "name": "a.bin", "phase": "PHASE_TYPE_COMPLETE"}
    })
}

pub fn upload_task_body(phase: &str, file_id: &str) -> Value {
    json!({"id": "task-1", "type": "upload", "phase": phase, "file_id": file_id, "progress": 50})
}

pub fn entry_body(id: &str, name: &str) -> Value {
    json!({"id": id, "kind": "drive#file", "name": name, "size": "3", "phase": "PHASE_TYPE_COMPLETE"})
}
