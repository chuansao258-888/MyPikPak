use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc,
    },
    time::Duration,
};

use rusqlite::{Connection, OpenFlags};

use mypikpak_core::transfers::ports::StorageError;

use crate::migrations;
use rows::{category_from, category_str};

mod display_modes;
mod ledger;
mod play_history;
mod preferences;
mod rows;
mod search;
mod transfers;
mod uploads;

pub use preferences::read_boot_render_flags;

const BUSY_TIMEOUT_MS: u64 = 5_000;
const READ_POOL_SIZE: usize = 3;
type Job = Box<dyn FnOnce(&mut Connection) + Send>;

struct ReadPool {
    slots: Vec<Mutex<Connection>>,
    next: AtomicUsize,
}

impl ReadPool {
    fn open(path: &Path) -> Result<Self, StorageError> {
        if path.to_str() == Some(":memory:") {
            return Ok(Self {
                slots: Vec::new(),
                next: AtomicUsize::new(0),
            });
        }
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let mut slots = Vec::with_capacity(READ_POOL_SIZE);
        for _ in 0..READ_POOL_SIZE {
            let conn =
                Connection::open_with_flags(path, flags).map_err(|_| StorageError::Failed)?;
            conn.busy_timeout(Duration::from_millis(BUSY_TIMEOUT_MS))
                .map_err(|_| StorageError::Failed)?;
            conn.pragma_update(None, "query_only", "ON")
                .map_err(|_| StorageError::Failed)?;
            slots.push(Mutex::new(conn));
        }
        Ok(Self {
            slots,
            next: AtomicUsize::new(0),
        })
    }

    fn acquire(&self) -> Option<std::sync::MutexGuard<'_, Connection>> {
        if self.slots.is_empty() {
            return None;
        }
        let start = self.next.fetch_add(1, Ordering::Relaxed);
        for offset in 0..self.slots.len() {
            let idx = (start + offset) % self.slots.len();
            if let Ok(guard) = self.slots[idx].try_lock() {
                return Some(guard);
            }
        }
        Some(self.slots[start % self.slots.len()].lock().unwrap())
    }
}

struct PurgeSignal {
    pending: Mutex<bool>,
    cv: Condvar,
    shutdown: AtomicBool,
}

impl PurgeSignal {
    fn new() -> Self {
        Self {
            pending: Mutex::new(false),
            cv: Condvar::new(),
            shutdown: AtomicBool::new(false),
        }
    }

    fn notify(&self) {
        let mut pending = self.pending.lock().unwrap();
        *pending = true;
        self.cv.notify_one();
    }
}

/// Single-writer SQLite store with a read-only WAL connection pool for UI reads
/// and a background chunked-purge worker for retired search generations.
pub struct SqliteTransferStore {
    sender: Mutex<mpsc::Sender<Job>>,
    read_pool: ReadPool,
    purge_signal: Arc<PurgeSignal>,
    purge_thread: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl Drop for SqliteTransferStore {
    fn drop(&mut self) {
        self.purge_signal.shutdown.store(true, Ordering::Release);
        self.purge_signal.cv.notify_all();
        if let Some(handle) = self.purge_thread.lock().unwrap().take() {
            let _ = handle.join();
        }
    }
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
        let writer_path: PathBuf = path.to_path_buf();
        std::thread::Builder::new()
            .name("transfer-store".into())
            .spawn(move || {
                let initialized = Self::initialize(&writer_path);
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

        let read_pool = ReadPool::open(path)?;
        let purge_signal = Arc::new(PurgeSignal::new());
        let purge_sender = job_tx.clone();
        let purge_signal_bg = Arc::clone(&purge_signal);
        let purge_handle = std::thread::Builder::new()
            .name("sqlite-chunk-purge".into())
            .spawn(move || Self::run_purge_loop(purge_sender, purge_signal_bg))
            .map_err(|_| StorageError::Failed)?;

        let store = Self {
            sender: Mutex::new(job_tx),
            read_pool,
            purge_signal,
            purge_thread: Mutex::new(Some(purge_handle)),
        };
        // Resume any retiring/failed-entry cleanup left over from a prior run.
        store.notify_purge();
        Ok(store)
    }

    fn run_purge_loop(sender: mpsc::Sender<Job>, signal: Arc<PurgeSignal>) {
        loop {
            {
                let mut pending = signal.pending.lock().unwrap();
                while !*pending && !signal.shutdown.load(Ordering::Acquire) {
                    pending = signal.cv.wait(pending).unwrap();
                }
                if signal.shutdown.load(Ordering::Acquire) {
                    return;
                }
                *pending = false;
            }
            loop {
                if signal.shutdown.load(Ordering::Acquire) {
                    return;
                }
                let (reply_tx, reply_rx) = mpsc::channel();
                let sent = sender.send(Box::new(move |conn| {
                    let _ = reply_tx.send(Self::purge_one_retired_chunk(conn));
                }));
                if sent.is_err() {
                    return;
                }
                match reply_rx.recv() {
                    Ok(Ok(true)) => {
                        // Yield between chunks so writer transactions and UI
                        // reads are never starved.
                        std::thread::yield_now();
                        std::thread::sleep(Duration::from_millis(1));
                    }
                    Ok(Ok(false)) | Ok(Err(_)) | Err(_) => break,
                }
            }
        }
    }

    pub(in crate::store) fn notify_purge(&self) {
        self.purge_signal.notify();
    }

    fn initialize(path: &Path) -> Result<Connection, StorageError> {
        let mut conn = Connection::open(path).map_err(|_| StorageError::Failed)?;
        conn.pragma_update(None, "journal_mode", "WAL")
            .map_err(|_| StorageError::Failed)?;
        conn.pragma_update(None, "foreign_keys", "ON")
            .map_err(|_| StorageError::Failed)?;
        // WAL + synchronous = NORMAL cannot corrupt the database file; the
        // search index is rebuildable and transfer checkpoints tolerate losing
        // the last commit on sudden power loss (PERF-F02).
        conn.pragma_update(None, "synchronous", "NORMAL")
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

    pub(in crate::store) fn call_read<T>(
        &self,
        job: impl FnOnce(&Connection) -> Result<T, StorageError> + Send + 'static,
    ) -> Result<T, StorageError>
    where
        T: Send + 'static,
    {
        if let Some(guard) = self.read_pool.acquire() {
            return job(&guard);
        }
        self.call(move |conn| job(conn))
    }

    #[doc(hidden)]
    pub fn hold_write_tx_for_test(&self, duration: Duration) -> Result<(), StorageError> {
        self.call(move |conn| {
            let tx = conn
                .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                .map_err(|_| StorageError::Failed)?;
            std::thread::sleep(duration);
            tx.commit().map_err(|_| StorageError::Failed)
        })
    }

    #[doc(hidden)]
    pub fn synchronous_mode_for_test(&self) -> Result<i64, StorageError> {
        self.call(|conn| {
            conn.pragma_query_value(None, "synchronous", |row| row.get::<_, i64>(0))
                .map_err(|_| StorageError::Failed)
        })
    }

    pub fn health(&self) -> Result<(), StorageError> {
        self.call_read(|conn| {
            conn.query_row("SELECT 1", [], |row| row.get::<_, i64>(0))
                .map_err(|_| StorageError::Failed)?;
            Ok(())
        })
    }
}
