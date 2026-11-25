use std::{
    path::{Path, PathBuf},
    sync::{Mutex, mpsc},
    time::Duration,
};

use rusqlite::Connection;

use mypikpak_core::transfers::ports::StorageError;

use crate::migrations;
use rows::{category_from, category_str};

mod ledger;
mod play_history;
mod preferences;
mod rows;
mod search;
mod transfers;
mod uploads;

pub use preferences::read_boot_render_flags;

const BUSY_TIMEOUT_MS: u64 = 5_000;
type Job = Box<dyn FnOnce(&mut Connection) + Send>;

/// Single-writer SQLite store: one dedicated thread owns the connection and
/// executes every read and write serially.
pub struct SqliteTransferStore {
    sender: Mutex<mpsc::Sender<Job>>,
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as u64)
        .unwrap_or(0)
}
impl SqliteTransferStore {
    pub fn open(path: &Path) -> Result<Self, StorageError> {
        let (job_tx, job_rx) = mpsc::channel::<Job>();
        let (init_tx, init_rx) = mpsc::channel::<Result<(), StorageError>>();
        let path: PathBuf = path.to_path_buf();
        std::thread::Builder::new()
            .name("transfer-store".into())
            .spawn(move || {
                let initialized = Self::initialize(&path);
                let mut conn = match initialized {
                    Ok(conn) => {
                        let _ = init_tx.send(Ok(()));
                        conn
                    }
                    Err(error) => {
                        let _ = init_tx.send(Err(error));
                        return;
                    }
                };
                while let Ok(job) = job_rx.recv() {
                    job(&mut conn);
                }
            })
            .map_err(|_| StorageError::Failed)?;
        init_rx.recv().map_err(|_| StorageError::Failed)??;
        Ok(Self {
            sender: Mutex::new(job_tx),
        })
    }

    fn initialize(path: &Path) -> Result<Connection, StorageError> {
        let mut conn = Connection::open(path).map_err(|_| StorageError::Failed)?;
        conn.pragma_update(None, "journal_mode", "WAL")
            .map_err(|_| StorageError::Failed)?;
        conn.pragma_update(None, "foreign_keys", "ON")
            .map_err(|_| StorageError::Failed)?;
        conn.pragma_update(None, "synchronous", "FULL")
            .map_err(|_| StorageError::Failed)?;
        conn.busy_timeout(Duration::from_millis(BUSY_TIMEOUT_MS))
            .map_err(|_| StorageError::Failed)?;
        migrations::apply(&mut conn, migrations::MIGRATIONS)?;
        Self::recover_search_generations(&mut conn, now_ms() as i64)
            .map_err(|_| StorageError::Failed)?;
        Ok(conn)
    }

    fn call<T>(
        &self,
        job: impl FnOnce(&mut Connection) -> Result<T, StorageError> + Send + 'static,
    ) -> Result<T, StorageError>
    where
        T: Send + 'static,
    {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.sender
            .lock()
            .unwrap()
            .send(Box::new(move |conn| {
                let _ = reply_tx.send(job(conn));
            }))
            .map_err(|_| StorageError::Failed)?;
        reply_rx.recv().map_err(|_| StorageError::Failed)?
    }

    pub fn health(&self) -> Result<(), StorageError> {
        self.call(|conn| {
            conn.query_row("SELECT 1", [], |row| row.get::<_, i64>(0))
                .map_err(|_| StorageError::Failed)?;
            Ok(())
        })
    }
}
