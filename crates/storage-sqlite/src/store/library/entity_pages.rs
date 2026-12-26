use super::{SqliteTransferStore, works::parse_state};
use mypikpak_core::library::fold_facet_query;
use mypikpak_domain::{
    error::DomainError,
    library::{EntityKind, EntityPage, EntityPageItem, EntityRef, EntitySort, WorkDetail},
};
use rusqlite::{Connection, OptionalExtension, params, params_from_iter, types::Value};
use std::collections::HashMap;

/// L28: pages on the maintained `library_entities.work_count` (kept by the
/// `library_we_count_*` triggers), so no page aggregates the kind partition.
const ENTITIES_SQL: &str = "SELECT e.entity_id,e.name,e.avatar_entry_id,e.work_count,p.checked_at
FROM library_entities AS e INDEXED BY idx_library_entities_count
LEFT JOIN library_actor_photos AS p INDEXED BY idx_library_actor_photos_state
  ON p.account_scope=e.account_scope AND p.folded_name=e.folded_name AND p.state='ok'
WHERE e.account_scope=?1 AND e.kind=?2 AND e.work_count>0
__CURSOR__
AND (? IS NULL OR e.folded_name LIKE ? ESCAPE '\\')
ORDER BY __ORDER__
LIMIT ?";

const COUNT_SQL: &str = "SELECT count(*) FROM library_entities AS e INDEXED BY idx_library_entities_count
WHERE e.account_scope=?1 AND e.kind=?2 AND e.work_count>0 AND (?3 IS NULL OR e.folded_name LIKE ?4 ESCAPE '\\')";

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

pub(super) const WORK_ENTITY_SQL: &str = "SELECT e.kind,e.entity_id,e.name,e.avatar_entry_id,p.checked_at
FROM library_work_entities AS we
JOIN library_entities AS e
  ON e.account_scope=we.account_scope AND e.entity_id=we.entity_id AND e.kind=we.kind
LEFT JOIN library_actor_photos AS p INDEXED BY idx_library_actor_photos_state
  ON e.kind='actor' AND p.account_scope=e.account_scope AND p.folded_name=e.folded_name AND p.state='ok'
WHERE we.account_scope=?1 AND we.folder_id=?2
ORDER BY we.kind,we.ord,e.entity_id";

const BATCH_WORK_ENTITY_SQL: &str =
    "SELECT we.folder_id,e.kind,e.entity_id,e.name,e.avatar_entry_id
FROM library_work_entities AS we
JOIN library_entities AS e
  ON e.account_scope=we.account_scope AND e.entity_id=we.entity_id AND e.kind=we.kind
WHERE we.account_scope=?1 AND we.folder_id IN (__IDS__)
ORDER BY we.folder_id,we.kind,we.ord,e.entity_id";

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

