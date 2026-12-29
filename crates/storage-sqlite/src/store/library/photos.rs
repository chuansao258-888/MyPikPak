use super::{SqliteTransferStore, db};
use mypikpak_core::library::ports::{
    ActorPhotoRef, ActorPhotoRow, MissingPhotoActor, PhotoWorkCode,
};
use mypikpak_domain::{error::DomainError, limits::ACTOR_PHOTO_NONE_FRESH_MS};
use rusqlite::{Connection, OptionalExtension, params, params_from_iter, types::Value};

/// APH-R3: the single missing-photo predicate. `?2` is the freshness cutoff
/// (`now_ms - ACTOR_PHOTO_NONE_FRESH_MS`).
const MISSING_PREDICATE: &str = "e.kind='actor' AND e.work_count>0 AND e.avatar_entry_id IS NULL
AND NOT EXISTS (
  SELECT 1 FROM library_actor_photos AS p INDEXED BY idx_library_actor_photos_state
  WHERE p.account_scope=e.account_scope AND p.folded_name=e.folded_name AND p.state='ok'
)
AND NOT EXISTS (
  SELECT 1 FROM library_actor_photos AS p INDEXED BY idx_library_actor_photos_state
  WHERE p.account_scope=e.account_scope AND p.folded_name=e.folded_name
    AND p.state='none' AND p.checked_at>=?2 AND p.work_count=e.work_count
)";

const MISSING_ACTORS_SQL: &str = "SELECT e.entity_id,e.name,e.work_count
FROM library_entities AS e INDEXED BY idx_library_entities_count
WHERE e.account_scope=?1 AND __MISSING__
ORDER BY e.work_count DESC,e.entity_id ASC
LIMIT ?3";

const MISSING_COUNT_SQL: &str = "SELECT count(*)
FROM library_entities AS e INDEXED BY idx_library_entities_count
WHERE e.account_scope=?1 AND __MISSING__";

const WORK_CODES_SQL: &str = "SELECT r.entity_id,r.code,r.code_kind FROM (
SELECT we.entity_id AS entity_id,
       coalesce(nullif(w.manual_code,''),w.code) AS code,
       w.code_kind AS code_kind,
       ROW_NUMBER() OVER (
         PARTITION BY we.entity_id
         ORDER BY w.release_date DESC,w.discovered_at DESC,w.folder_id
       ) AS rn
FROM library_work_entities AS we INDEXED BY idx_library_we_entity
JOIN library_works AS w
  ON w.account_scope=we.account_scope AND w.folder_id=we.folder_id AND w.visible=1
WHERE we.account_scope=?1 AND we.kind='actor' AND we.entity_id IN (__IDS__)
  AND coalesce(nullif(w.manual_code,''),w.code) IS NOT NULL
  AND coalesce(nullif(w.manual_code,''),w.code)<>''
) AS r
WHERE r.rn<=3
ORDER BY r.entity_id,r.rn";

const SAVE_SQL: &str =
    "INSERT INTO library_actor_photos(account_scope,folded_name,state,checked_at,work_count,image)
VALUES(?1,?2,?3,?4,?5,?6)
ON CONFLICT(account_scope,folded_name) DO UPDATE SET
  state=excluded.state,
  checked_at=excluded.checked_at,
  work_count=excluded.work_count,
  image=excluded.image
WHERE excluded.checked_at>=library_actor_photos.checked_at
  AND NOT (excluded.state='none' AND library_actor_photos.state='ok')";

const ACTOR_PHOTO_SQL: &str = "SELECT image FROM library_actor_photos
WHERE account_scope=?1 AND folded_name=?2 AND state='ok'";

// LC-98 R2: the primary key answers whether an image exists without reading it.
const HAS_ACTOR_PHOTO_SQL: &str = "SELECT EXISTS(SELECT 1 FROM library_actor_photos
WHERE account_scope=?1 AND folded_name=?2 AND state='ok')";

const ACTOR_PHOTOS_SQL: &str = "SELECT e.entity_id,p.checked_at,p.image
FROM library_entities AS e
JOIN library_actor_photos AS p
  ON p.account_scope=e.account_scope AND p.folded_name=e.folded_name AND p.state='ok'
WHERE e.account_scope=?1 AND e.kind='actor' AND e.entity_id IN (__IDS__)";

