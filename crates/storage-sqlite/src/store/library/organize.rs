use rusqlite::{Connection, OptionalExtension, Row, params, types::Value};

use mypikpak_domain::{
    error::DomainError,
    library::{
        OrganizeChildren, OrganizeEntryOutcome, OrganizeIndexEntry, OrganizeJournalEntry,
        OrganizeRun, OrganizeRunStatus,
    },
};

use super::{db, query_rows};
use crate::store::SqliteTransferStore;

const ACTIVE_GENERATION_SQL: &str =
    "SELECT generation FROM search_index_generations WHERE account_scope=?1 AND state='active'";
const CHILDREN_SQL: &str = "SELECT entry_id,parent_id,display_name,entry_kind,category,size_bytes FROM search_index_entries INDEXED BY idx_search_entries_parent WHERE account_scope=?1 AND generation=?2 AND parent_id=?3 ORDER BY entry_kind,display_name,entry_id";
const COVERAGE_SQL: &str = "SELECT EXISTS(SELECT 1 FROM search_folder_coverage WHERE account_scope=?1 AND generation=?2 AND parent_id=?3 AND complete=1)";
const PATH_SQL: &str = "WITH RECURSIVE chain(entry_id,parent_id,display_name,entry_kind,category,size_bytes,depth) AS (SELECT entry_id,parent_id,display_name,entry_kind,category,size_bytes,0 FROM search_index_entries WHERE account_scope=?1 AND generation=?2 AND entry_id=?3 UNION ALL SELECT e.entry_id,e.parent_id,e.display_name,e.entry_kind,e.category,e.size_bytes,c.depth+1 FROM chain c CROSS JOIN search_index_entries e ON e.account_scope=?1 AND e.generation=?2 AND e.entry_id=c.parent_id WHERE c.parent_id IS NOT NULL AND c.depth<64) SELECT entry_id,parent_id,display_name,entry_kind,category,size_bytes FROM chain ORDER BY depth";
const NODES_SQL: &str = "SELECT entry_id,parent_id,display_name,entry_kind,category,size_bytes FROM search_index_entries WHERE account_scope=?1 AND generation=?2 AND entry_id IN (__IDS__)";
const METADATA_FOLDERS_SQL: &str = "SELECT folder_id FROM library_works WHERE account_scope=?1 AND visible=1 AND folder_id IN (__IDS__) AND (title IS NOT NULL OR scraped_at IS NOT NULL OR source IS NOT NULL OR nfo_entry_id IS NOT NULL)";
const CURRENT_ENTRIES_SQL: &str = "SELECT entry_id,parent_id,display_name,entry_kind,category,size_bytes FROM search_index_entries WHERE account_scope=?1 AND generation=(SELECT generation FROM search_index_generations WHERE account_scope=?1 AND state='active') AND entry_id IN (__IDS__)";

const INSERT_RUN_SQL: &str = "INSERT INTO library_organize_runs(account_scope,run_id,plan_id,status,destination_id,all_together,created_at,started_at,updated_at,finished_at,error_code) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)";
const SAVE_RUN_SQL: &str = "UPDATE library_organize_runs SET status=?3,error_code=?4,finished_at=?5,updated_at=?6 WHERE account_scope=?1 AND run_id=?2";
const GET_RUN_SQL: &str = "SELECT run_id,plan_id,status,destination_id,all_together,created_at,started_at,updated_at,finished_at,error_code FROM library_organize_runs WHERE account_scope=?1 AND run_id=?2";
const RUN_FOR_PLAN_SQL: &str = "SELECT run_id,plan_id,status,destination_id,all_together,created_at,started_at,updated_at,finished_at,error_code FROM library_organize_runs WHERE account_scope=?1 AND plan_id=?2 ORDER BY created_at DESC,run_id DESC LIMIT 1";
const LIST_RUNS_SQL: &str = "SELECT run_id,plan_id,status,destination_id,all_together,created_at,started_at,updated_at,finished_at,error_code FROM library_organize_runs WHERE account_scope=?1 ORDER BY updated_at DESC,run_id DESC";
const SAVE_ENTRY_SQL: &str = "INSERT INTO library_organize_entries(account_scope,run_id,seq,group_key,entry_id,name,parent_before,intended_parent,request_id,outcome,made_folder,is_folder_create,updated_at) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13) ON CONFLICT(account_scope,run_id,entry_id) DO UPDATE SET intended_parent=excluded.intended_parent,request_id=excluded.request_id,outcome=excluded.outcome,made_folder=excluded.made_folder,updated_at=excluded.updated_at";
const LIST_ENTRIES_SQL: &str = "SELECT run_id,seq,group_key,entry_id,name,parent_before,intended_parent,request_id,outcome,made_folder,is_folder_create,updated_at FROM library_organize_entries WHERE account_scope=?1 AND run_id=?2 ORDER BY seq,entry_id";

