use serde_json::Value;

use mypikpak_domain::{account::AccountQuota, settings::SecretText};

use super::flex::number_opt;

pub struct AccountFields {
    pub phone: Option<SecretText>,
    pub email: Option<SecretText>,
    pub facebook_label: Option<String>,
}

pub fn account_fields(value: &Value) -> AccountFields {
    let email = value
        .get("email")
        .and_then(Value::as_str)
        .filter(|v| !v.is_empty())
        .map(SecretText::new);
    let facebook_label = value
        .get("providers")
        .and_then(Value::as_array)
        .filter(|providers| {
            providers.iter().any(|p| {
                p.get("name")
                    .and_then(Value::as_str)
                    .is_some_and(|v| v.eq_ignore_ascii_case("facebook"))
            })
        })
        .map(|_| "已绑定".to_owned());
    AccountFields {
        phone: None,
        email,
        facebook_label,
    }
}

pub fn space_quota(value: &Value) -> AccountQuota {
    let quota = value.get("quota").unwrap_or(&Value::Null);
    AccountQuota {
        space_used_bytes: quota.get("usage").and_then(number_value),
        space_total_bytes: quota.get("limit").and_then(number_value),
        ..AccountQuota::default()
    }
}

pub fn vip_tier(value: &Value) -> Option<String> {
    let items = value.get("data")?.get("vipItem")?.as_array()?;
    Some(
        if items.iter().any(|item| {
            item.get("status")
                .and_then(Value::as_str)
                .is_some_and(|status| status == "ok")
        }) {
            "Premium"
        } else {
            "Free"
        }
        .to_owned(),
    )
}

pub fn transfer_quota(value: &Value) -> (Option<u64>, Option<u64>) {
    let download = value
        .get("base")
        .and_then(|base| base.get("download"))
        .and_then(Value::as_object);
    (
        download
            .and_then(|item| item.get("assets"))
            .and_then(number_value),
        download
            .and_then(|item| item.get("total_assets"))
            .and_then(number_value),
    )
}

fn number_value(value: &Value) -> Option<u64> {
    number_opt(value).or_else(|| value.as_str().and_then(|v| v.parse().ok()))
}
