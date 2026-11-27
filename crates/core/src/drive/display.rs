use std::{collections::HashMap, sync::Mutex};

use mypikpak_domain::{
    drive::{FolderDisplayMode, FolderDisplayModeUpdate, is_valid_folder_display_key},
    error::DomainError,
};

use super::FolderDisplayStore;

const DISPLAY_MODE_CAP: usize = 2_000;
const DISPLAY_MODE_KEEP: usize = 1_000;
const GLOBAL_KEY: &str = "global";

#[derive(Default)]
pub struct InMemoryFolderDisplayStore {
    rows: Mutex<HashMap<(String, String), FolderDisplayMode>>,
}

impl FolderDisplayStore for InMemoryFolderDisplayStore {
    fn list(&self, account: &str) -> Result<Vec<FolderDisplayMode>, DomainError> {
        let rows = self.rows.lock().map_err(|_| DomainError::StorageFailed)?;
        Ok(rows
            .iter()
            .filter(|((acc, _), _)| acc == account)
            .map(|(_, mode)| mode.clone())
            .collect())
    }

    fn get(
        &self,
        account: &str,
        folder_key: &str,
    ) -> Result<Option<FolderDisplayMode>, DomainError> {
        if !is_valid_folder_display_key(folder_key) {
            return Err(DomainError::InvalidInput);
        }
        let rows = self.rows.lock().map_err(|_| DomainError::StorageFailed)?;
        Ok(rows
            .get(&(account.to_owned(), folder_key.to_owned()))
            .cloned())
    }

    fn set(
        &self,
        account: &str,
        update: &FolderDisplayModeUpdate,
    ) -> Result<FolderDisplayMode, DomainError> {
        if account.trim().is_empty() || !is_valid_folder_display_key(&update.folder_key) {
            return Err(DomainError::InvalidInput);
        }
        let mut rows = self.rows.lock().map_err(|_| DomainError::StorageFailed)?;
        let key = (account.to_owned(), update.folder_key.clone());
        let existing = rows.get(&key).cloned();
        let is_global = update.folder_key == GLOBAL_KEY;
        let merged = FolderDisplayMode {
            folder_key: update.folder_key.clone(),
            sort_field: update
                .sort_field
                .or_else(|| existing.as_ref().and_then(|m| m.sort_field)),
            sort_direction: update
                .sort_direction
                .or_else(|| existing.as_ref().and_then(|m| m.sort_direction)),
            pin_folders_top: update
                .pin_folders_top
                .or_else(|| existing.as_ref().and_then(|m| m.pin_folders_top)),
            view_type: update
                .view_type
                .or_else(|| existing.as_ref().and_then(|m| m.view_type)),
            order_setting_global: if is_global {
                update
                    .order_setting_global
                    .unwrap_or_else(|| existing.as_ref().is_some_and(|m| m.order_setting_global))
            } else {
                false
            },
            view_setting_global: if is_global {
                update
                    .view_setting_global
                    .unwrap_or_else(|| existing.as_ref().is_some_and(|m| m.view_setting_global))
            } else {
                false
            },
            updated_at_ms: update.updated_at_ms,
        };
        rows.insert(key, merged.clone());

        if !is_global
            && (update.order_setting_global.is_some() || update.view_setting_global.is_some())
        {
            let global_key = (account.to_owned(), GLOBAL_KEY.to_owned());
            let global_existing = rows.get(&global_key).cloned();
            let global_row = FolderDisplayMode {
                folder_key: GLOBAL_KEY.to_owned(),
                sort_field: global_existing.as_ref().and_then(|m| m.sort_field),
                sort_direction: global_existing.as_ref().and_then(|m| m.sort_direction),
                pin_folders_top: global_existing.as_ref().and_then(|m| m.pin_folders_top),
                view_type: global_existing.as_ref().and_then(|m| m.view_type),
                order_setting_global: update.order_setting_global.unwrap_or_else(|| {
                    global_existing
                        .as_ref()
                        .is_some_and(|m| m.order_setting_global)
                }),
                view_setting_global: update.view_setting_global.unwrap_or_else(|| {
                    global_existing
                        .as_ref()
                        .is_some_and(|m| m.view_setting_global)
                }),
                updated_at_ms: update.updated_at_ms,
            };
            rows.insert(global_key, global_row);
        }

        let account_count = rows.keys().filter(|(acc, _)| acc == account).count();
        if account_count > DISPLAY_MODE_CAP {
            let mut non_global: Vec<(String, i64)> = rows
                .iter()
                .filter(|((acc, fk), _)| acc == account && fk != GLOBAL_KEY)
                .map(|((_, fk), mode)| (fk.clone(), mode.updated_at_ms))
                .collect();
            non_global.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| b.0.cmp(&a.0)));
            for (fk, _) in non_global.into_iter().skip(DISPLAY_MODE_KEEP) {
                rows.remove(&(account.to_owned(), fk));
            }
        }
        Ok(merged)
    }

    fn clear_account(&self, account: &str) -> Result<(), DomainError> {
        let mut rows = self.rows.lock().map_err(|_| DomainError::StorageFailed)?;
        rows.retain(|(acc, _), _| acc != account);
        Ok(())
    }
}
