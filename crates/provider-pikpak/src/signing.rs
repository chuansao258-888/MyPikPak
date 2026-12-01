use crate::identity::Identity;

/// Captcha init signature (AUTH-06 `meta.captcha_sign`): `"1."` plus an MD5
/// fold over the identity salts, seeded with the client identity tuple.
/// Ported from the P01 probe (golden-verified against the official signer).
pub fn captcha_sign(identity: &Identity, device_id: &str) -> String {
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

#[cfg(test)]
mod tests {
    use super::captcha_sign;
    use crate::identity::Identity;

    fn identity(salts: &[&str]) -> Identity {
        Identity {
            client_id: "cid".into(),
            client_version: "1.2.3".into(),
            package_name: "pkg".into(),
            shield_captcha_timestamp: "1700000000".into(),
            user_host: "user.example.invalid".into(),
            drive_host: "api-drive.example.invalid".into(),
            redirect_uri: "https://local.example.invalid/auth".into(),
            login_web_origin: None,
            login_web_client_id: None,
            captcha_salts: salts.iter().map(|s| (*s).to_string()).collect(),
        }
    }

    #[test]
    fn folds_md5_over_salts_from_identity_seed() {
        let single = identity(&["salt-1"]);
        let seed = format!(
            "{}{}{}{}{}",
            single.client_id,
            single.client_version,
            single.package_name,
            "device-42",
            single.shield_captcha_timestamp
        );
        let one = format!("{:x}", md5::compute(format!("{seed}salt-1")));
        assert_eq!(captcha_sign(&single, "device-42"), format!("1.{one}"));

        let chained = identity(&["salt-1", "salt-2"]);
        let two = format!("{:x}", md5::compute(format!("{one}salt-2")));
        assert_eq!(captcha_sign(&chained, "device-42"), format!("1.{two}"));
    }

    #[test]
    fn is_deterministic_and_device_sensitive() {
        let subject = identity(&["a", "b", "c"]);
        assert_eq!(captcha_sign(&subject, "dev"), captcha_sign(&subject, "dev"));
        assert_ne!(captcha_sign(&subject, "dev"), captcha_sign(&subject, "de"));
    }
}
