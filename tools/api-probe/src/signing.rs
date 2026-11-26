use crate::model::Identity;
pub fn captcha(identity: &Identity, device_id: &str) -> String {
    let mut value = format!(
        "{}{}{}{}{}",
        identity.client_id,
        identity.client_version,
        identity.package_name,
        device_id,
        identity.shield_captcha_timestamp
    );
    for salt in &identity.captcha_salts {
        value = format!("{:x}", md5::compute(format!("{value}{salt}")));
    }
    format!("1.{value}")
}
