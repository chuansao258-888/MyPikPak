//! Named-pipe server loop for the CLI (CLI-R2, CLI-R3).
//!
//! Creates the first pipe instance synchronously so `OpenError::Taken` is a
//! return value, always creates the next instance before serving the accepted
//! client, bounds concurrency to `CONTROL_MAX_CONNECTIONS`, and runs every task
//! through `TaskRegistry`.

use std::{
    future::Future,
    io,
    pin::Pin,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use mypikpak_core::{
    retry::{RetryFuture, Sleeper, TokioSleeper, run_retry},
    tasks::{TaskHandle, TaskRegistry, TaskScope},
};
use mypikpak_domain::{
    control::{AppFrame, ControlError, ControlErrorCode, ControlOutcome, ControlReply},
    http::HttpClass,
};
use serde::{Serialize, de::DeserializeOwned};
use tokio::{
    io::{AsyncRead, AsyncWrite, AsyncWriteExt, split},
    net::windows::named_pipe::NamedPipeServer,
    sync::{Notify, Semaphore, watch},
};

use super::{
    Access, CONTROL_BUSY_WRITE_TIMEOUT, CONTROL_CLOSE_GRACE, CONTROL_INSTANCE_RETRY_POLICY,
    CONTROL_MAX_CONNECTIONS, OpenError, read_frame, write_frame,
};
use crate::platform::diag::{DiagEvent, LogLevel, log_event};

/// One connected client. Exposes no pipe type.
pub struct Connection {
    reader: Box<dyn AsyncRead + Unpin + Send>,
    writer: Box<dyn AsyncWrite + Unpin + Send>,
    shutdown: watch::Receiver<bool>,
    closed_tx: watch::Sender<bool>,
    closed_rx: watch::Receiver<bool>,
}

impl Connection {
    // reuse-ignore: wraps an accepted named pipe as a Connection
    fn from_pipe(pipe: NamedPipeServer, shutdown: watch::Receiver<bool>) -> Self {
        let (reader, writer) = split(pipe);
        let (closed_tx, closed_rx) = watch::channel(false);
        Self {
            reader: Box::new(reader),
            writer: Box::new(writer),
            shutdown,
            closed_tx,
            closed_rx,
        }
    }

    /// Reads one length-prefixed JSON frame within `limit`.
    /// Any error (or server shutdown) marks the connection closed.
    // reuse-ignore: connection read that also ends on server shutdown; read_frame is the length-prefixed JSON decoder
    pub async fn read<T: DeserializeOwned>(&mut self, limit: Duration) -> io::Result<T> {
        let mut shutdown = self.shutdown.clone();
        let result = tokio::select! {
            biased;
            _ = wait_true(&mut shutdown) => {
                Err(io::Error::new(io::ErrorKind::ConnectionReset, "control server closed"))
            }
            result = read_frame(&mut self.reader, limit) => result,
        };
        if result.is_err() {
            self.closed_tx.send_replace(true);
        }
        result
    }

    /// Writes one length-prefixed JSON frame.
    /// Any error (or server shutdown) marks the connection closed.
    // reuse-ignore: connection write that also ends on server shutdown; write_frame is the length-prefixed JSON encoder
    pub async fn write<T: Serialize>(&mut self, frame: &T) -> io::Result<()> {
        let mut shutdown = self.shutdown.clone();
        let result = tokio::select! {
            biased;
            _ = wait_true(&mut shutdown) => {
                Err(io::Error::new(io::ErrorKind::ConnectionReset, "control server closed"))
            }
            result = write_frame(&mut self.writer, frame) => result,
        };
        if result.is_err() {
            self.closed_tx.send_replace(true);
        }
        result
    }

    /// Completes when the client has gone away or the server closes.
    // reuse-ignore: waits until this pipe connection ends; library worker closed is a job-state flag
    pub fn closed(&self) -> impl Future<Output = ()> + Send + 'static {
        let mut shutdown = self.shutdown.clone();
        let mut closed = self.closed_rx.clone();
        async move {
            tokio::select! {
                biased;
                _ = wait_true(&mut shutdown) => {}
                _ = wait_true(&mut closed) => {}
            }
        }
    }
}

