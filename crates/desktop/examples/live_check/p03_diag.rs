// P03 raw-wire diagnostic mode (MYPIKPAK_LIVE=1 + MYPIKPAK_LIVE_P03D=1).
// It prints only status classes, bounded counts, presence booleans, and safe
// error codes; response text, IDs, names, URLs, and tokens never reach stdout.

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use mypikpak_desktop::platform::clock::SystemLocalOffset;
use mypikpak_domain::{session::AccountScope, time::CalendarDate, transfers::OperationId};
use mypikpak_provider_pikpak::{ApiHost, ApiRequest, ApiResponse, ApiTransport, PikPakDrive};
use serde_json::{Value, json};

use super::copy::{create_fixture, fixture_payload, random_nonce, status_class};
use super::upload::{CONTROL_TIMEOUT, build_live_upload, run_whole, trash_folder};

const FIXTURE_FILE_NAME: &str = "p03-diag-fixture.bin";

fn safe_error_code(body: &Value) -> &'static str {
    match body.get("error").and_then(Value::as_str) {
        None => "none",
        Some(code)
            if (1..=64).contains(&code.len())
                && code.bytes().all(|byte| {
                    byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_'
                }) =>
        {
            // The code is not static, but the caller emits it directly only after this check.
            // This branch is handled by `error_code` to retain the validated value.
            "valid"
        }
        Some(_) => "redacted",
    }
}

fn error_code(body: &Value) -> String {
    match safe_error_code(body) {
        "valid" => body
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("redacted")
            .to_owned(),
        label => label.to_owned(),
    }
}

fn files_count(response: &ApiResponse) -> String {
    if (200..300).contains(&response.status) {
        response
            .body
            .get("files")
            .and_then(Value::as_array)
            .map_or_else(|| "0".to_owned(), |files| files.len().to_string())
    } else {
        "-".to_owned()
    }
}

fn print_response(name: &str, response: &ApiResponse, extra: &str) {
    println!(
        "LIVE diag.{name}: status_class={} error_code={} files={}{}",
        status_class(response.status),
        error_code(&response.body),
        files_count(response),
        extra,
    );
}

fn print_transport_error(name: &str, extra: &str) {
    // ApiTransport currently exposes the unit `TransportError` variant only.
    println!("LIVE diag.{name}: status_class=transport error_code=TransportError files=-{extra}");
}

async fn send_raw<T: ApiTransport>(
    transport: &Arc<T>,
    name: &str,
    request: ApiRequest,
) -> Option<ApiResponse> {
    match tokio::time::timeout(CONTROL_TIMEOUT, transport.send(request)).await {
        Ok(Ok(response)) => Some(response),
        Ok(Err(_)) => {
            print_transport_error(name, "");
            None
        }
        Err(_) => {
            println!("LIVE diag.{name}: status_class=timeout error_code=Timeout files=-");
            None
        }
    }
}

