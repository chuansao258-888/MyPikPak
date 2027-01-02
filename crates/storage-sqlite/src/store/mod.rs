use std::{
    collections::{HashMap, VecDeque},
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

use rusqlite::{Connection, OpenFlags};

use mypikpak_core::transfers::ports::StorageError;
use mypikpak_domain::limits;

use crate::migrations;
use rows::{category_from, category_str};

mod collections;
mod display_modes;
mod duplicate_rules;
mod duplicates;
mod facet_snapshots;
mod ledger;
mod library;
mod local_pins;
mod page_snapshots;
mod preferences;
mod rows;
mod search;
mod staging_cleanup;
mod subtitle_ai;
mod subtitle_choice;
mod thumbnail_links;
mod transfers;
mod upload_cleanup;
mod upload_folder_jobs;
mod uploads;
mod vacuum;
pub(crate) mod writer_watch;

pub use preferences::{
    BootPreferences, read_boot_preferences, read_boot_proxy, read_boot_render_flags,
};
pub use search::entries_named_sql;

#[cfg(test)]
#[path = "../../../core/tests/support/budget.rs"]
mod budget_support;

type Job = Box<dyn FnOnce(&mut Connection) + Send>;

struct QueuedJob {
    lane: StoreLane,
    site: writer_watch::CallSite,
    enqueued_at: Instant,
    run: Job,
}

/// STU-B05: user-initiated writes are queued ahead of background index batches.
#[derive(Clone, Copy, PartialEq, Eq)]
enum WriterPriority {
    Foreground,
    Background,
}

/// BE-R5: public lane selector for all database work.
///
/// `Read` uses the read-only WAL pool (STU-B03); `WriteForeground` and
/// `WriteBackground` share the single writer, with foreground jobs drained first
/// (STU-B05).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoreLane {
    Read,
    WriteForeground,
    WriteBackground,
}

#[derive(Default)]
struct WriterQueueState {
    foreground: VecDeque<QueuedJob>,
    background: VecDeque<QueuedJob>,
    closed: bool,
}

/// Two-lane queue consumed by the single writer thread. Foreground jobs always
/// drain before queued background jobs; one writer thread is still used.
struct WriterQueue {
    state: Mutex<WriterQueueState>,
    cv: Condvar,
}

enum WriterWake {
    Job(QueuedJob),
    Idle,
    Closed,
}

impl WriterQueue {
    fn new() -> Self {
        Self {
            state: Mutex::new(WriterQueueState::default()),
            cv: Condvar::new(),
        }
    }

    fn push(&self, priority: WriterPriority, job: QueuedJob) -> bool {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        if state.closed {
            return false;
        }
        match priority {
            WriterPriority::Foreground => state.foreground.push_back(job),
            WriterPriority::Background => state.background.push_back(job),
        }
        self.cv.notify_one();
        true
    }

    /// Without the store's own jobs: the purge worker queues one at every start.
    fn queued(&self) -> (usize, usize) {
        let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        let count =
            |jobs: &VecDeque<QueuedJob>| jobs.iter().filter(|job| !job.site.is_in(file!())).count();
        (count(&state.foreground), count(&state.background))
    }

    fn close(&self) {
        self.state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .closed = true;
        self.cv.notify_all();
    }

    /// Blocks until a job is available, the timeout elapses with no job, or
    /// the queue closes. Foreground is always checked before background.
    fn next(&self, timeout: Duration) -> WriterWake {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        loop {
            if let Some(job) = state.foreground.pop_front() {
                return WriterWake::Job(job);
            }
            if let Some(job) = state.background.pop_front() {
                return WriterWake::Job(job);
            }
            if state.closed {
                return WriterWake::Closed;
            }
            let (next, waited) = self
                .cv
                .wait_timeout(state, timeout)
                .unwrap_or_else(|error| error.into_inner());
            state = next;
            if waited.timed_out() && state.foreground.is_empty() && state.background.is_empty() {
                return WriterWake::Idle;
            }
        }
    }
}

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

struct ReadPoolState {
    idle: VecDeque<Connection>,
    closed: bool,
}

/// STU-B03 / SC-A4: read-only WAL connections handed out as leases. A waiter
/// takes whichever connection is returned first, never a fixed slot.
struct ReadPool {
    capacity: usize,
    state: Mutex<ReadPoolState>,
    cv: Condvar,
}