/// Answers one client connection.
pub trait ControlHandler: Send + Sync + 'static {
    // reuse-ignore: answers one accepted pipe connection; gate test NoopHandler is a test double
    fn handle(&self, connection: Connection) -> Pin<Box<dyn Future<Output = ()> + Send + '_>>;
}

struct OpenInstances {
    count: AtomicUsize,
    idle: Notify,
}

impl OpenInstances {
    // reuse-ignore: live pipe-instance counter for ControlServer::close
    fn new() -> Arc<Self> {
        Arc::new(Self {
            count: AtomicUsize::new(0),
            idle: Notify::new(),
        })
    }

    // reuse-ignore: counts live pipe instances until close; qos enter is the foreground activity gate
    fn enter(self: &Arc<Self>) -> InstanceGuard {
        self.count.fetch_add(1, Ordering::AcqRel);
        InstanceGuard {
            instances: Arc::clone(self),
        }
    }

    // reuse-ignore: waits until every pipe instance guard has dropped
    async fn wait_zero(&self) {
        loop {
            let notified = self.idle.notified();
            if self.count.load(Ordering::Acquire) == 0 {
                return;
            }
            notified.await;
        }
    }
}

struct InstanceGuard {
    instances: Arc<OpenInstances>,
}

impl Drop for InstanceGuard {
    // reuse-ignore: decrements the live pipe-instance count; other Drop impls release unrelated resources
    fn drop(&mut self) {
        if self.instances.count.fetch_sub(1, Ordering::AcqRel) == 1 {
            self.instances.idle.notify_waiters();
        }
    }
}

/// Running named-pipe server.
pub struct ControlServer {
    shutdown_tx: watch::Sender<bool>,
    abort_tx: watch::Sender<bool>,
    instances: Arc<OpenInstances>,
    loop_handle: Option<TaskHandle<()>>,
}

impl ControlServer {
    /// Creates the first instance synchronously so `OpenError::Taken` is a
    /// return value, then accepts connections on registered tasks.
    // reuse-ignore: opens the first pipe instance and spawns accept_loop; ControlGate::start owns the allow-switch lifecycle
    pub fn open(
        name: String,
        access: Arc<Access>,
        handler: Arc<dyn ControlHandler>,
        registry: TaskRegistry,
        scope: TaskScope,
    ) -> Result<Self, OpenError> {
        let first = access.instance(&name, true)?;
        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        let (abort_tx, abort_rx) = watch::channel(false);
        let instances = OpenInstances::new();
        let permits = Arc::new(Semaphore::new(CONTROL_MAX_CONNECTIONS));

        let loop_instances = Arc::clone(&instances);
        let loop_registry = registry.clone();
        let loop_scope = scope.clone();
        let loop_handle = registry.spawn("control_pipe.accept", scope, async move {
            accept_loop(
                first,
                name,
                access,
                handler,
                loop_registry,
                loop_scope,
                permits,
                loop_instances,
                shutdown_rx,
                abort_rx,
            )
            .await;
        });

        Ok(Self {
            shutdown_tx,
            abort_tx,
            instances,
            loop_handle: Some(loop_handle),
        })
    }

    /// Stops accepting new clients, ends all open connections, and waits until
    /// every pipe instance is dropped so the pipe name is free on return.
    // reuse-ignore: shuts down the control pipe server; playback close stops a media player
    pub async fn close(mut self) {
        let _ = self.shutdown_tx.send(true);
        if let Some(handle) = self.loop_handle.take() {
            let _ = handle.await;
        }
        if tokio::time::timeout(CONTROL_CLOSE_GRACE, self.instances.wait_zero())
            .await
            .is_err()
        {
            let _ = self.abort_tx.send(true);
            self.instances.wait_zero().await;
        }
    }
}

impl Drop for ControlServer {
    // reuse-ignore: signals pipe shutdown if close was not awaited; other Drop impls release unrelated resources
    fn drop(&mut self) {
        let _ = self.shutdown_tx.send(true);
    }
}

