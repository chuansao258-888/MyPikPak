use std::{env, fs, path::PathBuf};

use mypikpak_domain::error::DomainError;
use serde::{Deserialize, Serialize};

/// Official client identity parameters (RD-09). Values live only in local
/// protected storage (`.local/`), never in Git, logs, evidence or Debug output.
#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Identity {
    pub client_id: String,
    pub client_version: String,
    pub package_name: String,
    pub shield_captcha_timestamp: String,
    pub user_host: String,
    pub drive_host: String,
    pub redirect_uri: String,
    pub captcha_salts: Vec<String>,
}

impl std::fmt::Debug for Identity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Identity([REDACTED])")
    }
}

impl Identity {
    pub fn from_value(value: serde_json::Value) -> Result<Self, DomainError> {
        let identity: Self =
            serde_json::from_value(value).map_err(|_| DomainError::StorageFailed)?;
        identity.validate()?;
        Ok(identity)
    }

    fn validate(&self) -> Result<(), DomainError> {
        if self.client_id.is_empty()
            || self.client_version.is_empty()
            || self.package_name.is_empty()
            || self.user_host.is_empty()
            || self.drive_host.is_empty()
            || self.redirect_uri.is_empty()
            || self.captcha_salts.is_empty()
            || self
                .captcha_salts
                .iter()
                .any(|salt| salt.is_empty() || salt.contains(','))
        {
            return Err(DomainError::StorageFailed);
        }
        Ok(())
    }
}

pub fn path() -> PathBuf {
    if let Some(value) = env::var_os("MYPIKPAK_IDENTITY") {
        return PathBuf::from(value);
    }
    // Walk up from the current directory (a dev runner may start anywhere
    // below the repo root) looking for the ignored local identity file.
    let mut dir = env::current_dir().unwrap_or_default();
    loop {
        let candidate = dir.join(".local").join("p01").join("identity.json");
        if candidate.is_file() {
            return candidate;
        }
        if !dir.pop() {
            break;
        }
    }
    PathBuf::from(".local/p01/identity.json")
}

pub fn load() -> Result<Identity, DomainError> {
    let bytes = fs::read(path()).map_err(|_| DomainError::StorageFailed)?;
    let value: serde_json::Value =
        serde_json::from_slice(&bytes).map_err(|_| DomainError::StorageFailed)?;
    Identity::from_value(value)
}

#[cfg(test)]
mod tests {
    use super::Identity;
    use mypikpak_domain::error::DomainError;
    use serde_json::json;

    fn complete() -> serde_json::Value {
        json!({
            "clientId": "synthetic-client",
            "clientVersion": "9.9.9",
            "packageName": "synthetic.pkg",
            "shieldCaptchaTimestamp": "0",
            "userHost": "user.example.invalid",
            "driveHost": "api-drive.example.invalid",
            "redirectUri": "https://local.example.invalid/auth",
            "captchaSalts": ["salt-a", "salt-b"]
        })
    }

    #[test]
    fn parses_camel_case_shape_and_redacts_debug() {
        let identity = Identity::from_value(complete()).unwrap();
        assert_eq!(identity.client_id, "synthetic-client");
        assert_eq!(format!("{identity:?}"), "Identity([REDACTED])");
    }

    #[test]
    fn rejects_incomplete_identity() {
        for drop in [
            "clientId",
            "clientVersion",
            "packageName",
            "userHost",
            "driveHost",
            "redirectUri",
            "captchaSalts",
        ] {
            let mut value = complete();
            value[drop] = json!("");
            assert_eq!(
                Identity::from_value(value).err(),
                Some(DomainError::StorageFailed),
                "{drop}"
            );
        }
        let mut empty_salts = complete();
        empty_salts["captchaSalts"] = json!([""]);
        assert_eq!(
            Identity::from_value(empty_salts).err(),
            Some(DomainError::StorageFailed)
        );
    }
}
