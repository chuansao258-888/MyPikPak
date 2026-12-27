const CURRENT_SQL: &str = "SELECT EXISTS(SELECT 1 FROM search_index_entries e JOIN search_index_generations g USING(account_scope,generation)
 WHERE account_scope=?1 AND parent_id=?2 AND entry_id=?3 AND modified_at IS ?4 AND g.state='active')
 AND NOT EXISTS(SELECT 1 FROM library_write_ops WHERE account_scope=?1 AND folder_id=?2 AND step<>'done')";
use super::{NfoItem, SqliteTransferStore, db, entities, write_ops};
use crate::store::collections::save_manual_cover;
use mypikpak_core::{
    collections::works::{Picture, standing_cover},
    library::{CodeKind, code_kind_for, ports::CoverHints},
};
use mypikpak_domain::{
    error::DomainError,
    library::{NfoMetadata, OldCover, ScrapeSourceKind, WriteOp, WriteOpStep},
};
use rusqlite::{Connection, OptionalExtension, params};

const GET_SQL: &str = "SELECT coalesce(manual_code,code,''),coalesce(title,''),coalesce(original_title,''),coalesce(release_date,''),runtime_min,rating,coalesce(plot,''),coalesce(source_url,'') FROM library_works WHERE account_scope=?1 AND folder_id=?2 AND visible=1";
const NEW_SQL: &str = "INSERT INTO library_works(account_scope,folder_id,root_id,state,visible,discovered_at,updated_at,last_parent_id) VALUES(?1,?2,?3,'unscraped',1,?4,?4,?3) ON CONFLICT(account_scope,folder_id) DO NOTHING";
const UPDATE_SQL: &str = "UPDATE library_works SET code=?3,code_kind=?13,title=nullif(?4,''),original_title=nullif(?5,''),release_date=nullif(?6,''),runtime_min=?7,rating=?8,plot=nullif(?9,''),source_url=nullif(?10,''),source=?11,state=CASE WHEN ?11='nfo' THEN 'nfo' ELSE 'scraped' END,updated_at=?12,scraped_at=CASE WHEN ?11='nfo' THEN scraped_at ELSE ?12 END WHERE account_scope=?1 AND folder_id=?2 AND visible=1";
const PAIR_SQL: &str = "SELECT manual_code,code,code_kind FROM library_works WHERE account_scope=?1 AND folder_id=?2 AND visible=1";

/// `(manual_code, code, code_kind)` as stored for one work.
pub(super) type StoredPair = (Option<String>, Option<String>, Option<String>);

pub(super) fn stored_pair(
    c: &Connection,
    account: &str,
    folder: &str,
) -> Result<Option<StoredPair>, DomainError> {
    c.query_row(PAIR_SQL, [account, folder], |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?))
    })
    .optional()
    .map_err(db)
}

/// CRX-2: code and its kind move as a pair. A manual code keeps its effective
/// code and kind; otherwise a non-empty incoming code becomes effective and
/// recomputes the kind; otherwise the stored pair is kept.
pub(super) fn code_kind_pair(
    manual_code: Option<&str>,
    incoming_code: Option<&str>,
    incoming_kind: Option<CodeKind>,
    stored_code: Option<&str>,
    stored_kind: Option<&str>,
) -> (Option<String>, Option<String>) {
    if let Some(manual) = manual_code.filter(|code| !code.is_empty()) {
        return (
            Some(manual.to_owned()),
            Some(code_kind_for(manual).as_str().to_owned()),
        );
    }
    if let Some(code) = incoming_code.filter(|code| !code.is_empty()) {
        let kind = Some(
            incoming_kind
                .unwrap_or_else(|| code_kind_for(code))
                .as_str()
                .to_owned(),
        );
        return (Some(code.to_owned()), kind);
    }
    (
        stored_code.map(str::to_owned),
        stored_kind.map(str::to_owned),
    )
}
const STAMP_SQL: &str = "UPDATE library_works SET nfo_entry_id=?3,nfo_modified_at=?4,state=CASE WHEN ?5 THEN 'nfo_invalid' ELSE state END WHERE account_scope=?1 AND folder_id=?2 AND visible=1";
const PENDING_SQL:&str="SELECT w.folder_id,e.entry_id,e.modified_at,e.size_bytes,w.nfo_entry_id,w.nfo_modified_at,e.display_name
FROM library_works w JOIN search_index_generations g ON g.account_scope=w.account_scope AND g.state='active'
JOIN search_index_entries e INDEXED BY idx_search_entries_sidecar ON e.account_scope=w.account_scope AND e.generation=g.generation AND e.parent_id=w.folder_id
WHERE w.account_scope=?1 AND w.visible=1 AND e.entry_kind='file' AND substr(lower(e.display_name),-4) IN ('.srt','.ass','.ssa','.vtt','.nfo') AND substr(lower(e.display_name),-4)='.nfo'
AND NOT EXISTS(SELECT 1 FROM library_write_ops op WHERE op.account_scope=w.account_scope AND op.folder_id=w.folder_id AND op.step<>'done')
ORDER BY w.folder_id,lower(e.display_name)='movie.nfo' DESC,e.entry_id";
const VIDEO_SQL: &str = "SELECT e.display_name FROM search_index_entries e INDEXED BY idx_search_entries_video JOIN search_index_generations g ON g.account_scope=e.account_scope AND g.generation=e.generation WHERE e.account_scope=?1 AND g.state='active' AND e.parent_id=?2 AND e.entry_kind='file' AND e.category='video'";

