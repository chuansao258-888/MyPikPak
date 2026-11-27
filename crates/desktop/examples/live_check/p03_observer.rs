// Sanitized wire-metadata observer for P03 live verification.

use std::sync::{Arc, Mutex};

use mypikpak_domain::time::parse_rfc3339_utc_ms;
use mypikpak_provider_pikpak::{
    ApiHost, ApiRequest, ApiResponse, ApiTransport, transport::TransportFuture,
};
use serde_json::Value;

use super::copy::status_class;

#[derive(Default)]
pub(super) struct ObservedWire {
    pub(super) share_create_statuses: Vec<&'static str>,
    pub(super) share_update_statuses: Vec<&'static str>,
    pub(super) share_revoke_statuses: Vec<&'static str>,
    pub(super) share_list_statuses: Vec<&'static str>,
    pub(super) share_list_rows: Vec<(String, Option<i64>, Option<String>)>,
    pub(super) cloud_create_status: Option<&'static str>,
    pub(super) cloud_create_has_params: Option<bool>,
    pub(super) recent_statuses: Vec<&'static str>,
    pub(super) recent_created_times: Vec<Option<String>>,
    pub(super) decompress_statuses: Vec<String>,
    pub(super) media_expiries: Vec<MediaExpiry>,
}

pub(super) struct MediaExpiry {
    pub(super) jwt_exp: Option<u64>,
    pub(super) expire_kind: &'static str,
    pub(super) expire_secs: Option<u64>,
}

/// Pass-through transport capturing only sanitized wire metadata in memory
/// so real provider calls can be verified without extra requests or leaking PII.
pub(super) struct Observer<T> {
    inner: Arc<T>,
    pub(super) observed: Arc<Mutex<ObservedWire>>,
}

impl<T: ApiTransport> Observer<T> {
    pub(super) fn new(inner: Arc<T>) -> Self {
        Self {
            inner,
            observed: Arc::new(Mutex::new(ObservedWire::default())),
        }
    }

    fn record_response(&self, req: &ApiRequest, resp: &ApiResponse) {
        if req.host != ApiHost::Drive {
            return;
        }
        let class = status_class(resp.status);
        let mut obs = self.observed.lock().unwrap();
        let has_q = |k: &str, v: &str| req.query.iter().any(|(qk, qv)| qk == k && qv == v);
        let segs = req.segments.len();
        if req.method == "POST" && req.path == "/drive/v1/share" && segs == 0 {
            obs.share_create_statuses.push(class);
        } else if req.method == "PATCH" && req.path == "/drive/v1/share" && segs == 0 {
            obs.share_update_statuses.push(class);
        } else if req.method == "POST" && req.path == "/drive/v1/share:batchDelete" && segs == 0 {
            obs.share_revoke_statuses.push(class);
        } else if req.method == "GET" && req.path == "/drive/v1/share/list" && segs == 0 {
            obs.share_list_statuses.push(class);
            for row in resp
                .body
                .get("data")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let Some(id) = row.get("share_id").and_then(Value::as_str) else {
                    continue;
                };
                let days = match row.get("expiration_days") {
                    Some(Value::Number(n)) => n.as_i64(),
                    Some(Value::String(s)) => s.trim().parse().ok(),
                    _ => None,
                };
                let exp = row
                    .get("expiration_at")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned);
                obs.share_list_rows.push((id.to_owned(), days, exp));
            }
        } else if req.method == "POST" && req.path == "/drive/v1/files" && segs == 0 {
            let is_url = req
                .body
                .as_ref()
                .and_then(|b| b.get("upload_type"))
                .and_then(Value::as_str)
                == Some("UPLOAD_TYPE_URL");
            if is_url {
                obs.cloud_create_status = Some(class);
                let has_params = req
                    .body
                    .as_ref()
                    .and_then(|b| b.get("params"))
                    .is_some_and(|p| p.get("with_thumbnail").is_some() && p.get("from").is_some());
                obs.cloud_create_has_params = Some(has_params);
            }
        } else if req.method == "GET"
            && req.path == "/drive/v1/files"
            && segs == 0
            && has_q("parent_id", "*")
        {
            obs.recent_statuses.push(class);
            for f in resp
                .body
                .get("files")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                obs.recent_created_times.push(
                    f.get("created_time")
                        .and_then(Value::as_str)
                        .map(str::to_owned),
                );
            }
        } else if req.method == "GET"
            && req.path == "/drive/v1/files"
            && segs == 1
            && has_q("usage", "ALL")
        {
            for media in resp
                .body
                .get("medias")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let link = media.get("link");
                let jwt = link
                    .and_then(|link| link.get("token"))
                    .and_then(Value::as_str)
                    .and_then(parse_jwt_exp_secs);
                let (expire_kind, expire_secs) = match link.and_then(|link| link.get("expire")) {
                    None => ("missing", None),
                    Some(Value::String(s)) => match parse_rfc3339_utc_ms(Some(s)) {
                        Some(ms) => ("string-rfc3339", u64::try_from(ms.div_euclid(1_000)).ok()),
                        None => ("string-other", None),
                    },
                    Some(Value::Number(n)) => ("number", n.as_u64()),
                    Some(_) => ("other", None),
                };
                obs.media_expiries.push(MediaExpiry {
                    jwt_exp: jwt,
                    expire_kind,
                    expire_secs,
                });
            }
        } else if req.method == "POST" && req.path == "/decompress/v1/list" && segs == 0 {
            // Pairs: [http class, sanitized body status] per request.
            obs.decompress_statuses.push(class.to_owned());
            obs.decompress_statuses
                .push(sanitize_decompress_status(resp.body.get("status")));
        }
    }
}

