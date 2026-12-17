#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod common;

use common::{
    Fake, drive, drive_with_clock_and_offset, drive_with_offset, resp, share_ids, share_row,
};
use mypikpak_core::share::ShareRemote;
use mypikpak_domain::{
    drive::{EntryId, MutationOutcome},
    error::DomainError,
    session::AccountScope,
    share::{ShareExpiration, ShareId, SharePresetDays, ShareStatus},
    time::CalendarDate,
};
use mypikpak_provider_pikpak::TransportError;
use serde_json::json;

fn scope() -> AccountScope {
    "acct".into()
}

#[tokio::test]
async fn create_public_request_shape() {
    let fake = Fake::ok(vec![resp(
        200,
        json!({"share_id":"SH1","share_url":"https://mypikpak.com/s/SH1",
               "pass_code":"","share_text":"synthetic","share_error_files":[]}),
    )]);
    let (d, delays) = drive(fake.clone());
    let created = d
        .create(
            &scope(),
            &[EntryId("f1".into()), EntryId("f2".into())],
            &ShareExpiration::Preset {
                days: SharePresetDays::Seven,
            },
            false,
        )
        .await
        .unwrap();
    let requests = fake.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].path, "/drive/v1/share");
    assert!(requests[0].query.is_empty());
    assert_eq!(
        requests[0].body,
        Some(json!({"file_ids": ["f1", "f2"],
                    "share_to": "publiclink",
                    "pass_code_option": "NOT_REQUIRED",
                    "expiration_days": 7}))
    );
    assert_eq!(created.record.id, ShareId("SH1".into()));
    assert_eq!(created.record.status, ShareStatus::Active);
    assert_eq!(created.record.file_count, Some(2));
    assert_eq!(
        created.record.expiration_display_label.as_deref(),
        Some("7 天")
    );
    assert_eq!(created.share_url, "https://mypikpak.com/s/SH1");
    assert_eq!(created.passcode, None);
    assert!(delays.lock().unwrap().is_empty());
}

#[tokio::test]
async fn create_with_passcode_request_shape() {
    let fake = Fake::ok(vec![resp(
        200,
        json!({"share_id":"SH2","share_url":"https://mypikpak.com/s/SH2",
               "pass_code":"4821"}),
    )]);
    let (d, _delays) = drive(fake.clone());
    let created = d
        .create(
            &scope(),
            &[EntryId("f1".into())],
            &ShareExpiration::Forever,
            true,
        )
        .await
        .unwrap();
    let body = fake.requests()[0].body.clone().unwrap();
    assert_eq!(body["share_to"], json!("encryptedlink"));
    assert_eq!(body["pass_code_option"], json!("REQUIRED"));
    assert_eq!(created.passcode.as_deref(), Some("4821"));
}

#[tokio::test]
async fn create_forever_presets_and_custom_request_bodies() {
    let fake = Fake::ok(vec![
        resp(200, json!({"share_id":"S-A"})),
        resp(200, json!({"share_id":"S-B"})),
        resp(200, json!({"share_id":"S-C"})),
        resp(200, json!({"share_id":"S-D"})),
        resp(200, json!({"share_id":"S-E"})),
    ]);
    let (d, _delays) = drive_with_offset(fake.clone(), 8 * 3_600);
    for expiration in [
        ShareExpiration::Forever,
        ShareExpiration::Preset {
            days: SharePresetDays::Seven,
        },
        ShareExpiration::Preset {
            days: SharePresetDays::Fourteen,
        },
        ShareExpiration::Preset {
            days: SharePresetDays::Thirty,
        },
        ShareExpiration::Custom {
            date: CalendarDate::new(2026, 12, 1),
        },
    ] {
        d.create(&scope(), &[EntryId("f1".into())], &expiration, false)
            .await
            .unwrap();
    }
    let requests = fake.requests();
    assert_eq!(
        requests[0].body.as_ref().unwrap()["expiration_days"],
        json!(-1)
    );
    assert!(
        requests[0]
            .body
            .as_ref()
            .unwrap()
            .get("expiration_at")
            .is_none()
    );
    assert_eq!(
        requests[1].body.as_ref().unwrap()["expiration_days"],
        json!(7)
    );
    assert!(
        requests[1]
            .body
            .as_ref()
            .unwrap()
            .get("expiration_at")
            .is_none()
    );
    assert_eq!(
        requests[2].body.as_ref().unwrap()["expiration_days"],
        json!(14)
    );
    assert_eq!(
        requests[3].body.as_ref().unwrap()["expiration_days"],
        json!(30)
    );
    assert!(
        requests[4]
            .body
            .as_ref()
            .unwrap()
            .get("expiration_days")
            .is_none()
    );
    assert_eq!(
        requests[4].body.as_ref().unwrap()["expiration_at"],
        json!("2026-12-01T23:59:59.000+08:00")
    );
}