#[allow(clippy::too_many_arguments)]
// reuse-ignore: accepts pipe clients and hands each connection to ControlHandler; ControlGate::start only opens or closes the server
async fn accept_loop(
    first: NamedPipeServer,
    name: String,
    access: Arc<Access>,
    handler: Arc<dyn ControlHandler>,
    registry: TaskRegistry,
    scope: TaskScope,
    permits: Arc<Semaphore>,
    instances: Arc<OpenInstances>,
    mut shutdown_rx: watch::Receiver<bool>,
    abort_rx: watch::Receiver<bool>,
) {
    let mut current = Some(first);
    loop {
        let pipe = match current.take() {
            Some(pipe) => pipe,
            None => match create_next_instance(&access, &name, &mut shutdown_rx).await {
                Some(pipe) => pipe,
                None => break,
            },
        };

        let connected = tokio::select! {
            biased;
            _ = wait_true(&mut shutdown_rx) => {
                drop(pipe);
                break;
            }
            result = pipe.connect() => result,
        };

        if let Err(error) = connected {
            drop(pipe);
            log_pipe_error("control_pipe.connect", &error);
            if *shutdown_rx.borrow() {
                break;
            }
            current = create_next_instance(&access, &name, &mut shutdown_rx).await;
            if current.is_none() {
                break;
            }
            continue;
        }

        if *shutdown_rx.borrow() {
            drop(pipe);
            break;
        }

        // CLI-R3: create the next instance BEFORE serving this client.
        current = create_next_instance(&access, &name, &mut shutdown_rx).await;
        if current.is_none() {
            drop(pipe);
            break;
        }

        match Arc::clone(&permits).try_acquire_owned() {
            Ok(permit) => {
                let guard = instances.enter();
                let handler = Arc::clone(&handler);
                let conn_shutdown = shutdown_rx.clone();
                let mut conn_abort = abort_rx.clone();
                drop(
                    registry.spawn("control_pipe.connection", scope.clone(), async move {
                        let _guard = guard;
                        let _permit = permit;
                        let connection = Connection::from_pipe(pipe, conn_shutdown);
                        tokio::select! {
                            biased;
                            _ = wait_true(&mut conn_abort) => {}
                            _ = handler.handle(connection) => {}
                        }
                    }),
                );
            }
            Err(_) => {
                let guard = instances.enter();
                let mut busy_abort = abort_rx.clone();
                drop(
                    registry.spawn("control_pipe.busy", scope.clone(), async move {
                        let _guard = guard;
                        tokio::select! {
                            biased;
                            _ = wait_true(&mut busy_abort) => {}
                            _ = send_busy(pipe) => {}
                        }
                    }),
                );
            }
        }
    }
}

// reuse-ignore: creates the next pipe instance with retry through CONTROL_INSTANCE_RETRY_POLICY
async fn create_next_instance(
    access: &Access,
    name: &str,
    shutdown: &mut watch::Receiver<bool>,
) -> Option<NamedPipeServer> {
    open_with_retry(|| access.instance(name, false), &TokioSleeper, shutdown).await
}

fn try_open_instance<T, F>(opener: &mut F) -> RetryFuture<'_, T, OpenError>
where
    T: Send + 'static,
    F: FnMut() -> Result<T, OpenError>,
{
    let result = opener();
    if let Err(error) = &result {
        log_open_error("control_pipe.instance", error);
    }
    Box::pin(std::future::ready(result))
}

// reuse-ignore: retries opening the next pipe instance through core::retry::run_retry until it opens or shutdown is signaled
async fn open_with_retry<T, F>(
    mut open: F,
    sleeper: &dyn Sleeper,
    shutdown: &mut watch::Receiver<bool>,
) -> Option<T>
where
    T: Send + 'static,
    F: FnMut() -> Result<T, OpenError> + Send,
{
    if *shutdown.borrow() {
        return None;
    }
    tokio::select! {
        biased;
        _ = wait_true(shutdown) => None,
        opened = run_retry(
            &CONTROL_INSTANCE_RETRY_POLICY,
            false,
            sleeper,
            &mut open,
            try_open_instance,
            |_| HttpClass::Retryable {
                retry_after_ms: None,
            },
        ) => opened.ok(),
    }
}

// reuse-ignore: writes a busy reply to an extra CLI client and drops it
async fn send_busy(mut pipe: NamedPipeServer) {
    let reply = AppFrame::Reply(ControlReply {
        account: None,
        outcome: ControlOutcome::Error(ControlError::new(
            ControlErrorCode::Busy,
            "Too many commands are running at once.",
            "Wait a moment and try again.",
        )),
    });
    let _ = tokio::time::timeout(CONTROL_BUSY_WRITE_TIMEOUT, write_frame(&mut pipe, &reply)).await;
    let _ = tokio::time::timeout(CONTROL_BUSY_WRITE_TIMEOUT, pipe.flush()).await;
}