// The asked performers first, by their id: with many ids the planner else walks every photo.
const ACTOR_PHOTO_REFS_SQL: &str = "SELECT e.entity_id,p.checked_at
FROM library_entities AS e NOT INDEXED
CROSS JOIN library_actor_photos AS p INDEXED BY idx_library_actor_photos_state
  ON p.account_scope=e.account_scope AND p.folded_name=e.folded_name AND p.state='ok'
WHERE e.account_scope=?1 AND e.kind='actor' AND e.entity_id IN (__IDS__)";

const PRUNE_SQL: &str = "DELETE FROM library_actor_photos INDEXED BY idx_library_actor_photos_state
WHERE account_scope=?1
AND NOT EXISTS (
  SELECT 1 FROM library_entities AS e
  WHERE e.account_scope=library_actor_photos.account_scope
    AND e.kind='actor' AND e.work_count>0
    AND e.folded_name=library_actor_photos.folded_name
)";

fn cutoff(now_ms: i64) -> i64 {
    now_ms.saturating_sub(ACTOR_PHOTO_NONE_FRESH_MS)
}

pub(super) fn missing_count_with(
    conn: &Connection,
    account: &str,
    now_ms: i64,
) -> Result<u64, DomainError> {
    let sql = MISSING_COUNT_SQL.replace("__MISSING__", MISSING_PREDICATE);
    let count: i64 = conn
        .query_row(&sql, params![account, cutoff(now_ms)], |row| row.get(0))
        .map_err(db)?;
    Ok(count.max(0) as u64)
}

// reuse-ignore: SQL of the APH-R3 list; the actor loop of core is its caller
pub(super) fn missing_photo_actors(
    store: &SqliteTransferStore,
    account: &str,
    now_ms: i64,
    limit: u32,
) -> Result<Vec<MissingPhotoActor>, DomainError> {
    let account = account.to_owned();
    let now = cutoff(now_ms);
    let limit = i64::from(limit);
    store.call_search_read(move |conn| {
        let sql = MISSING_ACTORS_SQL.replace("__MISSING__", MISSING_PREDICATE);
        let mut stmt = conn.prepare(&sql).map_err(db)?;
        let rows = stmt
            .query_map(params![account, now, limit], |row| {
                let (entity_id, name, work_count) = super::entity_id_name_count(row)?;
                Ok(MissingPhotoActor {
                    entity_id,
                    name,
                    work_count,
                })
            })
            .map_err(db)?;
        rows.collect::<rusqlite::Result<Vec<_>>>().map_err(db)
    })
}

pub(super) fn missing_photo_count(
    store: &SqliteTransferStore,
    account: &str,
    now_ms: i64,
) -> Result<u64, DomainError> {
    let account = account.to_owned();
    store.call_search_read(move |conn| missing_count_with(conn, &account, now_ms))
}

pub(super) fn photo_work_codes(
    store: &SqliteTransferStore,
    account: &str,
    entity_ids: &[i64],
) -> Result<Vec<PhotoWorkCode>, DomainError> {
    let account = account.to_owned();
    let entity_ids = entity_ids.to_vec();
    store.call_search_read(move |conn| {
        let mut rows = Vec::new();
        for chunk in entity_ids.chunks(400) {
            if chunk.is_empty() {
                continue;
            }
            let ids = vec!["?"; chunk.len()].join(",");
            let sql = WORK_CODES_SQL.replace("__IDS__", &ids);
            let mut values = vec![Value::Text(account.clone())];
            values.extend(chunk.iter().map(|id| Value::Integer(*id)));
            let mut stmt = conn.prepare(&sql).map_err(db)?;
            let chunk_rows = stmt
                .query_map(params_from_iter(values.iter()), |row| {
                    Ok(PhotoWorkCode {
                        entity_id: row.get(0)?,
                        code: row.get(1)?,
                        code_kind: row.get(2)?,
                    })
                })
                .map_err(db)?;
            for row in chunk_rows {
                rows.push(row.map_err(db)?);
            }
        }
        Ok(rows)
    })
}

