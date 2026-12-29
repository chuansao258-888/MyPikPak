use mypikpak_domain::{
    error::DomainError,
    settings::{PreferenceKey, WallpaperSelection},
};

use super::{SettingsService, ports::PickedWallpaper, ports::StoredPreferenceValue};

impl SettingsService {
    pub async fn pick_wallpaper(
        &self,
        expected_session_id: &str,
    ) -> Result<Option<PickedWallpaper>, DomainError> {
        self.fence(expected_session_id)?;
        let Some(store) = &self.wallpaper else {
            return Err(DomainError::UnsupportedCapability);
        };
        let picked = store.import_picked().await?;
        self.fence(expected_session_id)?;
        Ok(picked)
    }

    pub async fn wallpaper_from_entry(
        &self,
        expected_session_id: &str,
        entry_id: &str,
        max_bytes: usize,
    ) -> Result<PickedWallpaper, DomainError> {
        if entry_id.trim().is_empty() || max_bytes == 0 {
            return Err(DomainError::InvalidInput);
        }
        let (epoch, account) = self.fence_account(expected_session_id)?;
        let Some(store) = &self.wallpaper else {
            return Err(DomainError::UnsupportedCapability);
        };
        let Some(source) = &self.wallpaper_source else {
            return Err(DomainError::UnsupportedCapability);
        };
        let image = source.image(&account, entry_id, max_bytes).await?;
        let (after_epoch, after_account) = self.fence_account(expected_session_id)?;
        if after_epoch != epoch || after_account != account {
            return Err(DomainError::SessionChanged);
        }
        store.import_bytes(image.bytes, image.display_name).await
    }

    pub(crate) async fn discard_replaced_wallpaper(
        &self,
        old_value: Option<&StoredPreferenceValue>,
        new_value: &StoredPreferenceValue,
    ) {
        let Some(store) = &self.wallpaper else {
            return;
        };
        let Some(StoredPreferenceValue::Wallpaper(WallpaperSelection::Custom {
            token: old_token,
            ..
        })) = old_value
        else {
            return;
        };
        let unchanged = matches!(
            new_value,
            StoredPreferenceValue::Wallpaper(WallpaperSelection::Custom { token, .. })
                if token == old_token
        );
        if !unchanged {
            let _ = store.discard(old_token).await;
        }
    }

    pub(crate) async fn resolve_wallpaper(
        &self,
        selection: WallpaperSelection,
    ) -> (WallpaperSelection, bool) {
        match selection {
            WallpaperSelection::Custom {
                ref token,
                ref display_name,
            } => {
                let valid = if let Some(store) = &self.wallpaper {
                    store.resolve(token).await.ok().flatten().is_some()
                } else {
                    false
                };
                if valid {
                    (
                        WallpaperSelection::Custom {
                            token: token.clone(),
                            display_name: display_name.clone(),
                        },
                        false,
                    )
                } else {
                    (WallpaperSelection::Default, true)
                }
            }
            other => (other, false),
        }
    }

    pub(crate) async fn verify_wallpaper_for_save(
        &self,
        selection: &WallpaperSelection,
    ) -> Result<(), DomainError> {
        if let WallpaperSelection::Custom { token, .. } = selection {
            let Some(store) = &self.wallpaper else {
                return Err(DomainError::InvalidInput);
            };
            let exists = store.resolve(token).await?.is_some();
            if !exists {
                return Err(DomainError::InvalidInput);
            }
        }
        Ok(())
    }

    pub(crate) async fn cleanup_failed_wallpaper_token(
        &self,
        old_value: Option<&StoredPreferenceValue>,
        new_value: &StoredPreferenceValue,
    ) {
        if let StoredPreferenceValue::Wallpaper(WallpaperSelection::Custom { token, .. }) =
            new_value
        {
            let same_as_old = matches!(
                old_value,
                Some(StoredPreferenceValue::Wallpaper(WallpaperSelection::Custom {
                    token: old_token,
                    ..
                })) if old_token == token
            );
            if !same_as_old && let Some(store) = &self.wallpaper {
                let _ = store.discard(token).await;
            }
        }
    }

    pub(crate) fn is_wallpaper_key(key: PreferenceKey) -> bool {
        key == PreferenceKey::AppearanceWallpaper
    }

    /// Reads all persisted scopes that can hold `appearance.wallpaper` and
    /// returns the referenced custom wallpaper tokens. Returns an error if
    /// storage cannot be read or the wallpaper preference row is corrupted, so
    /// startup pruning never deletes files on uncertain state.
    pub fn collect_referenced_wallpaper_tokens(&self) -> Result<Vec<String>, DomainError> {
        let scope = super::registry::scope_for(PreferenceKey::AppearanceWallpaper);
        let loaded = self.store.load_all(&scope)?;
        if loaded
            .corrupted_keys
            .contains(&PreferenceKey::AppearanceWallpaper)
        {
            return Err(DomainError::StorageFailed);
        }
        let mut tokens = Vec::new();
        if let Some(entry) = loaded.entries.get(&PreferenceKey::AppearanceWallpaper)
            && let StoredPreferenceValue::Wallpaper(WallpaperSelection::Custom { token, .. }) =
                &entry.value
        {
            tokens.push(token.clone());
        }
        Ok(tokens)
    }
}
