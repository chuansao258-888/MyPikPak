#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use mypikpak_core::search::{
    NameCheckItem, NameCheckResult, fold_name,
    ports::{IndexedEntry, SearchIndexStore},
};
use mypikpak_domain::{
    drive::{EntryCategory, EntryKind},
    error::DomainError,
    search::{CoverageCompleteness, CoverageSource, SearchCoverage},
};
use mypikpak_storage_sqlite::SqliteTransferStore;
use rusqlite::{Connection, params};

const ACCOUNT_A: &str = "synthetic-nam-a";
const ACCOUNT_B: &str = "synthetic-nam-b";

fn open(dir: &tempfile::TempDir) -> SqliteTransferStore {
    SqliteTransferStore::open(&dir.path().join("mypikpak.sqlite3")).expect("store opens")
}

fn complete_coverage() -> SearchCoverage {
    SearchCoverage {
        source: CoverageSource::Local,
        completeness: CoverageCompleteness::Complete,
        reason: None,
    }
}

fn entry(id: &str, parent_id: Option<&str>, name: &str, kind: EntryKind) -> IndexedEntry {
    IndexedEntry {
        width: None,
        height: None,
        entry_id: id.into(),
        parent_id: parent_id.map(str::to_owned),
        display_name: name.into(),
        folded_name: fold_name(name),
        entry_kind: kind,
        category: if kind == EntryKind::Folder {
            EntryCategory::Folder
        } else {
            EntryCategory::Doc
        },
        size_bytes: (kind == EntryKind::File).then_some(128),
        content_hash: None,
        modified_at_ms: Some(1),
        created_at_ms: Some(1),
        starred: false,
        shared: Some(false),
        uploaded: Some(false),
    }
}

fn build_account(store: &SqliteTransferStore, account: &str, entries: &[IndexedEntry]) {
    let generation = store.begin_generation(account, 1).unwrap();
    store.insert_batch(account, generation, entries).unwrap();
    store
        .activate_generation(
            account,
            generation,
            complete_coverage(),
            1,
            entries.len() as u64,
            2,
        )
        .unwrap();
}

fn item(name: &str, kind: EntryKind) -> NameCheckItem {
    NameCheckItem {
        name: name.into(),
        kind,
    }
}

fn fixture_entries() -> Vec<IndexedEntry> {
    vec![
        // Root.
        entry("root-travel", None, "旅行", EntryKind::Folder),
        entry("root-doc", None, "说明.pdf", EntryKind::File),
        entry("p1", None, "相册", EntryKind::Folder),
        entry("p2", None, "其他", EntryKind::Folder),
        // Folder p1: a folder, two same-named files and a file of the name that
        // the root folder also uses.
        entry("p1-photo", Some("p1"), "照片", EntryKind::Folder),
        entry("p1-rename", Some("p1"), "草稿.txt", EntryKind::File),
        entry("p1-rename-sibling", Some("p1"), "草稿.txt", EntryKind::File),
        entry("p1-file-travel", Some("p1"), "旅行", EntryKind::File),
        // Folder p2 has a same-named folder as p1.
        entry("p2-photo", Some("p2"), "照片", EntryKind::Folder),
    ]
}

fn built_store(dir: &tempfile::TempDir) -> SqliteTransferStore {
    let store = open(dir);
    build_account(&store, ACCOUNT_A, &fixture_entries());
    build_account(
        &store,
        ACCOUNT_B,
        &[
            entry("b-root-travel", None, "旅行", EntryKind::Folder),
            entry("b-p1", None, "相册", EntryKind::Folder),
            entry("b-p1-photo", Some("b-p1"), "照片", EntryKind::Folder),
        ],
    );
    store
}