pub(super) fn save_actor_photo(
    store: &SqliteTransferStore,
    account: &str,
    folded_name: &str,
    state: &str,
    checked_at: i64,
    work_count: u64,
    image: Option<&[u8]>,
) -> Result<(), DomainError> {
    let account = account.to_owned();
    let folded_name = folded_name.to_owned();
    let state = state.to_owned();
    let image = image.map(<[u8]>::to_vec);
    let work_count = i64::try_from(work_count).map_err(|_| DomainError::InvalidInput)?;
    store.call_search_background(move |conn| {
        conn.execute(
            SAVE_SQL,
            params![account, folded_name, state, checked_at, work_count, image],
        )
        .map(|_| ())
        .map_err(db)
    })
}

pub(super) fn actor_photo(
    store: &SqliteTransferStore,
    account: &str,
    folded_name: &str,
) -> Result<Option<Vec<u8>>, DomainError> {
    let keys = [account.to_owned(), folded_name.to_owned()];
    store.call_search_read(move |conn| {
        conn.query_row(ACTOR_PHOTO_SQL, keys, |row| row.get(0))
            .optional()
            .map_err(db)
    })
}

pub(super) fn has_actor_photo(
    store: &SqliteTransferStore,
    account: &str,
    folded_name: &str,
) -> Result<bool, DomainError> {
    let keys = [account.to_owned(), folded_name.to_owned()];
    store.call_search_read(move |conn| {
        conn.query_row(HAS_ACTOR_PHOTO_SQL, keys, |row| row.get(0))
            .map_err(db)
    })
}

pub(super) fn actor_photos(
    store: &SqliteTransferStore,
    account: &str,
    entity_ids: &[i64],
) -> Result<Vec<ActorPhotoRow>, DomainError> {
    let account = account.to_owned();
    let entity_ids = entity_ids.to_vec();
    store.call_search_read(move |conn| {
        let mut rows = Vec::new();
        for chunk in entity_ids.chunks(400) {
            if chunk.is_empty() {
                continue;
            }
            let ids = vec!["?"; chunk.len()].join(",");
            let sql = ACTOR_PHOTOS_SQL.replace("__IDS__", &ids);
            let mut values = vec![Value::Text(account.clone())];
            values.extend(chunk.iter().map(|id| Value::Integer(*id)));
            let mut stmt = conn.prepare(&sql).map_err(db)?;
            let chunk_rows = stmt
                .query_map(params_from_iter(values.iter()), |row| {
                    Ok(ActorPhotoRow {
                        entity_id: row.get(0)?,
                        photo_at: row.get(1)?,
                        image: row.get(2)?,
                    })
                })
                .map_err(db)?;
            for row in chunk_rows {
                rows.push(row.map_err(db)?);
            }
        }
        Ok(rows)
    })
}

// reuse-ignore: SQL side of the store port of the same name
pub(super) fn actor_photo_refs(
    store: &SqliteTransferStore,
    account: &str,
    entity_ids: &[i64],
) -> Result<Vec<ActorPhotoRef>, DomainError> {
    let account = account.to_owned();
    let entity_ids = entity_ids.to_vec();
    store.call_search_read(move |conn| {
        let mut rows = Vec::new();
        for chunk in entity_ids.chunks(400) {
            if chunk.is_empty() {
                continue;
            }
            let ids = vec!["?"; chunk.len()].join(",");
            let sql = ACTOR_PHOTO_REFS_SQL.replace("__IDS__", &ids);
            let mut values = vec![Value::Text(account.clone())];
            values.extend(chunk.iter().map(|id| Value::Integer(*id)));
            let mut stmt = conn.prepare(&sql).map_err(db)?;
            let chunk_rows = stmt
                .query_map(params_from_iter(values.iter()), |row| {
                    Ok(ActorPhotoRef {
                        entity_id: row.get(0)?,
                        photo_at: row.get(1)?,
                    })
                })
                .map_err(db)?;
            for row in chunk_rows {
                rows.push(row.map_err(db)?);
            }
        }
        Ok(rows)
    })
}

pub(super) fn prune_actor_photos(
    store: &SqliteTransferStore,
    account: &str,
) -> Result<(), DomainError> {
    let account = account.to_owned();
    store.call_search_background(move |conn| {
        conn.execute(PRUNE_SQL, [account]).map(|_| ()).map_err(db)
    })
}

#[cfg(test)]
mod plan_tests {
    use super::super::entity_pages::{WORK_ENTITY_SQL, entities_query};
    use super::*;
    use crate::migrations;
    use mypikpak_domain::library::EntitySort;
    use rusqlite::Connection;

