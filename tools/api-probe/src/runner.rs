use crate::{
    auth::{
        captcha::{self, CaptchaCache},
        tokens,
    },
    manifest,
    model::{
        EffectSummary, Error, Evidence, EvidenceRecord, Identity, Operation, Pagination, Result,
        Tokens, spans,
    },
    redact,
};
use mypikpak_provider_pikpak::{
    auth::captcha::{action as captcha_action, looks_like_captcha_error},
    auth::tokens::looks_like_unauthenticated,
    http_port::ReqwestHttpPort,
};
use reqwest::{Client, StatusCode};
use serde_json::{Map, Value};
use std::{
    collections::HashMap,
    fs,
    path::Path,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

struct Budget(u32);
impl Budget {
    fn take(&mut self) -> Result<()> {
        if self.0 == 0 {
            Err(Error("request budget exhausted".into()))
        } else {
            self.0 -= 1;
            Ok(())
        }
    }
}

trait ProbeTransport {
    async fn send(
        &self,
        method: &str,
        url: &str,
        body: Option<&Value>,
        access_token: &str,
        captcha_token: &str,
    ) -> Result<(StatusCode, String, Value)>;

    async fn init_captcha(
        &self,
        access_token: &str,
        action: &str,
        previous_token: &str,
    ) -> Result<(String, u64)>;

    async fn refresh_tokens(&self, previous: Tokens) -> Result<Tokens>;

    async fn send_range(&self, url: &str, range: &str) -> Result<(StatusCode, bool, usize)>;
}

struct LiveTransport {
    client: Client,
    identity: Identity,
    device: String,
    http: ReqwestHttpPort,
}

impl ProbeTransport for LiveTransport {
    async fn send(
        &self,
        method: &str,
        url: &str,
        body: Option<&Value>,
        access_token: &str,
        captcha_token: &str,
    ) -> Result<(StatusCode, String, Value)> {
        let mut request = match method {
            "POST" => self.client.post(url),
            "PATCH" => self.client.patch(url),
            "DELETE" => self.client.delete(url),
            _ => self.client.get(url),
        };
        if let Some(body) = body {
            request = request.json(body);
        }
        let response = request
            .bearer_auth(access_token)
            .header("x-device-id", &self.device)
            .header("x-client-id", &self.identity.client_id)
            .header("x-client-version", &self.identity.client_version)
            .header("x-captcha-token", captcha_token)
            .send()
            .await
            .map_err(|_| Error("network request failed".into()))?;
        let status = response.status();
        let raw = response
            .text()
            .await
            .map_err(|_| Error("response read failed".into()))?;
        let value = serde_json::from_str(&raw).unwrap_or(Value::Null);
        Ok((status, raw, value))
    }

    async fn init_captcha(
        &self,
        access_token: &str,
        action: &str,
        previous_token: &str,
    ) -> Result<(String, u64)> {
        captcha::init(
            &self.client,
            &self.identity,
            &self.device,
            access_token,
            action,
            previous_token,
        )
        .await
    }

    async fn refresh_tokens(&self, previous: Tokens) -> Result<Tokens> {
        tokens::refresh_and_save(&self.http, &self.identity, &self.device, &previous).await
    }

    async fn send_range(&self, url: &str, range: &str) -> Result<(StatusCode, bool, usize)> {
        let response = self
            .client
            .get(url)
            .header("Range", range)
            .send()
            .await
            .map_err(|_| Error("range request failed".into()))?;
        let status = response.status();
        let has_content_range = response.headers().contains_key("content-range");
        let bytes = response
            .bytes()
            .await
            .map_err(|_| Error("range body read failed".into()))?;
        Ok((status, has_content_range, bytes.len()))
    }
}

pub async fn run(path: &Path) -> Result<()> {
    let manifest = manifest::load(path)?;
    let timeout = manifest.budgets.request_timeout_seconds;
    let (identity, mut tokens, device, client) = tokens::session(timeout).await?;
    let http = ReqwestHttpPort::with_timeout(Duration::from_secs(timeout))
        .map_err(|_| Error("network client initialization failed".into()))?;
    let transport = LiveTransport {
        client,
        identity,
        device,
        http,
    };
    let mut budget = Budget(manifest.budgets.max_requests);
    let mut captcha_cache = CaptchaCache::new();
    let mut state = RunState::default();
    let mut result = Vec::new();
    let transport = &transport;
    let identity = &transport.identity;
    for operation in &manifest.operations {
        result.push(
            execute(
                operation,
                transport,
                base_host(identity, &operation.host),
                &mut tokens,
                &mut captcha_cache,
                &mut budget,
                &mut state,
                tokens::now(),
            )
            .await,
        );
    }
    let run_id = format!("p01-{}", now_millis());
    let evidence = Evidence {
        schema_version: 2,
        run_id: run_id.clone(),
        source_version: manifest.source_version,
        proof_level: "LIVE_OBSERVED",
        records: result,
    };
    let dir = Path::new("specs/providers/pikpak/evidence");
    fs::create_dir_all(dir)?;
    fs::write(
        dir.join(format!("{run_id}.json")),
        serde_json::to_vec_pretty(&evidence)?,
    )?;
    println!(
        "redacted evidence written for {} operations, {} of {} budgeted requests used",
        evidence.records.len(),
        manifest.budgets.max_requests - budget.0,
        manifest.budgets.max_requests
    );
    Ok(())
}

fn base_host<'a>(identity: &'a Identity, host: &str) -> &'a str {
    if host == "user" || host == "user-unauth" {
        &identity.user_host
    } else {
        &identity.drive_host
    }
}

