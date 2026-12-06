use super::*;

pub(super) struct Fixture {
    pub(super) store: Arc<SqliteTransferStore>,
    pub(super) generation: i64,
    dir: TempDir,
}

impl Fixture {
    pub(super) fn path(&self) -> std::path::PathBuf {
        self.dir.path().join("mypikpak.sqlite3")
    }
}

const FIXTURE_BATCH: usize = 10_000;

fn fixture_rows(folders: usize, total: usize, start: usize) -> Vec<IndexedEntry> {
    let mut rows = Vec::with_capacity(FIXTURE_BATCH.min(total - start));
    for i in start..(start + FIXTURE_BATCH).min(total) {
        if i < folders {
            let mut e = row(&format!("f{i:04}"), &format!("Film {i}"), None);
            e.entry_kind = EntryKind::Folder;
            e.category = EntryCategory::Folder;
            rows.push(e);
        } else if i < folders + folders * 30 {
            let parent = (i - folders) / 30;
            let mut e = row(
                &format!("c{i:07}"),
                &format!("Film {parent} episode {i}"),
                None,
            );
            e.parent_id = Some(format!("f{parent:04}"));
            e.category = if i % 3 == 0 {
                EntryCategory::Video
            } else {
                EntryCategory::Image
            };
            e.width = Some(600);
            e.height = Some(900);
            rows.push(e);
        } else {
            rows.push(row(&format!("filler{i:07}"), "unrelated", None));
        }
    }
    rows
}

pub(super) fn build_fixture() -> Fixture {
    const TOTAL: usize = 1_000_000;
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(SqliteTransferStore::open(&dir.path().join("mypikpak.sqlite3")).unwrap());
    let generation = store.begin_generation(A, 1).unwrap();
    let fixture = Fixture {
        store,
        generation,
        dir,
    };
    let started = Instant::now();
    for start in (0..TOTAL).step_by(FIXTURE_BATCH) {
        fixture
            .store
            .insert_batch(A, generation, &fixture_rows(FOLDERS, TOTAL, start))
            .unwrap();
    }
    fixture
        .store
        .activate_generation(A, generation, coverage(true), 1, TOTAL as u64, 2)
        .unwrap();
    report(format_args!(
        "COL-3 BE-R2 production C 1M fixture build: {} ms",
        started.elapsed().as_millis()
    ));
    insert_coverage(&fixture.path(), generation, FOLDERS);
    fixture
}

fn insert_coverage(path: &std::path::Path, generation: i64, folders: usize) {
    let conn = Connection::open(path).unwrap();
    for i in 0..folders {
        conn.execute(
            "INSERT INTO search_folder_coverage(account_scope,generation,parent_id,complete,last_reconciled_at) VALUES(?1,?2,?3,1,1)",
            params![A, generation, format!("f{i:04}")],
        )
        .unwrap();
    }
}
