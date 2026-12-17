#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod common;

use common::p6::*;
use mypikpak_core::account::AccountRemote;
use mypikpak_domain::error::DomainError;
use mypikpak_provider_pikpak::{ApiHost, PikPakAccount};
use serde_json::json;

#[tokio::test]
async fn account_reads_each_endpoint_once_in_order() {
    let script = Script::new(account_steps());
    let summary = PikPakAccount::with_sleeper(script.clone(), ZeroSleeper)
        .get_summary(&"a".into())
        .await
        .unwrap();
    assert_eq!(summary.tier_label.as_deref(), Some("Premium"));
    assert_eq!(summary.facebook_label.as_deref(), Some("已绑定"));
    script.done();
}

#[tokio::test]
async fn account_maps_quota_strings_to_numbers() {
    let script = Script::new(account_steps());
    let quota = PikPakAccount::with_sleeper(script.clone(), ZeroSleeper)
        .get_summary(&"a".into())
        .await
        .unwrap()
        .quota
        .unwrap();
    assert_eq!(
        (quota.space_used_bytes, quota.space_total_bytes),
        (Some(12), Some(100))
    );
    script.done();
}

#[tokio::test]
async fn account_tier_from_vip_items() {
    let cases = [
        (
            json!({"data":{"vipItem":[{"type":"code","status":"ok"}]}}),
            Some("Premium"),
        ),
        (
            json!({"data":{"vipItem":[{"type":"bad","status":"expired"},{"type":"code","status":"ok"}]}}),
            Some("Premium"),
        ),
        (
            json!({"data":{"vipItem":[{"type":"code","status":"expired"}]}}),
            Some("Free"),
        ),
        (json!({"data":{"vipItem":[]}}), Some("Free")),
        (json!({"data":{}}), None),
        (json!({"data":{"vipItem":{}}}), None),
    ];
    for (vip, expected) in cases {
        let mut steps = account_steps();
        steps[2].body = vip;
        let script = Script::new(steps);
        let summary = PikPakAccount::with_sleeper(script.clone(), ZeroSleeper)
            .get_summary(&"a".into())
            .await
            .unwrap();
        assert_eq!(summary.tier_label.as_deref(), expected);
        assert!(!format!("{summary:?}").contains("code"));
        script.done();
    }
}

#[tokio::test]
async fn account_transfer_quota_from_quantity_list() {
    let script = Script::new(account_steps());
    let quota = PikPakAccount::with_sleeper(script.clone(), ZeroSleeper)
        .get_summary(&"a".into())
        .await
        .unwrap()
        .quota
        .unwrap();
    assert_eq!(
        (
            quota.transfer_quota_used_bytes,
            quota.transfer_quota_total_bytes
        ),
        (Some(17), Some(170))
    );
    script.done();
    let cases = [
        (json!({"base":{}}), (None, None)),
        (json!({"base":{"download":{}}}), (None, None)),
        (
            json!({"base":{"download":{"assets":"bad","total_assets":170}}}),
            (None, Some(170)),
        ),
        (json!({"base":{"download":[]}}), (None, None)),
    ];
    for (quantity, expected) in cases {
        let mut steps = account_steps();
        steps[3].body = quantity;
        let script = Script::new(steps);
        let quota = PikPakAccount::with_sleeper(script.clone(), ZeroSleeper)
            .get_summary(&"a".into())
            .await
            .unwrap()
            .quota
            .unwrap();
        assert_eq!(
            (
                quota.transfer_quota_used_bytes,
                quota.transfer_quota_total_bytes
            ),
            expected
        );
        script.done();
    }
}

#[tokio::test]
async fn account_partial_failure_keeps_other_fields() {
    for endpoint in 0..4 {
        let mut steps = account_steps();
        steps[endpoint].status = 500;
        let script = Script::new(repeat_failed(steps, endpoint));
        let summary = PikPakAccount::with_sleeper(script.clone(), ZeroSleeper)
            .get_summary(&"a".into())
            .await
            .unwrap();
        assert_eq!(summary.raw_email.is_some(), endpoint != 0);
        assert_eq!(
            summary
                .quota
                .as_ref()
                .and_then(|q| q.space_total_bytes)
                .is_some(),
            endpoint != 1
        );
        assert_eq!(summary.tier_label.is_some(), endpoint != 2);
        assert_eq!(
            summary
                .quota
                .as_ref()
                .and_then(|q| q.transfer_quota_total_bytes)
                .is_some(),
            endpoint != 3
        );
        script.done();
    }
}

#[tokio::test]
async fn account_auth_expired_stops_immediately() {
    for endpoint in 0..4 {
        let mut steps = account_steps();
        steps[endpoint].status = 401;
        steps.truncate(endpoint + 1);
        let script = Script::new(steps);
        assert_eq!(
            PikPakAccount::with_sleeper(script.clone(), ZeroSleeper)
                .get_summary(&"a".into())
                .await,
            Err(DomainError::AuthExpired)
        );
        assert_eq!(script.steps.lock().unwrap().len(), 0);
        for (index, (host, path)) in [
            (ApiHost::User, "/v1/user/me"),
            (ApiHost::Drive, "/drive/v1/about"),
            (ApiHost::Drive, "/vip/v1/vip/info"),
            (ApiHost::Drive, "/vip/v1/quantity/list"),
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(script.count(host, path), usize::from(index <= endpoint));
        }
        script.done();
    }
}

