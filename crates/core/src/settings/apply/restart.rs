use mypikpak_domain::{
    error::DomainError,
    settings::{PreferenceKey, SettingsApplyStatus},
};

use crate::settings::{SettingsService, ports::StoredPreferenceValue, registry::scope_for};

impl SettingsService {
    /// Restart-required preference (`desktop.gpu_acceleration`, `desktop.compat_rendering`).
    pub(crate) async fn apply_restart(
        &self,
        key: PreferenceKey,
        value: StoredPreferenceValue,
    ) -> Result<SettingsApplyStatus, DomainError> {
        let scope = scope_for(key);
        let now = self.clock.now_ms();
        if self.put_preference(scope, key, value, now).await.is_err() {
            return Ok(SettingsApplyStatus::StorageFailed);
        }
        Ok(SettingsApplyStatus::SavedRequiresRestart)
    }
}