#[test]
fn names_taken_create_lookup_covers_folder_and_root_without_exclusion() {
    let dir = tempfile::tempdir().unwrap();
    let store = built_store(&dir);

    let folder = store
        .names_taken(
            ACCOUNT_A,
            Some("p1"),
            None,
            &[
                item("照片", EntryKind::Folder),
                item("旅行", EntryKind::Folder),
                item("旅行", EntryKind::File),
                item("缺失", EntryKind::File),
                item("草稿.txt", EntryKind::Folder),
            ],
        )
        .unwrap();
    assert_eq!(folder.parent_id.as_deref(), Some("p1"));
    assert_eq!(folder.items.len(), 5);
    assert_eq!(folder.items[0], taken("p1-photo", "照片(1)"));
    // Same name of another kind never matches.
    assert_eq!(folder.items[1], free("旅行(1)"));
    assert_eq!(folder.items[2], taken("p1-file-travel", "旅行(1)"));
    assert_eq!(folder.items[3], free("缺失(1)"));
    // A folder lookup never matches a file; folder suggestions append at the end.
    assert_eq!(folder.items[4], free("草稿.txt(1)"));
    assert_eq!(folder.items.len(), 5);

    // Root uses the SQL NULL parent; the requested order is kept.
    let root = store
        .names_taken(
            ACCOUNT_A,
            None,
            None,
            &[
                item("旅行", EntryKind::Folder),
                item("说明.pdf", EntryKind::File),
                item("新建", EntryKind::Folder),
                item("旅行(1)", EntryKind::Folder),
            ],
        )
        .unwrap();
    assert_eq!(root.parent_id, None);
    assert_eq!(
        root.items,
        vec![
            taken("root-travel", "旅行(1)"),
            taken("root-doc", "说明(1).pdf"),
            free("新建(1)"),
            free("旅行(2)"),
        ]
    );
}

#[test]
fn names_taken_rename_uses_entry_folder_and_excludes_the_entry() {
    let dir = tempfile::tempdir().unwrap();
    let store = built_store(&dir);

    // parentId is ignored when renameEntryId is present.
    let renamed = store
        .names_taken(
            ACCOUNT_A,
            Some("p2"),
            Some("p1-rename"),
            &[
                item("草稿.txt", EntryKind::File),
                item("照片", EntryKind::Folder),
                item("旅行", EntryKind::Folder),
                item("相册", EntryKind::Folder),
            ],
        )
        .unwrap();
    assert_eq!(renamed.parent_id.as_deref(), Some("p1"));
    assert_eq!(
        renamed.items[0],
        // The other same-named sibling still answers.
        taken("p1-rename-sibling", "草稿(1).txt")
    );
    assert_eq!(renamed.items[1], taken("p1-photo", "照片(1)"));
    assert_eq!(renamed.items[2], free("旅行(1)"));
    assert_eq!(renamed.items[3], free("相册(1)"));

    // Excluding the only matching entry makes the rename lookup free.
    let only_self = store
        .names_taken(
            ACCOUNT_A,
            None,
            Some("p1-photo"),
            &[item("照片", EntryKind::Folder)],
        )
        .unwrap();
    assert_eq!(only_self.parent_id.as_deref(), Some("p1"));
    assert_eq!(only_self.items[0], free("照片(1)"));

    // Without an excluded entry the same folder lookup finds the row.
    let plain = store
        .names_taken(
            ACCOUNT_A,
            Some("p1"),
            None,
            &[item("照片", EntryKind::Folder)],
        )
        .unwrap();
    assert_eq!(plain.items[0], taken("p1-photo", "照片(1)"));
}

#[test]
fn names_taken_scopes_by_folder_and_account() {
    let dir = tempfile::tempdir().unwrap();
    let store = built_store(&dir);

    // Same name in another folder does not match.
    let other_folder = store
        .names_taken(
            ACCOUNT_A,
            Some("p2"),
            None,
            &[item("照片", EntryKind::Folder)],
        )
        .unwrap();
    assert_eq!(other_folder.items[0], taken("p2-photo", "照片(1)"));
    let absent = store
        .names_taken(
            ACCOUNT_A,
            Some("p2"),
            None,
            &[item("草稿.txt", EntryKind::File)],
        )
        .unwrap();
    assert_eq!(absent.items[0], free("草稿(1).txt"));

    // The same folder id under another account answers only that account's row.
    let account_b = store
        .names_taken(ACCOUNT_B, None, None, &[item("旅行", EntryKind::Folder)])
        .unwrap();
    assert_eq!(account_b.items[0], taken("b-root-travel", "旅行(1)"));
    let account_a = store
        .names_taken(ACCOUNT_A, None, None, &[item("旅行", EntryKind::Folder)])
        .unwrap();
    assert_eq!(account_a.items[0], taken("root-travel", "旅行(1)"));
}