#[tokio::test]
async fn create_error_files_is_definite() {
    let fake = Fake::ok(vec![resp(
        200,
        json!({"share_error_files":[{"file_id":"f1","reason":"synthetic"}]}),
    )]);
    let (d, _delays) = drive(fake.clone());
    let error = d
        .create(
            &scope(),
            &[EntryId("f1".into())],
            &ShareExpiration::Forever,
            false,
        )
        .await
        .expect_err("rejected files with no share id are a definite failure");
    assert_ne!(error, DomainError::MutationUnknown);
    assert_eq!(error, DomainError::InvalidInput);
    assert_eq!(fake.count(), 1);
}

#[tokio::test]
async fn create_5xx_is_ambiguous_and_sent_once() {
    let fake = Fake::ok(vec![resp(503, json!({"error":"internal"}))]);
    let (d, delays) = drive(fake.clone());
    let error = d
        .create(
            &scope(),
            &[EntryId("f1".into())],
            &ShareExpiration::Forever,
            false,
        )
        .await
        .expect_err("PV-17: 5xx on a write is ambiguous");
    assert_eq!(error, DomainError::MutationUnknown);
    assert_eq!(fake.count(), 1);
    assert!(delays.lock().unwrap().is_empty());
}

#[tokio::test]
async fn create_2xx_without_share_id_is_unknown() {
    let fake = Fake::ok(vec![resp(
        200,
        json!({"share_url":"https://mypikpak.com/s/x"}),
    )]);
    let (d, _delays) = drive(fake.clone());
    let error = d
        .create(
            &scope(),
            &[EntryId("f1".into())],
            &ShareExpiration::Forever,
            false,
        )
        .await
        .expect_err("an accepted create without a share id is unknown");
    assert_eq!(error, DomainError::MutationUnknown);
}

#[tokio::test]
async fn update_then_reads_detail() {
    let mut row = share_row("SH9");
    row["share_url"] = json!("https://mypikpak.com/s/SH9");
    let fake = Fake::ok(vec![
        resp(
            200,
            json!({"data": {"share_id": "SH9", "share_status": "OK"}}),
        ),
        common::share_list_body(vec![share_row("SH8"), row.clone()], ""),
    ]);
    let (d, _delays) = drive_with_clock_and_offset(fake.clone(), 1_795_744_800, 8 * 3_600);
    let detail = d
        .update(
            &scope(),
            &ShareId("SH9".into()),
            &ShareExpiration::Preset {
                days: SharePresetDays::Fourteen,
            },
        )
        .await
        .unwrap();
    let requests = fake.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0].method, "PATCH");
    assert_eq!(requests[0].path, "/drive/v1/share");
    assert_eq!(
        requests[0].body,
        Some(json!({"share_id": "SH9",
                    "expiration_at": "2026-12-11T23:59:59.000+08:00"}))
    );
    assert_eq!(requests[1].method, "GET");
    assert_eq!(detail.record.id, ShareId("SH9".into()));
    assert_eq!(detail.share_url, "https://mypikpak.com/s/SH9");
    assert_eq!(detail.record.name, "share-SH9");
}

#[tokio::test]
async fn update_forever_sends_only_the_official_body() {
    let mut row = share_row("SH-P");
    row["pass_code"] = json!("4821");
    let fake = Fake::ok(vec![
        resp(200, json!({"data": {"share_id": "SH-P"}})),
        common::share_list_body(vec![row], ""),
    ]);
    let (d, _delays) = drive(fake.clone());
    d.update(&scope(), &ShareId("SH-P".into()), &ShareExpiration::Forever)
        .await
        .unwrap();
    let patch = &fake.requests()[0];
    assert_eq!(patch.method, "PATCH");
    assert_eq!(
        patch.body,
        Some(json!({"share_id": "SH-P", "expiration_at": "-1"}))
    );
}

#[tokio::test]
async fn update_missing_share_surfaces_from_patch() {
    let fake = Fake::ok(vec![resp(
        404,
        json!({"error":"file_not_found","error_code":5,"error_description":"gone"}),
    )]);
    let (d, _delays) = drive(fake.clone());
    let error = d
        .update(
            &scope(),
            &ShareId("ABSENT".into()),
            &ShareExpiration::Forever,
        )
        .await
        .expect_err("the patch response is definite");
    assert_eq!(error, DomainError::ShareNotFound);
    assert_eq!(fake.count(), 1);
    assert_eq!(fake.requests()[0].method, "PATCH");
}

#[tokio::test]
async fn update_read_failure_after_patch_is_unknown() {
    let fake = Fake::ok(vec![
        resp(200, json!({"data": {"share_id": "SH1"}})),
        resp(
            404,
            json!({"error":"file_not_found","error_code":5,"error_description":"gone"}),
        ),
    ]);
    let (d, _delays) = drive(fake.clone());
    let error = d
        .update(&scope(), &ShareId("SH1".into()), &ShareExpiration::Forever)
        .await
        .expect_err("a failed read-back after an accepted patch is never definite");
    assert_eq!(error, DomainError::MutationUnknown);
    assert_eq!(fake.count(), 2);
}