fn placeholders(count: usize) -> String {
    std::iter::repeat_n("?", count)
        .collect::<Vec<_>>()
        .join(",")
}

fn parse_entry(row: &Row<'_>) -> rusqlite::Result<OrganizeIndexEntry> {
    let kind: String = row.get(3)?;
    let size: Option<i64> = row.get(5)?;
    Ok(OrganizeIndexEntry {
        entry_id: row.get(0)?,
        parent_id: row.get(1)?,
        name: row.get(2)?,
        folder: kind == "folder",
        category: row.get(4)?,
        size_bytes: size.and_then(|value| u64::try_from(value).ok()),
    })
}

// reuse-ignore: SQL row mapper for OrganizeRun; the domain struct has no SQL shape
fn parse_run(row: &Row<'_>) -> rusqlite::Result<OrganizeRun> {
    let status: String = row.get(2)?;
    Ok(OrganizeRun {
        run_id: row.get(0)?,
        plan_id: row.get(1)?,
        status: OrganizeRunStatus::parse(&status).ok_or(rusqlite::Error::InvalidQuery)?,
        destination_id: row.get(3)?,
        all_together: row.get::<_, i64>(4)? != 0,
        created_at: row.get(5)?,
        started_at: row.get(6)?,
        updated_at: row.get(7)?,
        finished_at: row.get(8)?,
        error_code: row.get(9)?,
    })
}

// reuse-ignore: SQL row mapper for OrganizeJournalEntry; the domain struct has no SQL shape
fn parse_journal(row: &Row<'_>) -> rusqlite::Result<OrganizeJournalEntry> {
    let outcome: String = row.get(8)?;
    Ok(OrganizeJournalEntry {
        run_id: row.get(0)?,
        seq: u32::try_from(row.get::<_, i64>(1)?).map_err(|_| rusqlite::Error::InvalidQuery)?,
        group_key: row.get(2)?,
        entry_id: row.get(3)?,
        name: row.get(4)?,
        parent_before: row.get(5)?,
        intended_parent: row.get(6)?,
        request_id: row.get(7)?,
        outcome: OrganizeEntryOutcome::parse(&outcome).ok_or(rusqlite::Error::InvalidQuery)?,
        made_folder: row.get(9)?,
        is_folder_create: row.get::<_, i64>(10)? != 0,
        updated_at: row.get(11)?,
    })
}

pub(super) fn read_generation(
    store: &SqliteTransferStore,
    account: &str,
) -> Result<Option<i64>, DomainError> {
    let account = account.to_owned();
    store.call_search_read(move |conn| {
        conn.query_row(ACTIVE_GENERATION_SQL, [account], |row| row.get(0))
            .optional()
            .map_err(db)
    })
}

pub(super) fn children(
    store: &SqliteTransferStore,
    account: &str,
    generation: i64,
    parent_id: &str,
) -> Result<OrganizeChildren, DomainError> {
    let account = account.to_owned();
    let parent_id = parent_id.to_owned();
    store.call_search_read(move |conn| {
        let values = [
            Value::Text(account.clone()),
            Value::Integer(generation),
            Value::Text(parent_id.clone()),
        ];
        let entries = query_rows(conn, CHILDREN_SQL, &values, parse_entry)?;
        let complete: bool = conn
            .query_row(
                COVERAGE_SQL,
                params![account, generation, parent_id],
                |row| row.get(0),
            )
            .map_err(db)?;
        Ok(OrganizeChildren { complete, entries })
    })
}

pub(super) fn read_path(
    store: &SqliteTransferStore,
    account: &str,
    generation: i64,
    id: &str,
) -> Result<Vec<OrganizeIndexEntry>, DomainError> {
    let account = account.to_owned();
    let id = id.to_owned();
    store.call_search_read(move |conn| {
        let values = [
            Value::Text(account),
            Value::Integer(generation),
            Value::Text(id),
        ];
        query_rows(conn, PATH_SQL, &values, parse_entry)
    })
}