#[test]
fn names_taken_requires_a_selected_generation_and_a_known_rename_entry() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);

    assert_eq!(
        store.names_taken(ACCOUNT_A, None, None, &[item("新建", EntryKind::Folder)]),
        Err(DomainError::StorageFailed)
    );

    // A failed generation is inactive and never answers.
    let generation = store.begin_generation(ACCOUNT_A, 1).unwrap();
    store
        .insert_batch(
            ACCOUNT_A,
            generation,
            &[entry("root-travel", None, "旅行", EntryKind::Folder)],
        )
        .unwrap();
    store
        .fail_generation(ACCOUNT_A, generation, "cancelled", 2)
        .unwrap();
    assert_eq!(
        store.names_taken(ACCOUNT_A, None, None, &[item("旅行", EntryKind::Folder)]),
        Err(DomainError::StorageFailed)
    );

    let built = built_store(&dir);
    assert_eq!(
        built.names_taken(
            ACCOUNT_A,
            Some("p1"),
            Some("missing-entry"),
            &[item("照片", EntryKind::Folder)]
        ),
        Err(DomainError::DriveNotFound)
    );
}

#[test]
fn names_taken_refuses_zero_and_more_than_500_items() {
    let dir = tempfile::tempdir().unwrap();
    let store = built_store(&dir);

    assert_eq!(
        store.names_taken(ACCOUNT_A, None, None, &[]),
        Err(DomainError::InvalidInput)
    );
    let too_many: Vec<NameCheckItem> = (0..501)
        .map(|index| item(&format!("名称{index}"), EntryKind::File))
        .collect();
    assert_eq!(
        store.names_taken(ACCOUNT_A, None, None, &too_many),
        Err(DomainError::InvalidInput)
    );
    let max: Vec<NameCheckItem> = (0..500)
        .map(|index| item(&format!("名称{index}"), EntryKind::File))
        .collect();
    assert_eq!(
        store
            .names_taken(ACCOUNT_A, None, None, &max)
            .unwrap()
            .items
            .len(),
        500
    );
}

#[test]
fn names_taken_query_plan_uses_name_index_and_folded_name() {
    let mut conn = Connection::open_in_memory().unwrap();
    mypikpak_storage_sqlite::migrations::apply(
        &mut conn,
        mypikpak_storage_sqlite::migrations::MIGRATIONS,
    )
    .unwrap();
    let sql = "EXPLAIN QUERY PLAN
        SELECT entry_id FROM search_index_entries INDEXED BY search_index_entries_name
        WHERE account_scope = ?1 AND generation = ?2 AND folded_name = ?3
          AND display_name = ?4 AND parent_id IS ?5 AND entry_kind = ?6
          AND (?7 IS NULL OR entry_id <> ?7)
        LIMIT 1";
    let plan: Vec<String> = conn
        .prepare(sql)
        .unwrap()
        .query_map(
            params![
                ACCOUNT_A,
                1_i64,
                "旅行",
                "旅行",
                Option::<String>::None,
                "folder",
                Option::<String>::None
            ],
            |row| row.get::<_, String>(3),
        )
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let joined = plan.join("\n");
    assert!(
        joined.contains("USING INDEX search_index_entries_name"),
        "expected search_index_entries_name in query plan, got: {joined}"
    );
    assert!(
        joined.contains("folded_name=?"),
        "expected folded_name=? in query plan, got: {joined}"
    );
}