// reuse-ignore: waits until a control-pipe watch flag becomes true
async fn wait_true(rx: &mut watch::Receiver<bool>) {
    let _ = rx.wait_for(|value| *value).await;
}

// reuse-ignore: logs a pipe-instance open error; gate log_open_failure is the allow-switch path
fn log_open_error(op: &str, error: &OpenError) {
    let code = match error {
        OpenError::Taken => "taken",
        OpenError::Failed(_) => "failed",
    };
    log_event(
        LogLevel::Warn,
        "control_pipe",
        &DiagEvent {
            op,
            code,
            elapsed_ms: None,
            fields: &[],
        },
    );
}

// reuse-ignore: logs a pipe I/O error kind without names or paths
fn log_pipe_error(op: &str, error: &io::Error) {
    let kind = error.kind().to_string();
    log_event(
        LogLevel::Warn,
        "control_pipe",
        &DiagEvent {
            op,
            code: "error",
            elapsed_ms: None,
            fields: &[("kind", &kind)],
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::control_pipe::user_sid;
    use mypikpak_core::retry::sleep_ms;
    use mypikpak_domain::limits::CONTROL_FRAME_MAX_BYTES;
    use std::sync::Mutex;
    use tokio::{
        io::AsyncWriteExt,
        net::windows::named_pipe::{ClientOptions, NamedPipeClient},
    };

    const TEST_TIMEOUT: Duration = Duration::from_secs(3);
    const ERROR_PIPE_BUSY: i32 = 231;

    fn random_name() -> String {
        crate::platform::control_pipe::random_test_pipe_name("srv")
    }

    async fn connect_client(name: &str) -> NamedPipeClient {
        tokio::time::timeout(TEST_TIMEOUT, async {
            loop {
                match ClientOptions::new().open(name) {
                    Ok(client) => return client,
                    Err(error) if error.raw_os_error() == Some(ERROR_PIPE_BUSY) => {
                        sleep_ms(10).await;
                    }
                    Err(error) => panic!("connect client failed: {error}"),
                }
            }
        })
        .await
        .unwrap()
    }

    struct EchoOrRecordHandler {
        last_error: Arc<Mutex<Option<io::ErrorKind>>>,
        error_seen: Arc<Notify>,
    }

    impl ControlHandler for EchoOrRecordHandler {
        fn handle(&self, mut conn: Connection) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
            let last_error = Arc::clone(&self.last_error);
            let error_seen = Arc::clone(&self.error_seen);
            Box::pin(async move {
                match conn.read::<serde_json::Value>(TEST_TIMEOUT).await {
                    Ok(value) => {
                        let _ = conn.write(&value).await;
                    }
                    Err(error) => {
                        if let Ok(mut guard) = last_error.lock() {
                            *guard = Some(error.kind());
                        }
                        error_seen.notify_one();
                    }
                }
            })
        }
    }

    struct HoldOpenHandler {
        entered: Arc<AtomicUsize>,
        target: usize,
        all_entered: Arc<Notify>,
        ended: Arc<Notify>,
    }

    impl ControlHandler for HoldOpenHandler {
        fn handle(&self, conn: Connection) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
            let entered = Arc::clone(&self.entered);
            let target = self.target;
            let all_entered = Arc::clone(&self.all_entered);
            let ended = Arc::clone(&self.ended);
            Box::pin(async move {
                let count = entered.fetch_add(1, Ordering::AcqRel) + 1;
                if count >= target {
                    all_entered.notify_waiters();
                }
                conn.closed().await;
                ended.notify_one();
            })
        }
    }

    #[tokio::test]
    async fn cli_r3_a_frame_that_is_too_large_ends_the_connection() {
        let access = Arc::new(Access::new(&user_sid().unwrap()).unwrap());
        let name = random_name();
        let last_error = Arc::new(Mutex::new(None));
        let error_seen = Arc::new(Notify::new());
        let handler = Arc::new(EchoOrRecordHandler {
            last_error: Arc::clone(&last_error),
            error_seen: Arc::clone(&error_seen),
        });
        let server = ControlServer::open(
            name.clone(),
            access,
            handler,
            TaskRegistry::new(),
            TaskScope::named("test.too_large"),
        )
        .unwrap();

        let mut bad = connect_client(&name).await;
        tokio::time::timeout(
            TEST_TIMEOUT,
            bad.write_u32_le((CONTROL_FRAME_MAX_BYTES + 1) as u32),
        )
        .await
        .unwrap()
        .unwrap();
        tokio::time::timeout(TEST_TIMEOUT, error_seen.notified())
            .await
            .unwrap();
        assert_eq!(
            *last_error.lock().unwrap(),
            Some(io::ErrorKind::InvalidData)
        );
        drop(bad);

        let mut good = connect_client(&name).await;
        let payload = serde_json::json!({"ok": true});
        tokio::time::timeout(TEST_TIMEOUT, write_frame(&mut good, &payload))
            .await
            .unwrap()
            .unwrap();
        let reply: serde_json::Value = read_frame(&mut good, TEST_TIMEOUT).await.unwrap();
        assert_eq!(reply, payload);

        tokio::time::timeout(TEST_TIMEOUT, server.close())
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn cli_r3_one_connection_too_many_is_told_busy() {
        let access = Arc::new(Access::new(&user_sid().unwrap()).unwrap());
        let name = random_name();
        let entered = Arc::new(AtomicUsize::new(0));
        let all_entered = Arc::new(Notify::new());
        let ended = Arc::new(Notify::new());
        let handler = Arc::new(HoldOpenHandler {
            entered: Arc::clone(&entered),
            target: CONTROL_MAX_CONNECTIONS,
            all_entered: Arc::clone(&all_entered),
            ended,
        });
        let server = ControlServer::open(
            name.clone(),
            access,
            handler,
            TaskRegistry::new(),
            TaskScope::named("test.busy"),
        )
        .unwrap();

        let mut clients = Vec::with_capacity(CONTROL_MAX_CONNECTIONS);
        for _ in 0..CONTROL_MAX_CONNECTIONS {
            clients.push(connect_client(&name).await);
        }
        tokio::time::timeout(TEST_TIMEOUT, all_entered.notified())
            .await
            .unwrap();

        let mut extra = connect_client(&name).await;
        let frame: AppFrame = read_frame(&mut extra, TEST_TIMEOUT).await.unwrap();
        match frame {
            AppFrame::Reply(reply) => match reply.outcome {
                ControlOutcome::Error(error) => {
                    assert_eq!(error.code, ControlErrorCode::Busy);
                }
                other => panic!("expected error reply, got {other:?}"),
            },
            other => panic!("expected reply frame, got {other:?}"),
        }

        drop(extra);
        drop(clients);
        tokio::time::timeout(TEST_TIMEOUT, server.close())
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn cli_r2_closing_the_pipe_ends_open_connections() {
        let access = Arc::new(Access::new(&user_sid().unwrap()).unwrap());
        let name = random_name();
        let entered = Arc::new(AtomicUsize::new(0));
        let all_entered = Arc::new(Notify::new());
        let ended = Arc::new(Notify::new());
        let handler = Arc::new(HoldOpenHandler {
            entered,
            target: 1,
            all_entered: Arc::clone(&all_entered),
            ended: Arc::clone(&ended),
        });
        let server = ControlServer::open(
            name.clone(),
            Arc::clone(&access),
            handler,
            TaskRegistry::new(),
            TaskScope::named("test.close"),
        )
        .unwrap();

        let _client = connect_client(&name).await;
        tokio::time::timeout(TEST_TIMEOUT, all_entered.notified())
            .await
            .unwrap();

        tokio::time::timeout(TEST_TIMEOUT, server.close())
            .await
            .unwrap();
        tokio::time::timeout(TEST_TIMEOUT, ended.notified())
            .await
            .unwrap();

        let _reopened = access.instance(&name, true).unwrap();
    }

    #[tokio::test]
    async fn cli_r3_a_broken_client_does_not_end_the_server() {
        let access = Arc::new(Access::new(&user_sid().unwrap()).unwrap());
        let name = random_name();
        let last_error = Arc::new(Mutex::new(None));
        let error_seen = Arc::new(Notify::new());
        let handler = Arc::new(EchoOrRecordHandler {
            last_error: Arc::clone(&last_error),
            error_seen: Arc::clone(&error_seen),
        });
        let server = ControlServer::open(
            name.clone(),
            access,
            handler,
            TaskRegistry::new(),
            TaskScope::named("test.broken"),
        )
        .unwrap();

        let dropped = connect_client(&name).await;
        drop(dropped);
        tokio::time::timeout(TEST_TIMEOUT, error_seen.notified())
            .await
            .unwrap();

        let mut bad_json = connect_client(&name).await;
        tokio::time::timeout(TEST_TIMEOUT, async {
            bad_json.write_u32_le(1).await?;
            bad_json.write_all(b"{").await
        })
        .await
        .unwrap()
        .unwrap();
        tokio::time::timeout(TEST_TIMEOUT, error_seen.notified())
            .await
            .unwrap();
        assert_eq!(
            *last_error.lock().unwrap(),
            Some(io::ErrorKind::InvalidData)
        );
        drop(bad_json);

        let mut good = connect_client(&name).await;
        let payload = serde_json::json!({"alive": true});
        tokio::time::timeout(TEST_TIMEOUT, write_frame(&mut good, &payload))
            .await
            .unwrap()
            .unwrap();
        let reply: serde_json::Value = read_frame(&mut good, TEST_TIMEOUT).await.unwrap();
        assert_eq!(reply, payload);

        tokio::time::timeout(TEST_TIMEOUT, server.close())
            .await
            .unwrap();
    }

    #[derive(Default)]
    struct InstantSleeper {
        delays: Arc<Mutex<Vec<u64>>>,
    }

    impl Sleeper for InstantSleeper {
        fn sleep<'a>(&'a self, delay_ms: u64) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
            if let Ok(mut guard) = self.delays.lock() {
                guard.push(delay_ms);
            }
            Box::pin(async {})
        }
    }

    struct ShutdownAfterSleeper {
        remaining: AtomicUsize,
        delays: Arc<Mutex<Vec<u64>>>,
        shutdown_tx: watch::Sender<bool>,
    }

    impl Sleeper for ShutdownAfterSleeper {
        fn sleep<'a>(&'a self, delay_ms: u64) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
            if let Ok(mut guard) = self.delays.lock() {
                guard.push(delay_ms);
            }
            let left = self.remaining.fetch_sub(1, Ordering::AcqRel);
            if left == 1 {
                let _ = self.shutdown_tx.send(true);
            }
            Box::pin(async move {
                if left == 1 {
                    tokio::task::yield_now().await;
                }
            })
        }
    }

    #[tokio::test]
    async fn cli_r3_the_next_instance_is_tried_until_it_opens_or_the_app_ends() {
        let (_shutdown_tx, mut shutdown_rx) = watch::channel(false);
        let sleeper = InstantSleeper::default();
        let mut attempts = 0usize;
        let opened = open_with_retry(
            || {
                attempts += 1;
                if attempts <= 3 {
                    Err(OpenError::Failed(io::Error::new(
                        io::ErrorKind::WouldBlock,
                        "busy",
                    )))
                } else {
                    Ok(42usize)
                }
            },
            &sleeper,
            &mut shutdown_rx,
        )
        .await;
        assert_eq!(opened, Some(42));
        assert_eq!(attempts, 4);
        assert_eq!(*sleeper.delays.lock().unwrap(), vec![50, 100, 200]);

        let (shutdown_tx, mut shutdown_rx) = watch::channel(false);
        let shutdown_sleeper = ShutdownAfterSleeper {
            remaining: AtomicUsize::new(3),
            delays: Arc::new(Mutex::new(Vec::new())),
            shutdown_tx,
        };
        let mut failed_attempts = 0usize;
        let closed = tokio::time::timeout(
            TEST_TIMEOUT,
            open_with_retry::<usize, _>(
                || {
                    failed_attempts += 1;
                    Err(OpenError::Failed(io::Error::new(
                        io::ErrorKind::WouldBlock,
                        "still busy",
                    )))
                },
                &shutdown_sleeper,
                &mut shutdown_rx,
            ),
        )
        .await
        .unwrap();
        assert_eq!(closed, None);
        assert_eq!(failed_attempts, 3);
        assert_eq!(*shutdown_sleeper.delays.lock().unwrap(), vec![50, 100, 200]);
    }
}