pub(super) fn read_nodes(
    store: &SqliteTransferStore,
    account: &str,
    generation: i64,
    ids: &[String],
) -> Result<Vec<OrganizeIndexEntry>, DomainError> {
    let account = account.to_owned();
    let ids = ids.to_vec();
    store.call_search_read(move |conn| {
        let mut found = Vec::new();
        for chunk in ids.chunks(mypikpak_domain::limits::SQL_IN_CHUNK_ROWS) {
            if chunk.is_empty() {
                continue;
            }
            let sql = NODES_SQL.replace("__IDS__", &placeholders(chunk.len()));
            let mut values = vec![Value::Text(account.clone()), Value::Integer(generation)];
            values.extend(chunk.iter().cloned().map(Value::Text));
            found.extend(query_rows(conn, &sql, &values, parse_entry)?);
        }
        Ok(found)
    })
}

pub(super) fn read_metadata_folders(
    store: &SqliteTransferStore,
    account: &str,
    folder_ids: &[String],
) -> Result<Vec<String>, DomainError> {
    let account = account.to_owned();
    let folder_ids = folder_ids.to_vec();
    store.call_search_read(move |conn| {
        let mut found = Vec::new();
        for chunk in folder_ids.chunks(mypikpak_domain::limits::SQL_IN_CHUNK_ROWS) {
            if chunk.is_empty() {
                continue;
            }
            let sql = METADATA_FOLDERS_SQL.replace("__IDS__", &placeholders(chunk.len()));
            let mut values = vec![Value::Text(account.clone())];
            values.extend(chunk.iter().cloned().map(Value::Text));
            found.extend(query_rows(conn, &sql, &values, |row| {
                row.get::<_, String>(0)
            })?);
        }
        Ok(found)
    })
}

pub(super) fn current_entries(
    store: &SqliteTransferStore,
    account: &str,
    ids: &[String],
) -> Result<Vec<OrganizeIndexEntry>, DomainError> {
    let account = account.to_owned();
    let ids = ids.to_vec();
    store.call_search_read(move |conn| {
        let mut found = Vec::new();
        for chunk in ids.chunks(mypikpak_domain::limits::SQL_IN_CHUNK_ROWS) {
            if chunk.is_empty() {
                continue;
            }
            let sql = CURRENT_ENTRIES_SQL.replace("__IDS__", &placeholders(chunk.len()));
            let mut values = vec![Value::Text(account.clone())];
            values.extend(chunk.iter().cloned().map(Value::Text));
            found.extend(query_rows(conn, &sql, &values, parse_entry)?);
        }
        Ok(found)
    })
}

// reuse-ignore: SQL upsert of one journal row; OrganizeJournalEntry is the domain value
fn save_entry_in(
    conn: &Connection,
    account: &str,
    entry: &OrganizeJournalEntry,
) -> Result<(), DomainError> {
    conn.execute(
        SAVE_ENTRY_SQL,
        params![
            account,
            entry.run_id,
            i64::from(entry.seq),
            entry.group_key,
            entry.entry_id,
            entry.name,
            entry.parent_before,
            entry.intended_parent,
            entry.request_id,
            entry.outcome.as_str(),
            entry.made_folder,
            if entry.is_folder_create { 1 } else { 0 },
            entry.updated_at
        ],
    )
    .map_err(db)?;
    Ok(())
}

// reuse-ignore: SQL transaction inserting a run; OrganizeRun is the domain value
pub(super) fn insert_run(
    store: &SqliteTransferStore,
    account: &str,
    run: &OrganizeRun,
    entries: &[OrganizeJournalEntry],
) -> Result<(), DomainError> {
    let account = account.to_owned();
    let run = run.clone();
    let entries = entries.to_vec();
    store.call_search(move |conn| {
        let tx = conn.transaction().map_err(db)?;
        tx.execute(
            INSERT_RUN_SQL,
            params![
                account,
                run.run_id,
                run.plan_id,
                run.status.as_str(),
                run.destination_id,
                if run.all_together { 1 } else { 0 },
                run.created_at,
                run.started_at,
                run.updated_at,
                run.finished_at,
                run.error_code
            ],
        )
        .map_err(db)?;
        for entry in &entries {
            save_entry_in(&tx, &account, entry)?;
        }
        tx.commit().map_err(db)?;
        Ok(())
    })
}

