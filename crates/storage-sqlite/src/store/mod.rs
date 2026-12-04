use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

use rusqlite::{Connection, OpenFlags};

use mypikpak_core::transfers::ports::StorageError;

use crate::migrations;
use rows::{category_from, category_str};

mod collections;
mod display_modes;
mod ledger;
mod local_pins;
mod play_history;
mod preferences;
mod rows;
mod search;
mod staging_cleanup;
mod transfers;
mod uploads;
mod vacuum;

pub use preferences::read_boot_render_flags;

const BUSY_TIMEOUT_MS: u64 = 5_000;
const READ_POOL_SIZE: usize = 3;
const WAL_SIZE_LIMIT_BYTES: i64 = 64 * 1024 * 1024;
const IDLE_CHECKPOINT_DELAY_MS: u64 = 30_000;
type Job = Box<dyn FnOnce(&mut Connection) + Send>;

/// BRW-B17: SQLite orders facet pages with the same natural, Unicode
/// case-insensitive comparison the Rust sorter uses, so the two paths agree.
pub(crate) const FACET_NAME_COLLATION: &str = "mypikpak_natural_ci";

fn register_collations(conn: &Connection) -> Result<(), StorageError> {
    conn.create_collation(
        FACET_NAME_COLLATION,
        mypikpak_domain::drive_sort::natural_case_insensitive_cmp,
    )
    .map_err(|_| StorageError::Failed)
}

struct ReadPool {
    slots: Vec<Mutex<Option<Connection>>>,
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
            register_collations(&conn)?;
            conn.busy_timeout(Duration::from_millis(BUSY_TIMEOUT_MS))
                .map_err(|_| StorageError::Failed)?;
            conn.pragma_update(None, "query_only", "ON")
                .map_err(|_| StorageError::Failed)?;
            slots.push(Mutex::new(Some(conn)));
        }
        Ok(Self {
            slots,
            next: AtomicUsize::new(0),
        })
    }

    fn acquire(&self) -> Option<std::sync::MutexGuard<'_, Option<Connection>>> {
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

    fn close(&self) {
        for slot in &self.slots {
            slot.lock().unwrap().take();
        }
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
    sender: Mutex<Option<mpsc::Sender<Job>>>,
    read_pool: ReadPool,
    purge_signal: Arc<PurgeSignal>,
    purge_thread: Mutex<Option<std::thread::JoinHandle<()>>>,
    writer_thread: Mutex<Option<std::thread::JoinHandle<()>>>,
    idle_checkpoint_ms: Arc<AtomicU64>,
    idle_checkpoint_attempts: Arc<AtomicU64>,
    compact_after_clear_count: Arc<AtomicU64>,
}