    fn fixture() -> Connection {
        let mut conn = Connection::open_in_memory().unwrap();
        migrations::apply(&mut conn, migrations::MIGRATIONS).unwrap();
        conn.execute_batch(
            "INSERT INTO library_works(account_scope,folder_id,root_id,state,visible,code,manual_code,release_date,discovered_at,updated_at)
             VALUES ('a','w1','r','scraped',1,'SSIS-001',NULL,'2026-01-01',1,1),
                    ('a','w2','r','scraped',1,'SSIS-002','MAN-2','2026-01-02',2,1);
             INSERT INTO library_entities(entity_id,account_scope,kind,name,folded_name,work_count)
             VALUES (1,'a','actor','A','a',2);
             INSERT INTO library_work_entities(account_scope,folder_id,entity_id,kind,ord)
             VALUES ('a','w1',1,'actor',0),('a','w2',1,'actor',1);",
        )
        .unwrap();
        conn
    }

    fn plan(conn: &Connection, sql: &str, values: &[Value]) -> String {
        crate::store::search::explain_query_plan(conn, sql, params_from_iter(values.iter()))
    }

    #[test]
    fn aph_r3_missing_predicate_uses_entity_count_and_photo_state_index() {
        let conn = fixture();
        let sql = MISSING_COUNT_SQL.replace("__MISSING__", MISSING_PREDICATE);
        let plan = plan(
            &conn,
            &sql,
            &[Value::Text("a".into()), Value::Integer(1_000)],
        );
        assert!(
            plan.contains("idx_library_entities_count"),
            "missing predicate entity index: {plan}"
        );
        assert!(
            plan.matches(PHOTO_STATE_SEARCH).count() == 2,
            "both missing predicate probes use the covering photo state index: {plan}"
        );
    }

    #[test]
    fn aph_r4_work_codes_use_we_entity_and_works_pk() {
        let conn = fixture();
        let sql = WORK_CODES_SQL.replace("__IDS__", "?");
        let plan = plan(&conn, &sql, &[Value::Text("a".into()), Value::Integer(1)]);
        assert!(
            plan.contains("idx_library_we_entity"),
            "work codes entity index: {plan}"
        );
        assert!(
            plan.contains("SEARCH w USING PRIMARY KEY"),
            "work codes works primary key: {plan}"
        );
    }

    #[test]
    fn aph_r1_actor_photos_use_entity_pk_and_photo_pk() {
        let conn = fixture();
        let sql = ACTOR_PHOTOS_SQL.replace("__IDS__", "?");
        let plan = plan(&conn, &sql, &[Value::Text("a".into()), Value::Integer(1)]);
        assert!(
            plan.contains("SEARCH p USING PRIMARY KEY"),
            "actor_photos photo primary key: {plan}"
        );
        assert!(
            plan.contains("SEARCH e USING INTEGER PRIMARY KEY"),
            "actor_photos entity primary key: {plan}"
        );
    }

    #[test]
    fn aph_r9_prune_uses_the_unique_name_index_not_a_scan() {
        let conn = fixture();
        let plan = plan(&conn, PRUNE_SQL, &[Value::Text("a".into())]);
        assert!(
            plan.contains("SEARCH e USING INDEX sqlite_autoindex_library_entities_1"),
            "prune must seek the unique (account, kind, folded_name) index: {plan}"
        );
        assert!(!plan.contains("SCAN"), "prune must not scan actors: {plan}");
        assert!(
            plan.contains("SEARCH library_actor_photos USING INDEX idx_library_actor_photos_state"),
            "prune candidate lookup uses the photo state index: {plan}"
        );
    }

    #[test]
    fn aph_r3_save_and_read_use_photo_primary_key() {
        let conn = fixture();
        let actor_plan = plan(
            &conn,
            ACTOR_PHOTO_SQL,
            &[Value::Text("a".into()), Value::Text("a".into())],
        );
        assert!(
            actor_plan.contains("PRIMARY KEY"),
            "actor_photo lookup uses photo primary key: {actor_plan}"
        );
        let has_plan = plan(
            &conn,
            HAS_ACTOR_PHOTO_SQL,
            &[Value::Text("a".into()), Value::Text("a".into())],
        );
        assert!(
            has_plan.contains("PRIMARY KEY"),
            "LC-98 local-photo question uses the photo primary key: {has_plan}"
        );
    }