#[tokio::test]
async fn account_all_failures_return_an_error() {
    let mut steps = account_steps();
    for step in &mut steps {
        step.status = 500;
    }
    steps[0].status = 400;
    let script = Script::new(repeat_failed(repeat_failed(repeat_failed(steps, 1), 4), 7));
    assert_eq!(
        PikPakAccount::with_sleeper(script.clone(), ZeroSleeper)
            .get_summary(&"a".into())
            .await,
        Err(DomainError::NetworkFailed)
    );
    assert_eq!(script.steps.lock().unwrap().len(), 0);
    assert_eq!(script.count(ApiHost::User, "/v1/user/me"), 1);
    assert_eq!(script.count(ApiHost::Drive, "/drive/v1/about"), 3);
    assert_eq!(script.count(ApiHost::Drive, "/vip/v1/vip/info"), 3);
    assert_eq!(script.count(ApiHost::Drive, "/vip/v1/quantity/list"), 3);
    script.done();
}

#[tokio::test]
async fn account_unproven_fields_stay_none() {
    let script = Script::new(account_steps());
    let summary = PikPakAccount::with_sleeper(script.clone(), ZeroSleeper)
        .get_summary(&"a".into())
        .await
        .unwrap();
    assert_eq!(summary.password_set, None);
    assert_eq!(summary.raw_phone, None);
    assert!(
        summary.integrations.mcp.is_none()
            && summary.integrations.third_party.is_none()
            && summary.integrations.access_tokens.is_none()
    );
    script.done();
}

#[tokio::test]
async fn account_phone_and_email_are_secret_text() {
    let script = Script::new(account_steps());
    let summary = PikPakAccount::with_sleeper(script.clone(), ZeroSleeper)
        .get_summary(&"a".into())
        .await
        .unwrap();
    assert_eq!(
        summary.raw_email.as_ref().unwrap().expose(),
        "synthetic@example.test"
    );
    assert_eq!(summary.raw_phone, None);
    let debug = format!("{summary:?}");
    assert!(!debug.contains("synthetic@example.test") && !debug.contains("+10000000002"));
    script.done();
}

#[tokio::test]
async fn account_bad_shapes_do_not_fail_the_summary() {
    for endpoint in 0..4 {
        let mut steps = account_steps();
        steps[endpoint].body = match endpoint {
            0 => json!({"providers":{}}),
            1 => json!({"quota":[]}),
            2 => json!({"data":{"vipItem":true}}),
            _ => json!({"base":{"download":"bad"}}),
        };
        let script = Script::new(steps);
        let summary = PikPakAccount::with_sleeper(script.clone(), ZeroSleeper)
            .get_summary(&"a".into())
            .await
            .unwrap();
        assert_eq!(summary.raw_email.is_some(), endpoint != 0);
        assert_eq!(
            summary
                .quota
                .as_ref()
                .and_then(|q| q.space_total_bytes)
                .is_some(),
            endpoint != 1
        );
        assert_eq!(
            summary.tier_label,
            (endpoint != 2).then(|| "Premium".to_owned())
        );
        assert_eq!(
            summary
                .quota
                .as_ref()
                .and_then(|q| q.transfer_quota_total_bytes),
            (endpoint != 3).then_some(170)
        );
        script.done();
    }
}

#[tokio::test]
async fn account_retry_rule_is_the_read_rule() {
    let mut steps = account_steps();
    steps[0].status = 500;
    let script = Script::new(repeat_failed(steps, 0));
    assert!(
        PikPakAccount::with_sleeper(script.clone(), ZeroSleeper)
            .get_summary(&"a".into())
            .await
            .is_ok()
    );
    assert_eq!(script.steps.lock().unwrap().len(), 0);
    assert_eq!(script.count(ApiHost::User, "/v1/user/me"), 3);
    assert_eq!(script.count(ApiHost::Drive, "/drive/v1/about"), 1);
    assert_eq!(script.count(ApiHost::Drive, "/vip/v1/vip/info"), 1);
    assert_eq!(script.count(ApiHost::Drive, "/vip/v1/quantity/list"), 1);
    script.done();
    let mut steps = account_steps();
    steps[0].status = 400;
    let script = Script::new(steps);
    assert!(
        PikPakAccount::with_sleeper(script.clone(), ZeroSleeper)
            .get_summary(&"a".into())
            .await
            .is_ok()
    );
    assert_eq!(script.steps.lock().unwrap().len(), 0);
    assert_eq!(script.count(ApiHost::User, "/v1/user/me"), 1);
    assert_eq!(script.count(ApiHost::Drive, "/drive/v1/about"), 1);
    assert_eq!(script.count(ApiHost::Drive, "/vip/v1/vip/info"), 1);
    assert_eq!(script.count(ApiHost::Drive, "/vip/v1/quantity/list"), 1);
    script.done();
}