/// Test-local mirror of `NameCheckResult` for readable assertions.
fn taken(taken_by: &str, suggested_name: &str) -> NameCheckResult {
    NameCheckResult {
        taken: true,
        taken_by: Some(taken_by.into()),
        suggested_name: Some(suggested_name.into()),
    }
}

fn free(suggested_name: &str) -> NameCheckResult {
    NameCheckResult {
        taken: false,
        taken_by: None,
        suggested_name: Some(suggested_name.into()),
    }
}

#[test]
fn names_taken_suggestion_skips_existing_candidates_and_stops_after_100() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    let mut entries = vec![
        entry("photo", None, "照片", EntryKind::Folder),
        entry("photo-1", None, "照片(1)", EntryKind::Folder),
        entry("photo-2", None, "照片(2)", EntryKind::Folder),
        entry("report", None, "报告.pdf", EntryKind::File),
        entry("report-1", None, "报告(1).pdf", EntryKind::File),
        entry("full", None, "满", EntryKind::Folder),
    ];
    for number in 1..=100 {
        entries.push(entry(
            &format!("full-{number}"),
            None,
            &format!("满({number})"),
            EntryKind::Folder,
        ));
    }
    build_account(&store, ACCOUNT_A, &entries);

    let result = store
        .names_taken(
            ACCOUNT_A,
            None,
            None,
            &[
                item("照片", EntryKind::Folder),
                item("报告.pdf", EntryKind::File),
                item("满", EntryKind::Folder),
                item("新建", EntryKind::Folder),
            ],
        )
        .unwrap();
    assert_eq!(result.items[0], taken("photo", "照片(3)"));
    assert_eq!(result.items[1], taken("report", "报告(2).pdf"));
    assert_eq!(
        result.items[2],
        NameCheckResult {
            taken: true,
            taken_by: Some("full".into()),
            suggested_name: None,
        }
    );
    assert_eq!(result.items[3], free("新建(1)"));
}

#[test]
fn cli_r9_entries_named_uses_the_name_index() {
    let mut conn = Connection::open_in_memory().unwrap();
    mypikpak_storage_sqlite::migrations::apply(
        &mut conn,
        mypikpak_storage_sqlite::migrations::MIGRATIONS,
    )
    .unwrap();
    let sql = format!(
        "EXPLAIN QUERY PLAN {}",
        mypikpak_storage_sqlite::entries_named_sql()
    );
    let mut statement = conn.prepare(&sql).unwrap();
    let plan: Vec<String> = statement
        .query_map(
            params![ACCOUNT_A, 1_i64, "name", Option::<String>::None, "name"],
            |row| row.get(3),
        )
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let plan = plan.join("\n");
    assert!(
        plan.contains("USING INDEX search_index_entries_name"),
        "{plan}"
    );
    assert!(plan.contains("folded_name=?"), "{plan}");
}

#[test]
fn entries_named_filters_exact_name_parent_and_account_and_caps_results() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    let mut entries: Vec<_> = (0..12)
        .map(|i| entry(&format!("id-{i}"), Some("parent"), "Name", EntryKind::File))
        .collect();
    entries.push(entry("other-case", Some("parent"), "name", EntryKind::File));
    entries.push(entry("other-parent", None, "Name", EntryKind::File));
    build_account(&store, ACCOUNT_A, &entries);
    build_account(
        &store,
        ACCOUNT_B,
        &[entry(
            "other-account",
            Some("parent"),
            "Name",
            EntryKind::File,
        )],
    );
    let matches = store
        .entries_named(ACCOUNT_A, Some("parent"), "Name")
        .unwrap();
    assert_eq!(matches.len(), 11);
    assert!(
        matches
            .iter()
            .all(|row| row.entry_id.starts_with("id-") && row.display_name == "Name")
    );
    let root = store.entries_named(ACCOUNT_A, None, "Name").unwrap();
    assert_eq!(root.len(), 1);
    assert_eq!(root[0].entry_id, "other-parent");
}