const COVER_SQL: &str = "SELECT e.entry_id,e.display_name,e.width,e.height FROM search_index_generations g CROSS JOIN search_index_entries e INDEXED BY idx_search_entries_parent ON e.account_scope=g.account_scope AND e.generation=g.generation AND e.parent_id=?2 WHERE g.account_scope=?1 AND g.state='active' AND e.entry_kind='file' AND e.category='image'";
const HINTS_SQL: &str = "SELECT (SELECT e.display_name FROM search_index_entries e JOIN search_index_generations g USING(account_scope,generation) WHERE e.account_scope=?1 AND e.entry_id=?2 AND e.entry_kind='folder' AND g.state='active'),(SELECT image_entry_id FROM local_work_covers WHERE account_scope=?1 AND folder_id=?2)";

pub(super) fn load(
    c: &Connection,
    account: &str,
    folder: &str,
) -> Result<NfoMetadata, DomainError> {
    let mut m = c
        .query_row(GET_SQL, [account, folder], |r| {
            Ok(NfoMetadata {
                code: r.get(0)?,
                title: r.get(1)?,
                original_title: r.get(2)?,
                release_date: r.get(3)?,
                runtime_min: r.get(4)?,
                rating: r.get(5)?,
                plot: r.get(6)?,
                website: r.get(7)?,
                ..Default::default()
            })
        })
        .optional()
        .map_err(db)?
        .ok_or(DomainError::DriveNotFound)?;
    entities::read(c, account, folder, &mut m)?;
    Ok(m)
}

pub(super) fn work_metadata(
    store: &SqliteTransferStore,
    account: &str,
    folder: &str,
) -> Result<NfoMetadata, DomainError> {
    let [a, f] = [account, folder].map(str::to_owned);
    store.call_search_read(move |c| {
        let mut m = load(c, &a, &f)?;
        // LC-63: with it the preview knows whether a write adds a cover.
        if let Some(cover) = read_hints(c, &a, &f)?.shown {
            m.fanart = cover.name;
        }
        Ok(m)
    })
}

/// LC-80: what the index says about the cover of a work, by the rule that the write uses.
// reuse-ignore: fills CoverHints from the index; the rule is standing_cover, shared with prepare
fn read_hints(c: &Connection, account: &str, folder: &str) -> Result<CoverHints, DomainError> {
    type Row = (String, String, Option<u32>, Option<u32>);
    let (folder_name, chosen): (Option<String>, Option<String>) = c
        .query_row(HINTS_SQL, [account, folder], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(db)?;
    let rows = c
        .prepare(COVER_SQL)
        .map_err(db)?
        .query_map([account, folder], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })
        .map_err(db)?
        .collect::<rusqlite::Result<Vec<Row>>>()
        .map_err(db)?;
    let pictures = rows
        .iter()
        .map(|(id, name, width, height)| Picture {
            id,
            name,
            width: *width,
            height: *height,
        })
        .collect::<Vec<_>>();
    let name = folder_name.as_deref().unwrap_or_default();
    let shown = standing_cover(name, &pictures, chosen.as_deref()).map(|cover| OldCover {
        id: cover.id.to_owned(),
        name: cover.name.to_owned(),
    });
    Ok(CoverHints {
        folder_name,
        chosen,
        shown,
    })
}