pub(super) fn entities_query(sort: EntitySort, has_cursor: bool) -> String {
    let (cursor_sql, order) = match sort {
        EntitySort::Count => (
            if has_cursor {
                "AND (e.work_count<?3 OR (e.work_count=?3 AND e.entity_id>?4))"
            } else {
                ""
            },
            "e.work_count DESC,e.entity_id ASC",
        ),
        EntitySort::Name => (
            if has_cursor {
                "AND (e.name COLLATE NOCASE>?3 OR (e.name COLLATE NOCASE=?3 AND e.entity_id>?4))"
            } else {
                ""
            },
            "e.name COLLATE NOCASE,e.entity_id ASC",
        ),
    };
    ENTITIES_SQL
        .replace("__CURSOR__", cursor_sql)
        .replace("__ORDER__", order)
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
    let first_page = after.is_none();
    let query = query
        .map(|value| fold_facet_query(value.trim()))
        .filter(|value| !value.is_empty())
        .map(|value| {
            value
                .replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_")
        });
    let missing_photos_eligible = kind_value == EntityKind::Actor && first_page && query.is_none();
    let now_ms = super::super::now_ms() as i64;
    store.call_search_read(move |conn| {
        let sql = entities_query(sort, cursor.is_some());
        let mut values = vec![Value::Text(account.clone()), Value::Text(kind.clone())];
        if let Some((value, entity_id)) = &cursor {
            values.push(Value::Text(value.clone()));
            values.push(Value::Integer(*entity_id));
        }
        let pattern = query
            .map(|value| Value::Text(format!("%{value}%")))
            .unwrap_or(Value::Null);
        values.push(pattern.clone());
        values.push(pattern.clone());
        values.push(Value::Integer(i64::from(limit) + 1));
        let mut stmt = conn.prepare(&sql).map_err(|_| DomainError::StorageFailed)?;
        let rows = stmt
            .query_map(params_from_iter(values.iter()), |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, Option<i64>>(4)?,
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
            .map(
                |(entity_id, name, avatar_entry_id, count, photo_at)| EntityPageItem {
                    entity_id,
                    kind: kind_value,
                    name,
                    count: count.max(0) as u64,
                    avatar_entry_id,
                    photo_at: if kind_value == EntityKind::Actor {
                        photo_at
                    } else {
                        None
                    },
                    recent_folder_ids: recent.get(&entity_id).cloned().unwrap_or_default(),
                },
            )
            .collect();
        let total = if first_page {
            Some(
                conn.query_row(COUNT_SQL, params![account, kind, pattern, pattern], |row| {
                    row.get::<_, i64>(0)
                })
                .map_err(|_| DomainError::StorageFailed)?
                .max(0) as u64,
            )
        } else {
            None
        };
        let missing_photos = if missing_photos_eligible {
            Some(super::photos::missing_count_with(conn, &account, now_ms)?)
        } else {
            None
        };
        Ok(EntityPage {
            items,
            next_cursor,
            total,
            missing_photos,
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
            photo_at: row.get(4)?,
        },
    ))
}

#[derive(Default)]
struct DetailFields {
    code: Option<String>,
    manual_code: Option<String>,
    title: Option<String>,
    original_title: Option<String>,
    release_date: Option<String>,
    runtime_min: Option<u32>,
    rating: Option<f64>,
    plot: Option<String>,
    source: Option<String>,
    state: Option<String>,
}

impl DetailFields {
    /// Reads code..state in `DETAIL_SQL` order starting at `offset`.
    fn read(row: &rusqlite::Row<'_>, offset: usize) -> rusqlite::Result<Self> {
        Ok(Self {
            code: row.get(offset)?,
            manual_code: row.get(offset + 1)?,
            title: row.get(offset + 2)?,
            original_title: row.get(offset + 3)?,
            release_date: row.get(offset + 4)?,
            runtime_min: row.get(offset + 5)?,
            rating: row.get(offset + 6)?,
            plot: row.get(offset + 7)?,
            source: row.get(offset + 8)?,
            state: row.get(offset + 9)?,
        })
    }

    fn into_detail(self, folder_id: String) -> Result<WorkDetail, DomainError> {
        Ok(WorkDetail {
            folder_id,
            code: self.code,
            manual_code: self.manual_code,
            title: self.title,
            original_title: self.original_title,
            release_date: self.release_date,
            runtime_min: self.runtime_min,
            rating: self.rating,
            plot: self.plot,
            source: self.source,
            state: parse_state(self.state.as_deref().unwrap_or(""))?,
            actors: vec![],
            directors: vec![],
            tags: vec![],
            series: None,
            studio: None,
            label: None,
        })
    }
}

fn push_entity(detail: &mut WorkDetail, kind: &str, value: EntityRef) -> Result<(), DomainError> {
    match kind {
        "actor" => detail.actors.push(value),
        "director" => detail.directors.push(value),
        "tag" => detail.tags.push(value),
        "series" => detail.series = Some(value),
        "studio" => detail.studio = Some(value),
        "label" => detail.label = Some(value),
        _ => return Err(DomainError::StorageFailed),
    }
    Ok(())
}

pub(super) fn work_detail(
    store: &SqliteTransferStore,
    account: &str,
    folder_id: &str,
) -> Result<WorkDetail, DomainError> {
    let keys = [account.to_owned(), folder_id.to_owned()];
    store.call_search_read(move |conn| {
        let fields = conn
            .query_row(DETAIL_SQL, params![keys[0], keys[1]], |row| {
                DetailFields::read(row, 0)
            })
            .optional()
            .map_err(|_| DomainError::StorageFailed)?
            .ok_or(DomainError::DriveNotFound)?;
        let mut detail = fields.into_detail(keys[1].clone())?;
        let mut stmt = conn
            .prepare(WORK_ENTITY_SQL)
            .map_err(|_| DomainError::StorageFailed)?;
        let rows = stmt
            .query_map(params![keys[0], keys[1]], entity_ref)
            .map_err(|_| DomainError::StorageFailed)?;
        for row in rows {
            let (kind, value) = row.map_err(|_| DomainError::StorageFailed)?;
            push_entity(&mut detail, &kind, value)?;
        }
        Ok(detail)
    })
}

/// L31: one call for the tag dialog instead of one `workDetail` invoke per work.
pub(super) fn work_details(
    store: &SqliteTransferStore,
    account: &str,
    folder_ids: &[String],
) -> Result<Vec<WorkDetail>, DomainError> {
    let account = account.to_owned();
    let folder_ids = folder_ids.to_vec();
    store.call_search_read(move |conn| {
        let mut details: HashMap<String, WorkDetail> = HashMap::new();
        for chunk in folder_ids.chunks(400) {
            let ids = vec!["?"; chunk.len()].join(",");
            let sql = format!(
                "SELECT folder_id,code,manual_code,title,original_title,release_date,runtime_min,rating,plot,source,state FROM library_works WHERE account_scope=? AND visible=1 AND folder_id IN ({ids})"
            );
            let mut values = vec![Value::Text(account.clone())];
            values.extend(chunk.iter().cloned().map(Value::Text));
            let mut stmt = conn.prepare(&sql).map_err(|_| DomainError::StorageFailed)?;
            let rows = stmt
                .query_map(params_from_iter(values.iter()), |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        DetailFields::read(row, 1)?,
                    ))
                })
                .map_err(|_| DomainError::StorageFailed)?;
            for row in rows {
                let (folder_id, fields) = row.map_err(|_| DomainError::StorageFailed)?;
                details.insert(folder_id.clone(), fields.into_detail(folder_id)?);
            }
            let entity_sql = BATCH_WORK_ENTITY_SQL.replace("__IDS__", &ids);
            let mut stmt = conn
                .prepare(&entity_sql)
                .map_err(|_| DomainError::StorageFailed)?;
            let rows = stmt
                .query_map(params_from_iter(values.iter()), |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        EntityRef {
                            entity_id: row.get(2)?,
                            name: row.get(3)?,
                            avatar_entry_id: row.get(4)?,
                            photo_at: None,
                        },
                    ))
                })
                .map_err(|_| DomainError::StorageFailed)?;
            for row in rows {
                let (folder_id, kind, value) = row.map_err(|_| DomainError::StorageFailed)?;
                if let Some(detail) = details.get_mut(&folder_id) {
                    push_entity(detail, &kind, value)?;
                }
            }
        }
        Ok(folder_ids
            .iter()
            .filter_map(|id| details.remove(id))
            .collect())
    })
}

