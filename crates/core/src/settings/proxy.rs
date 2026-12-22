use std::sync::Arc;

use mypikpak_domain::{
    error::DomainError,
    settings::{
        PreferenceKey, ProxyConfig, ProxyTestOutcome, ProxyValue, SecretText, SettingsApplyStatus,
    },
};

use crate::settings::{
    PROXY_PASSWORD_SLOT, SettingsService,
    ports::StoredPreferenceValue,
    registry::{PREFERENCE_VERSION, default_stored, scope_for, validate_proxy_config},
};

impl SettingsService {
    async fn resolve_effective_password(&self, proxy: &ProxyValue) -> Option<SecretText> {
        if proxy.clear_password {
            None
        } else if let Some(secret) = &proxy.password {
            Some(secret.clone())
        } else if let Some(secrets) = &self.secrets {
            secrets.get(PROXY_PASSWORD_SLOT).await.ok().flatten()
        } else {
            None
        }
    }

    pub async fn test_proxy(
        &self,
        expected_session_id: &str,
        proxy: ProxyValue,
    ) -> Result<ProxyTestOutcome, DomainError> {
        self.fence(expected_session_id)?;
        let config = proxy.config();
        validate_proxy_config(&config)?;
        if !matches!(config.mode, mypikpak_domain::settings::ProxyMode::Custom) {
            return Ok(ProxyTestOutcome::Ok {
                label: config.label(),
            });
        }
        let tester = self
            .proxy_tester
            .as_ref()
            .ok_or(DomainError::UnsupportedCapability)?;
        let active_label = self.active_proxy_label();
        let effective_password = self.resolve_effective_password(&proxy).await;
        match tester.test(&config, effective_password.as_ref()).await {
            Ok(Ok(())) => Ok(ProxyTestOutcome::Ok {
                label: config.label(),
            }),
            Ok(Err(code)) => Ok(ProxyTestOutcome::Failed {
                active_config_label: active_label,
                code,
            }),
            Err(_) => Ok(ProxyTestOutcome::Failed {
                active_config_label: active_label,
                code: "proxy_test_failed".to_owned(),
            }),
        }
    }

    /// Proxy save order: validate -> test -> secret -> store -> consumer,
    /// keeping the old config and old password on any failure.
    pub(crate) async fn apply_proxy(
        &self,
        proxy: ProxyValue,
        old_config: ProxyConfig,
    ) -> Result<SettingsApplyStatus, DomainError> {
        let new_config = proxy.config();
        validate_proxy_config(&new_config)?;
        let consumer = self
            .proxy_consumer
            .as_ref()
            .ok_or(DomainError::UnsupportedCapability)?;
        let active_label = old_config.label();
        let old_password = match &self.secrets {
            Some(secrets) => secrets.get(PROXY_PASSWORD_SLOT).await.ok().flatten(),
            None => None,
        };
        let effective_password = if proxy.clear_password {
            None
        } else if let Some(secret) = &proxy.password {
            Some(secret.clone())
        } else {
            old_password.clone()
        };

        if matches!(
            new_config.mode,
            mypikpak_domain::settings::ProxyMode::Custom
        ) {
            let tester = self
                .proxy_tester
                .as_ref()
                .ok_or(DomainError::UnsupportedCapability)?;
            match tester.test(&new_config, effective_password.as_ref()).await {
                Ok(Ok(())) => {}
                Ok(Err(code)) => {
                    return Ok(SettingsApplyStatus::ProxyTestFailed { active_label, code });
                }
                Err(_) => {
                    return Ok(SettingsApplyStatus::ProxyTestFailed {
                        active_label,
                        code: "proxy_test_failed".to_owned(),
                    });
                }
            }
        }

        let password_changed = proxy.password.is_some() || proxy.clear_password;
        if password_changed {
            let Some(secrets) = &self.secrets else {
                return Ok(SettingsApplyStatus::StorageFailed);
            };
            let secret_result = if proxy.clear_password {
                secrets.clear(PROXY_PASSWORD_SLOT).await
            } else if let Some(secret) = &proxy.password {
                secrets.set(PROXY_PASSWORD_SLOT, secret).await
            } else {
                Ok(())
            };
            if secret_result.is_err() {
                return Ok(SettingsApplyStatus::StorageFailed);
            }
        }

        let scope = scope_for(PreferenceKey::NetworkProxy);
        let now = self.clock.now_ms();
        let stored_new = StoredPreferenceValue::Proxy(new_config.clone());
        let store = Arc::clone(&self.store);
        let scope_for_put = scope.clone();
        if crate::shared::store_call::store_call(move || {
            store.put(
                &scope_for_put,
                PreferenceKey::NetworkProxy,
                &stored_new,
                PREFERENCE_VERSION,
                now,
            )
        })
        .await
        .is_err()
        {
            if password_changed {
                self.rollback_proxy_password(old_password.as_ref()).await;
            }
            return Ok(SettingsApplyStatus::StorageFailed);
        }

        if consumer
            .apply(&new_config, effective_password.as_ref())
            .await
            .is_err()
        {
            let store = Arc::clone(&self.store);
            let scope_for_put = scope.clone();
            let old_value = StoredPreferenceValue::Proxy(old_config);
            let _ = crate::shared::store_call::store_call(move || {
                store.put(
                    &scope_for_put,
                    PreferenceKey::NetworkProxy,
                    &old_value,
                    PREFERENCE_VERSION,
                    now,
                )
            })
            .await;
            if password_changed {
                self.rollback_proxy_password(old_password.as_ref()).await;
            }
            return Ok(SettingsApplyStatus::RuntimeApplyFailed);
        }

        Ok(SettingsApplyStatus::Applied)
    }

    async fn rollback_proxy_password(&self, old_password: Option<&SecretText>) {
        let Some(secrets) = &self.secrets else {
            return;
        };
        match old_password {
            Some(prev) => {
                let _ = secrets.set(PROXY_PASSWORD_SLOT, prev).await;
            }
            None => {
                let _ = secrets.clear(PROXY_PASSWORD_SLOT).await;
            }
        }
    }

    pub(crate) fn active_proxy_label(&self) -> String {
        let scope = scope_for(PreferenceKey::NetworkProxy);
        if let Ok(loaded) = self.store.load_all(&scope)
            && let Some(StoredPreferenceValue::Proxy(cfg)) = loaded
                .entries
                .get(&PreferenceKey::NetworkProxy)
                .map(|e| &e.value)
        {
            return cfg.label();
        }
        match default_stored(PreferenceKey::NetworkProxy) {
            Some(StoredPreferenceValue::Proxy(cfg)) => cfg.label(),
            _ => "system".to_owned(),
        }
    }
}
