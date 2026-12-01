use std::{fs, path::Path, sync::Arc};

use mypikpak_core::session::AuthRemote;
use mypikpak_domain::error::DomainError;
use mypikpak_provider_pikpak::identity::{self, Identity};

use crate::platform::official_client::{SystemOfficialClientLocator, locate_bundle_files};

pub fn resolve_identity(data_dir: &Path) -> Result<Identity, DomainError> {
    #[cfg(debug_assertions)]
    if let Ok(mut identity) = identity::load() {
        identity.login_web_client_id = super::web_config::fetch();
        return Ok(identity);
    }

    resolve_identity_from(
        data_dir,
        &SystemOfficialClientLocator,
        super::web_config::fetch,
    )
}

fn resolve_identity_from(
    data_dir: &Path,
    locator: &dyn crate::platform::official_client::OfficialClientLocator,
    fetch: impl FnOnce() -> Option<String>,
) -> Result<Identity, DomainError> {
    let mut identity = if let Some(files) = locate_bundle_files(locator)
        && let (Ok(main), Ok(login)) = (
            fs::read_to_string(files.main),
            fs::read_to_string(files.login),
        )
        && let Ok(identity) = identity::official::parse(&main, &login)
    {
        identity
    } else {
        identity::parse(
            &fs::read(data_dir.join("identity.json"))
                .map_err(|_| DomainError::IdentityUnavailable)?,
        )
        .map_err(|_| DomainError::IdentityUnavailable)?
    };
    identity.login_web_client_id = fetch();
    write_cache_if_changed(data_dir, &identity)?;
    Ok(identity)
}

fn write_cache_if_changed(data_dir: &Path, identity: &Identity) -> Result<(), DomainError> {
    let cache = data_dir.join("identity.json");
    let bytes = serde_json::to_vec_pretty(identity).map_err(|_| DomainError::StorageFailed)?;
    if fs::read(&cache).ok().as_deref() == Some(bytes.as_slice()) {
        return Ok(());
    }
    fs::create_dir_all(data_dir).map_err(|_| DomainError::StorageFailed)?;
    let temporary = data_dir.join("identity.json.tmp");
    fs::write(&temporary, bytes).map_err(|_| DomainError::StorageFailed)?;
    fs::rename(temporary, cache).map_err(|_| DomainError::StorageFailed)
}

pub(super) fn unavailable_auth() -> Arc<dyn AuthRemote> {
    Arc::new(mypikpak_provider_pikpak::auth::IdentityUnavailableAuth)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::official_client::OfficialClientLocator;
    use std::path::PathBuf;

    struct Locator(Option<PathBuf>);
    impl OfficialClientLocator for Locator {
        fn install_locations(&self) -> Vec<PathBuf> {
            self.0.iter().cloned().collect()
        }
    }
    fn bundle(root: &Path) {
        let renderer = root.join("resources/app/out/main-renderer");
        fs::create_dir_all(renderer.join("chunk")).unwrap();
        fs::write(renderer.join("main.fixture.js"), "{clientId:\"fixture-client-id\",clientVersion:\"undefined\",packageName:\"example.invalid\",timestamp:\"fixture-ts\",algorithms:[{alg:\"md5\",salt:\"fixture-salt\"}]};DEFAULT_PIKPAK_ROOT_DOMAINS=[\"example.invalid\"]").unwrap();
        fs::write(renderer.join("chunk/pikcloud_login_ui_component.fixture.js"), "P=[\"web.example.invalid\"];_n=P.map(e=>[`https://${e}`,`https://${e}/drive/login`]).flat();renamed.push(\"https://login.example.invalid/return\")").unwrap();
    }
    #[test]
    fn idn05_prefers_official_and_refreshes_cache() {
        let temp = tempfile::tempdir().unwrap();
        let install = temp.path().join("install");
        bundle(&install);
        fs::create_dir_all(temp.path().join("data")).unwrap();
        fs::write(temp.path().join("data/identity.json"), b"{}").unwrap();
        let identity =
            resolve_identity_from(&temp.path().join("data"), &Locator(Some(install)), || None)
                .unwrap();
        assert_eq!(identity.package_name, "example.invalid");
        assert_eq!(
            identity.login_web_origin.as_deref(),
            Some("https://web.example.invalid/drive/login")
        );
        assert!(
            identity::parse(&fs::read(temp.path().join("data/identity.json")).unwrap()).is_ok()
        );
        assert_eq!(
            identity::parse(&fs::read(temp.path().join("data/identity.json")).unwrap())
                .unwrap()
                .login_web_origin
                .as_deref(),
            Some("https://web.example.invalid/drive/login")
        );
    }
    #[test]
    fn idn05_falls_back_to_cache_without_official() {
        let temp = tempfile::tempdir().unwrap();
        let data = temp.path().join("data");
        fs::create_dir_all(&data).unwrap();
        fs::write(data.join("identity.json"), b"{\"clientId\":\"fixture-client-id\",\"clientVersion\":\"undefined\",\"packageName\":\"example.invalid\",\"shieldCaptchaTimestamp\":\"fixture-ts\",\"userHost\":\"user.example.invalid\",\"driveHost\":\"api-drive.example.invalid\",\"redirectUri\":\"https://login.example.invalid/return\",\"loginWebOrigin\":\"https://web.example.invalid\",\"captchaSalts\":[\"fixture-salt\"]}").unwrap();
        let cached = resolve_identity_from(&data, &Locator(None), || None).unwrap();
        assert_eq!(cached.package_name, "example.invalid");
        assert_eq!(
            cached.login_web_origin.as_deref(),
            Some("https://web.example.invalid")
        );
    }
    #[test]
    fn idn05_cache_not_rewritten_when_unchanged() {
        let temp = tempfile::tempdir().unwrap();
        let install = temp.path().join("install");
        bundle(&install);
        let data = temp.path().join("data");
        resolve_identity_from(&data, &Locator(Some(install.clone())), || None).unwrap();
        let before = fs::metadata(data.join("identity.json"))
            .unwrap()
            .modified()
            .unwrap();
        resolve_identity_from(&data, &Locator(Some(install)), || None).unwrap();
        assert_eq!(
            fs::metadata(data.join("identity.json"))
                .unwrap()
                .modified()
                .unwrap(),
            before
        );
    }
    #[test]
    fn r11g_fetch_result_is_cached_without_intermediate_rewrite() {
        let temp = tempfile::tempdir().unwrap();
        let install = temp.path().join("install");
        bundle(&install);
        let data = temp.path().join("data");
        let locator = Locator(Some(install));
        let first =
            resolve_identity_from(&data, &locator, || Some("synthetic-web-id".into())).unwrap();
        assert_eq!(
            first.login_web_client_id.as_deref(),
            Some("synthetic-web-id")
        );
        let cache = data.join("identity.json");
        let before = fs::metadata(&cache).unwrap().modified().unwrap();
        let second =
            resolve_identity_from(&data, &locator, || Some("synthetic-web-id".into())).unwrap();
        assert_eq!(
            second.login_web_client_id.as_deref(),
            Some("synthetic-web-id")
        );
        assert_eq!(fs::metadata(&cache).unwrap().modified().unwrap(), before);
        let offline = resolve_identity_from(&data, &locator, || None).unwrap();
        assert_eq!(offline.login_web_client_id, None);
        assert_eq!(
            identity::parse(&fs::read(cache).unwrap())
                .unwrap()
                .login_web_client_id,
            None
        );
    }
}
