use mypikpak_core::drive::FolderDisplayStore;
use mypikpak_domain::{
    drive::{
        FolderDisplayMode, FolderDisplayModeUpdate, SortDirection, SortField, ViewType,
        is_valid_folder_display_key,
    },
    error::DomainError,
};
use rusqlite::{Connection, OptionalExtension, params};

use crate::store::SqliteTransferStore;

const DISPLAY_MODE_CAP: i64 = 2_000;
const DISPLAY_MODE_KEEP: i64 = 1_000;
const GLOBAL_KEY: &str = "global";

fn sort_field_str(field: SortField) -> &'static str {
    match field {
        SortField::Name => "name",
        SortField::ModifiedAt => "modifiedAt",
        SortField::SizeBytes => "sizeBytes",
    }
}

fn parse_sort_field(raw: &str) -> Option<SortField> {
    match raw {
        "name" => Some(SortField::Name),
        "modifiedAt" => Some(SortField::ModifiedAt),
        "sizeBytes" => Some(SortField::SizeBytes),
        _ => None,
    }
}

fn sort_direction_str(dir: SortDirection) -> &'static str {
    match dir {
        SortDirection::Asc => "asc",
        SortDirection::Desc => "desc",
    }
}

fn parse_sort_direction(raw: &str) -> Option<SortDirection> {
    match raw {
        "asc" => Some(SortDirection::Asc),
        "desc" => Some(SortDirection::Desc),
        _ => None,
    }
}

fn view_type_str(view: ViewType) -> &'static str {
    match view {
        ViewType::Grid => "grid",
        ViewType::List => "list",
    }
}

fn parse_view_type(raw: &str) -> Option<ViewType> {
    match raw {
        "grid" => Some(ViewType::Grid),
        "list" => Some(ViewType::List),
        _ => None,
    }
}

fn row_to_mode(row: &rusqlite::Row<'_>) -> rusqlite::Result<FolderDisplayMode> {
    let sort_field = row
        .get::<_, Option<String>>(1)?
        .and_then(|s| parse_sort_field(&s));
    let sort_direction = row
        .get::<_, Option<String>>(2)?
        .and_then(|s| parse_sort_direction(&s));
    let pin_folders_top = row.get::<_, Option<i64>>(3)?.map(|v| v != 0);
    let view_type = row
        .get::<_, Option<String>>(4)?
        .and_then(|s| parse_view_type(&s));
    let order_setting_global = row.get::<_, i64>(5)? != 0;
    let view_setting_global = row.get::<_, i64>(6)? != 0;
    let updated_at_ms = row.get::<_, i64>(7)?;
    Ok(FolderDisplayMode {
        folder_key: row.get(0)?,
        sort_field,
        sort_direction,
        pin_folders_top,
        view_type,
        order_setting_global,
        view_setting_global,
        updated_at_ms,
    })
}

fn select_one(
    conn: &Connection,
    account: &str,
    folder_key: &str,
) -> Result<Option<FolderDisplayMode>, rusqlite::Error> {
    conn.query_row(
        "SELECT folder_key, sort_field, sort_direction, pin_folders_top, view_type,
                order_setting_global, view_setting_global, updated_at
         FROM folder_display_modes
         WHERE account_scope = ?1 AND folder_key = ?2",
        params![account, folder_key],
        row_to_mode,
    )
    .optional()
}

fn upsert_row(
    conn: &Connection,
    account: &str,
    mode: &FolderDisplayMode,
) -> Result<(), rusqlite::Error> {
    conn.execute(
        "INSERT INTO folder_display_modes (
            account_scope, folder_key, sort_field, sort_direction, pin_folders_top,
            view_type, order_setting_global, view_setting_global, updated_at
         )
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
         ON CONFLICT(account_scope, folder_key) DO UPDATE SET
            sort_field = excluded.sort_field,
            sort_direction = excluded.sort_direction,
            pin_folders_top = excluded.pin_folders_top,
            view_type = excluded.view_type,
            order_setting_global = excluded.order_setting_global,
            view_setting_global = excluded.view_setting_global,
            updated_at = excluded.updated_at",
        params![
            account,
            mode.folder_key,
            mode.sort_field.map(sort_field_str),
            mode.sort_direction.map(sort_direction_str),
            mode.pin_folders_top.map(i64::from),
            mode.view_type.map(view_type_str),
            i64::from(mode.order_setting_global),
            i64::from(mode.view_setting_global),
            mode.updated_at_ms,
        ],
    )?;
    Ok(())
}

