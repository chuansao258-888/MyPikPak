use std::{
    env, fs,
    path::{Path, PathBuf},
};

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

/// The P01 probe reads/writes its identity under `MYPIKPAK_P01_IDENTITY`, falling
/// back to the fixed repo-relative path. This is the probe-side location the
/// `init-identity` bootstrap writes to and `run`/`login`/`whoami` read from.
pub fn p01_path() -> PathBuf {
    env::var_os("MYPIKPAK_P01_IDENTITY")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(".local/p01/identity.json"))
}

/// Parse and validate identity JSON (camelCase) from raw bytes.
pub fn parse(bytes: &[u8]) -> Result<Identity, DomainError> {
    let value: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|_| DomainError::StorageFailed)?;
    Identity::from_value(value)
}

/// Bootstrap the identity config from a legacy Electron source archive, writing
/// it to `p01_path()`. Metadata values are read from the JS but never printed.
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
        captcha_salts: quoted_array(&signer, "SALTS")?,
    };
    let path = p01_path();
    let parent = path.parent().ok_or(DomainError::StorageFailed)?;
    fs::create_dir_all(parent).map_err(|_| DomainError::StorageFailed)?;
    let bytes = serde_json::to_vec_pretty(&identity).map_err(|_| DomainError::StorageFailed)?;
    fs::write(&path, bytes).map_err(|_| DomainError::StorageFailed)?;
    Ok(())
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
    let values = source
        .split_once(&format!("const {key} = ["))
        // The legacy JS omits semicolons, so the array ends at the first `]`.
        .and_then(|(_, tail)| tail.split_once(']'))
        .map(|(body, _)| {
            body.split('\'')
                .skip(1)
                .step_by(2)
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    if values.is_empty() {
        Err(DomainError::StorageFailed)
    } else {
        Ok(values)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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

    #[test]
    fn quoted_array_handles_arrays_without_semicolons() {
        let multi = "const SALTS = [
  'a1',
  'b2',
]

function f() {}";
        assert_eq!(quoted_array(multi, "SALTS").unwrap(), vec!["a1", "b2"]);
        let single = "const SALTS = ['x', 'y'];";
        assert_eq!(quoted_array(single, "SALTS").unwrap(), vec!["x", "y"]);
        assert!(quoted_array("const OTHER = ['z']", "SALTS").is_err());
    }

    #[test]
    fn extracts_synthetic_defaults() {
        assert_eq!(env_default("x: env('A', 'value')", "x").unwrap(), "value");
        assert_eq!(
            function_string("function h() { return 'host' }", "h").unwrap(),
            "host"
        );
    }
}
