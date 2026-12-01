pub mod web_config;
use std::{
    env, fs,
    path::{Path, PathBuf},
};

use mypikpak_domain::error::DomainError;
use serde::{Deserialize, Serialize};

pub mod official;

/// Official client identity parameters. Values are never rendered through Debug.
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
    /// R11: official login-page web origin; `None` disables Apple/Facebook.
    #[serde(default)]
    pub login_web_origin: Option<String>,
    #[serde(default)]
    pub login_web_client_id: Option<String>,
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

    pub fn validate(&self) -> Result<(), DomainError> {
        if self.client_id.is_empty()
            || self.client_version.is_empty()
            || self.package_name.is_empty()
            || self.user_host.is_empty()
            || self.drive_host.is_empty()
            || self.redirect_uri.is_empty()
            || self
                .login_web_origin
                .as_deref()
                .is_some_and(|origin| origin.is_empty() || !origin.starts_with("https://"))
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
    parse(&fs::read(path()).map_err(|_| DomainError::StorageFailed)?)
}

pub fn p01_path() -> PathBuf {
    env::var_os("MYPIKPAK_P01_IDENTITY")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(".local/p01/identity.json"))
}

pub fn parse(bytes: &[u8]) -> Result<Identity, DomainError> {
    Identity::from_value(serde_json::from_slice(bytes).map_err(|_| DomainError::StorageFailed)?)
}

/// Legacy local bootstrap retained for the probe workflow; official bundles use `official::parse`.
pub fn extract(archive: &Path) -> Result<(), DomainError> {
    let api = if archive.join("auth-manager.js").is_file() {
        archive.to_path_buf()
    } else {
        archive.join("electron/services/api")
    };
    let secrets =
        fs::read_to_string(api.join("secrets.js")).map_err(|_| DomainError::StorageFailed)?;
    let endpoints = fs::read_to_string(api.join("endpoint-config.js"))
        .map_err(|_| DomainError::StorageFailed)?;
    let signer = fs::read_to_string(api.join("captcha-signer.js"))
        .map_err(|_| DomainError::StorageFailed)?;
    let identity = Identity {
        client_id: env_default(&secrets, "oAuthClientId")?,
        client_version: env_default(&secrets, "clientVersion")?,
        package_name: env_default(&secrets, "packageName")?,
        shield_captcha_timestamp: env_default(&secrets, "shieldCaptchaTimestamp")?,
        user_host: function_string(&endpoints, "userHost")?,
        drive_host: function_string(&endpoints, "driveHost")?,
        redirect_uri: env_default(&secrets, "oAuthRedirectUri")?,
        login_web_origin: None,
        login_web_client_id: None,
        captcha_salts: quoted_array(&signer, "SALTS")?,
    };
    let path = p01_path();
    fs::create_dir_all(path.parent().ok_or(DomainError::StorageFailed)?)
        .map_err(|_| DomainError::StorageFailed)?;
    fs::write(
        path,
        serde_json::to_vec_pretty(&identity).map_err(|_| DomainError::StorageFailed)?,
    )
    .map_err(|_| DomainError::StorageFailed)
}

fn env_default(source: &str, key: &str) -> Result<String, DomainError> {
    source
        .split_once(&format!("{key}: env("))
        .and_then(|(_, tail)| tail.split('\'').nth(3))
        .map(str::to_string)
        .filter(|value| !value.is_empty())
        .ok_or(DomainError::StorageFailed)
}
fn function_string(source: &str, key: &str) -> Result<String, DomainError> {
    source
        .split_once(&format!("function {key}() {{"))
        .and_then(|(_, tail)| tail.split('\'').nth(1))
        .map(str::to_string)
        .filter(|value| !value.is_empty())
        .ok_or(DomainError::StorageFailed)
}
fn quoted_array(source: &str, key: &str) -> Result<Vec<String>, DomainError> {
    let values: Vec<String> = source
        .split_once(&format!("const {key} = ["))
        .and_then(|(_, tail)| tail.split_once(']'))
        .map(|(body, _)| {
            body.split('\'')
                .skip(1)
                .step_by(2)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    (!values.is_empty())
        .then_some(values)
        .ok_or(DomainError::StorageFailed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn complete() -> serde_json::Value {
        json!({"clientId":"synthetic-client","clientVersion":"9.9.9","packageName":"synthetic.pkg","shieldCaptchaTimestamp":"0","userHost":"user.example.invalid","driveHost":"api-drive.example.invalid","redirectUri":"https://local.example.invalid/auth","loginWebOrigin":"https://web.example.invalid","captchaSalts":["salt-a"]})
    }
    #[test]
    fn parses_camel_case_shape_and_redacts_debug() {
        let identity = Identity::from_value(complete()).unwrap();
        assert_eq!(identity.client_id, "synthetic-client");
        assert_eq!(
            identity.login_web_origin.as_deref(),
            Some("https://web.example.invalid")
        );
        assert_eq!(format!("{identity:?}"), "Identity([REDACTED])");
    }
    #[test]
    fn web_origin_is_optional_and_validated() {
        let mut value = complete();
        value.as_object_mut().unwrap().remove("loginWebOrigin");
        assert_eq!(Identity::from_value(value).unwrap().login_web_origin, None);
        for bad in ["", "http://web.example.invalid"] {
            let mut value = complete();
            value["loginWebOrigin"] = json!(bad);
            assert!(Identity::from_value(value).is_err());
        }
    }
    #[test]
    fn rejects_incomplete_identity() {
        let mut value = complete();
        value["captchaSalts"] = json!([""]);
        assert!(matches!(
            Identity::from_value(value),
            Err(DomainError::StorageFailed)
        ));
    }
}
