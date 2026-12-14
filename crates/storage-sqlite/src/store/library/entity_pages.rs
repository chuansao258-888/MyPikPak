use super::{SqliteTransferStore, works::parse_state};
use mypikpak_core::library::fold_facet_query;
use mypikpak_domain::{
    error::DomainError,
    library::{EntityKind, EntityPage, EntityPageItem, EntityRef, EntitySort, WorkDetail},
};
use rusqlite::{Connection, OptionalExtension, params, params_from_iter, types::Value};

const ENTITIES_SQL: &str = "SELECT e.entity_id,e.name,e.avatar_entry_id,count(we.folder_id) AS cnt
FROM library_entities AS e
CROSS JOIN library_work_entities AS we INDEXED BY idx_library_we_kind
WHERE e.account_scope=?1 AND e.kind=?2
  AND we.account_scope=e.account_scope AND we.entity_id=e.entity_id AND we.kind=e.kind
GROUP BY e.entity_id
HAVING count(we.folder_id)>0
__CURSOR__
AND (? IS NULL OR e.folded_name LIKE ? ESCAPE '\\')
ORDER BY __ORDER__
LIMIT ?";

const COUNT_SQL: &str = "SELECT count(*) FROM (
SELECT we.entity_id FROM library_work_entities AS we INDEXED BY idx_library_we_kind
JOIN library_entities AS e ON e.account_scope=we.account_scope AND e.entity_id=we.entity_id AND e.kind=we.kind
WHERE we.account_scope=?1 AND we.kind=?2 AND (?3 IS NULL OR e.folded_name LIKE ?4 ESCAPE '\\')
GROUP BY we.entity_id)";

const RECENT_SQL: &str = "SELECT entity_id,folder_id FROM (
SELECT we.entity_id AS entity_id,w.folder_id AS folder_id,
       ROW_NUMBER() OVER (PARTITION BY we.entity_id ORDER BY w.discovered_at DESC,w.folder_id) AS rn
FROM library_work_entities AS we INDEXED BY idx_library_we_entity
JOIN library_works AS w ON w.account_scope=we.account_scope AND w.folder_id=we.folder_id AND w.visible=1
WHERE we.account_scope=?1 AND we.kind=?2 AND we.entity_id IN (__IDS__)
) WHERE rn<=3 ORDER BY entity_id,rn";

const DETAIL_SQL: &str =
    "SELECT code,manual_code,title,original_title,release_date,runtime_min,rating,plot,source,state
FROM library_works WHERE account_scope=?1 AND folder_id=?2 AND visible=1";

const WORK_ENTITY_SQL: &str = "SELECT e.kind,e.entity_id,e.name,e.avatar_entry_id
FROM library_work_entities AS we
JOIN library_entities AS e
  ON e.account_scope=we.account_scope AND e.entity_id=we.entity_id AND e.kind=we.kind
WHERE we.account_scope=?1 AND we.folder_id=?2
ORDER BY we.kind,we.ord,e.entity_id";

fn parse_kind(kind: &str) -> Option<EntityKind> {
    Some(match kind {
        "actor" => EntityKind::Actor,
        "series" => EntityKind::Series,
        "studio" => EntityKind::Studio,
        "label" => EntityKind::Label,
        "director" => EntityKind::Director,
        "tag" => EntityKind::Tag,
        _ => return None,
    })
}

fn cursor_parts(cursor: Option<&str>) -> Option<(String, i64)> {
    cursor?.split_once('\0').and_then(|(value, id)| {
        id.parse::<i64>()
            .ok()
            .map(|entity_id| (value.to_owned(), entity_id))
    })
}

