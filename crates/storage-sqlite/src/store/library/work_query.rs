use mypikpak_core::library::fold_facet_query;
use rusqlite::types::Value;

pub(super) fn escape_like(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

fn pattern(value: &str) -> Value {
    Value::Text(format!("%{}%", escape_like(value)))
}

// reuse-ignore: builds the SQL of the search with fold_facet_query, which only folds one word.
pub(super) fn append(
    sql: &mut String,
    values: &mut Vec<Value>,
    account: &str,
    generation: i64,
    query: &str,
) {
    for word in query.split_whitespace().take(5) {
        let mut clauses = Vec::new();
        let number: String = word.chars().filter(|c| *c != '-' && *c != '_').collect();
        if !number.is_empty() {
            clauses.push("replace(replace(replace(COALESCE(w.manual_code,w.code,''),'-',''),'_',''),' ','') LIKE ? ESCAPE '\\'");
            values.push(pattern(&number));
        }
        let folded = fold_facet_query(word);
        for candidate in std::iter::once(word).chain((folded != word).then_some(folded.as_str())) {
            clauses.push("COALESCE(w.title,'') LIKE ? ESCAPE '\\'");
            values.push(pattern(candidate));
            clauses.push("COALESCE(w.original_title,'') LIKE ? ESCAPE '\\'");
            values.push(pattern(candidate));
        }
        if folded.is_empty() {
            sql.push_str(&format!(" AND ({})", clauses.join(" OR ")));
            continue;
        }
        clauses.push("w.folder_id IN (SELECT we.folder_id FROM library_entities e JOIN library_work_entities we INDEXED BY idx_library_we_entity ON we.account_scope=e.account_scope AND we.entity_id=e.entity_id WHERE e.account_scope=? AND e.folded_name LIKE ? ESCAPE '\\')");
        values.push(Value::Text(account.to_owned()));
        values.push(pattern(&folded));
        let folder = format!(
            "(COALESCE(w.title,'')='' AND EXISTS(SELECT 1 FROM search_index_entries s WHERE s.account_scope=w.account_scope AND s.generation={} AND s.entry_id=w.folder_id AND s.entry_kind='folder' AND s.folded_name LIKE ? ESCAPE '\\'))",
            generation
        );
        clauses.push(&folder);
        values.push(pattern(&folded));
        sql.push_str(" AND (");
        sql.push_str(&clauses.join(" OR "));
        sql.push(')');
    }
}

#[cfg(test)]
mod tests {
    use super::super::works::filtered_where;
    use mypikpak_domain::library::FacetFilter;
    use rusqlite::{Connection, params_from_iter};

    #[test]
    fn lc86_r4_plan() {
        let mut conn = Connection::open_in_memory().unwrap();
        crate::migrations::apply(&mut conn, crate::migrations::MIGRATIONS).unwrap();
        let filter = FacetFilter {
            query: Some("actor".into()),
            ..Default::default()
        };
        let (conditions, values) = filtered_where("a", &filter, 1, None);
        let mut stmt = conn
            .prepare(&format!(
                "EXPLAIN QUERY PLAN SELECT w.folder_id FROM library_works w WHERE {conditions}"
            ))
            .unwrap();
        let plan = stmt
            .query_map(params_from_iter(values.iter()), |r| r.get::<_, String>(3))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        let entity = plan
            .iter()
            .position(|line| line.contains("idx_library_we_entity"))
            .unwrap();
        let subquery = plan[..entity]
            .iter()
            .rev()
            .find(|line| line.contains("SUBQUERY"))
            .unwrap();
        assert!(!subquery.contains("CORRELATED"), "{plan:?}");
    }
}