/// Values handed from one row to the next (file ids, page tokens). They are account data, so they
/// live only for the duration of a run and never reach the evidence file.
#[derive(Default)]
struct RunState {
    values: HashMap<String, String>,
    pages: HashMap<(String, String), String>,
    last_ids: HashMap<String, Vec<String>>,
}

impl RunState {
    /// Replace every `{name}` placeholder, or `None` when a value is still missing. In a query
    /// string a substituted value is percent-encoded: page tokens and timestamps are opaque and
    /// can carry `+`, `/`, `=` or `:`, which the server would otherwise read as separators.
    fn resolve(&self, op: &Operation, text: &str, url_encode: bool) -> Option<String> {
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

    fn resolve_json(&self, op: &Operation, value: &Value) -> Option<Value> {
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

    fn capture(&mut self, op: &Operation, value: &Value) {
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

#[allow(clippy::too_many_arguments)] // The runner coordinates short-lived per-run transport, cache, and selection state.
async fn execute<T: ProbeTransport>(
    op: &Operation,
    transport: &T,
    host: &str,
    tokens: &mut Tokens,
    captcha_cache: &mut CaptchaCache,
    budget: &mut Budget,
    state: &mut RunState,
    now_secs: u64,
) -> EvidenceRecord {
    let missing = || {
        record(
            op,
            None,
            None,
            "NOT_AVAILABLE",
            None,
            Value::Null,
            None,
            None,
        )
    };
    let Some(path) = state.resolve(op, &op.path, false) else {
        return missing();
    };
    let Some(query) = op
        .query
        .as_ref()
        .map(|q| state.resolve(op, q, true))
        .unwrap_or_else(|| Some(String::new()))
    else {
        return missing();
    };
    let resolved_body = match op.body.as_ref() {
        Some(raw) => state.resolve_json(op, raw),
        None => None,
    };
    if op.body.is_some() && resolved_body.is_none() {
        return missing();
    }
    let body = if op.path == "/v1/auth/revoke" {
        Some(serde_json::json!({ "token": tokens.access_token }))
    } else {
        resolved_body
    };
    if op.host == "user-unauth" {
        if budget.take().is_err() {
            return record(op, None, None, "BLOCKED", None, Value::Null, None, None);
        }
        let url = format!("https://{host}{path}");
        return match transport
            .send(&op.method, &url, None, "invalid_p01_token", "")
            .await
        {
            Ok((status, _, value)) => record(
                op,
                None,
                None,
                if status == StatusCode::UNAUTHORIZED {
                    "CONFIRMED"
                } else {
                    "BLOCKED"
                },
                Some(status),
                value,
                None,
                Some(EffectSummary {
                    http_status: Some(status.as_u16()),
                    ..Default::default()
                }),
            ),
            Err(_) => record(op, None, None, "BLOCKED", None, Value::Null, None, None),
        };
    }
    if op.path == "/v1/auth/token" {
        if budget.take().is_err() {
            return record(op, None, None, "BLOCKED", None, Value::Null, None, None);
        }
        return match transport.refresh_tokens(tokens.clone()).await {
            Ok(refreshed) => {
                *tokens = refreshed;
                record(
                    op,
                    None,
                    None,
                    "CONFIRMED",
                    Some(StatusCode::OK),
                    Value::Null,
                    None,
                    Some(EffectSummary {
                        http_status: Some(200),
                        ..Default::default()
                    }),
                )
            }
            Err(error) => {
                eprintln!("{}: blocked: {}", op.id, error.0);
                record(op, None, None, "BLOCKED", None, Value::Null, None, None)
            }
        };
    }
    if op.host == "signed-url" {
        let Some(range) = op.range.as_deref() else {
            return missing();
        };
        if op.id.contains("concurrent") {
            if budget.take().is_err() || budget.take().is_err() {
                return record(op, None, None, "BLOCKED", None, Value::Null, None, None);
            }
            let (r1, r2) = tokio::join!(
                transport.send_range(&path, range),
                transport.send_range(&path, range)
            );
            return match (r1, r2) {
                (Ok((s1, cr1, b1)), Ok((s2, cr2, b2))) => {
                    let ok = (s1 == StatusCode::PARTIAL_CONTENT || s1.is_success())
                        && (s2 == StatusCode::PARTIAL_CONTENT || s2.is_success());
                    let effect = Some(EffectSummary {
                        http_status: Some(s2.as_u16()),
                        content_range_present: Some(cr1 && cr2),
                        bytes_received: Some(b1 + b2),
                        ..Default::default()
                    });
                    record(
                        op,
                        None,
                        None,
                        if ok { "CONFIRMED" } else { "BLOCKED" },
                        Some(s2),
                        Value::Null,
                        None,
                        effect,
                    )
                }
                _ => record(op, None, None, "BLOCKED", None, Value::Null, None, None),
            };
        }
        if budget.take().is_err() {
            return record(op, None, None, "BLOCKED", None, Value::Null, None, None);
        }
        return match transport.send_range(&path, range).await {
            Ok((status, has_content_range, bytes_len)) => {
                let effect = Some(EffectSummary {
                    http_status: Some(status.as_u16()),
                    content_range_present: Some(has_content_range),
                    bytes_received: Some(bytes_len),
                    ..Default::default()
                });
                let verdict = if status == StatusCode::PARTIAL_CONTENT || status.is_success() {
                    "CONFIRMED"
                } else {
                    "BLOCKED"
                };
                record(
                    op,
                    None,
                    None,
                    verdict,
                    Some(status),
                    Value::Null,
                    None,
                    effect,
                )
            }
            Err(error) => {
                eprintln!("{}: blocked: {}", op.id, error.0);
                record(op, None, None, "BLOCKED", None, Value::Null, None, None)
            }
        };
    }
    let url = if query.is_empty() {
        format!("https://{host}{path}")
    } else {
        format!("https://{host}{path}?{query}")
    };
    // The action is the URL actually being sent, so the captcha claim matches what the server
    // checks; the files-family collapse in `captcha_action` keeps one token covering every
    // listing, detail and batch row of the same shape.
    let action = captcha_action(&op.method, &path);
    match request_with_auth_and_captcha(
        transport,
        &op.method,
        &url,
        body.as_ref(),
        &action,
        tokens,
        captcha_cache,
        budget,
        now_secs,
    )
    .await
    {
        Ok((status, value)) => {
            state.capture(op, &value);
            let effect = if status.is_success() {
                compute_effect(op, &value, state)
            } else {
                None
            };
            let params = param_names(&query);
            let body_keys = body
                .as_ref()
                .and_then(Value::as_object)
                .map(|entries| {
                    let mut keys: Vec<String> = entries.keys().cloned().collect();
                    keys.sort();
                    keys
                })
                .unwrap_or_default();
            let pages = pagination(op, &value);
            record(
                op,
                Some(&params),
                Some(&body_keys),
                if status.is_success() {
                    "CONFIRMED"
                } else {
                    "BLOCKED"
                },
                Some(status),
                value,
                pages,
                effect,
            )
        }
        Err(error) => {
            // Tool-side failures carry only the tool's own generic message (never tokens or values).
            eprintln!("{}: blocked: {}", op.id, error.0);
            record(op, None, None, "BLOCKED", None, Value::Null, None, None)
        }
    }
}

fn param_names(query: &str) -> Vec<String> {
    let mut names: Vec<String> = query
        .split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| pair.split('=').next().unwrap_or_default().to_string())
        .collect();
    names.sort();
    names.dedup();
    names
}

async fn obtain_captcha<T: ProbeTransport>(
    transport: &T,
    action: &str,
    access_token: &str,
    captcha_cache: &mut CaptchaCache,
    budget: &mut Budget,
    now_secs: u64,
) -> Result<String> {
    if let Some(cached) = captcha_cache.get(action, now_secs) {
        return Ok(cached);
    }
    budget.take()?;
    let (token, expires_in) = transport.init_captcha(access_token, action, "").await?;
    captcha_cache.insert(action, token.clone(), expires_in, now_secs);
    Ok(token)
}

#[allow(clippy::too_many_arguments)] // Same short-lived per-run state the caller threads through `execute`.
async fn request_with_auth_and_captcha<T: ProbeTransport>(
    transport: &T,
    method: &str,
    url: &str,
    body: Option<&Value>,
    action: &str,
    tokens: &mut Tokens,
    captcha_cache: &mut CaptchaCache,
    budget: &mut Budget,
    now_secs: u64,
) -> Result<(StatusCode, Value)> {
    let mut refresh_budget: u8 = 1;
    let mut captcha_budget: u8 = 1;

    loop {
        let captcha_token = obtain_captcha(
            transport,
            action,
            &tokens.access_token,
            captcha_cache,
            budget,
            now_secs,
        )
        .await?;
        budget.take()?;
        let (status, _, value) = transport
            .send(method, url, body, &tokens.access_token, &captcha_token)
            .await?;

        if looks_like_unauthenticated(status.as_u16(), &value) && refresh_budget > 0 {
            refresh_budget -= 1;
            budget.take()?;
            *tokens = transport.refresh_tokens(tokens.clone()).await?;
            continue;
        }

        if !status.is_success() && captcha_budget > 0 && looks_like_captcha_error(&value) {
            captcha_budget -= 1;
            captcha_cache.invalidate(action);
            budget.take()?;
            let (new_token, expires_in) = transport
                .init_captcha(&tokens.access_token, action, "")
                .await?;
            captcha_cache.insert(action, new_token, expires_in, now_secs);
            continue;
        }

        return Ok((status, value));
    }
}

#[allow(clippy::too_many_arguments)] // Internal record builder assembling pre-computed redacted fields.
fn record(
    op: &Operation,
    query_params: Option<&Vec<String>>,
    body_keys: Option<&Vec<String>>,
    verdict: &'static str,
    status: Option<StatusCode>,
    value: Value,
    pagination: Option<Pagination>,
    effect: Option<EffectSummary>,
) -> EvidenceRecord {
    let (description, dropped) = redact::error_text(&value);
    if let Some(chars) = dropped {
        eprintln!("{}: error_description dropped ({chars} chars)", op.id);
    }
    let error = if value.get("error").is_some()
        || value.get("error_code").is_some()
        || description.is_some()
    {
        Some(crate::model::ProviderError {
            error: value
                .get("error")
                .and_then(Value::as_str)
                .map(str::to_string),
            error_code: value.get("error_code").and_then(Value::as_i64),
            error_description: description,
        })
    } else {
        None
    };
    EvidenceRecord {
        operation_id: op.id.clone(),
        source: op.source.clone(),
        verdict,
        http_status_class: status.map(|s| format!("{}xx", s.as_u16() / 100)),
        query_params: query_params.cloned().unwrap_or_default(),
        body_keys: body_keys.cloned().unwrap_or_default(),
        fields: redact::fields(&value),
        pagination,
        filter_honoured: op.filter_honoured.clone(),
        error,
        effect,
    }
}

fn compute_effect(op: &Operation, value: &Value, state: &mut RunState) -> Option<EffectSummary> {
    if let Some(collection) = &op.list
        && let Some(items) = value.get(collection).and_then(Value::as_array)
    {
        let ids: Vec<String> = items
            .iter()
            .enumerate()
            .map(|(idx, item)| {
                item.get("id")
                    .or_else(|| item.get("product"))
                    .or_else(|| item.get("name"))
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .unwrap_or_else(|| idx.to_string())
            })
            .collect();
        let (same_as_previous, reversed_from_previous, overlap_with_previous) = if let Some(prev) =
            state.last_ids.get(collection)
        {
            let overlap = ids.iter().filter(|id| prev.contains(id)).count();
            (
                Some(prev == &ids),
                Some(ids.len() > 1 && prev.len() == ids.len() && prev.iter().rev().eq(ids.iter())),
                Some(overlap),
            )
        } else {
            (None, None, None)
        };
        state.last_ids.insert(collection.clone(), ids);
        let mut summary = EffectSummary {
            item_count: Some(items.len()),
            same_as_previous,
            reversed_from_previous,
            overlap_with_previous,
            ..Default::default()
        };
        if collection == "files" {
            summary.trashed_true_count = Some(
                items
                    .iter()
                    .filter(|item| item.get("trashed").and_then(Value::as_bool) == Some(true))
                    .count(),
            );
            summary.trashed_false_count = Some(
                items
                    .iter()
                    .filter(|item| item.get("trashed").and_then(Value::as_bool) == Some(false))
                    .count(),
            );
            summary.audit_present_count = Some(
                items
                    .iter()
                    .filter(|item| item.get("audit").is_some())
                    .count(),
            );
        } else if collection == "tasks" {
            summary.file_ids_present_count = Some(
                items
                    .iter()
                    .filter(|item| item.get("file_ids").is_some())
                    .count(),
            );
        }
        return Some(summary);
    }
    if op.path.starts_with("/drive/v1/files/") && value.get("id").is_some() {
        return Some(EffectSummary {
            links_non_empty: Some(
                value
                    .get("links")
                    .and_then(Value::as_object)
                    .is_some_and(|m| !m.is_empty()),
            ),
            medias_non_empty: Some(
                value
                    .get("medias")
                    .and_then(Value::as_array)
                    .is_some_and(|a| !a.is_empty()),
            ),
            web_content_link_non_empty: Some(
                value
                    .get("web_content_link")
                    .and_then(Value::as_str)
                    .is_some_and(|s| !s.is_empty()),
            ),
            ..Default::default()
        });
    }
    None
}

fn pagination(op: &Operation, value: &Value) -> Option<Pagination> {
    op.list.as_ref().map(|collection| Pagination {
        collection_path: format!("$.{collection}[]"),
        next_page_token_present: value
            .get("next_page_token")
            .and_then(Value::as_str)
            .is_some_and(|token| !token.is_empty()),
    })
}

fn now_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
}

#[cfg(test)]
#[path = "runner_tests.rs"]
mod tests;