// reuse-ignore: SQL update of a run status; core organize run.rs saves the same domain status through the trait
pub(super) fn save_run(
    store: &SqliteTransferStore,
    account: &str,
    run_id: &str,
    status: OrganizeRunStatus,
    error_code: Option<&str>,
    finished_at: Option<i64>,
    updated_at: i64,
) -> Result<(), DomainError> {
    let account = account.to_owned();
    let run_id = run_id.to_owned();
    let error_code = error_code.map(str::to_owned);
    store.call_search(move |conn| {
        conn.execute(
            SAVE_RUN_SQL,
            params![
                account,
                run_id,
                status.as_str(),
                error_code,
                finished_at,
                updated_at
            ],
        )
        .map(|_| ())
        .map_err(db)
    })
}

pub(super) fn get_run(
    store: &SqliteTransferStore,
    account: &str,
    run_id: &str,
) -> Result<Option<OrganizeRun>, DomainError> {
    let keys = [account.to_owned(), run_id.to_owned()];
    store.call_search_read(move |conn| {
        conn.query_row(GET_RUN_SQL, keys, parse_run)
            .optional()
            .map_err(db)
    })
}

pub(super) fn get_run_for_plan(
    store: &SqliteTransferStore,
    account: &str,
    plan_id: &str,
) -> Result<Option<OrganizeRun>, DomainError> {
    let keys = [account.to_owned(), plan_id.to_owned()];
    store.call_search_read(move |conn| {
        conn.query_row(RUN_FOR_PLAN_SQL, keys, parse_run)
            .optional()
            .map_err(db)
    })
}

pub(super) fn list_runs(
    store: &SqliteTransferStore,
    account: &str,
) -> Result<Vec<OrganizeRun>, DomainError> {
    let account = account.to_owned();
    store.call_search_read(move |conn| {
        conn.prepare(LIST_RUNS_SQL)
            .map_err(db)?
            .query_map([account], parse_run)
            .map_err(db)?
            .collect::<Result<_, _>>()
            .map_err(db)
    })
}

pub(super) fn list_entries(
    store: &SqliteTransferStore,
    account: &str,
    run_id: &str,
) -> Result<Vec<OrganizeJournalEntry>, DomainError> {
    let keys = [account.to_owned(), run_id.to_owned()];
    store.call_search_read(move |conn| {
        conn.prepare(LIST_ENTRIES_SQL)
            .map_err(db)?
            .query_map(keys, parse_journal)
            .map_err(db)?
            .collect::<Result<_, _>>()
            .map_err(db)
    })
}

pub(super) fn save_entry(
    store: &SqliteTransferStore,
    account: &str,
    entry: &OrganizeJournalEntry,
) -> Result<(), DomainError> {
    let account = account.to_owned();
    let entry = entry.clone();
    store.call_search(move |conn| save_entry_in(conn, &account, &entry))
}

/// LIB-B37/B39: every new SQL statement has an EXPLAIN QUERY PLAN guard.
#[cfg(test)]
mod query_plan_tests {
    use super::*;

    fn plan(conn: &Connection, sql: &str, params: &[&dyn rusqlite::ToSql]) -> String {
        conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
            .unwrap()
            .query_map(params, |row| row.get::<_, String>(3))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
            .join(" | ")
    }

    fn db() -> Connection {
        let mut conn = Connection::open_in_memory().unwrap();
        crate::migrations::apply(&mut conn, crate::migrations::MIGRATIONS).unwrap();
        conn
    }

    fn seed(conn: &Connection) {
        conn.execute_batch("INSERT INTO search_index_generations(account_scope,generation,state,started_at) VALUES('a',1,'active',1); INSERT INTO search_index_entries(account_scope,generation,entry_id,parent_id,display_name,folded_name,entry_kind,category,size_bytes) VALUES('a',1,'root','','root','root','folder','folder',NULL),('a',1,'g1','root','n0001.title','n0001.title','folder','folder',NULL),('a',1,'f1','g1','n0001.mp4','n0001.mp4','file','video',10);").unwrap();
    }

    #[test]
    fn lib_b37_organize_children_query_plan_uses_parent_index() {
        let conn = db();
        seed(&conn);
        let joined = plan(&conn, CHILDREN_SQL, &[&"a", &1_i64, &"g1"]);
        assert!(
            joined.contains("idx_search_entries_parent"),
            "organize_children must use idx_search_entries_parent: {joined}"
        );
        assert!(
            !joined.contains("SCAN search_index_entries"),
            "organize_children must not scan the index: {joined}"
        );
        let coverage = plan(&conn, COVERAGE_SQL, &[&"a", &1_i64, &"g1"]);
        assert!(
            coverage.contains("PRIMARY KEY") || coverage.contains("COVERING INDEX"),
            "coverage check is a key lookup: {coverage}"
        );
    }

