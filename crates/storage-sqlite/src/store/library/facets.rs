use super::discover;
use super::works::filtered_where;
use crate::store::SqliteTransferStore;
use mypikpak_core::library::fold_facet_query;
use mypikpak_domain::{
    error::DomainError,
    library::{FacetFilter, FacetValue},
};
use rusqlite::{params_from_iter, types::Value};

/// L27: no filter other than the faceted kind itself. Entities are driven from
/// their own link index and only visible works are counted.
const FACETS_UNFILTERED_SQL: &str = "SELECT e.entity_id,e.name,count(*),e.avatar_entry_id FROM library_entities AS e CROSS JOIN library_work_entities AS we INDEXED BY idx_library_we_entity CROSS JOIN library_works AS w WHERE e.account_scope=? AND e.kind=? AND we.account_scope=e.account_scope AND we.entity_id=e.entity_id AND +we.kind=e.kind AND w.account_scope=we.account_scope AND w.folder_id=we.folder_id AND w.visible=1 AND (? IS NULL OR e.folded_name LIKE ? ESCAPE '\\') GROUP BY e.entity_id ORDER BY count(*) DESC,e.name COLLATE NOCASE,e.entity_id LIMIT ?";

/// L27: with a filter active the join starts from the filtered works, so the
/// `w` constraints apply before the entity links are expanded.
const FACETS_FILTERED_SQL: &str = "SELECT e.entity_id,e.name,count(*),e.avatar_entry_id FROM library_works AS w CROSS JOIN library_work_entities AS we CROSS JOIN library_entities AS e WHERE __FILTERS__ AND we.account_scope=w.account_scope AND we.folder_id=w.folder_id AND we.kind=? AND e.account_scope=we.account_scope AND e.entity_id=we.entity_id AND e.kind=we.kind AND (? IS NULL OR e.folded_name LIKE ? ESCAPE '\\') GROUP BY e.entity_id ORDER BY count(*) DESC,e.name COLLATE NOCASE,e.entity_id LIMIT ?";

fn escape_like(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

fn valid_kind(kind: &str) -> bool {
    matches!(
        kind,
        "actor" | "series" | "studio" | "label" | "director" | "tag"
    )
}

/// True when the filter constrains works beyond the kind being faceted.
fn filter_narrows_works(filter: &FacetFilter, omit_kind: &str) -> bool {
    filter.state.is_some()
        || filter.subtitle.is_some()
        || (omit_kind != "actor" && !filter.actor_ids.is_empty())
        || (omit_kind != "series" && filter.series_id.is_some())
        || (omit_kind != "studio" && filter.studio_id.is_some())
        || (omit_kind != "tag" && !filter.tag_ids.is_empty())
        || (omit_kind != "director" && !filter.director_ids.is_empty())
        || (omit_kind != "label" && filter.label_id.is_some())
}

/// L27: builds the statement and its bound values; unfiltered facets drive
/// from the entity links, filtered ones from the filtered works.
pub(super) fn facet_query(
    account: &str,
    filter: &FacetFilter,
    kind: &str,
    query: Option<&str>,
    limit: u32,
    generation: i64,
) -> (String, Vec<Value>) {
    let (filters, dimension_values) = filtered_where(account, filter, generation, Some(kind));
    let folded = query
        .map(|value| fold_facet_query(value.trim()))
        .filter(|value| !value.is_empty());
    let pattern = folded
        .map(|value| Value::Text(format!("%{}%", escape_like(&value))))
        .unwrap_or(Value::Null);
    let (sql, mut params) = if filter_narrows_works(filter, kind) {
        let mut params = dimension_values;
        params.push(Value::Text(kind.to_owned()));
        (FACETS_FILTERED_SQL.replace("__FILTERS__", &filters), params)
    } else {
        (
            FACETS_UNFILTERED_SQL.to_owned(),
            vec![
                Value::Text(account.to_owned()),
                Value::Text(kind.to_owned()),
            ],
        )
    };
    params.push(pattern.clone());
    params.push(pattern);
    params.push(Value::Integer(i64::from(limit)));
    (sql, params)
}

pub(super) fn facets(
    store: &SqliteTransferStore,
    account: &str,
    filter: &FacetFilter,
    kind: &str,
    query: Option<&str>,
    limit: u32,
) -> Result<Vec<FacetValue>, DomainError> {
    if !valid_kind(kind) {
        return Err(DomainError::InvalidInput);
    }
    let account = account.to_owned();
    let filter = filter.clone();
    let kind = kind.to_owned();
    let query = query.map(str::to_owned);
    store.call_search_read(move |conn| {
        let generation = discover::active_generation(conn, &account)?.unwrap_or(0);
        let (sql, params) = facet_query(
            &account,
            &filter,
            &kind,
            query.as_deref(),
            limit,
            generation,
        );
        let mut stmt = conn.prepare(&sql).map_err(|_| DomainError::StorageFailed)?;
        let rows = stmt
            .query_map(params_from_iter(params.iter()), |row| {
                Ok(FacetValue {
                    entity_id: row.get(0)?,
                    name: row.get(1)?,
                    count: row.get::<_, i64>(2)? as u64,
                    avatar_entry_id: row.get(3)?,
                })
            })
            .map_err(|_| DomainError::StorageFailed)?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|_| DomainError::StorageFailed)
    })
}

