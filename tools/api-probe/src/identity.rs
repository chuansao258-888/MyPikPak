use crate::model::{Error, Identity, Result};
use std::{
    env, fs,
    path::{Path, PathBuf},
};

pub fn path() -> PathBuf {
    env::var_os("MYPIKPAK_P01_IDENTITY")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(".local/p01/identity.json"))
}
pub fn load() -> Result<Identity> {
    let path = path();
    let value: Identity = serde_json::from_slice(&fs::read(&path).map_err(|_| {
        Error(format!(
            "identity config unavailable at {}; run init-identity",
            path.display()
        ))
    })?)?;
    if value.client_id.is_empty() || value.redirect_uri.is_empty() || value.captcha_salts.is_empty()
    {
        return Err(Error("identity config is incomplete".into()));
    }
    Ok(value)
}
pub fn extract(archive: &Path) -> Result<()> {
    let api = if archive.join("auth-manager.js").is_file() {
        archive.to_path_buf()
    } else {
        archive.join("electron/services/api")
    };
    let secrets = fs::read_to_string(api.join("secrets.js"))?;
    let endpoints = fs::read_to_string(api.join("endpoint-config.js"))?;
    let signer = fs::read_to_string(api.join("captcha-signer.js"))?;
    let value = Identity {
        client_id: env_default(&secrets, "oAuthClientId")?,
        client_version: env_default(&secrets, "clientVersion")?,
        package_name: env_default(&secrets, "packageName")?,
        shield_captcha_timestamp: env_default(&secrets, "shieldCaptchaTimestamp")?,
        user_host: function_string(&endpoints, "userHost")?,
        drive_host: function_string(&endpoints, "driveHost")?,
        redirect_uri: env_default(&secrets, "oAuthRedirectUri")?,
        captcha_salts: quoted_array(&signer, "SALTS")?,
    };
    let path = path();
    fs::create_dir_all(
        path.parent()
            .ok_or_else(|| Error("identity path has no parent".into()))?,
    )?;
    fs::write(path, serde_json::to_vec_pretty(&value)?)?;
    println!("identity metadata extracted to local config; no values were printed");
    Ok(())
}
fn env_default(source: &str, key: &str) -> Result<String> {
    source
        .split_once(&format!("{key}: env("))
        .and_then(|(_, tail)| tail.split('\'').nth(3))
        .map(str::to_string)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| Error(format!("legacy metadata is missing {key}")))
}
fn function_string(source: &str, key: &str) -> Result<String> {
    source
        .split_once(&format!("function {key}() {{"))
        .and_then(|(_, tail)| tail.split('\'').nth(1))
        .map(str::to_string)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| Error(format!("legacy endpoint metadata is missing {key}")))
}
fn quoted_array(source: &str, key: &str) -> Result<Vec<String>> {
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
        Err(Error(format!("legacy metadata is missing {key}")))
    } else {
        Ok(values)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