    #[test]
    fn lib_b37_organize_path_and_nodes_query_plans_are_key_lookups() {
        let conn = db();
        seed(&conn);
        let path = plan(&conn, PATH_SQL, &[&"a", &1_i64, &"g1"]);
        assert!(
            path.contains("USING PRIMARY KEY"),
            "path walk probes search_index_entries by primary key: {path}"
        );
        let nodes = plan(
            &conn,
            &NODES_SQL.replace("__IDS__", "?"),
            &[&"a", &1_i64, &"g1"],
        );
        assert!(
            nodes.contains("USING PRIMARY KEY"),
            "node lookup by id uses the primary key: {nodes}"
        );
        let current = plan(
            &conn,
            &CURRENT_ENTRIES_SQL.replace("__IDS__", "?"),
            &[&"a", &"g1"],
        );
        assert!(
            current.contains("USING PRIMARY KEY"),
            "current-entry read probes by primary key: {current}"
        );
    }

    #[test]
    fn lib_b41_organize_metadata_query_plan_uses_work_key() {
        let conn = db();
        seed(&conn);
        let meta = plan(
            &conn,
            &METADATA_FOLDERS_SQL.replace("__IDS__", "?"),
            &[&"a", &"g1"],
        );
        assert!(
            meta.contains("USING PRIMARY KEY") || meta.contains("USING COVERING INDEX"),
            "metadata warning is a library_works key lookup: {meta}"
        );
    }

    #[test]
    fn lib_b39_journal_queries_have_bounded_plans() {
        let conn = db();
        seed(&conn);
        let plan_lines = [
            plan(&conn, GET_RUN_SQL, &[&"a", &"r1"]),
            plan(&conn, RUN_FOR_PLAN_SQL, &[&"a", &"p1"]),
            plan(&conn, LIST_RUNS_SQL, &[&"a"]),
            plan(&conn, LIST_ENTRIES_SQL, &[&"a", &"r1"]),
        ];
        for line in &plan_lines {
            assert!(
                line.contains("PRIMARY KEY")
                    || line.contains("idx_library_organize_runs_updated")
                    || line.contains("idx_library_organize_runs_plan")
                    || line.contains("idx_library_organize_entries_seq"),
                "journal plan is index backed: {line}"
            );
        }
        assert!(
            plan_lines[0].contains("PRIMARY KEY"),
            "get_run: {}",
            plan_lines[0]
        );
        assert!(
            plan_lines[3].contains("idx_library_organize_entries_seq"),
            "list_entries: {}",
            plan_lines[3]
        );
    }

    #[test]
    fn lib_b39_journal_writes_and_generation_read_are_keyed() {
        let conn = db();
        seed(&conn);
        let generation = plan(&conn, ACTIVE_GENERATION_SQL, &[&"a"]);
        assert!(
            generation.contains("search_index_generations"),
            "active generation read: {generation}"
        );
        let run = plan(
            &conn,
            INSERT_RUN_SQL,
            &[
                &"a",
                &"r1",
                &"p1",
                &"running",
                &"dest",
                &1_i64,
                &1_i64,
                &1_i64,
                &1_i64,
                &Option::<i64>::None,
                &Option::<String>::None,
            ],
        );
        assert!(run.contains("library_organize_runs"), "{run}");
        let save = plan(
            &conn,
            SAVE_RUN_SQL,
            &[
                &"a",
                &"r1",
                &"done",
                &Option::<String>::None,
                &Option::<i64>::None,
                &2_i64,
            ],
        );
        assert!(
            save.contains("USING PRIMARY KEY") || save.contains("PRIMARY KEY"),
            "save run updates one run by key: {save}"
        );
        let entry = plan(
            &conn,
            SAVE_ENTRY_SQL,
            &[
                &"a",
                &"r1",
                &1_i64,
                &"g",
                &"e",
                &"n",
                &"p",
                &"i",
                &Option::<String>::None,
                &"pending",
                &Option::<String>::None,
                &0_i64,
                &1_i64,
            ],
        );
        assert!(
            entry.contains("library_organize_entries")
                && (entry.contains("PRIMARY KEY") || entry.contains("USING INDEX")),
            "save entry uses the journal key: {entry}"
        );
    }
}
