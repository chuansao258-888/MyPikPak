use super::discover;
use super::works::filtered_where;
use crate::store::SqliteTransferStore;
use mypikpak_core::library::fold_facet_query;
use mypikpak_domain::{
    error::DomainError,
    library::{FacetFilter, FacetValue},
};
use rusqlite::{params_from_iter, types::Value};

const FACETS_SQL: &str = "SELECT e.entity_id,e.name,count(DISTINCT w.folder_id),e.avatar_entry_id FROM library_entities AS e CROSS JOIN library_work_entities AS we INDEXED BY idx_library_we_entity CROSS JOIN library_works AS w WHERE e.account_scope=? AND e.kind=? AND we.account_scope=e.account_scope AND we.entity_id=e.entity_id AND +we.kind=e.kind AND w.account_scope=we.account_scope AND w.folder_id=we.folder_id AND __FILTERS__ AND (? IS NULL OR e.folded_name LIKE ? ESCAPE '\\') GROUP BY e.entity_id ORDER BY count(DISTINCT w.folder_id) DESC,e.name COLLATE NOCASE,e.entity_id LIMIT ?";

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
    let query = query
        .map(|value| fold_facet_query(value.trim()))
        .filter(|value| !value.is_empty());
    store.call_search_read(move |conn| {
        let generation = discover::active_generation(conn, &account)?.unwrap_or(0);
        let (filters, mut dimension_values) =
            filtered_where(&account, &filter, generation, Some(&kind));
        let sql = FACETS_SQL.replace("__FILTERS__", &filters);
        let pattern = query
            .map(|value| Value::Text(format!("%{}%", escape_like(&value))))
            .unwrap_or(Value::Null);
        let mut params = vec![Value::Text(account.clone()), Value::Text(kind)];
        params.append(&mut dimension_values);
        params.push(pattern.clone());
        params.push(pattern);
        params.push(Value::Integer(i64::from(limit)));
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