impl FolderDisplayStore for SqliteTransferStore {
    fn list(&self, account: &str) -> Result<Vec<FolderDisplayMode>, DomainError> {
        let account = account.to_owned();
        self.call_read(move |conn| {
            let mut stmt = conn
                .prepare(
                    "SELECT folder_key, sort_field, sort_direction, pin_folders_top, view_type,
                            order_setting_global, view_setting_global, updated_at
                     FROM folder_display_modes
                     WHERE account_scope = ?1",
                )
                .map_err(|_| crate::transfers_storage_failed())?;
            let rows = stmt
                .query_map(params![account], row_to_mode)
                .map_err(|_| crate::transfers_storage_failed())?;
            rows.collect::<Result<Vec<_>, _>>()
                .map_err(|_| crate::transfers_storage_failed())
        })
        .map_err(|_| DomainError::StorageFailed)
    }

    fn get(
        &self,
        account: &str,
        folder_key: &str,
    ) -> Result<Option<FolderDisplayMode>, DomainError> {
        if !is_valid_folder_display_key(folder_key) {
            return Err(DomainError::InvalidInput);
        }
        let account = account.to_owned();
        let folder_key = folder_key.to_owned();
        self.call_read(move |conn| {
            select_one(conn, &account, &folder_key).map_err(|_| crate::transfers_storage_failed())
        })
        .map_err(|_| DomainError::StorageFailed)
    }

    fn set(
        &self,
        account: &str,
        update: &FolderDisplayModeUpdate,
    ) -> Result<FolderDisplayMode, DomainError> {
        if account.trim().is_empty() || !is_valid_folder_display_key(&update.folder_key) {
            return Err(DomainError::InvalidInput);
        }
        let account = account.to_owned();
        let update = update.clone();
        self.call(move |conn| {
            let tx = conn
                .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                .map_err(|_| crate::transfers_storage_failed())?;

            let existing = select_one(&tx, &account, &update.folder_key)
                .map_err(|_| crate::transfers_storage_failed())?;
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
                    update.order_setting_global.unwrap_or_else(|| {
                        existing.as_ref().is_some_and(|m| m.order_setting_global)
                    })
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
            upsert_row(&tx, &account, &merged).map_err(|_| crate::transfers_storage_failed())?;

            // If global flags were provided on a non-global call, persist them on the `global` row too.
            if !is_global
                && (update.order_setting_global.is_some() || update.view_setting_global.is_some())
            {
                let global_existing = select_one(&tx, &account, GLOBAL_KEY)
                    .map_err(|_| crate::transfers_storage_failed())?;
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
                upsert_row(&tx, &account, &global_row)
                    .map_err(|_| crate::transfers_storage_failed())?;
            }

            let count: i64 = tx
                .query_row(
                    "SELECT COUNT(*) FROM folder_display_modes WHERE account_scope = ?1",
                    params![account],
                    |row| row.get(0),
                )
                .map_err(|_| crate::transfers_storage_failed())?;
            if count > DISPLAY_MODE_CAP {
                tx.execute(
                    "DELETE FROM folder_display_modes
                     WHERE account_scope = ?1
                       AND folder_key != ?2
                       AND folder_key NOT IN (
                         SELECT folder_key
                         FROM folder_display_modes
                         WHERE account_scope = ?1 AND folder_key != ?2
                         ORDER BY updated_at DESC, folder_key DESC
                         LIMIT ?3
                       )",
                    params![account, GLOBAL_KEY, DISPLAY_MODE_KEEP],
                )
                .map_err(|_| crate::transfers_storage_failed())?;
            }

            tx.commit().map_err(|_| crate::transfers_storage_failed())?;
            Ok(merged)
        })
        .map_err(|_| DomainError::StorageFailed)
    }

    fn clear_account(&self, account: &str) -> Result<(), DomainError> {
        let account = account.to_owned();
        self.call(move |conn| {
            conn.execute(
                "DELETE FROM folder_display_modes WHERE account_scope = ?1",
                params![account],
            )
            .map_err(|_| crate::transfers_storage_failed())?;
            Ok(())
        })
        .map_err(|_| DomainError::StorageFailed)
    }
}
