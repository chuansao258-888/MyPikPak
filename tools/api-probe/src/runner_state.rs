use crate::{
    manifest,
    model::{Operation, spans},
};
use serde_json::{Map, Value};
use std::collections::HashMap;

/// Values handed from one row to the next (file ids, page tokens). They are account data, so they
/// live only for the duration of a run and never reach the evidence file.
#[derive(Default)]
pub(super) struct RunState {
    pub(super) values: HashMap<String, String>,
    pages: HashMap<(String, String), String>,
    pub(super) last_ids: HashMap<String, Vec<String>>,
}

impl RunState {
    /// Replace every `{name}` placeholder, or `None` when a value is still missing. In a query
    /// string a substituted value is percent-encoded: page tokens and timestamps are opaque and
    /// can carry `+`, `/`, `=` or `:`, which the server would otherwise read as separators.
    pub(super) fn resolve(&self, op: &Operation, text: &str, url_encode: bool) -> Option<String> {
        let mut out = String::new();
        let mut last = 0usize;
        for (start, end, name) in spans(text) {
            let value = if name == "pageToken" {
                self.pages.get(&(op.host.clone(), manifest::page_key(op)))
            } else {
                self.values.get(&name)
            }?;
            out.push_str(&text[last..start]);
            if url_encode {
                out.push_str(&encode_query_value(value));
            } else {
                out.push_str(value);
            }
            last = end;
        }
        out.push_str(&text[last..]);
        Some(out)
    }

    pub(super) fn resolve_json(&self, op: &Operation, value: &Value) -> Option<Value> {
        Some(match value {
            Value::String(text) => Value::String(self.resolve(op, text, false)?),
            Value::Array(items) => Value::Array(
                items
                    .iter()
                    .map(|i| self.resolve_json(op, i))
                    .collect::<Option<_>>()?,
            ),
            Value::Object(entries) => {
                let mut out = Map::new();
                for (key, item) in entries {
                    out.insert(key.clone(), self.resolve_json(op, item)?);
                }
                Value::Object(out)
            }
            other => other.clone(),
        })
    }

    pub(super) fn capture(&mut self, op: &Operation, value: &Value) {
        for name in &op.captures {
            let found = match name.as_str() {
                "fileId" => first_id(value, "files", |_| true),
                "nonFolderFileId" => first_id(value, "files", |f| {
                    f.get("kind").and_then(Value::as_str) == Some("drive#file")
                        && f.get("size")
                            .and_then(Value::as_str)
                            .and_then(|s| s.parse::<u64>().ok())
                            .is_some_and(|sz| sz > 0)
                }),
                "folderId" => first_id(value, "files", |f| {
                    f.get("kind").and_then(Value::as_str) == Some("drive#folder")
                }),
                "zipFileId" => first_id(value, "files", |f| {
                    f.get("name")
                        .and_then(Value::as_str)
                        .is_some_and(|n| n.to_ascii_lowercase().ends_with(".zip"))
                }),
                "taskId" => first_id(value, "tasks", |_| true),
                "shareId" => first_id(value, "shares", |_| true),
                "eventId" => first_id(value, "events", |_| true),
                "createdFolderId" => value
                    .pointer("/file/id")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                "createdSubId" => value
                    .pointer("/file/id")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                "createdShareId" => value
                    .get("share_id")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                "createdEventId" => value
                    .get("id")
                    .or_else(|| value.pointer("/event/id"))
                    .and_then(Value::as_str)
                    .map(str::to_string),
                "createdTaskId" => value
                    .pointer("/task/id")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                "passCodeToken" => value
                    .get("pass_code_token")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                "downloadUrl" => value
                    .get("web_content_link")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .or_else(|| {
                        value
                            .pointer("/links/application~1octet-stream/url")
                            .and_then(Value::as_str)
                            .filter(|s| !s.is_empty())
                    })
                    .map(str::to_string),
                "mediaUrl" => value
                    .pointer("/medias/0/link/url")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string),
                "syncTime" => value
                    .get("sync_time")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                "pageToken" => value
                    .get("next_page_token")
                    .and_then(Value::as_str)
                    .filter(|token| !token.is_empty())
                    .map(str::to_string),
                _ => None,
            };
            if let Some(value) = found {
                if name == "pageToken" {
                    self.pages
                        .insert((op.host.clone(), manifest::page_key(op)), value);
                } else {
                    // First row that finds it wins, so a later filtered listing cannot retarget
                    // a placeholder onto, say, a trashed file.
                    self.values.entry(name.clone()).or_insert(value);
                }
            }
        }
    }
}

fn first_id(value: &Value, collection: &str, pick: impl Fn(&Value) -> bool) -> Option<String> {
    value
        .get(collection)
        .and_then(Value::as_array)
        .and_then(|items| items.iter().find(|item| pick(item)))
        .and_then(|item| item.get("id"))
        .and_then(Value::as_str)
        .map(str::to_string)
}

fn encode_query_value(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.' | '~') {
            out.push(ch);
        } else {
            for byte in ch.to_string().as_bytes() {
                out.push_str(&format!("%{byte:02X}"));
            }
        }
    }
    out
}
