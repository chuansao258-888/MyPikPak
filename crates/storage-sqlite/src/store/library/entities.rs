use super::{SqliteTransferStore, db};
use mypikpak_core::library::{fold_facet_query as fold, tag_names::tag_name};
use mypikpak_domain::{error::DomainError, library::NfoMetadata};
use rusqlite::{Connection, OptionalExtension, params};

const PREFIX_SQL: &str = "SELECT dmm_prefix FROM library_dmm_prefixes WHERE label_prefix=?1";
const LEARN_SQL: &str = "INSERT OR REPLACE INTO library_dmm_prefixes(label_prefix,dmm_prefix,learned_at) VALUES(?1,?2,?3)";
const REMOVED_SQL: &str =
    "SELECT kind,folded_name FROM library_removed_values WHERE account_scope=?1 AND folder_id=?2";
const ADD_SQL: &str = "INSERT OR REPLACE INTO library_removed_values(account_scope,folder_id,kind,folded_name,removed_at) VALUES(?1,?2,?3,?4,?5)";
const REMOVE_SQL: &str = "DELETE FROM library_removed_values WHERE account_scope=?1 AND folder_id=?2 AND kind=?3 AND folded_name=?4";
const AVATAR_SQL: &str = "SELECT avatar_entry_id FROM library_entities WHERE account_scope=?1 AND kind='actor' AND folded_name=?2 AND avatar_entry_id IS NOT NULL";
const SET_SQL: &str = "INSERT INTO library_entities(account_scope,kind,name,folded_name,avatar_entry_id) VALUES(?1,'actor',?2,?3,?4) ON CONFLICT(account_scope,kind,folded_name) DO UPDATE SET avatar_entry_id=excluded.avatar_entry_id";
const CLEAR_SQL: &str =
    "DELETE FROM library_work_entities WHERE account_scope=?1 AND folder_id=?2 RETURNING entity_id";
const INSERT_SQL: &str = "INSERT INTO library_entities(account_scope,kind,name,folded_name) VALUES(?1,?2,?3,?4) ON CONFLICT(account_scope,kind,folded_name) DO NOTHING";
const LINK_SQL: &str = "INSERT OR IGNORE INTO library_work_entities(account_scope,folder_id,entity_id,kind,ord) SELECT ?1,?2,entity_id,?3,?5 FROM library_entities WHERE account_scope=?1 AND kind=?3 AND folded_name=?4";
const GC_SQL: &str = "DELETE FROM library_entities WHERE account_scope=?1 AND entity_id=?2 AND avatar_entry_id IS NULL AND NOT EXISTS(SELECT 1 FROM library_work_entities WHERE account_scope=?1 AND entity_id=?2)";
const READ_SQL: &str = "SELECT e.kind,e.name FROM library_work_entities w JOIN library_entities e ON e.entity_id=w.entity_id AND e.account_scope=w.account_scope WHERE w.account_scope=?1 AND w.folder_id=?2 ORDER BY w.ord";