pub(super) fn cover_hints(
    store: &SqliteTransferStore,
    account: &str,
    folder: &str,
) -> Result<CoverHints, DomainError> {
    let [a, f] = [account, folder].map(str::to_owned);
    store.call_search_read(move |c| read_hints(c, &a, &f))
}

const KIND_SQL: &str =
    "SELECT code_kind FROM library_works WHERE account_scope=?1 AND folder_id=?2 AND visible=1";

pub(super) fn work_code_kind(
    store: &SqliteTransferStore,
    account: &str,
    folder: &str,
) -> Result<Option<String>, DomainError> {
    let [a, f] = [account.to_owned(), folder.to_owned()];
    store.call_search_read(move |c| {
        c.query_row(KIND_SQL, [a, f], |r| r.get::<_, Option<String>>(0))
            .optional()
            .map(Option::flatten)
            .map_err(db)
    })
}
fn update(
    c: &Connection,
    a: &str,
    f: &str,
    m: &NfoMetadata,
    source: &str,
    now: i64,
) -> Result<(), DomainError> {
    let Some((manual, stored_code, stored_kind)) = stored_pair(c, a, f)? else {
        return Err(DomainError::DriveNotFound);
    };
    let (code, kind) = code_kind_pair(
        manual.as_deref(),
        Some(m.code.as_str()),
        None,
        stored_code.as_deref(),
        stored_kind.as_deref(),
    );
    if c.execute(
        UPDATE_SQL,
        params![
            a,
            f,
            code,
            m.title,
            m.original_title,
            m.release_date,
            m.runtime_min,
            m.rating,
            m.plot,
            m.website,
            source,
            now,
            kind
        ],
    )
    .map_err(db)?
        != 1
    {
        return Err(DomainError::DriveNotFound);
    }
    entities::replace(c, a, f, m)
}
pub(super) fn commit_work_metadata(
    store: &SqliteTransferStore,
    account: &str,
    op: &WriteOp,
) -> Result<(), DomainError> {
    let (a, mut op) = (account.to_owned(), op.clone());
    store.call_search(move |c| {
        let tx = c.transaction().map_err(db)?;
        if op.step != WriteOpStep::Commit {
            return Err(DomainError::RequestConflict);
        }
        if op.payload.video_id.is_some() {
            tx.execute(
                NEW_SQL,
                params![a, op.folder_id, op.payload.root_id, op.updated_at],
            )
            .map_err(db)?;
        }
        if !op.payload.nfo_only {
            let source = match op.payload.candidate.source {
                ScrapeSourceKind::Dmm => "dmm",
                ScrapeSourceKind::JavDb => "javdb",
                ScrapeSourceKind::OnePondo => "one_pondo",
                ScrapeSourceKind::TenMusume => "ten_musume",
                ScrapeSourceKind::Pacopacomama => "pacopacomama",
                ScrapeSourceKind::Carib => "carib",
                ScrapeSourceKind::TokyoHot => "tokyo_hot",
                ScrapeSourceKind::KnightsVisual => "knights_visual",
                ScrapeSourceKind::JavLibrary => "javlibrary",
                ScrapeSourceKind::Fc2 => "fc2",
                ScrapeSourceKind::CaribPr => "carib_pr",
                ScrapeSourceKind::H4610 => "h4610",
            };
            update(
                &tx,
                &a,
                &op.folder_id,
                &op.payload.candidate.metadata,
                source,
                op.updated_at,
            )?;
        }
        for file in &op.payload.files {
            let id = file.entry_id.as_ref().ok_or(DomainError::InvalidInput)?;
            if let Some(name) = &file.actor {
                entities::avatar(&tx, &a, name, id)?;
            }
            // LC-80: neither an earlier 设为封面 nor another picture wins over it.
            if file.name == "fanart.jpg"
                && file.actor.is_none()
                && (file.replaces.is_some() || op.payload.old_cover.is_some())
            {
                save_manual_cover(&tx, &a, &op.folder_id, id)?;
            }
            if file.name == "movie.nfo" {
                tx.execute(STAMP_SQL, params![a, op.folder_id, id, None::<i64>, false])
                    .map_err(db)?;
            }
        }
        op.step = WriteOpStep::Done;
        op.error_code = None;
        write_ops::save(&tx, &a, &op)?;
        tx.commit().map_err(db)
    })
}
pub(super) fn update_nfo_import(
    store: &SqliteTransferStore,
    account: &str,
    item: &NfoItem,
    metadata: Option<&NfoMetadata>,
) -> Result<(), DomainError> {
    let (a, item, m) = (account.to_owned(), item.clone(), metadata.cloned());
    store.call_search_background(move |c| {
        let tx = c.transaction().map_err(db)?;

        if !tx
            .query_row(
                CURRENT_SQL,
                params![a, item.folder_id, item.entry_id, item.modified_at],
                |r| r.get::<_, bool>(0),
            )
            .map_err(db)?
        {
            return Err(DomainError::SourceChanged);
        }
        if let Some(m) = &m {
            update(
                &tx,
                &a,
                &item.folder_id,
                m,
                "nfo",
                crate::store::now_ms() as i64,
            )?;
        }
        if tx
            .execute(
                STAMP_SQL,
                params![
                    a,
                    item.folder_id,
                    item.entry_id,
                    item.modified_at,
                    m.is_none()
                ],
            )
            .map_err(db)?
            != 1
        {
            return Err(DomainError::DriveNotFound);
        }
        tx.commit().map_err(db)
    })
}
pub(super) fn pending_nfos(
    store: &SqliteTransferStore,
    account: &str,
) -> Result<Vec<NfoItem>, DomainError> {
    let a = account.to_owned();
    store.call_search_read(move |c| {
        let mut stmt = c.prepare(PENDING_SQL).map_err(db)?;
        let mut videos = c.prepare(VIDEO_SQL).map_err(db)?;
        let mut rows = stmt.query([&a]).map_err(db)?;
        let mut result = vec![];
        let mut previous = String::new();
        while let Some(r) = rows.next().map_err(db)? {
            let folder_id: String = r.get(0).map_err(db)?;
            if previous == folder_id {
                continue;
            }
            let name: String = r.get(6).map_err(db)?;
            if !name.eq_ignore_ascii_case("movie.nfo") {
                let stem = &name[..name.len() - 4];
                let mut names = videos.query([&a, &folder_id]).map_err(db)?;
                let mut found = false;
                while let Some(v) = names.next().map_err(db)? {
                    if v.get::<_, String>(0)
                        .map_err(db)?
                        .rsplit_once('.')
                        .is_some_and(|(s, _)| s.eq_ignore_ascii_case(stem))
                    {
                        found = true;
                        break;
                    }
                }
                if !found {
                    continue;
                }
            }
            previous.clone_from(&folder_id);
            let item = NfoItem {
                folder_id,
                entry_id: r.get(1).map_err(db)?,
                modified_at: r.get(2).map_err(db)?,
                size: r
                    .get::<_, Option<i64>>(3)
                    .map_err(db)?
                    .and_then(|n| n.try_into().ok()),
            };
            if r.get::<_, Option<String>>(4).map_err(db)?.as_ref() != Some(&item.entry_id)
                || r.get::<_, Option<i64>>(5).map_err(db)? != item.modified_at
            {
                result.push(item);
            }
        }
        Ok(result)
    })
}