/// SC-A4: a borrowed read connection; dropping it returns the connection to
/// the idle list (or drops it once the pool is closed), including on unwind.
struct ReadLease<'a> {
    pool: &'a ReadPool,
    conn: Option<Connection>,
}

impl Drop for ReadLease<'_> {
    fn drop(&mut self) {
        if let Some(conn) = self.conn.take() {
            self.pool.release(conn);
        }
    }
}

impl ReadPool {
    fn open(path: &Path) -> Result<Self, StorageError> {
        if path.to_str() == Some(":memory:") {
            return Ok(Self {
                capacity: 0,
                state: Mutex::new(ReadPoolState {
                    idle: VecDeque::new(),
                    closed: false,
                }),
                cv: Condvar::new(),
            });
        }
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let mut idle = VecDeque::with_capacity(limits::STORE_READ_POOL_SIZE);
        for _ in 0..limits::STORE_READ_POOL_SIZE {
            let conn =
                Connection::open_with_flags(path, flags).map_err(|_| StorageError::Failed)?;
            register_collations(&conn)?;
            conn.busy_timeout(Duration::from_millis(limits::STORE_BUSY_TIMEOUT_MS))
                .map_err(|_| StorageError::Failed)?;
            conn.pragma_update(None, "temp_store", "MEMORY")
                .map_err(|_| StorageError::Failed)?;
            conn.pragma_update(None, "cache_size", -16_000)
                .map_err(|_| StorageError::Failed)?;
            conn.pragma_update(None, "query_only", "ON")
                .map_err(|_| StorageError::Failed)?;
            idle.push_back(conn);
        }
        Ok(Self {
            capacity: limits::STORE_READ_POOL_SIZE,
            state: Mutex::new(ReadPoolState {
                idle,
                closed: false,
            }),
            cv: Condvar::new(),
        })
    }

    fn acquire(&self) -> Option<ReadLease<'_>> {
        if self.capacity == 0 {
            return None;
        }
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        loop {
            if state.closed {
                return None;
            }
            let conn = state.idle.pop_front();
            if conn.is_some() {
                return Some(ReadLease { pool: self, conn });
            }
            state = self
                .cv
                .wait(state)
                .unwrap_or_else(|error| error.into_inner());
        }
    }

    fn release(&self, conn: Connection) {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        if state.closed {
            drop(state);
            drop(conn);
            return;
        }
        state.idle.push_back(conn);
        self.cv.notify_one();
    }

    fn close(&self) {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        state.closed = true;
        let idle = std::mem::take(&mut state.idle);
        drop(state);
        drop(idle);
        self.cv.notify_all();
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
        let mut pending = self
            .pending
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        *pending = true;
        self.cv.notify_one();
    }

    /// Ends the purge thread. The lock is held, because a thread between its
    /// look at `shutdown` and its wait would miss the call and wait for ever.
    fn end(&self) {
        let _pending = self
            .pending
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        self.shutdown.store(true, Ordering::Release);
        self.cv.notify_all();
    }
}

/// Single-writer SQLite store with a read-only WAL connection pool for UI reads
/// and a background chunked-purge worker for retired search generations.
pub struct SqliteTransferStore {
    queue: Arc<WriterQueue>,
    read_pool: ReadPool,
    purge_signal: Arc<PurgeSignal>,
    purge_thread: Mutex<Option<std::thread::JoinHandle<()>>>,
    writer_thread: Mutex<Option<std::thread::JoinHandle<()>>>,
    idle_checkpoint_ms: Arc<AtomicU64>,
    idle_checkpoint_attempts: Arc<AtomicU64>,
    writer_watch: Arc<writer_watch::WriterWatch>,
    compact_after_clear_count: Arc<AtomicU64>,
    /// THC-B12 / TL-PR-1: per-account write epoch. `clear_account` bumps it
    /// before enqueuing its delete so a write-behind batch captured earlier is
    /// dropped inside the writer job instead of resurrecting cleared links.
    thumbnail_link_epochs: Arc<Mutex<HashMap<String, u64>>>,
    /// THC-B12: index media-count queries issued by link purge (must be one
    /// per purge call, never per chunk).
    thumbnail_cap_count_queries: AtomicU64,
}

impl Drop for SqliteTransferStore {
    fn drop(&mut self) {
        self.purge_signal.end();
        if let Some(handle) = self
            .purge_thread
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take()
        {
            let _ = handle.join();
        }
        self.read_pool.close();
        self.queue.close();
        if let Some(handle) = self
            .writer_thread
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take()
        {
            let _ = handle.join();
        }
    }
}

