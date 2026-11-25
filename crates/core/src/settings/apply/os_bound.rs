use mypikpak_domain::{
    error::DomainError,
    settings::{LoginItemOutcome, PreferenceKey, SettingsApplyStatus},
};

use crate::settings::{
    SettingsService,
    ports::StoredPreferenceValue,
    registry::{PREFERENCE_VERSION, scope_for},
};

impl SettingsService {
    /// OS-bound preference (`desktop.launch_at_login`): apply to OS first -> store -> rollback OS on store failure.
    pub(crate) async fn apply_os_bound(
        &self,
        key: PreferenceKey,
        enabled: bool,
        old_enabled: bool,
    ) -> Result<SettingsApplyStatus, DomainError> {
        let Some(login_item) = &self.login_item else {
            return Ok(SettingsApplyStatus::OsDenied);
        };
        match login_item.set(enabled).await {
            Ok(LoginItemOutcome::Applied) => {}
            Ok(LoginItemOutcome::Denied) | Err(_) => {
                return Ok(SettingsApplyStatus::OsDenied);
            }
            Ok(LoginItemOutcome::Unknown) => {
                // Unknown may have mutated the OS state; attempt best-effort restore.
                let _ = login_item.set(old_enabled).await;
                return Ok(SettingsApplyStatus::OsDenied);
            }
        }
        let scope = scope_for(key);
        let now = self.clock.now_ms();
        if self
            .store
            .put(
                &scope,
                key,
                &StoredPreferenceValue::Bool(enabled),
                PREFERENCE_VERSION,
                now,
            )
            .is_err()
        {
            let _ = login_item.set(old_enabled).await;
            return Ok(SettingsApplyStatus::StorageFailed);
        }
        Ok(SettingsApplyStatus::Applied)
    }
}