fn raw_request(
    method: &str,
    path: &str,
    query: Vec<(String, String)>,
    body: Option<Value>,
) -> ApiRequest {
    ApiRequest {
        method: method.to_owned(),
        host: ApiHost::Drive,
        path: path.to_owned(),
        segments: vec![],
        query,
        headers: vec![],
        body,
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or(0)
}

fn merge_extra(body: &mut Value, extra: Value) {
    if let (Some(map), Some(items)) = (body.as_object_mut(), extra.as_object()) {
        for (key, value) in items {
            map.insert(key.clone(), value.clone());
        }
    }
}

async fn create_share<T: ApiTransport>(
    transport: &Arc<T>,
    name: &str,
    fixture: &str,
    extra: Value,
    shares: &mut Vec<String>,
) -> Option<String> {
    let mut body = json!({
        "file_ids": [fixture],
        "share_to": "publiclink",
        "pass_code_option": "NOT_REQUIRED",
    });
    merge_extra(&mut body, extra);
    let request = raw_request("POST", "/drive/v1/share", vec![], Some(body));
    let response = send_raw(transport, name, request).await?;
    let share_id = response
        .body
        .get("share_id")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
        .map(str::to_owned);
    println!(
        "LIVE diag.{name}: status_class={} error_code={} share_id_present={}",
        status_class(response.status),
        error_code(&response.body),
        share_id.is_some(),
    );
    if let Some(id) = &share_id {
        shares.push(id.clone());
    }
    share_id
}

async fn patch_share<T: ApiTransport>(
    transport: &Arc<T>,
    name: &str,
    share_id: &str,
    extra: Value,
) -> bool {
    let mut body = json!({ "share_id": share_id, "pass_code_option": "NOT_REQUIRED" });
    merge_extra(&mut body, extra);
    let request = raw_request("PATCH", "/drive/v1/share", vec![], Some(body));
    let Some(response) = send_raw(transport, name, request).await else {
        return false;
    };
    println!(
        "LIVE diag.{name}: status_class={} error_code={}",
        status_class(response.status),
        error_code(&response.body),
    );
    (200..300).contains(&response.status)
}

async fn readback_share<T: ApiTransport>(transport: &Arc<T>, name: &str, share_id: &str) {
    let request = raw_request(
        "GET",
        "/drive/v1/share/list",
        vec![
            ("limit".to_owned(), "100".to_owned()),
            ("thumbnail_size".to_owned(), "SIZE_SMALL".to_owned()),
        ],
        None,
    );
    let Some(response) = send_raw(transport, name, request).await else {
        return;
    };
    let row = response
        .body
        .get("data")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .find(|row| row.get("share_id").and_then(Value::as_str) == Some(share_id));
    let days_raw = match row.as_ref().and_then(|row| row.get("expiration_days")) {
        Some(Value::Number(n)) => n
            .as_i64()
            .map(|v| v.to_string())
            .unwrap_or_else(|| "none".to_owned()),
        Some(Value::String(s)) => s
            .trim()
            .parse::<i64>()
            .map(|v| v.to_string())
            .unwrap_or_else(|_| "none".to_owned()),
        _ => "none".to_owned(),
    };
    let expiration_at_present = row
        .as_ref()
        .and_then(|row| row.get("expiration_at"))
        .and_then(Value::as_str)
        .is_some_and(|s| !s.is_empty());
    println!(
        "LIVE diag.{name}.readback: days_raw={days_raw} expiration_at_present={expiration_at_present}"
    );
}

async fn cleanup<T: ApiTransport>(transport: &Arc<T>, shares: &[String]) -> bool {
    let mut ok = true;
    if !shares.is_empty() {
        let request = raw_request(
            "POST",
            "/drive/v1/share:batchDelete",
            vec![],
            Some(json!({ "ids": shares })),
        );
        match send_raw(transport, "cleanup.shares", request).await {
            Some(response) => {
                print_response("cleanup.shares", &response, "");
                ok &= (200..300).contains(&response.status);
            }
            None => ok = false,
        }
    }
    ok
}

pub(crate) async fn run_p03_diag<T: ApiTransport + 'static>(
    scope: &AccountScope,
    drive: &PikPakDrive<Arc<T>>,
    transport: Arc<T>,
) -> bool {
    let Some(nonce) = random_nonce() else {
        super::verdict("diag.fixtures", "FAIL (random-source)");
        return false;
    };
    let root_name = format!("p03_diag_{nonce:032x}");
    let Some(root) = create_fixture(drive, scope, None, &root_name, "diag.root.create").await
    else {
        return false;
    };

    let uploaded = match build_live_upload(Arc::clone(&transport), "live-p03d-h") {
        Some(upload) => {
            run_whole(
                &upload,
                scope,
                &root.id,
                &fixture_payload(nonce),
                FIXTURE_FILE_NAME.to_owned(),
                OperationId(format!("live-p03d-upload-{nonce:032x}")),
            )
            .await
        }
        None => None,
    };
    let mut shares = Vec::new();
    let mut probes_ok = uploaded.is_some();
    if let Some(receipt) = uploaded {
        let fixture = receipt.remote_entry_id.0;
        let seconds = now_ms().div_euclid(1_000);
        let utc_today = CalendarDate::from_local_unix_seconds(seconds, 0);
        let today = CalendarDate::from_local_unix_seconds(
            seconds,
            SystemLocalOffset.offset_secs(utc_today),
        );
        let end = |offset_days: i64| {
            let date = CalendarDate::from_epoch_days(today.to_epoch_days() + offset_days);
            date.format_end_of_day_ms(SystemLocalOffset.offset_secs(date))
        };

        // u0: integer expiration_days at create, then integer expiration_days via PATCH.
        if let Some(id) = create_share(
            &transport,
            "u0.create",
            &fixture,
            json!({ "expiration_days": 7 }),
            &mut shares,
        )
        .await
        {
            patch_share(
                &transport,
                "u0.patch",
                &id,
                json!({ "expiration_days": 14 }),
            )
            .await;
            readback_share(&transport, "u0", &id).await;
        } else {
            probes_ok = false;
        }

        // u1: custom expiration_at at create, integer expiration_days via PATCH.
        if let Some(id) = create_share(
            &transport,
            "u1.create",
            &fixture,
            json!({ "expiration_at": end(5) }),
            &mut shares,
        )
        .await
        {
            patch_share(
                &transport,
                "u1.patch",
                &id,
                json!({ "expiration_days": 14 }),
            )
            .await;
            readback_share(&transport, "u1", &id).await;
        } else {
            probes_ok = false;
        }

        // u2: same as u1 but expiration_days sent as a string number.
        if let Some(id) = create_share(
            &transport,
            "u2.create",
            &fixture,
            json!({ "expiration_at": end(5) }),
            &mut shares,
        )
        .await
        {
            patch_share(
                &transport,
                "u2.patch",
                &id,
                json!({ "expiration_days": "14" }),
            )
            .await;
            readback_share(&transport, "u2", &id).await;
        } else {
            probes_ok = false;
        }

        // u3: integer expiration_days plus an empty expiration_at in one PATCH.
        if let Some(id) = create_share(
            &transport,
            "u3.create",
            &fixture,
            json!({ "expiration_at": end(5) }),
            &mut shares,
        )
        .await
        {
            patch_share(
                &transport,
                "u3.patch",
                &id,
                json!({ "expiration_days": 14, "expiration_at": "" }),
            )
            .await;
            readback_share(&transport, "u3", &id).await;
        } else {
            probes_ok = false;
        }

        // u4: pure custom-to-custom move via a new expiration_at.
        if let Some(id) = create_share(
            &transport,
            "u4.create",
            &fixture,
            json!({ "expiration_at": end(5) }),
            &mut shares,
        )
        .await
        {
            patch_share(
                &transport,
                "u4.patch",
                &id,
                json!({ "expiration_at": end(14) }),
            )
            .await;
            readback_share(&transport, "u4", &id).await;
        } else {
            probes_ok = false;
        }

        // u5: custom expiration_at converted to Forever via expiration_days: -1.
        if let Some(id) = create_share(
            &transport,
            "u5.create",
            &fixture,
            json!({ "expiration_at": end(5) }),
            &mut shares,
        )
        .await
        {
            patch_share(
                &transport,
                "u5.patch",
                &id,
                json!({ "expiration_days": -1 }),
            )
            .await;
            readback_share(&transport, "u5", &id).await;
        } else {
            probes_ok = false;
        }
    } else {
        super::verdict("diag.probes", "BLOCKED (fixture-upload-failed)");
        probes_ok = false;
    }

    let cleanup_ok = cleanup(&transport, &shares).await;
    let trash_ok = trash_folder(drive, scope, &root.id, "diag.cleanup.trash").await;
    probes_ok && cleanup_ok && trash_ok
}