impl Drop for SqliteTransferStore {
    fn drop(&mut self) {
        self.purge_signal.shutdown.store(true, Ordering::Release);
        self.purge_signal.cv.notify_all();
        if let Some(handle) = self.purge_thread.lock().unwrap().take() {
            let _ = handle.join();
        }
        self.read_pool.close();
        self.sender.lock().unwrap().take();
        if let Some(handle) = self.writer_thread.lock().unwrap().take() {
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
        let idle_checkpoint_ms = Arc::new(AtomicU64::new(IDLE_CHECKPOINT_DELAY_MS));
        let idle_checkpoint_ms_bg = Arc::clone(&idle_checkpoint_ms);
        let idle_checkpoint_attempts = Arc::new(AtomicU64::new(0));
        let idle_checkpoint_attempts_bg = Arc::clone(&idle_checkpoint_attempts);
        let writer_handle = std::thread::Builder::new()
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
                // PERF-R3 D1 inherited WAL: treat any WAL left behind by a prior
                // crashed/killed process as needing a TRUNCATE checkpoint after
                // the first idle period, even if this process performs no writes.
                let mut dirty = true;
                let mut last_write = Instant::now();
                loop {
                    let idle_delay =
                        Duration::from_millis(idle_checkpoint_ms_bg.load(Ordering::Relaxed).max(1));
                    let timeout = if dirty {
                        idle_delay.saturating_sub(last_write.elapsed())
                    } else {
                        idle_delay
                    };
                    match job_rx.recv_timeout(timeout) {
                        Ok(job) => {
                            let before = conn.total_changes();
                            job(&mut conn);
                            if conn.total_changes() != before {
                                dirty = true;
                                last_write = Instant::now();
                            }
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            if dirty && last_write.elapsed() >= idle_delay {
                                idle_checkpoint_attempts_bg.fetch_add(1, Ordering::Relaxed);
                                match Self::wal_checkpoint_truncate(&conn) {
                                    Ok((0, _, _)) => match Self::idle_incremental_vacuum(&conn) {
                                        Ok(true) => last_write = Instant::now(),
                                        Ok(false) => dirty = false,
                                        Err(_) => last_write = Instant::now(),
                                    },
                                    // Busy (a reader still holds a snapshot) or failed:
                                    // wait a full idle period before retrying instead of
                                    // spinning on a zero timeout.
                                    _ => last_write = Instant::now(),
                                }
                            }
                        }
                        Err(mpsc::RecvTimeoutError::Disconnected) => {
                            let _ = Self::wal_checkpoint_truncate(&conn);
                            break;
                        }
                    }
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
            sender: Mutex::new(Some(job_tx)),
            read_pool,
            purge_signal,
            purge_thread: Mutex::new(Some(purge_handle)),
            writer_thread: Mutex::new(Some(writer_handle)),
            idle_checkpoint_ms,
            idle_checkpoint_attempts,
            compact_after_clear_count: Arc::new(AtomicU64::new(0)),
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
        register_collations(&conn)?;
        Self::enable_incremental_auto_vacuum(&conn)?;
        conn.pragma_update(None, "journal_mode", "WAL")
            .map_err(|_| StorageError::Failed)?;
        conn.pragma_update(None, "foreign_keys", "ON")
            .map_err(|_| StorageError::Failed)?;
        // WAL + synchronous = NORMAL cannot corrupt the database file; the
        // search index is rebuildable and transfer checkpoints tolerate losing
        // the last commit on sudden power loss (PERF-F02).
        conn.pragma_update(None, "synchronous", "NORMAL")
            .map_err(|_| StorageError::Failed)?;
        conn.pragma_update(None, "journal_size_limit", WAL_SIZE_LIMIT_BYTES)
            .map_err(|_| StorageError::Failed)?;
        conn.busy_timeout(Duration::from_millis(BUSY_TIMEOUT_MS))
            .map_err(|_| StorageError::Failed)?;
        migrations::apply(&mut conn, migrations::MIGRATIONS)?;
        Self::recover_search_generations(&mut conn, now_ms() as i64)
            .map_err(|_| StorageError::Failed)?;
        Ok(conn)
    }

    pub(in crate::store) fn wal_checkpoint_passive(
        conn: &Connection,
    ) -> Result<(i64, i64, i64), StorageError> {
        conn.query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })
        .map_err(|_| StorageError::Failed)
    }

    pub(in crate::store) fn wal_checkpoint_truncate(
        conn: &Connection,
    ) -> Result<(i64, i64, i64), StorageError> {
        conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })
        .map_err(|_| StorageError::Failed)
    }

    fn call<T>(
        &self,
        job: impl FnOnce(&mut Connection) -> Result<T, StorageError> + Send + 'static,
    ) -> Result<T, StorageError>
    where
        T: Send + 'static,
    {
        let (reply_tx, reply_rx) = mpsc::channel();
        let guard = self.sender.lock().unwrap();
        let Some(sender) = guard.as_ref() else {
            return Err(StorageError::Failed);
        };
        sender
            .send(Box::new(move |conn| {
                let _ = reply_tx.send(job(conn));
            }))
            .map_err(|_| StorageError::Failed)?;
        drop(guard);
        reply_rx.recv().map_err(|_| StorageError::Failed)?
    }

    pub(in crate::store) fn call_read<T>(
        &self,
        job: impl FnOnce(&Connection) -> Result<T, StorageError> + Send + 'static,
    ) -> Result<T, StorageError>
    where
        T: Send + 'static,
    {
        if let Some(guard) = self.read_pool.acquire()
            && let Some(conn) = guard.as_ref()
        {
            return job(conn);
        }
        self.call(move |conn| job(conn))
    }

    #[doc(hidden)]
    pub fn set_idle_checkpoint_delay_for_test(&self, delay: Duration) {
        self.idle_checkpoint_ms
            .store(delay.as_millis().max(1) as u64, Ordering::Relaxed);
        // Wake the writer loop so it picks up the new timeout immediately.
        let _ = self.call(|_| Ok(()));
    }

    #[doc(hidden)]
    pub fn checkpoint_truncate_for_test(&self) -> Result<(i64, i64, i64), StorageError> {
        self.call(|conn| Self::wal_checkpoint_truncate(conn))
    }

    #[doc(hidden)]
    pub fn idle_checkpoint_attempts_for_test(&self) -> u64 {
        self.idle_checkpoint_attempts.load(Ordering::Relaxed)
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
    pub fn gate_write_tx_for_test(
        &self,
        entered: mpsc::Sender<()>,
        release: mpsc::Receiver<()>,
    ) -> Result<(), StorageError> {
        self.call(move |conn| {
            let tx = conn
                .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                .map_err(|_| StorageError::Failed)?;
            entered.send(()).map_err(|_| StorageError::Failed)?;
            release
                .recv_timeout(Duration::from_secs(60))
                .map_err(|_| StorageError::Failed)?;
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
