//! Pure parsing of the installed official renderer bundles. No I/O occurs here.
use super::Identity;
use mypikpak_domain::error::DomainError;

pub fn parse(main_bundle: &str, login_bundle: &str) -> Result<Identity, DomainError> {
    let identities = occurrences(main_bundle, "clientId:\"")
        .into_iter()
        .map(|start| parse_captcha(&main_bundle[start..]))
        .collect::<Result<Vec<_>, _>>()?;
    let mut identity = exactly_one(identities)?;
    let root = quoted_value(
        exactly_one(occurrences(main_bundle, "DEFAULT_PIKPAK_ROOT_DOMAINS=["))?
            .checked_add("DEFAULT_PIKPAK_ROOT_DOMAINS=[".len())
            .and_then(|start| main_bundle.get(start..))
            .ok_or(DomainError::StorageFailed)?,
    )?;
    if root != identity.package_name {
        return Err(DomainError::StorageFailed);
    }
    let redirects = occurrences(login_bundle, "/drive/login`]).flat();")
        .into_iter()
        .map(|start| redirect_after(&login_bundle[start..]))
        .collect::<Result<Vec<_>, _>>()?;
    identity.redirect_uri = exactly_one(redirects)?;
    identity.user_host = format!("user.{root}");
    identity.drive_host = format!("api-drive.{root}");
    identity.validate()?;
    Ok(identity)
}

fn parse_captcha(source: &str) -> Result<Identity, DomainError> {
    let end = source.find("]}").ok_or(DomainError::StorageFailed)?;
    let object = &source[..end];
    let salts = occurrences(object, "alg:\"md5\",salt:\"")
        .into_iter()
        .map(|start| quoted_after(&object[start + "alg:\"md5\",salt:\"".len()..]))
        .collect::<Result<Vec<_>, _>>()?;
    if salts.is_empty() {
        return Err(DomainError::StorageFailed);
    }
    Ok(Identity {
        client_id: quoted_field(object, "clientId")?,
        client_version: quoted_field(object, "clientVersion")?,
        package_name: quoted_field(object, "packageName")?,
        shield_captcha_timestamp: quoted_field(object, "timestamp")?,
        user_host: "pending".into(),
        drive_host: "pending".into(),
        redirect_uri: "pending".into(),
        captcha_salts: salts,
    })
}

fn redirect_after(source: &str) -> Result<String, DomainError> {
    quoted_after(
        source
            .split_once(".push(\"")
            .map(|(_, tail)| tail)
            .ok_or(DomainError::StorageFailed)?,
    )
}
fn quoted_field(source: &str, field: &str) -> Result<String, DomainError> {
    quoted_after(
        source
            .split_once(&format!("{field}:\""))
            .map(|(_, tail)| tail)
            .ok_or(DomainError::StorageFailed)?,
    )
}
fn quoted_after(source: &str) -> Result<String, DomainError> {
    source
        .split('"')
        .next()
        .map(str::to_owned)
        .filter(|value| !value.is_empty())
        .ok_or(DomainError::StorageFailed)
}
fn quoted_value(source: &str) -> Result<String, DomainError> {
    source
        .strip_prefix('"')
        .ok_or(DomainError::StorageFailed)
        .and_then(quoted_after)
}
fn occurrences(source: &str, needle: &str) -> Vec<usize> {
    source
        .match_indices(needle)
        .map(|(index, _)| index)
        .collect()
}
fn exactly_one<T>(mut values: Vec<T>) -> Result<T, DomainError> {
    if values.len() == 1 {
        Ok(values.remove(0))
    } else {
        Err(DomainError::StorageFailed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn main() -> String {
        "let x={clientId:\"fixture-client-id\",clientVersion:\"undefined\",packageName:\"example.invalid\",timestamp:\"fixture-ts\",algorithms:[{alg:\"md5\",salt:\"fixture-salt-a\"},{alg:\"md5\",salt:\"fixture-salt-b\"}]};DEFAULT_PIKPAK_ROOT_DOMAINS=[\"example.invalid\",\"fallback.invalid\"]".into()
    }
    fn login(variable: &str) -> String {
        format!(
            "https://dev.${{e}}/drive/login`]).flat();{variable}.push(\"https://login.example.invalid/return\")"
        )
    }
    #[test]
    fn idn01_extracts_every_field_from_official_bundle_shape() {
        let value = parse(&main(), &login("_n")).unwrap();
        assert_eq!(value.client_id, "fixture-client-id");
        assert_eq!(value.client_version, "undefined");
        assert_eq!(value.package_name, "example.invalid");
        assert_eq!(value.shield_captcha_timestamp, "fixture-ts");
        assert_eq!(value.user_host, "user.example.invalid");
        assert_eq!(value.drive_host, "api-drive.example.invalid");
        assert_eq!(value.redirect_uri, "https://login.example.invalid/return");
        assert_eq!(value.captcha_salts, ["fixture-salt-a", "fixture-salt-b"]);
    }
    #[test]
    fn idn02_rejects_missing_or_ambiguous_sources() {
        let valid_main = main();
        let valid_login = login("_n");
        for (main, login) in [
            ("no captcha".into(), valid_login.clone()),
            (format!("{valid_main}{valid_main}"), valid_login.clone()),
            (
                valid_main.replace("fixture-salt-a", ""),
                valid_login.clone(),
            ),
            (valid_main.clone(), "no redirect".into()),
            (valid_main.clone(), format!("{valid_login}{valid_login}")),
            (
                valid_main.replace("DEFAULT_PIKPAK_ROOT_DOMAINS", "OTHER"),
                valid_login.clone(),
            ),
            (
                valid_main.replace("example.invalid\",\"fallback", "wrong.invalid\",\"fallback"),
                valid_login,
            ),
        ] {
            assert!(parse(&main, &login).is_err());
        }
    }
    #[test]
    fn idn03_redirect_anchor_survives_renamed_variable() {
        assert!(parse(&main(), &login("renamed")).is_ok());
    }
}