#[cfg(test)]
mod h0_tests {
    use crate::store::SqliteTransferStore;
    use mypikpak_core::library::LibraryStore;
    use mypikpak_domain::library::{FacetFilter, WorkState};
    use rusqlite::{Connection, types::Value};

    fn setup() -> (tempfile::TempDir, SqliteTransferStore, Connection) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.sqlite3");
        let store = SqliteTransferStore::open(&path).unwrap();
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(
            "INSERT INTO library_works(account_scope,folder_id,root_id,state,visible,code,discovered_at,updated_at) VALUES
               ('a','w1','r','failed',1,'A-1',1,1),('a','w2','r','scraped',1,'A-2',2,1);
             INSERT INTO library_entities(entity_id,account_scope,kind,name,folded_name) VALUES
               (1,'a','actor','Alice','alice'),(2,'a','actor','Bob','bob'),(3,'a','series','Series','series');
             INSERT INTO library_work_entities(account_scope,folder_id,entity_id,kind,ord) VALUES
               ('a','w1',3,'series',0),('a','w1',1,'actor',0),('a','w2',3,'series',0),('a','w2',2,'actor',0);",
        )
        .unwrap();
        (dir, store, conn)
    }

    fn explain(conn: &Connection, sql: &str, values: &[Value]) -> String {
        conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
            .unwrap()
            .query_map(rusqlite::params_from_iter(values.iter()), |row| {
                row.get::<_, String>(3)
            })
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
            .join("\n")
    }

    /// L27: with a filter the facet join starts from the filtered works and the
    /// redundant DISTINCT is gone; state facets are served by the new index.
    #[test]
    fn h0_l27_facets_driven_by_works_when_filtered() {
        let (_dir, store, conn) = setup();
        let filter = FacetFilter {
            series_id: Some(3),
            ..FacetFilter::default()
        };
        let (sql, values) = super::facet_query("a", &filter, "actor", None, 20, 0);
        assert!(!sql.to_uppercase().contains("DISTINCT"), "{sql}");
        let plan = explain(&conn, &sql, &values);
        assert!(
            plan.lines().next().unwrap_or("").contains("library_works"),
            "{plan}"
        );
        assert!(
            !plan
                .lines()
                .next()
                .unwrap_or("")
                .contains("library_entities"),
            "{plan}"
        );
        let facets = LibraryStore::facets(&store, "a", &filter, "actor", None, 20).unwrap();
        assert_eq!(
            facets
                .iter()
                .map(|value| (value.entity_id, value.count))
                .collect::<Vec<_>>(),
            [(1, 1), (2, 1)]
        );

        let failed = FacetFilter {
            state: Some(WorkState::Failed),
            ..FacetFilter::default()
        };
        let (sql, values) = super::facet_query("a", &failed, "actor", None, 20, 0);
        let plan = explain(&conn, &sql, &values);
        assert!(plan.contains("idx_library_works_state"), "{plan}");
        let facets = LibraryStore::facets(&store, "a", &failed, "actor", None, 20).unwrap();
        assert_eq!(
            facets
                .iter()
                .map(|value| (value.entity_id, value.count))
                .collect::<Vec<_>>(),
            [(1, 1)]
        );
    }
}