#[tokio::test]
async fn update_custom_date_sends_only_expiration_at_with_millis() {
    let mut row = share_row("SH-C");
    row["expiration_days"] = json!("1");
    row["expiration_at"] = json!("2026-12-02T23:59:59.000+08:00");
    let fake = Fake::ok(vec![
        resp(200, json!({"data": {"share_id": "SH-C"}})),
        common::share_list_body(vec![row], ""),
    ]);
    let (d, _delays) = drive_with_offset(fake.clone(), 8 * 3_600);
    let detail = d
        .update(
            &scope(),
            &ShareId("SH-C".into()),
            &ShareExpiration::Custom {
                date: CalendarDate::new(2026, 12, 2),
            },
        )
        .await
        .unwrap();
    let patch = &fake.requests()[0];
    assert_eq!(patch.method, "PATCH");
    assert!(
        patch
            .body
            .as_ref()
            .unwrap()
            .get("expiration_days")
            .is_none()
    );
    assert_eq!(
        patch.body,
        Some(json!({
            "share_id": "SH-C",
            "expiration_at": "2026-12-02T23:59:59.000+08:00"
        }))
    );
    assert_eq!(
        detail.record.expiration_display_label.as_deref(),
        Some("2026-12-02T23:59:59.000+08:00")
    );
}

#[tokio::test]
async fn update_uses_local_today_after_offset_rollover() {
    let fake = Fake::ok(vec![
        resp(200, json!({"data": {"share_id": "SH-R"}})),
        common::share_list_body(vec![share_row("SH-R")], ""),
    ]);
    let (d, _delays) = drive_with_clock_and_offset(fake.clone(), 1_795_809_600, 8 * 3_600);
    d.update(
        &scope(),
        &ShareId("SH-R".into()),
        &ShareExpiration::Preset {
            days: SharePresetDays::Seven,
        },
    )
    .await
    .unwrap();
    assert_eq!(
        fake.requests()[0].body,
        Some(json!({
            "share_id": "SH-R",
            "expiration_at": "2026-12-05T23:59:59.000+08:00"
        }))
    );
}

#[tokio::test]
async fn update_4xx_is_definite() {
    let fake = Fake::ok(vec![resp(
        400,
        json!({"error":"invalid_argument","error_code":3,"error_description":""}),
    )]);
    let (d, _delays) = drive(fake.clone());
    let error = d
        .update(
            &scope(),
            &ShareId("SH1".into()),
            &ShareExpiration::Preset {
                days: SharePresetDays::Thirty,
            },
        )
        .await
        .expect_err("PV-17: a 4xx write is definite");
    assert_eq!(error, DomainError::InvalidInput);
    assert_eq!(fake.count(), 1);
}

#[tokio::test]
async fn revoke_chunks_at_100_and_keeps_earlier_results() {
    let fake = Fake::ok(vec![
        resp(200, json!({})),
        resp(503, json!({"error":"internal"})),
    ]);
    let (d, _delays) = drive(fake.clone());
    let results = d.revoke(&scope(), &share_ids(150, "sh")).await.unwrap();
    let requests = fake.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0].path, "/drive/v1/share:batchDelete");
    assert_eq!(
        requests[0].body.as_ref().unwrap()["ids"]
            .as_array()
            .unwrap()
            .len(),
        100
    );
    assert_eq!(
        requests[1].body.as_ref().unwrap()["ids"]
            .as_array()
            .unwrap()
            .len(),
        50
    );
    assert_eq!(results.len(), 150);
    assert!(
        results[..100]
            .iter()
            .all(|item| item.outcome == MutationOutcome::Succeeded)
    );
    assert!(
        results[100..]
            .iter()
            .all(|item| item.outcome == MutationOutcome::Unknown)
    );
}

#[tokio::test]
async fn revoke_ambiguous_chunk_stops() {
    let fake = Fake::ok(vec![
        resp(200, json!({})),
        resp(500, json!({"error":"internal"})),
    ]);
    let (d, _delays) = drive(fake.clone());
    let results = d.revoke(&scope(), &share_ids(250, "sh")).await.unwrap();
    assert_eq!(fake.count(), 2);
    assert_eq!(results.len(), 250);
    assert!(
        results[..100]
            .iter()
            .all(|item| item.outcome == MutationOutcome::Succeeded)
    );
    assert!(results[100..200].iter().all(|item| {
        item.outcome == MutationOutcome::Unknown && item.code.as_deref() == Some("ambiguous")
    }));
    assert!(results[200..].iter().all(|item| {
        item.outcome == MutationOutcome::Failed && item.code.as_deref() == Some("not_sent")
    }));
}

#[tokio::test]
async fn create_transport_error_is_unknown_and_sent_once() {
    let fake = Fake::make(vec![Err(TransportError)]);
    let (d, _delays) = drive(fake.clone());
    let error = d
        .create(
            &scope(),
            &[EntryId("f1".into())],
            &ShareExpiration::Forever,
            false,
        )
        .await
        .expect_err("a lost write receipt is ambiguous");
    assert_eq!(error, DomainError::MutationUnknown);
    assert_eq!(fake.count(), 1);
}