impl<T: ApiTransport> ApiTransport for Observer<T> {
    fn send<'a>(&'a self, request: ApiRequest) -> TransportFuture<'a> {
        let meta = ApiRequest {
            method: request.method.clone(),
            host: request.host,
            path: request.path.clone(),
            segments: request.segments.clone(),
            query: request.query.clone(),
            headers: vec![],
            body: request.body.clone(),
        };
        let fut = self.inner.send(request);
        Box::pin(async move {
            let result = fut.await;
            if let Ok(ref resp) = result {
                self.record_response(&meta, resp);
            }
            result
        })
    }
}

fn decode_b64url(input: &str) -> Option<Vec<u8>> {
    let (mut out, mut buf, mut bits) = (Vec::with_capacity(input.len() * 3 / 4), 0_u32, 0_u8);
    for byte in input.bytes() {
        let val = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'-' => 62,
            b'_' => 63,
            b'=' => continue,
            _ => return None,
        };
        buf = (buf << 6) | u32::from(val);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
            buf &= (1 << bits) - 1;
        }
    }
    Some(out)
}

fn parse_jwt_exp_secs(token: &str) -> Option<u64> {
    let mut parts = token.split('.');
    let (_, payload, _) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() {
        return None;
    }
    let doc: Value = serde_json::from_slice(&decode_b64url(payload)?).ok()?;
    doc.get("exp").and_then(|v| match v {
        Value::Number(n) => n.as_u64(),
        Value::String(s) => s.trim().parse::<u64>().ok(),
        _ => None,
    })
}

pub(super) fn days_class(days: Option<i64>) -> &'static str {
    match days {
        Some(7) => "7",
        Some(1) => "1",
        Some(14) => "14",
        Some(30) => "30",
        Some(-1) => "-1",
        Some(_) => "other",
        None => "missing",
    }
}

fn sanitize_decompress_status(raw: Option<&Value>) -> String {
    raw.and_then(Value::as_str)
        .filter(|s| {
            (1..=40).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_uppercase() || b == b'_')
        })
        .unwrap_or("redacted")
        .to_owned()
}