#[cfg(test)]
mod h0_tests {
    use crate::store::SqliteTransferStore;
    use mypikpak_core::library::LibraryStore;
    use mypikpak_domain::library::EntitySort;
    use rusqlite::Connection;

    fn setup() -> (tempfile::TempDir, SqliteTransferStore, Connection) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.sqlite3");
        let store = SqliteTransferStore::open(&path).unwrap();
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(
            "INSERT INTO library_works(account_scope,folder_id,root_id,state,visible,code,title,discovered_at,updated_at) VALUES
               ('a','w1','r','scraped',1,'ABP-1','One',1,1),
               ('a','w2','r','scraped',1,'ABP-2','Two',2,1),
               ('a','w3','r','scraped',1,'ABP-3','Three',3,1),
               ('a','w4','r','scraped',1,'ABP-4','Four',4,1);
             INSERT INTO library_entities(entity_id,account_scope,kind,name,folded_name) VALUES
               (1,'a','actor','Ada','ada'),(2,'a','actor','Bob','bob'),
               (3,'a','actor','Cid','cid'),(4,'a','actor','Dee','dee'),
               (20,'a','series','Ser','ser'),(10,'a','tag','TagA','taga'),(11,'a','tag','TagB','tagb');
             INSERT INTO library_work_entities(account_scope,folder_id,entity_id,kind,ord) VALUES
               ('a','w1',20,'series',0),('a','w1',1,'actor',0),('a','w1',10,'tag',0),('a','w1',11,'tag',1),
               ('a','w2',1,'actor',0),('a','w3',1,'actor',0),
               ('a','w4',2,'actor',0),('a','w4',3,'actor',1);",
        )
        .unwrap();
        (dir, store, conn)
    }

    /// L28: entity pages page on the maintained work_count and count only the
    /// first page; a cross join over the links is never used.
    #[test]
    fn h0_l28_entities_page_uses_work_count() {
        let (_dir, store, conn) = setup();
        let counts: Vec<(i64, i64)> = conn
            .prepare("SELECT entity_id,work_count FROM library_entities WHERE kind='actor' ORDER BY entity_id")
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(counts, [(1, 3), (2, 1), (3, 1), (4, 0)]);

        let sql = super::entities_query(EntitySort::Count, false);
        assert!(sql.contains("e.work_count>0"), "{sql}");
        assert!(!sql.contains("library_work_entities"), "{sql}");
        let plan = conn
            .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
            .unwrap()
            .query_map(
                rusqlite::params![
                    "a",
                    "actor",
                    rusqlite::types::Value::Null,
                    rusqlite::types::Value::Null,
                    2_i64
                ],
                |row| row.get::<_, String>(3),
            )
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
            .join("\n");
        assert!(plan.contains("idx_library_entities_count"), "{plan}");
        assert!(!plan.contains("library_work_entities"), "{plan}");

        let first =
            LibraryStore::entities_page(&store, "a", "actor", EntitySort::Count, None, None, 2)
                .unwrap();
        assert_eq!(
            first
                .items
                .iter()
                .map(|item| item.entity_id)
                .collect::<Vec<_>>(),
            [1, 2]
        );
        assert_eq!(first.items[0].count, 3);
        assert_eq!(first.total, Some(3));
        let cursor = first.next_cursor.expect("second page exists");
        let second = LibraryStore::entities_page(
            &store,
            "a",
            "actor",
            EntitySort::Count,
            Some(&cursor),
            None,
            2,
        )
        .unwrap();
        assert_eq!(
            second
                .items
                .iter()
                .map(|item| item.entity_id)
                .collect::<Vec<_>>(),
            [3]
        );
        assert_eq!(second.total, None);

        let by_name =
            LibraryStore::entities_page(&store, "a", "actor", EntitySort::Name, None, None, 10)
                .unwrap();
        assert_eq!(
            by_name
                .items
                .iter()
                .map(|item| item.name.as_str())
                .collect::<Vec<_>>(),
            ["Ada", "Bob", "Cid"]
        );
        assert_eq!(by_name.total, Some(3));

        // The trigger keeps work_count in step with link changes.
        conn.execute(
            "DELETE FROM library_work_entities WHERE account_scope='a' AND folder_id='w4' AND entity_id=2",
            [],
        )
        .unwrap();
        let after =
            LibraryStore::entities_page(&store, "a", "actor", EntitySort::Count, None, None, 10)
                .unwrap();
        assert_eq!(after.total, Some(2));
        assert_eq!(
            after
                .items
                .iter()
                .map(|item| item.entity_id)
                .collect::<Vec<_>>(),
            [1, 3]
        );
    }

    /// L31: one batch read returns the same details as the single-work read.
    #[test]
    fn h0_l31_batch_work_details_single_call() {
        let (_dir, store, _conn) = setup();
        let details = LibraryStore::work_details(
            &store,
            "a",
            &["w3".to_owned(), "w1".to_owned(), "missing".to_owned()],
        )
        .unwrap();
        assert_eq!(
            details
                .iter()
                .map(|detail| detail.folder_id.as_str())
                .collect::<Vec<_>>(),
            ["w3", "w1"]
        );
        assert_eq!(details[0].code.as_deref(), Some("ABP-3"));
        assert_eq!(
            details[0]
                .actors
                .iter()
                .map(|actor| actor.name.as_str())
                .collect::<Vec<_>>(),
            ["Ada"]
        );
        assert_eq!(
            details[1]
                .tags
                .iter()
                .map(|tag| tag.name.as_str())
                .collect::<Vec<_>>(),
            ["TagA", "TagB"]
        );
        assert_eq!(
            details[1]
                .series
                .as_ref()
                .map(|series| series.name.as_str()),
            Some("Ser")
        );
        let single = LibraryStore::work_detail(&store, "a", "w1").unwrap();
        assert_eq!(details[1], single);
    }
}