#[cfg(test)]
mod perf5_tests {
    use super::{COVER_SQL, PENDING_SQL, VIDEO_SQL, pending_nfos};
    use crate::migrations;
    use crate::store::SqliteTransferStore;
    use rusqlite::Connection;

    fn empty_db() -> Connection {
        let mut conn = Connection::open_in_memory().unwrap();
        migrations::apply(&mut conn, migrations::MIGRATIONS).unwrap();
        conn
    }

    fn plan(conn: &Connection, sql: &str, args: &[&dyn rusqlite::ToSql]) -> String {
        let explain = format!("EXPLAIN QUERY PLAN {sql}");
        let mut stmt = conn
            .prepare(&explain)
            .unwrap_or_else(|error| panic!("{error}: {explain}"));
        let rows = stmt.query_map(args, |row| row.get::<_, String>(3)).unwrap();
        let mut lines = Vec::new();
        for row in rows {
            lines.push(row.unwrap());
        }
        lines.join("\n")
    }

    #[test]
    fn perf5_pending_nfo_scan_uses_sidecar_index_on_empty_db() {
        let conn = empty_db();
        let access = plan(&conn, PENDING_SQL, &[&"a"]);
        assert!(
            access.contains("USING INDEX idx_search_entries_sidecar"),
            "{access}"
        );
        assert!(!access.contains("SCAN search_index_entries"), "{access}");
    }

