#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use mypikpak_storage_sqlite::migrations::{self, MIGRATIONS};
use rusqlite::Connection;

#[test]
fn perf5_migration_0034_upgrades_from_33_to_34() {
    let mut conn = Connection::open_in_memory().unwrap();
    let up_to_33 = &MIGRATIONS[..33];
    assert_eq!(up_to_33.last().unwrap().version, 33);
    migrations::apply(&mut conn, up_to_33).unwrap();
    conn.execute_batch(
        "INSERT INTO search_index_generations(account_scope,generation,state,coverage,started_at) VALUES('a',1,'active','complete',1);
         INSERT INTO search_index_entries(account_scope,generation,entry_id,parent_id,display_name,folded_name,entry_kind,category) VALUES
           ('a',1,'root',NULL,'Root','root','folder','folder'),
           ('a',1,'w','root','Work','work','folder','folder'),
           ('a',1,'v','w','movie.mp4','movie.mp4','file','video'),
           ('a',1,'s','w','a.SRT','a.srt','file','other'),
           ('a',1,'n','w','movie.nfo','movie.nfo','file','other'),
           ('a',1,'d','w','readme.txt','readme.txt','file','doc');",
    )
    .unwrap();
    for name in [
        "idx_search_entries_folder",
        "idx_search_entries_video",
        "idx_search_entries_sidecar",
    ] {
        let exists: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='index' AND name=?1)",
                [name],
                |row| row.get(0),
            )
            .unwrap();
        assert!(!exists, "{name} must not exist before 34");
    }
    migrations::apply(&mut conn, &MIGRATIONS[..34]).unwrap();
    migrations::apply(&mut conn, &MIGRATIONS[..34]).unwrap();
    let version: i64 = conn
        .query_row("SELECT max(version) FROM schema_migrations", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(version, 34);
    for name in [
        "idx_search_entries_folder",
        "idx_search_entries_video",
        "idx_search_entries_sidecar",
    ] {
        let exists: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='index' AND name=?1)",
                [name],
                |row| row.get(0),
            )
            .unwrap();
        assert!(exists, "{name} must exist after 34");
    }
    let folders: i64 = conn
        .query_row(
            "SELECT count(*) FROM search_index_entries INDEXED BY idx_search_entries_folder WHERE account_scope='a' AND generation=1 AND parent_id='root' AND entry_kind='folder'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let videos: i64 = conn
        .query_row(
            "SELECT count(*) FROM search_index_entries INDEXED BY idx_search_entries_video WHERE account_scope='a' AND generation=1 AND parent_id='w' AND entry_kind='file' AND category='video'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let subtitles: i64 = conn
        .query_row(
            "SELECT count(*) FROM search_index_entries INDEXED BY idx_search_entries_sidecar WHERE account_scope='a' AND generation=1 AND parent_id='w' AND entry_kind='file' AND substr(lower(display_name),-4) IN ('.srt','.ass','.ssa','.vtt','.nfo') AND substr(lower(display_name),-4)<>'.nfo'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!((folders, videos, subtitles), (1, 1, 1));
}