    #[test]
    fn aph_r1_actor_photo_refs_use_entity_pk_and_photo_state_index_without_the_image_column() {
        let conn = fixture();
        assert!(!ACTOR_PHOTO_REFS_SQL.contains("image"));
        let sql = ACTOR_PHOTO_REFS_SQL.replace("__IDS__", "?");
        let plan = plan(&conn, &sql, &[Value::Text("a".into()), Value::Integer(1)]);
        assert!(
            plan.contains(PHOTO_STATE_SEARCH),
            "actor_photo_refs covering photo state index: {plan}"
        );
        assert!(
            plan.contains("SEARCH e USING INTEGER PRIMARY KEY"),
            "actor_photo_refs entity primary key: {plan}"
        );
    }

    const PHOTO_STATE_SEARCH: &str = "SEARCH p USING COVERING INDEX idx_library_actor_photos_state";

    fn assert_photo_query_plans(conn: &Connection) {
        let page_sql = entities_query(EntitySort::Count, false);
        // SQLite can choose the covering index without a hint on an empty database.
        for (sql, probes) in [
            (MISSING_PREDICATE, 2),
            (page_sql.as_str(), 1),
            (ACTOR_PHOTO_REFS_SQL, 1),
            (WORK_ENTITY_SQL, 1),
        ] {
            assert_eq!(
                sql.matches("INDEXED BY idx_library_actor_photos_state")
                    .count(),
                probes,
                "{sql}"
            );
        }

        let missing_sql = MISSING_COUNT_SQL.replace("__MISSING__", MISSING_PREDICATE);
        let missing_plan = plan(
            conn,
            &missing_sql,
            &[Value::Text("a".into()), Value::Integer(0)],
        );
        assert!(
            missing_plan.contains("idx_library_entities_count"),
            "{missing_plan}"
        );
        assert!(
            missing_plan.matches(PHOTO_STATE_SEARCH).count() == 2,
            "{missing_plan}"
        );
        let page_plan = plan(
            conn,
            &page_sql,
            &[
                Value::Text("a".into()),
                Value::Text("actor".into()),
                Value::Null,
                Value::Null,
                Value::Integer(5000),
            ],
        );
        assert!(
            page_plan.contains("idx_library_entities_count"),
            "{page_plan}"
        );
        assert!(
            page_plan.contains(PHOTO_STATE_SEARCH),
            "actor first page left join: {page_plan}"
        );
        // A page asks for 100 performers; one id alone gets a good plan in any case.
        let refs_sql = ACTOR_PHOTO_REFS_SQL.replace("__IDS__", &["?"; 100].join(","));
        let mut refs_values = vec![Value::Text("a".into())];
        refs_values.extend((1..=100).map(Value::Integer));
        let refs_plan = plan(conn, &refs_sql, &refs_values);
        assert!(
            refs_plan.contains(PHOTO_STATE_SEARCH),
            "100 addresses covering photo state index: {refs_plan}"
        );
        assert!(
            refs_plan.contains("SEARCH e USING INTEGER PRIMARY KEY"),
            "100 addresses entity primary key: {refs_plan}"
        );
        let photo_plan = plan(
            conn,
            ACTOR_PHOTO_SQL,
            &[Value::Text("a".into()), Value::Text("actor1".into())],
        );
        assert!(
            photo_plan.contains("PRIMARY KEY"),
            "one photo answer primary key: {photo_plan}"
        );
        let has_photo_plan = plan(
            conn,
            HAS_ACTOR_PHOTO_SQL,
            &[Value::Text("a".into()), Value::Text("actor1".into())],
        );
        assert!(
            has_photo_plan.contains("PRIMARY KEY"),
            "one local-photo question primary key: {has_photo_plan}"
        );
        let work_plan = plan(
            conn,
            WORK_ENTITY_SQL,
            &[Value::Text("a".into()), Value::Text("w1".into())],
        );
        assert!(
            work_plan.contains(PHOTO_STATE_SEARCH),
            "work detail covering photo state index: {work_plan}"
        );
        let missing_actors_sql = MISSING_ACTORS_SQL.replace("__MISSING__", MISSING_PREDICATE);
        let missing_actors_plan = plan(
            conn,
            &missing_actors_sql,
            &[
                Value::Text("a".into()),
                Value::Integer(0),
                Value::Integer(100),
            ],
        );
        assert!(
            missing_actors_plan.matches(PHOTO_STATE_SEARCH).count() == 2,
            "both missing actor probes use the covering photo state index: {missing_actors_plan}"
        );
    }