fn recent_for(
    conn: &Connection,
    account: &str,
    kind: &str,
    entity_ids: &[i64],
) -> Result<std::collections::HashMap<i64, Vec<String>>, DomainError> {
    let mut recent = std::collections::HashMap::new();
    if entity_ids.is_empty() {
        return Ok(recent);
    }
    for chunk in entity_ids.chunks(400) {
        let ids = vec!["?"; chunk.len()].join(",");
        let sql = RECENT_SQL.replace("__IDS__", &ids);
        let mut values = vec![
            Value::Text(account.to_owned()),
            Value::Text(kind.to_owned()),
        ];
        values.extend(chunk.iter().map(|id| Value::Integer(*id)));
        let mut stmt = conn.prepare(&sql).map_err(|_| DomainError::StorageFailed)?;
        let rows = stmt
            .query_map(params_from_iter(values.iter()), |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(|_| DomainError::StorageFailed)?;
        for row in rows {
            let (entity_id, folder_id) = row.map_err(|_| DomainError::StorageFailed)?;
            recent
                .entry(entity_id)
                .or_insert_with(Vec::new)
                .push(folder_id);
        }
    }
    Ok(recent)
}

pub(super) fn entities_page(
    store: &SqliteTransferStore,
    account: &str,
    kind: &str,
    sort: EntitySort,
    after: Option<&str>,
    query: Option<&str>,
    limit: u32,
) -> Result<EntityPage, DomainError> {
    let Some(kind_value) = parse_kind(kind) else {
        return Err(DomainError::InvalidInput);
    };
    let account = account.to_owned();
    let kind = kind.to_owned();
    let cursor = cursor_parts(after);
    let query = query
        .map(|value| fold_facet_query(value.trim()))
        .filter(|value| !value.is_empty())
        .map(|value| {
            value
                .replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_")
        });
    store.call_search_read(move |conn| {
        let (cursor_sql, order) = match sort {
            EntitySort::Count => (
                cursor
                    .as_ref()
                    .map(|_| {
                        "AND (cnt<?3 OR (cnt=?3 AND e.entity_id>?4))"
                    })
                    .unwrap_or(""),
                "cnt DESC,e.name COLLATE NOCASE,e.entity_id ASC",
            ),
            EntitySort::Name => (
                cursor
                    .as_ref()
                    .map(|_| {
                        "AND (e.name COLLATE NOCASE>?3 OR (e.name COLLATE NOCASE=?3 AND e.entity_id>?4))"
                    })
                    .unwrap_or(""),
                "e.name COLLATE NOCASE,e.entity_id ASC",
            ),
        };
        let sql = ENTITIES_SQL
            .replace("__CURSOR__", cursor_sql)
            .replace("__ORDER__", order);
        let mut values = vec![
            Value::Text(account.clone()),
            Value::Text(kind.clone()),
        ];
        if let Some((value, entity_id)) = &cursor {
            values.push(Value::Text(value.clone()));
            values.push(Value::Integer(*entity_id));
        }
        let pattern = query.map(|value| Value::Text(format!("%{value}%"))).unwrap_or(Value::Null);
        values.push(pattern.clone());
        values.push(pattern.clone());
        values.push(Value::Integer(i64::from(limit) + 1));
        let mut stmt = conn
            .prepare(&sql)
            .map_err(|_| DomainError::StorageFailed)?;
        let rows = stmt
            .query_map(params_from_iter(values.iter()), |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, i64>(3)?,
                ))
            })
            .map_err(|_| DomainError::StorageFailed)?;
        let mut keyed = rows
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| DomainError::StorageFailed)?;
        drop(stmt);
        let has_more = keyed.len() > limit as usize;
        if has_more {
            keyed.pop();
        }
        let next_cursor = if has_more {
            keyed.last().map(|row| match sort {
                EntitySort::Count => format!("{}\0{}", row.3, row.0),
                EntitySort::Name => format!("{}\0{}", row.1, row.0),
            })
        } else {
            None
        };
        let ids: Vec<i64> = keyed.iter().map(|row| row.0).collect();
        let needs_recent = matches!(
            kind_value,
            EntityKind::Series | EntityKind::Studio | EntityKind::Label
        );
        let recent = if needs_recent {
            recent_for(conn, &account, &kind, &ids)?
        } else {
            Default::default()
        };
        let items = keyed
            .into_iter()
            .map(|(entity_id, name, avatar_entry_id, count)| EntityPageItem {
                entity_id,
                kind: kind_value,
                name,
                count: count.max(0) as u64,
                avatar_entry_id,
                recent_folder_ids: recent.get(&entity_id).cloned().unwrap_or_default(),
            })
            .collect();
        let total: i64 = conn
            .query_row(COUNT_SQL, params![account, kind, pattern, pattern], |row| row.get(0))
            .map_err(|_| DomainError::StorageFailed)?;
        Ok(EntityPage {
            items,
            next_cursor,
            total: total.max(0) as u64,
        })
    })
}

fn entity_ref(row: &rusqlite::Row<'_>) -> rusqlite::Result<(String, EntityRef)> {
    Ok((
        row.get(0)?,
        EntityRef {
            entity_id: row.get(1)?,
            name: row.get(2)?,
            avatar_entry_id: row.get(3)?,
        },
    ))
}

pub(super) fn work_detail(
    store: &SqliteTransferStore,
    account: &str,
    folder_id: &str,
) -> Result<WorkDetail, DomainError> {
    let keys = [account.to_owned(), folder_id.to_owned()];
    store.call_search_read(move |conn| {
        let base = conn
            .query_row(DETAIL_SQL, params![keys[0], keys[1]], |row| {
                Ok((
                    row.get::<_, Option<String>>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, Option<String>>(4)?,
                    row.get::<_, Option<i64>>(5)?,
                    row.get::<_, Option<f64>>(6)?,
                    row.get::<_, Option<String>>(7)?,
                    row.get::<_, Option<String>>(8)?,
                    row.get::<_, String>(9)?,
                ))
            })
            .optional()
            .map_err(|_| DomainError::StorageFailed)?
            .ok_or(DomainError::DriveNotFound)?;
        let mut detail = WorkDetail {
            folder_id: keys[1].clone(),
            code: base.0,
            manual_code: base.1,
            title: base.2,
            original_title: base.3,
            release_date: base.4,
            runtime_min: base.5.and_then(|value| value.try_into().ok()),
            rating: base.6,
            plot: base.7,
            source: base.8,
            state: parse_state(&base.9)?,
            actors: vec![],
            directors: vec![],
            tags: vec![],
            series: None,
            studio: None,
            label: None,
        };
        let mut stmt = conn
            .prepare(WORK_ENTITY_SQL)
            .map_err(|_| DomainError::StorageFailed)?;
        let rows = stmt
            .query_map(params![keys[0], keys[1]], entity_ref)
            .map_err(|_| DomainError::StorageFailed)?;
        for row in rows {
            let (kind, value) = row.map_err(|_| DomainError::StorageFailed)?;
            match kind.as_str() {
                "actor" => detail.actors.push(value),
                "director" => detail.directors.push(value),
                "tag" => detail.tags.push(value),
                "series" => detail.series = Some(value),
                "studio" => detail.studio = Some(value),
                "label" => detail.label = Some(value),
                _ => return Err(DomainError::StorageFailed),
            }
        }
        Ok(detail)
    })
}