#[allow(clippy::disallowed_methods, reason = "BE-R7 entry point")]
pub(crate) fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as u64)
        .unwrap_or(0)
}

/// Monotonic timestamp entry (BE-R7): the single storage call to `Instant::now`.
#[allow(clippy::disallowed_methods, reason = "BE-R7 entry point")]
pub fn monotonic_now() -> Instant {
    Instant::now()
}

// reuse-ignore: this is the single purge-yield helper; it consumes STORE_PURGE_CHUNK_YIELD_MS (name overlap only)
pub(crate) fn yield_between_purge_chunks() {
    mypikpak_core::retry::sleep_blocking(Duration::from_millis(limits::STORE_PURGE_CHUNK_YIELD_MS));
}
impl SqliteTransferStore {
    pub fn open(path: &Path) -> Result<Self, StorageError> {
        let queue = Arc::new(WriterQueue::new());
        let writer_queue = Arc::clone(&queue);
        let (init_tx, init_rx) = mpsc::channel::<Result<(), StorageError>>();
        let writer_path: PathBuf = path.to_path_buf();
        let idle_checkpoint_ms = Arc::new(AtomicU64::new(limits::STORE_IDLE_CHECKPOINT_DELAY_MS));
        let idle_checkpoint_ms_bg = Arc::clone(&idle_checkpoint_ms);
        let idle_checkpoint_attempts = Arc::new(AtomicU64::new(0));
        let idle_checkpoint_attempts_bg = Arc::clone(&idle_checkpoint_attempts);
        let writer_watch = Arc::new(writer_watch::WriterWatch::new(
            Duration::from_millis(limits::STORE_WRITER_HOLD_LOG_MS),
            Duration::from_millis(limits::STORE_WRITER_HOLD_WARN_MS),
            Duration::from_millis(limits::STORE_WRITER_LOG_RATE_MS),
        ));
        let writer_watch_bg = Arc::clone(&writer_watch);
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
                let mut last_write = monotonic_now();
                loop {
                    let idle_delay = Duration::from_millis(
                        idle_checkpoint_ms_bg
                            .load(Ordering::Relaxed)
                            .max(limits::STORE_IDLE_CHECKPOINT_MIN_MS),
                    );
                    let timeout = if dirty {
                        idle_delay.saturating_sub(last_write.elapsed())
                    } else {
                        idle_delay
                    };
                    match writer_queue.next(timeout) {
                        WriterWake::Job(queued) => {
                            let QueuedJob {
                                lane,
                                site,
                                enqueued_at,
                                run,
                            } = queued;
                            let started = monotonic_now();
                            let before = conn.total_changes();
                            run(&mut conn);
                            let finished = monotonic_now();
                            writer_watch::record_job(
                                &writer_watch_bg,
                                lane,
                                site,
                                enqueued_at,
                                started,
                                finished,
                            );
                            if conn.total_changes() != before {
                                dirty = true;
                                last_write = finished;
                            }
                        }
                        WriterWake::Idle => {
                            if dirty && last_write.elapsed() >= idle_delay {
                                idle_checkpoint_attempts_bg.fetch_add(1, Ordering::Relaxed);
                                match Self::idle_wal_checkpoint_truncate(&conn) {
                                    Ok((0, _, _)) => match Self::idle_incremental_vacuum(&conn) {
                                        Ok(true) => last_write = monotonic_now(),
                                        Ok(false) => dirty = false,
                                        Err(_) => last_write = monotonic_now(),
                                    },
                                    // Busy (a reader still holds a snapshot) or failed:
                                    // wait a full idle period before retrying instead of
                                    // spinning on a zero timeout.
                                    _ => last_write = monotonic_now(),
                                }
                            }
                        }
                        WriterWake::Closed => {
                            let _ = Self::idle_wal_checkpoint_truncate(&conn);
                            break;
                        }
                    }
                }
            })
            .map_err(|_| StorageError::Failed)?;
        match init_rx.recv() {
            Ok(Ok(())) => {}
            Ok(Err(error)) => {
                queue.close();
                let _ = writer_handle.join();
                return Err(error);
            }
            Err(_) => {
                queue.close();
                let _ = writer_handle.join();
                return Err(StorageError::Failed);
            }
        }

        let read_pool = match ReadPool::open(path) {
            Ok(read_pool) => read_pool,
            Err(error) => {
                queue.close();
                let _ = writer_handle.join();
                return Err(error);
            }
        };
        let purge_signal = Arc::new(PurgeSignal::new());
        let purge_queue = Arc::clone(&queue);
        let purge_signal_bg = Arc::clone(&purge_signal);
        let purge_handle = match std::thread::Builder::new()
            .name("sqlite-chunk-purge".into())
            .spawn(move || Self::run_purge_loop(purge_queue, purge_signal_bg))
        {
            Ok(handle) => handle,
            Err(_) => {
                purge_signal.end();
                queue.close();
                let _ = writer_handle.join();
                return Err(StorageError::Failed);
            }
        };

        let store = Self {
            queue,
            read_pool,
            purge_signal,
            purge_thread: Mutex::new(Some(purge_handle)),
            writer_thread: Mutex::new(Some(writer_handle)),
            idle_checkpoint_ms,
            idle_checkpoint_attempts,
            writer_watch,
            compact_after_clear_count: Arc::new(AtomicU64::new(0)),
            thumbnail_link_epochs: Arc::new(Mutex::new(HashMap::new())),
            thumbnail_cap_count_queries: AtomicU64::new(0),
        };
        // Resume any retiring/failed-entry cleanup left over from a prior run.
        store.notify_purge();
        Ok(store)
    }

    fn run_purge_loop(queue: Arc<WriterQueue>, signal: Arc<PurgeSignal>) {
        loop {
            {
                let mut pending = signal
                    .pending
                    .lock()
                    .unwrap_or_else(|error| error.into_inner());
                while !*pending && !signal.shutdown.load(Ordering::Acquire) {
                    pending = signal
                        .cv
                        .wait(pending)
                        .unwrap_or_else(|error| error.into_inner());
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
                let run: Job = Box::new(move |conn| {
                    let _ = reply_tx.send(Self::purge_one_retired_chunk(conn));
                });
                let queued = QueuedJob {
                    lane: StoreLane::WriteBackground,
                    site: writer_watch::CallSite::caller(),
                    enqueued_at: monotonic_now(),
                    run,
                };
                if !queue.push(WriterPriority::Background, queued) {
                    return;
                }
                match reply_rx.recv() {
                    Ok(Ok(true)) => {
                        // Yield between chunks so writer transactions and UI
                        // reads are never starved.
                        std::thread::yield_now();
                        yield_between_purge_chunks();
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
        conn.pragma_update(
            None,
            "journal_size_limit",
            limits::STORE_WAL_SIZE_LIMIT_BYTES,
        )
        .map_err(|_| StorageError::Failed)?;
        conn.busy_timeout(Duration::from_millis(limits::STORE_BUSY_TIMEOUT_MS))
            .map_err(|_| StorageError::Failed)?;
        conn.pragma_update(None, "temp_store", "MEMORY")
            .map_err(|_| StorageError::Failed)?;
        conn.pragma_update(None, "cache_size", -16_000)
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

    fn idle_wal_checkpoint_truncate(conn: &Connection) -> Result<(i64, i64, i64), StorageError> {
        conn.busy_timeout(Duration::ZERO)
            .map_err(|_| StorageError::Failed)?;
        let checkpoint = Self::wal_checkpoint_truncate(conn);
        let restored = conn
            .busy_timeout(Duration::from_millis(limits::STORE_BUSY_TIMEOUT_MS))
            .map_err(|_| StorageError::Failed);
        match (checkpoint, restored) {
            (Ok(result), Ok(())) => Ok(result),
            (Err(error), _) => Err(error),
            (Ok(_), Err(error)) => Err(error),
        }
    }

    /// BE-R5 single lane entry point for every database job.
    #[track_caller]
    pub fn dispatch<T>(
        &self,
        lane: StoreLane,
        job: impl FnOnce(&mut Connection) -> Result<T, StorageError> + Send + 'static,
    ) -> Result<T, StorageError>
    where
        T: Send + 'static,
    {
        match lane {
            StoreLane::Read => self.dispatch_read(job),
            StoreLane::WriteForeground => {
                self.dispatch_write(WriterPriority::Foreground, lane, job)
            }
            StoreLane::WriteBackground => {
                self.dispatch_write(WriterPriority::Background, lane, job)
            }
        }
    }

    #[track_caller]
    fn dispatch_read<T>(
        &self,
        job: impl FnOnce(&mut Connection) -> Result<T, StorageError> + Send + 'static,
    ) -> Result<T, StorageError>
    where
        T: Send + 'static,
    {
        let site = writer_watch::CallSite::caller();
        let asked = monotonic_now();
        if let Some(mut lease) = self.read_pool.acquire()
            && let Some(conn) = lease.conn.as_mut()
        {
            // QR-D5: a long read holds one of three connections, so it is watched too.
            let started = monotonic_now();
            let result = job(conn);
            let watch = &self.writer_watch;
            writer_watch::record_job(
                watch,
                StoreLane::Read,
                site,
                asked,
                started,
                monotonic_now(),
            );
            return result;
        }
        // `:memory:` databases have no separate read connection.
        self.dispatch_write(WriterPriority::Foreground, StoreLane::Read, job)
    }

    #[track_caller]
    fn dispatch_write<T>(
        &self,
        priority: WriterPriority,
        lane: StoreLane,
        job: impl FnOnce(&mut Connection) -> Result<T, StorageError> + Send + 'static,
    ) -> Result<T, StorageError>
    where
        T: Send + 'static,
    {
        let (reply_tx, reply_rx) = mpsc::channel();
        let run: Job = Box::new(move |conn| {
            let _ = reply_tx.send(job(conn));
        });
        let queued = QueuedJob {
            lane,
            site: writer_watch::CallSite::caller(),
            enqueued_at: monotonic_now(),
            run,
        };
        if !self.queue.push(priority, queued) {
            return Err(StorageError::Failed);
        }
        reply_rx.recv().map_err(|_| StorageError::Failed)?
    }

    #[track_caller]
    fn call<T>(
        &self,
        job: impl FnOnce(&mut Connection) -> Result<T, StorageError> + Send + 'static,
    ) -> Result<T, StorageError>
    where
        T: Send + 'static,
    {
        self.dispatch(StoreLane::WriteForeground, job)
    }

    /// STU-B05: background index batches yield the writer to every queued
    /// foreground (user-initiated) job.
    #[track_caller]
    pub(in crate::store) fn call_background<T>(
        &self,
        job: impl FnOnce(&mut Connection) -> Result<T, StorageError> + Send + 'static,
    ) -> Result<T, StorageError>
    where
        T: Send + 'static,
    {
        self.dispatch(StoreLane::WriteBackground, job)
    }

    #[track_caller]
    pub(in crate::store) fn call_read<T>(
        &self,
        job: impl FnOnce(&Connection) -> Result<T, StorageError> + Send + 'static,
    ) -> Result<T, StorageError>
    where
        T: Send + 'static,
    {
        self.dispatch(StoreLane::Read, move |conn| job(conn))
    }

    /// Writes of callers that wait for the single writer: (foreground, background).
    #[doc(hidden)]
    pub fn queued_writes_for_test(&self) -> (usize, usize) {
        self.queue.queued()
    }

    #[doc(hidden)]
    pub fn set_writer_hold_log_for_test(&self, hold_log: Duration) {
        self.writer_watch.set_hold_log(hold_log);
    }

    #[doc(hidden)]
    pub fn set_idle_checkpoint_delay_for_test(&self, delay: Duration) {
        self.idle_checkpoint_ms.store(
            delay
                .as_millis()
                .max(u128::from(limits::STORE_IDLE_CHECKPOINT_MIN_MS)) as u64,
            Ordering::Relaxed,
        );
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
            mypikpak_core::retry::sleep_blocking(duration);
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
                .recv_timeout(Duration::from_secs(limits::STORE_GATE_WRITE_TIMEOUT_SECS))
                .map_err(|_| StorageError::Failed)?;
            tx.commit().map_err(|_| StorageError::Failed)
        })
    }

    #[doc(hidden)]
    pub fn submit_foreground_for_test(
        &self,
        job: impl FnOnce(&mut Connection) -> Result<(), StorageError> + Send + 'static,
    ) -> Result<(), StorageError> {
        self.call(job)
    }

    #[doc(hidden)]
    pub fn submit_background_for_test(
        &self,
        job: impl FnOnce(&mut Connection) -> Result<(), StorageError> + Send + 'static,
    ) -> Result<(), StorageError> {
        self.call_background(job)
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

#[cfg(test)]
mod backend_hardening_tests {
    use super::*;
    use std::{sync::mpsc, thread};

    fn pragma_i64(conn: &Connection, name: &str) -> i64 {
        conn.query_row(&format!("PRAGMA {name}"), [], |row| row.get(0))
            .unwrap()
    }

    #[test]
    fn the_end_waits_for_a_purge_thread_that_is_about_to_sleep() {
        let signal = Arc::new(PurgeSignal::new());
        // The lock a purge thread holds between its look at `shutdown` and its wait.
        let about_to_sleep = signal.pending.lock().unwrap();
        let (done_tx, done_rx) = mpsc::channel();
        let ending = Arc::clone(&signal);
        let closer = thread::spawn(move || {
            ending.end();
            done_tx.send(()).unwrap();
        });
        assert!(done_rx.recv_timeout(Duration::from_millis(200)).is_err());
        drop(about_to_sleep);
        done_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        closer.join().unwrap();
        assert!(signal.shutdown.load(Ordering::Acquire));
    }

    #[test]
    fn sqlite_pragmas_enable_memory_temp_store_and_cache() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pragmas.sqlite3");
        let writer = SqliteTransferStore::initialize(&path).unwrap();
        assert_eq!(pragma_i64(&writer, "temp_store"), 2);
        assert_eq!(pragma_i64(&writer, "cache_size"), -16_000);
        drop(writer);

        let pool = ReadPool::open(&path).unwrap();
        let lease = pool.acquire().unwrap();
        let reader = lease.conn.as_ref().unwrap();
        assert_eq!(pragma_i64(reader, "temp_store"), 2);
        assert_eq!(pragma_i64(reader, "cache_size"), -16_000);
    }

    #[test]
    fn stu_b03_reads_use_read_pool_while_writer_busy() {
        let dir = tempfile::tempdir().unwrap();
        let store =
            Arc::new(SqliteTransferStore::open(&dir.path().join("read-pool.sqlite3")).unwrap());
        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let writer_store = Arc::clone(&store);
        let writer = thread::spawn(move || {
            writer_store.call(move |_| {
                started_tx.send(()).unwrap();
                release_rx.recv_timeout(Duration::from_secs(3)).unwrap();
                Ok(())
            })
        });
        started_rx.recv_timeout(Duration::from_secs(1)).unwrap();
        let read = store.call_read(|conn| {
            conn.query_row("SELECT 42", [], |row| row.get::<_, i64>(0))
                .map_err(|_| StorageError::Failed)
        });
        assert_eq!(read.unwrap(), 42);
        release_tx.send(()).unwrap();
        writer.join().unwrap().unwrap();
    }

    #[test]
    fn stu_b05_idle_checkpoint_and_search_begin_do_not_stall_foreground() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("foreground.sqlite3");
        let store = SqliteTransferStore::open(&path).unwrap();
        let pool_conn = store.read_pool.acquire().unwrap();
        let reader = pool_conn.conn.as_ref().unwrap();
        let tx = reader.unchecked_transaction().unwrap();
        let _: i64 = tx
            .query_row("SELECT count(*) FROM sqlite_master", [], |row| row.get(0))
            .unwrap();
        let checkpoint_started = Instant::now();
        store
            .call(|conn| SqliteTransferStore::idle_wal_checkpoint_truncate(conn).map(|_| ()))
            .unwrap();
        let checkpoint_elapsed = checkpoint_started.elapsed();
        eprintln!("stu_b05_idle_checkpoint elapsed={checkpoint_elapsed:?}");
        assert!(checkpoint_elapsed < super::budget_support::budget(Duration::from_millis(500)));
        drop(tx);
        drop(pool_conn);
        store.call(|conn| {
            conn.execute(
                "INSERT INTO search_index_generations(account_scope,generation,state,started_at) VALUES ('foreground-account',1,'failed',0)",
                [],
            ).map_err(|_| StorageError::Failed)?;
            let mut statement = conn.prepare_cached(
                "INSERT INTO search_index_entries(account_scope,generation,entry_id,display_name,folded_name,entry_kind,category) VALUES ('foreground-account',1,?1,?1,?1,'file','doc')",
            ).map_err(|_| StorageError::Failed)?;
            for index in 0..1_200 {
                statement.execute([format!("stale-{index}")]).map_err(|_| StorageError::Failed)?;
            }
            Ok(())
        }).unwrap();
        let begin_started = Instant::now();
        assert_eq!(
            mypikpak_core::search::ports::SearchIndexStore::begin_generation(
                &store,
                "foreground-account",
                1,
            )
            .unwrap(),
            2
        );
        let begin_elapsed = begin_started.elapsed();
        eprintln!("stu_b05_search_begin elapsed={begin_elapsed:?}");
        assert!(begin_elapsed < super::budget_support::budget(Duration::from_millis(500)));
    }
}