    #[test]
    fn perf5_video_query_uses_video_index_on_empty_db() {
        let conn = empty_db();
        let (account, folder) = ("a", "w");
        let args: Vec<&dyn rusqlite::ToSql> = vec![&account, &folder];
        let access = plan(&conn, VIDEO_SQL, &args);
        assert!(
            access.contains("USING INDEX idx_search_entries_video"),
            "{access}"
        );
        assert!(!access.contains("SCAN search_index_entries"), "{access}");
    }

    #[test]
    fn lc80_the_cover_query_reads_one_folder_over_the_parent_index() {
        let conn = empty_db();
        let access = plan(&conn, COVER_SQL, &[&"a", &"w"]);
        crate::store::search::assert_parent_index_plan(&access);
    }

    #[test]
    fn perf5_pending_nfos_edges_match_old_rules() {
        let temp = tempfile::tempdir().unwrap();
        let database = temp.path().join("metadata.sqlite3");
        let store = SqliteTransferStore::open(&database).unwrap();
        let conn = Connection::open(&database).unwrap();
        conn.execute_batch(
            "INSERT INTO search_index_generations(account_scope,generation,state,coverage,started_at) VALUES('a',1,'active','complete',1);
             INSERT INTO library_works(account_scope,folder_id,root_id,state,visible,discovered_at,updated_at) VALUES('a','w','r','unscraped',1,1,1),('a','x','r','unscraped',1,1,1);
             INSERT INTO search_index_entries(account_scope,generation,entry_id,parent_id,display_name,folded_name,entry_kind,category,size_bytes,modified_at) VALUES
               ('a',1,'nm','w','movie.nfo','movie.nfo','file','other',100,1),
               ('a',1,'nx','x','X.NFO','x.nfo','file','other',100,2),
               ('a',1,'ns','w','nfo','nfo','file','other',100,3),
               ('a',1,'na','w','abc','abc','file','other',100,4),
               ('a',1,'nd','w','.nfo','.nfo','file','other',100,5),
               ('a',1,'not','w','ignore.nfo.txt','ignore.nfo.txt','file','other',100,6),
               ('a',1,'vx','x','x.mp4','x.mp4','file','video',100,7);",
        )
        .unwrap();
        // The statement returns what the old `LIKE '%.nfo'` returned; one item
        // per work is then taken from it.
        let ids = |sql: &str| {
            conn.prepare(sql)
                .unwrap()
                .query_map(["a"], |row| row.get::<_, String>(1))
                .unwrap()
                .collect::<Result<Vec<_>, _>>()
                .unwrap()
        };
        let old = PENDING_SQL
            .replace(" INDEXED BY idx_search_entries_sidecar", "")
            .replace(
                "substr(lower(e.display_name),-4) IN ('.srt','.ass','.ssa','.vtt','.nfo') AND substr(lower(e.display_name),-4)='.nfo'",
                "lower(e.display_name) LIKE '%.nfo'",
            );
        assert!(old.contains("LIKE '%.nfo'"), "{old}");
        assert_eq!(ids(PENDING_SQL), ids(&old));
        assert_eq!(ids(PENDING_SQL), ["nm", "nd", "nx"]);
        let items = pending_nfos(&store, "a").unwrap();
        let ids = items
            .iter()
            .map(|item| item.entry_id.as_str())
            .collect::<Vec<_>>();
        assert_eq!(ids, ["nm", "nx"]);
    }
}
