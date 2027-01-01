use std::sync::Arc;

use mypikpak_domain::{
    error::DomainError,
    settings::{LoginItemOutcome, PreferenceKey, SettingsApplyStatus},
};

use crate::settings::{
    SettingsService,
    ports::{CliSwitch, LoginItemPort, MagnetProtocolPort, StoredPreferenceValue},
    registry::scope_for,
};

/// MAG-1e / CLI-R2: the OS-bound surfaces (login Run value, `magnet:` protocol,
/// command-line switch) share one apply flow; only the port differs.
enum OsTarget<'a> {
    LoginItem(&'a Arc<dyn LoginItemPort>),
    MagnetProtocol(&'a Arc<dyn MagnetProtocolPort>),
    CliSwitch(&'a Arc<dyn CliSwitch>),
}

impl OsTarget<'_> {
    async fn set(&self, enabled: bool) -> Result<LoginItemOutcome, DomainError> {
        match self {
            Self::LoginItem(port) => port.set(enabled).await,
            Self::MagnetProtocol(port) => port.set(enabled).await,
            Self::CliSwitch(port) => match port.set(enabled).await {
                Ok(()) => Ok(LoginItemOutcome::Applied),
                Err(_) => Ok(LoginItemOutcome::Unknown),
            },
        }
    }
}

impl SettingsService {
    /// OS-bound preference (`desktop.launch_at_login`, `desktop.magnet_protocol`,
    /// `cliEnabled`): apply to OS first -> store -> rollback OS on store failure.
    pub(crate) async fn apply_os_bound(
        &self,
        key: PreferenceKey,
        enabled: bool,
        old_enabled: bool,
    ) -> Result<SettingsApplyStatus, DomainError> {
        let target = match key {
            PreferenceKey::DesktopMagnetProtocol => {
                self.magnet_protocol.as_ref().map(OsTarget::MagnetProtocol)
            }
            PreferenceKey::CliEnabled => self.cli_switch.as_ref().map(OsTarget::CliSwitch),
            PreferenceKey::DesktopLaunchAtLogin => {
                self.login_item.as_ref().map(OsTarget::LoginItem)
            }
            _ => return Err(DomainError::InvalidInput),
        };
        let Some(target) = target else {
            return Ok(SettingsApplyStatus::OsDenied);
        };
        match target.set(enabled).await {
            Ok(LoginItemOutcome::Applied) => {}
            Ok(LoginItemOutcome::Denied) | Err(_) => {
                return Ok(SettingsApplyStatus::OsDenied);
            }
            Ok(LoginItemOutcome::Unknown) => {
                // Unknown may have mutated the OS state; attempt best-effort restore.
                let _ = target.set(old_enabled).await;
                return Ok(SettingsApplyStatus::OsDenied);
            }
        }
        let scope = scope_for(key);
        let now = self.clock.now_ms();
        if self
            .put_preference(scope, key, StoredPreferenceValue::Bool(enabled), now)
            .await
            .is_err()
        {
            let _ = target.set(old_enabled).await;
            return Ok(SettingsApplyStatus::StorageFailed);
        }
        Ok(SettingsApplyStatus::Applied)
    }
}
