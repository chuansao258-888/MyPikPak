use crate::store::SqliteTransferStore;
use mypikpak_domain::{
    error::DomainError,
    library::{ContentKind, LibraryRoot},
};
use rusqlite::{OptionalExtension, params};

pub(super) fn roots(
    store: &SqliteTransferStore,
    account: &str,
) -> Result<Vec<LibraryRoot>, DomainError> {
    let a = account.to_owned();
    store.call_search_read(move|c|{let mut s=c.prepare("SELECT root_id,content_kind,added_at FROM library_roots WHERE account_scope=?1 ORDER BY added_at,root_id").map_err(|_|DomainError::StorageFailed)?;s.query_map([a],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,i64>(2)?))).map_err(|_|DomainError::StorageFailed)?.map(|r|{let(id,kind,at)=r.map_err(|_|DomainError::StorageFailed)?;Ok(LibraryRoot{root_id:id,content_kind:if kind=="jav"{ContentKind::Jav}else{return Err(DomainError::StorageFailed)},added_at_ms:at})}).collect()})
}

pub(super) fn import_roots(
    store: &SqliteTransferStore,
    account: &str,
    ids: &[String],
    now: i64,
) -> Result<(usize, usize, usize), DomainError> {
    if ids.is_empty() || ids.len() > 100 {
        return Err(DomainError::InvalidInput);
    }
    let a = account.to_owned();
    let ids = ids.to_vec();
    store.call_search(move|c|{let tx=c.transaction().map_err(|_|DomainError::StorageFailed)?;let mut added=0;let mut already=0;let mut merged=0;
        for id in &ids {
            let exists:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM search_index_generations g JOIN search_index_entries e ON e.account_scope=g.account_scope AND e.generation=g.generation WHERE g.account_scope=?1 AND g.state='active' AND e.entry_id=?2 AND e.entry_kind='folder')",params![a,id],|r|r.get(0)).map_err(|_|DomainError::StorageFailed)?;
            if !exists {return Err(DomainError::DriveNotFound)}
            let already_here:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM library_roots WHERE account_scope=?1 AND root_id=?2)",params![a,id],|r|r.get(0)).map_err(|_|DomainError::StorageFailed)?;
            if already_here {already+=1;continue}
            let generation:Option<i64>=tx.query_row("SELECT generation FROM search_index_generations WHERE account_scope=?1 AND state='active'",[&a],|r|r.get(0)).optional().map_err(|_|DomainError::StorageFailed)?;
            let Some(generation)=generation else{return Err(DomainError::InvalidInput)};
            let children={let mut q=tx.prepare("WITH RECURSIVE tree(id,depth) AS (SELECT ?2,0 UNION ALL SELECT e.entry_id,t.depth+1 FROM search_index_entries e JOIN tree t ON e.parent_id=t.id WHERE e.account_scope=?1 AND e.generation=?3 AND e.entry_kind='folder' AND t.depth<64) SELECT r.root_id FROM library_roots r JOIN tree t ON t.id=r.root_id WHERE r.account_scope=?1").map_err(|_|DomainError::StorageFailed)?;q.query_map(params![a,id,generation],|r|r.get::<_,String>(0)).map_err(|_|DomainError::StorageFailed)?.collect::<Result<Vec<_>,_>>().map_err(|_|DomainError::StorageFailed)?};
            tx.execute("INSERT INTO library_roots(account_scope,root_id,content_kind,added_at) VALUES(?1,?2,'jav',?3)",params![a,id,now]).map_err(|_|DomainError::StorageFailed)?;added+=1;
            for child in children {tx.execute("UPDATE library_works SET root_id=?3,updated_at=?4 WHERE account_scope=?1 AND root_id=?2",params![a,child,id,now]).map_err(|_|DomainError::StorageFailed)?;tx.execute("DELETE FROM library_roots WHERE account_scope=?1 AND root_id=?2",params![a,child]).map_err(|_|DomainError::StorageFailed)?;merged+=1;}
        }
        tx.commit().map_err(|_|DomainError::StorageFailed)?;Ok((added,merged,already))})
}

pub(super) fn remove_root(
    store: &SqliteTransferStore,
    account: &str,
    id: &str,
) -> Result<(), DomainError> {
    let a = account.to_owned();
    let id = id.to_owned();
    store.call_search(move |c| {
        let tx = c.transaction().map_err(|_| DomainError::StorageFailed)?;
        tx.execute(
            "DELETE FROM library_roots WHERE account_scope=?1 AND root_id=?2",
            params![a, id],
        )
        .map_err(|_| DomainError::StorageFailed)?;
        tx.execute(
            "UPDATE library_works SET state='outside',visible=0 WHERE account_scope=?1 AND root_id=?2",
            params![a, id],
        )
        .map_err(|_| DomainError::StorageFailed)?;
        tx.commit().map_err(|_| DomainError::StorageFailed)?;
        Ok(())
    })
}

pub(super) fn roots_contains(
    store: &SqliteTransferStore,
    account: &str,
    ids: &[String],
) -> Result<Vec<String>, DomainError> {
    let a = account.to_owned();
    let ids = ids.to_vec();
    store.call_search_read(move |c| {
        let mut found = Vec::new();
        let mut q = c
            .prepare(
                "SELECT EXISTS(SELECT 1 FROM library_roots WHERE account_scope=?1 AND root_id=?2)",
            )
            .map_err(|_| DomainError::StorageFailed)?;
        for id in ids {
            let yes: bool = q
                .query_row(params![a, id], |r| r.get(0))
                .map_err(|_| DomainError::StorageFailed)?;
            if yes {
                found.push(id)
            }
        }
        Ok(found)
    })
}
