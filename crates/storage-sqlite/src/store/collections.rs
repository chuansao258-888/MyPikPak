use super::{SqliteTransferStore, category_from};
use mypikpak_core::collections::CollectionStore;
use mypikpak_domain::{
    collections::{CollectionItem, CollectionMembership, CollectionNode},
    drive::{DriveEntry, EntryId, EntryKind},
    error::DomainError,
    time::format_rfc3339_utc_ms,
};
use rusqlite::{Connection, OptionalExtension, params};

fn fail(_: rusqlite::Error) -> DomainError {
    DomainError::StorageFailed
}
fn node(row: &rusqlite::Row<'_>) -> rusqlite::Result<CollectionNode> {
    Ok(CollectionNode {
        collection_id: row.get(0)?,
        parent_id: row.get(1)?,
        name: row.get(2)?,
        created_at_ms: row.get(3)?,
        updated_at_ms: row.get(4)?,
        item_count: row.get::<_, i64>(5)? as u64,
    })
}
const NODE_SQL: &str = "SELECT c.collection_id,c.parent_id,c.name,c.created_at,c.updated_at,(SELECT count(*) FROM local_collection_items i WHERE i.account_scope=c.account_scope AND i.collection_id=c.collection_id) FROM local_collections c WHERE c.account_scope=?1";
fn get_node(conn: &Connection, account: &str, id: &str) -> Result<CollectionNode, DomainError> {
    conn.query_row(
        &format!("{NODE_SQL} AND c.collection_id=?2"),
        params![account, id],
        node,
    )
    .optional()
    .map_err(fail)?
    .ok_or(DomainError::InvalidInput)
}
fn valid_name(name: &str) -> Result<String, DomainError> {
    let name = name.trim();
    if name.is_empty() {
        Err(DomainError::InvalidInput)
    } else {
        Ok(name.to_owned())
    }
}
impl CollectionStore for SqliteTransferStore {
    fn list_tree(&self, account: &str) -> Result<Vec<CollectionNode>, DomainError> {
        let account = account.to_owned();
        self.call_search_read(move |conn| {
            let mut stmt = conn
                .prepare(&format!("{NODE_SQL} ORDER BY c.created_at,c.collection_id"))
                .map_err(fail)?;
            let rows = stmt.query_map([account], node).map_err(fail)?;
            rows.collect::<Result<Vec<_>, _>>().map_err(fail)
        })
    }
    fn create(
        &self,
        account: &str,
        parent_id: Option<&str>,
        name: &str,
        now_ms: i64,
    ) -> Result<CollectionNode, DomainError> {
        let name = valid_name(name)?;
        let account = account.to_owned();
        let parent = parent_id.map(str::to_owned);
        self.call_search(move |conn| {
            let tx = conn.transaction().map_err(fail)?;
            if let Some(ref id) = parent {
                get_node(&tx, &account, id)?;
            }
            let id: String = tx
                .query_row("SELECT lower(hex(randomblob(16)))", [], |r| r.get(0))
                .map_err(fail)?;
            tx.execute(
                "INSERT INTO local_collections VALUES (?1,?2,?3,?4,?5,?5)",
                params![account, id, parent, name, now_ms],
            )
            .map_err(fail)?;
            let result = get_node(&tx, &account, &id)?;
            tx.commit().map_err(fail)?;
            Ok(result)
        })
    }
    fn rename(
        &self,
        account: &str,
        collection_id: &str,
        name: &str,
        now_ms: i64,
    ) -> Result<CollectionNode, DomainError> {
        let name = valid_name(name)?;
        let account = account.to_owned();
        let id = collection_id.to_owned();
        self.call_search(move |conn| {
            let tx=conn.transaction().map_err(fail)?; if tx.execute("UPDATE local_collections SET name=?3,updated_at=?4 WHERE account_scope=?1 AND collection_id=?2",params![account,id,name,now_ms]).map_err(fail)?==0 { return Err(DomainError::InvalidInput); }
            let result=get_node(&tx,&account,&id)?; tx.commit().map_err(fail)?; Ok(result)
        })
    }
    fn delete(&self, account: &str, collection_id: &str) -> Result<(), DomainError> {
        let account = account.to_owned();
        let id = collection_id.to_owned();
        self.call_search(move |conn| {
            let tx=conn.transaction().map_err(fail)?;
            let descendants="WITH RECURSIVE descendants(id) AS (SELECT collection_id FROM local_collections WHERE account_scope=?1 AND collection_id=?2 UNION SELECT c.collection_id FROM local_collections c JOIN descendants d ON c.parent_id=d.id WHERE c.account_scope=?1)";
            for table in ["local_collection_items","local_collections"] { tx.execute(&format!("{descendants} DELETE FROM {table} WHERE account_scope=?1 AND collection_id IN (SELECT id FROM descendants)"),params![account,id]).map_err(fail)?; }
            tx.commit().map_err(fail)
        })
    }
    fn list_items(
        &self,
        account: &str,
        collection_id: &str,
    ) -> Result<Vec<CollectionItem>, DomainError> {
        let account = account.to_owned();
        let id = collection_id.to_owned();
        self.call_search_read(move |conn| {
            let mut stmt=conn.prepare("SELECT i.entry_id,i.added_at,e.entry_id,e.display_name,e.entry_kind,e.category,e.size_bytes,e.modified_at,e.created_at,e.starred FROM local_collection_items i LEFT JOIN search_index_entries e ON e.account_scope=i.account_scope AND e.entry_id=i.entry_id AND e.generation=(SELECT generation FROM search_index_generations WHERE account_scope=i.account_scope AND state IN ('active','building') ORDER BY CASE state WHEN 'active' THEN 0 ELSE 1 END,generation DESC LIMIT 1) WHERE i.account_scope=?1 AND i.collection_id=?2 ORDER BY i.added_at,i.entry_id").map_err(fail)?;
            let mut rows=stmt.query(params![account,id]).map_err(fail)?; let mut result=Vec::new();
            while let Some(r)=rows.next().map_err(fail)? { let entry_id:String=r.get(0).map_err(fail)?; let exists:Option<String>=r.get(2).map_err(fail)?;
                let entry=if let Some(id)=exists { let kind:String=r.get(4).map_err(fail)?; let kind=match kind.as_str() {"file"=>EntryKind::File,"folder"=>EntryKind::Folder,_=>return Err(DomainError::StorageFailed)}; let category:String=r.get(5).map_err(fail)?; let size:Option<i64>=r.get(6).map_err(fail)?; let modified:Option<i64>=r.get(7).map_err(fail)?; let created:Option<i64>=r.get(8).map_err(fail)?;
                    Some(DriveEntry {
            width: None,
            height: None, id:EntryId(id),name:r.get(3).map_err(fail)?,kind,category:category_from(&category).map_err(fail)?,size_bytes:size.map(|v|v.max(0) as u64),modified_at:modified.map(format_rfc3339_utc_ms),created_at:created.map(format_rfc3339_utc_ms),starred:r.get::<_,i64>(9).map_err(fail)?!=0 })
                } else { None }; result.push(CollectionItem {entry_id,added_at_ms:r.get(1).map_err(fail)?,entry}); }
            Ok(result)
        })
    }
    fn set_memberships(
        &self,
        account: &str,
        entry_ids: &[String],
        add_collection_ids: &[String],
        remove_collection_ids: &[String],
        now_ms: i64,
    ) -> Result<(), DomainError> {
        let account = account.to_owned();
        let entries = entry_ids.to_vec();
        let add = add_collection_ids.to_vec();
        let remove = remove_collection_ids.to_vec();
        self.call_search(move |conn| { let tx=conn.transaction().map_err(fail)?; for id in add.iter().chain(remove.iter()) { get_node(&tx,&account,id)?; }
            for id in &add { for entry in &entries { tx.execute("INSERT OR IGNORE INTO local_collection_items VALUES (?1,?2,?3,?4)",params![account,id,entry,now_ms]).map_err(fail)?; } }
            for id in &remove { for entry in &entries { tx.execute("DELETE FROM local_collection_items WHERE account_scope=?1 AND collection_id=?2 AND entry_id=?3",params![account,id,entry]).map_err(fail)?; } } tx.commit().map_err(fail)
        })
    }
    fn remove_items(
        &self,
        account: &str,
        collection_id: &str,
        entry_ids: &[String],
    ) -> Result<(), DomainError> {
        let account = account.to_owned();
        let id = collection_id.to_owned();
        let entries = entry_ids.to_vec();
        self.call_search(move |conn| { let tx=conn.transaction().map_err(fail)?; for entry in entries { tx.execute("DELETE FROM local_collection_items WHERE account_scope=?1 AND collection_id=?2 AND entry_id=?3",params![account,id,entry]).map_err(fail)?; } tx.commit().map_err(fail) })
    }
    fn entry_memberships(
        &self,
        account: &str,
        entry_ids: &[String],
    ) -> Result<Vec<CollectionMembership>, DomainError> {
        let account = account.to_owned();
        let entries = entry_ids.to_vec();
        self.call_search_read(move |conn| { let mut stmt=conn.prepare("SELECT collection_id FROM local_collection_items WHERE account_scope=?1 AND entry_id=?2 ORDER BY collection_id").map_err(fail)?; let mut out=Vec::new(); for entry in entries { let ids=stmt.query_map(params![account,entry],|r|r.get(0)).map_err(fail)?.collect::<Result<Vec<_>,_>>().map_err(fail)?; out.push(CollectionMembership {entry_id:entry,collection_ids:ids}); } Ok(out) })
    }
    fn purge_entries(&self, account: &str, entry_ids: &[String]) -> Result<(), DomainError> {
        let account = account.to_owned();
        let entries = entry_ids.to_vec();
        self.call_search(move |conn| {
            let tx = conn.transaction().map_err(fail)?;
            for entry in entries {
                tx.execute(
                    "DELETE FROM local_collection_items WHERE account_scope=?1 AND entry_id=?2",
                    params![account, entry],
                )
                .map_err(fail)?;
            }
            tx.commit().map_err(fail)
        })
    }
}
