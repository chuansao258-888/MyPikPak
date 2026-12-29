use mypikpak_domain::{
    error::DomainError,
    settings::{PreferenceKey, SettingsApplyStatus},
};

use crate::settings::{SettingsService, ports::StoredPreferenceValue, registry::scope_for};

impl SettingsService {
    /// Standard / runtime-bound preference: store -> apply to runtime consumer -> rollback store on failure.
    pub(crate) async fn apply_immediate(
        &self,
        key: PreferenceKey,
        new_value: StoredPreferenceValue,
        old_value: Option<StoredPreferenceValue>,
        notifications: (bool, bool),
    ) -> Result<SettingsApplyStatus, DomainError> {
        let scope = scope_for(key);
        let now = self.clock.now_ms();
        if self
            .put_preference(scope.clone(), key, new_value.clone(), now)
            .await
            .is_err()
        {
            return Ok(SettingsApplyStatus::StorageFailed);
        }
        if self
            .apply_runtime_consumer(key, &new_value, notifications)
            .await
            .is_err()
        {
            match old_value {
                Some(prev) => {
                    let _ = self.put_preference(scope.clone(), key, prev, now).await;
                }
                None => {
                    let _ = self.remove_preference(scope.clone(), key).await;
                }
            }
            return Ok(SettingsApplyStatus::RuntimeApplyFailed);
        }
        Ok(SettingsApplyStatus::Applied)
    }

    async fn apply_runtime_consumer(
        &self,
        key: PreferenceKey,
        value: &StoredPreferenceValue,
        notifications: (bool, bool),
    ) -> Result<(), DomainError> {
        let Some(consumers) = &self.consumers else {
            return Ok(());
        };
        match (key, value) {
            (PreferenceKey::TransferMaxConcurrent, StoredPreferenceValue::Int(max)) => {
                consumers
                    .set_max_concurrent_for(
                        crate::transfers::scheduler::TransferKind::Download,
                        *max as u32,
                    )
                    .await
            }
            (PreferenceKey::TransferMaxConcurrentUploads, StoredPreferenceValue::Int(max)) => {
                consumers
                    .set_max_concurrent_for(
                        crate::transfers::scheduler::TransferKind::Upload,
                        *max as u32,
                    )
                    .await
            }
            (PreferenceKey::TransferGlobalRateLimitKib, StoredPreferenceValue::Int(kib)) => {
                consumers.set_rate_limit(*kib as u32).await
            }
            (PreferenceKey::GeneralPreventSleep, StoredPreferenceValue::Bool(enabled)) => {
                consumers.set_prevent_sleep(*enabled).await
            }
            (PreferenceKey::GeneralClipboardMagnet, StoredPreferenceValue::Bool(enabled)) => {
                consumers.set_clipboard_magnet(*enabled).await
            }
            (PreferenceKey::GeneralClipboardShare, StoredPreferenceValue::Bool(enabled)) => {
                consumers.set_clipboard_share(*enabled).await
            }
            (PreferenceKey::GeneralLinkPreview, StoredPreferenceValue::Bool(enabled)) => {
                consumers.set_link_preview(*enabled).await
            }
            (PreferenceKey::NotificationsTaskCompleted, StoredPreferenceValue::Bool(completed)) => {
                consumers
                    .set_notifications(*completed, notifications.1)
                    .await
            }
            (PreferenceKey::NotificationsTaskFailed, StoredPreferenceValue::Bool(failed)) => {
                consumers.set_notifications(notifications.0, *failed).await
            }
            _ => Ok(()),
        }
    }
}