pub(super) fn get_dmm_prefix(
    store: &SqliteTransferStore,
    label: &str,
) -> Result<Option<String>, DomainError> {
    let label = fold(label);
    store.call_search_read(move |c| {
        c.query_row(PREFIX_SQL, [label], |r| r.get(0))
            .optional()
            .map_err(db)
    })
}
pub(super) fn put_dmm_prefix(
    store: &SqliteTransferStore,
    label: &str,
    prefix: &str,
    now: i64,
) -> Result<(), DomainError> {
    let (label, prefix) = (fold(label), prefix.to_owned());
    store.call_search(move |c| {
        c.execute(LEARN_SQL, params![label, prefix, now])
            .map(|_| ())
            .map_err(db)
    })
}
pub(super) fn list_removed_values(
    store: &SqliteTransferStore,
    account: &str,
    folder: &str,
) -> Result<Vec<(String, String)>, DomainError> {
    let keys = [account.to_owned(), folder.to_owned()];
    store.call_search_read(move |c| {
        c.prepare(REMOVED_SQL)
            .map_err(db)?
            .query_map(keys, |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(db)?
            .collect::<Result<_, _>>()
            .map_err(db)
    })
}
pub(super) fn add_removed_value(
    store: &SqliteTransferStore,
    account: &str,
    folder: &str,
    kind: &str,
    value: &str,
    now: i64,
) -> Result<(), DomainError> {
    let [a, f, k, v] = [
        account.to_owned(),
        folder.to_owned(),
        kind.to_owned(),
        fold(value),
    ];
    store.call_search(move |c| {
        c.execute(ADD_SQL, params![a, f, k, v, now])
            .map(|_| ())
            .map_err(db)
    })
}
pub(super) fn remove_removed_value(
    store: &SqliteTransferStore,
    account: &str,
    folder: &str,
    kind: &str,
    value: &str,
) -> Result<(), DomainError> {
    let keys = [
        account.to_owned(),
        folder.to_owned(),
        kind.to_owned(),
        fold(value),
    ];
    store.call_search(move |c| c.execute(REMOVE_SQL, keys).map(|_| ()).map_err(db))
}
pub(super) fn find_actor_avatar(
    store: &SqliteTransferStore,
    account: &str,
    name: &str,
) -> Result<Option<String>, DomainError> {
    let keys = [account.to_owned(), fold(name)];
    store.call_search_read(move |c| {
        c.query_row(AVATAR_SQL, keys, |r| r.get(0))
            .optional()
            .map_err(db)
    })
}
pub(super) fn avatar(c: &Connection, a: &str, name: &str, id: &str) -> Result<(), DomainError> {
    c.execute(SET_SQL, params![a, name, fold(name), id])
        .map_err(db)?;
    Ok(())
}
pub(super) fn set_actor_avatar(
    store: &SqliteTransferStore,
    account: &str,
    name: &str,
    entry: &str,
) -> Result<(), DomainError> {
    let [a, n, e] = [account, name, entry].map(str::to_owned);
    store.call_search(move |c| avatar(c, &a, &n, &e))
}
pub(super) fn replace(
    c: &Connection,
    a: &str,
    f: &str,
    m: &NfoMetadata,
) -> Result<(), DomainError> {
    let old = c
        .prepare(CLEAR_SQL)
        .map_err(db)?
        .query_map([a, f], |r| r.get::<_, i64>(0))
        .map_err(db)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(db)?;
    for (kind, names) in [
        ("actor", m.actors.as_slice()),
        ("tag", &m.tags),
        ("director", &m.directors),
        ("series", std::slice::from_ref(&m.series)),
        ("studio", std::slice::from_ref(&m.studio)),
        ("label", std::slice::from_ref(&m.label)),
    ] {
        for (ord, name) in names.iter().enumerate() {
            // LIB-B73: NFO files of other programs read the same as the sources.
            let name = if kind == "tag" {
                let Some(name) = tag_name(name) else {
                    continue;
                };
                name
            } else {
                name.as_str()
            };
            let key = fold(name);
            if key.is_empty() {
                continue;
            }
            c.execute(INSERT_SQL, params![a, kind, name, key])
                .map_err(db)?;
            c.execute(LINK_SQL, params![a, f, kind, key, ord as i64])
                .map_err(db)?;
        }
    }
    for id in old {
        c.execute(GC_SQL, params![a, id]).map_err(db)?;
    }
    Ok(())
}
pub(super) fn read(
    c: &Connection,
    a: &str,
    f: &str,
    m: &mut NfoMetadata,
) -> Result<(), DomainError> {
    let mut stmt = c.prepare(READ_SQL).map_err(db)?;
    let mut rows = stmt.query([a, f]).map_err(db)?;
    while let Some(row) = rows.next().map_err(db)? {
        let name = row.get(1).map_err(db)?;
        match row.get::<_, String>(0).map_err(db)?.as_str() {
            "actor" => m.actors.push(name),
            "director" => m.directors.push(name),
            "tag" => m.tags.push(name),
            "series" => m.series = name,
            "studio" => m.studio = name,
            "label" => m.label = name,
            _ => return Err(DomainError::StorageFailed),
        }
    }
    Ok(())
}
