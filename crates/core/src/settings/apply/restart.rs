use mypikpak_domain::{
    error::DomainError,
    settings::{PreferenceKey, SettingsApplyStatus},
};

use crate::settings::{
    SettingsService,
    ports::StoredPreferenceValue,
    registry::{PREFERENCE_VERSION, scope_for},
};

impl SettingsService {
    /// Restart-required preference (`desktop.gpu_acceleration`, `desktop.compat_rendering`).
    pub(crate) fn apply_restart(
        &self,
        key: PreferenceKey,
        value: StoredPreferenceValue,
    ) -> Result<SettingsApplyStatus, DomainError> {
        let scope = scope_for(key);
        let now = self.clock.now_ms();
        if self
            .store
            .put(&scope, key, &value, PREFERENCE_VERSION, now)
            .is_err()
        {
            return Ok(SettingsApplyStatus::StorageFailed);
        }
        Ok(SettingsApplyStatus::SavedRequiresRestart)
    }
}