    #[test]
    fn aph_photo_query_plans_on_empty_database() {
        let mut conn = Connection::open_in_memory().unwrap();
        migrations::apply(&mut conn, migrations::MIGRATIONS).unwrap();
        assert_photo_query_plans(&conn);
    }

    #[test]
    fn aph_store_open_upgrades_version_32_before_photo_queries() {
        use mypikpak_core::library::LibraryStore;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photos-upgrade.sqlite");
        {
            let mut conn = Connection::open(&path).unwrap();
            migrations::apply(&mut conn, &migrations::MIGRATIONS[..32]).unwrap();
            let sql = MISSING_COUNT_SQL.replace("__MISSING__", MISSING_PREDICATE);
            let error = conn.prepare(&sql).err().unwrap();
            assert!(
                error
                    .to_string()
                    .contains("no such index: idx_library_actor_photos_state"),
                "{error}"
            );
        }

        let store = SqliteTransferStore::open(&path).unwrap();
        assert_eq!(store.missing_photo_count("a", 0).unwrap(), 0);
    }

    #[test]
    #[ignore = "perf: actor photos, 5k actors, 2k photos and 100 address rows"]
    fn aph_perf_photo_queries_stay_within_plan_budgets() {
        use crate::store::budget_support::budget;
        use mypikpak_core::library::LibraryStore;
        use std::time::{Duration, Instant};

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photos-perf.sqlite");
        let store = SqliteTransferStore::open(&path).unwrap();
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(
                "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<5000)
                 INSERT INTO library_entities(entity_id,account_scope,kind,name,folded_name,work_count)
                 SELECT i,'a','actor','Actor '||i,'actor'||i,1 FROM n;
                 WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<2000)
                 INSERT INTO library_actor_photos(account_scope,folded_name,state,checked_at,work_count,image)
                 SELECT 'a','actor'||i,'ok',1000,1,zeroblob(49152) FROM n;",
            )
            .unwrap();
        }
        let conn = Connection::open(&path).unwrap();
        assert_photo_query_plans(&conn);

        let _ = store.missing_photo_count("a", 1_000_000).unwrap();
        let mut best = Duration::MAX;
        for _ in 0..3 {
            let start = Instant::now();
            let count = store.missing_photo_count("a", 1_000_000).unwrap();
            best = best.min(start.elapsed());
            assert_eq!(count, 3000);
        }
        println!("missing_photo_count best-of-three: {best:?}");
        assert!(
            best <= budget(Duration::from_millis(20)),
            "missing_photo_count {best:?}"
        );

        let _ = store
            .entities_page("a", "actor", EntitySort::Count, None, None, 5000)
            .unwrap();
        let mut best = Duration::MAX;
        for _ in 0..3 {
            let start = Instant::now();
            let page = store
                .entities_page("a", "actor", EntitySort::Count, None, None, 5000)
                .unwrap();
            best = best.min(start.elapsed());
            assert_eq!(page.items.len(), 5000);
        }
        println!("actor first page best-of-three: {best:?}");
        assert!(
            best <= budget(Duration::from_millis(200)),
            "actor first page {best:?}"
        );

        let ids: Vec<i64> = (1..=100).collect();
        let _ = store.actor_photo_refs("a", &ids).unwrap();
        let mut best = Duration::MAX;
        for _ in 0..3 {
            let start = Instant::now();
            let rows = store.actor_photo_refs("a", &ids).unwrap();
            best = best.min(start.elapsed());
            assert_eq!(rows.len(), 100);
        }
        println!("100 photo addresses best-of-three: {best:?}");
        assert!(
            best <= budget(Duration::from_millis(20)),
            "100 addresses {best:?}"
        );

        let _ = store.actor_photo("a", "actor1").unwrap();
        let mut best = Duration::MAX;
        for _ in 0..3 {
            let start = Instant::now();
            let photo = store.actor_photo("a", "actor1").unwrap();
            best = best.min(start.elapsed());
            assert_eq!(photo.map(|bytes| bytes.len()), Some(49152));
        }
        println!("one photo answer best-of-three: {best:?}");
        assert!(
            best <= budget(Duration::from_millis(10)),
            "one photo answer {best:?}"
        );
    }
}
