//! Process lifecycle and loopback readiness polling for `llama-server`
//! (SAI-R8, SAI-R9, engines.md §3).

use super::chat::{ApiKey, LlamaHttp};
use crate::{
    limits::SAI_LLAMA_CONTEXT_TOKENS,
    platform::{
        clock,
        engine_process::{self, EngineError, EngineSpec, Output, Running},
        subtitle_ai::{find_exe, log_step, store::EnginePaths},
        token,
    },
};
use mypikpak_core::{
    playback::{PinFuture, subtitle_ai::PartId},
    retry::{RetryFuture, RetryPolicy, TokioSleeper, run_retry},
};
use mypikpak_domain::{
    error::DomainError,
    http::{ErrorSignal, HttpClass, classify_http},
};
use std::{ffi::OsString, fmt, path::Path, time::Duration};

const SERVER_EXE: &str = "llama-server.exe";
const API_KEY_ENV: &str = "LLAMA_API_KEY";
const LOOPBACK_PREFIXES: &[&str] = &[
    "listening on http://localhost:",
    "listening on http://127.0.0.1:",
];

/// A started `llama-server` instance.
pub trait StartedServer: Send + Sync {
    fn is_running(&self) -> bool;
    fn output(&self) -> Output;
    fn end(self: Box<Self>) -> PinFuture<'static, Output>;
}

impl StartedServer for Running {
    fn is_running(&self) -> bool {
        Running::is_running(self)
    }

    fn output(&self) -> Output {
        Running::output(self)
    }

    fn end(self: Box<Self>) -> PinFuture<'static, Output> {
        Box::pin((*self).end())
    }
}

/// Seam over `engine_process::start` so tests can supply a stand-in program.
pub trait StartsServers: Send + Sync {
    fn start(&self, spec: &EngineSpec) -> Result<Box<dyn StartedServer>, EngineError>;
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ProcessStarter;

impl StartsServers for ProcessStarter {
    fn start(&self, spec: &EngineSpec) -> Result<Box<dyn StartedServer>, EngineError> {
        engine_process::start(spec).map(|running| Box::new(running) as Box<dyn StartedServer>)
    }
}

/// A live `llama-server` handle. SAI-R8: `Debug` omits the key.
pub struct ServerHandle {
    server: Box<dyn StartedServer>,
    port: u16,
    key: ApiKey,
}

impl fmt::Debug for ServerHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ServerHandle")
            .field("port", &self.port)
            .finish_non_exhaustive()
    }
}

impl ServerHandle {
    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn key(&self) -> &ApiKey {
        &self.key
    }

    pub fn is_running(&self) -> bool {
        self.server.is_running()
    }

    pub async fn end(self) {
        let _ = self.server.end().await;
    }
}

/// Builds the `EngineSpec` for `llama-server`. The key goes through
/// `LLAMA_API_KEY` in the environment, never as a command-line argument (SAI-R8).
pub fn build_spec(program: &Path, inside: &Path, model: &Path, key: &ApiKey) -> EngineSpec {
    let args = vec![
        OsString::from("--host"),
        OsString::from("127.0.0.1"),
        OsString::from("--port"),
        OsString::from("0"),
        OsString::from("-np"),
        OsString::from("1"),
        OsString::from("-c"),
        OsString::from(SAI_LLAMA_CONTEXT_TOKENS.to_string()),
        OsString::from("--offline"),
        OsString::from("--no-ui"),
        OsString::from("--no-slots"),
        OsString::from("-m"),
        model.as_os_str().to_os_string(),
    ];
    let env = vec![(OsString::from(API_KEY_ENV), OsString::from(key.expose()))];
    EngineSpec {
        program: program.to_path_buf(),
        inside: inside.to_path_buf(),
        args,
        env,
    }
}

/// Reads the bound loopback port from `llama-server` output (`llama.log` line:
/// `listening on http://localhost:<port>` or `listening on http://127.0.0.1:<port>`).
pub fn parse_port(stdout: &[u8], stderr: &[u8]) -> Option<u16> {
    parse_port_in(stderr).or_else(|| parse_port_in(stdout))
}

fn parse_port_in(bytes: &[u8]) -> Option<u16> {
    let text = String::from_utf8_lossy(bytes);
    for line in text.lines() {
        for prefix in LOOPBACK_PREFIXES {
            if let Some(rest) = line.split_once(prefix).map(|(_, after)| after) {
                let digits: String = rest.chars().take_while(|ch| ch.is_ascii_digit()).collect();
                if let Ok(port) = digits.parse::<u16>()
                    && port > 0
                {
                    return Some(port);
                }
            }
        }
    }
    None
}

struct PollState<'a> {
    server: &'a dyn StartedServer,
    http: &'a dyn LlamaHttp,
    port: Option<u16>,
}

struct PollError(HttpClass);

// reuse-ignore: polls GET /health and checks server liveness inside core::retry::run_retry; distinct from chat::send which POSTs a translation block.
fn poll_ready<'a, 's>(state: &'a mut PollState<'s>) -> RetryFuture<'a, u16, PollError> {
    Box::pin(async move {
        if !state.server.is_running() {
            return Err(PollError(HttpClass::InvalidInput));
        }
        let port = match state.port {
            Some(port) => port,
            None => {
                let output = state.server.output();
                let Some(port) = parse_port(&output.stdout, &output.stderr) else {
                    return Err(PollError(HttpClass::Retryable {
                        retry_after_ms: None,
                    }));
                };
                state.port = Some(port);
                port
            }
        };
        let ok = state.http.health(port).await.is_ok_and(|status| {
            let signal = ErrorSignal {
                status,
                ..ErrorSignal::default()
            };
            matches!(classify_http(&signal, false), HttpClass::Success)
        });
        if ok {
            Ok(port)
        } else if !state.server.is_running() {
            Err(PollError(HttpClass::InvalidInput))
        } else {
            Err(PollError(HttpClass::Retryable {
                retry_after_ms: None,
            }))
        }
    })
}

/// Starts `llama-server` with a fresh random key and polls `/health` until ready
/// through `core::retry::run_retry` within `start_timeout` (SAI-R8, SAI-R9).
// reuse-ignore: launches llama-server and polls /health via core::retry::run_retry; distinct from LlamaEngine::with_deps constructor.
pub async fn start_and_wait(
    paths: &dyn EnginePaths,
    starter: &dyn StartsServers,
    http: &dyn LlamaHttp,
    start_timeout: Duration,
    health_retry: &RetryPolicy,
) -> Result<ServerHandle, DomainError> {
    let started = clock::monotonic_now();
    let Some(engine_dir) = paths.ready_path(PartId::LlamaVulkan) else {
        return fail_log(started, "missing_part", DomainError::LaunchFailed);
    };
    let Some(model) = paths.ready_path(PartId::HyMt3) else {
        return fail_log(started, "missing_part", DomainError::LaunchFailed);
    };
    let Some(exe) = find_exe(&engine_dir, SERVER_EXE) else {
        return fail_log(started, "missing_part", DomainError::LaunchFailed);
    };
    let Some(raw_key) = token::confirmation_token() else {
        return fail_log(started, "key_failed", DomainError::LaunchFailed);
    };
    let key = ApiKey::new(raw_key);
    let spec = build_spec(&exe, &engine_dir, &model, &key);
    let server = match starter.start(&spec) {
        Ok(server) => server,
        Err(_) => return fail_log(started, "launch_failed", DomainError::LaunchFailed),
    };

    let waited = {
        let mut state = PollState {
            server: server.as_ref(),
            http,
            port: None,
        };
        tokio::time::timeout(
            start_timeout,
            run_retry(
                health_retry,
                false,
                &TokioSleeper,
                &mut state,
                poll_ready,
                |error: &PollError| error.0,
            ),
        )
        .await
    };

    match waited {
        Ok(Ok(port)) => {
            log_step("llama_start", "ok", Some(elapsed_ms(started)), None, None);
            Ok(ServerHandle { server, port, key })
        }
        Ok(Err(_)) => {
            let _ = server.end().await;
            fail_log(started, "health_failed", DomainError::LaunchFailed)
        }
        Err(_) => {
            let _ = server.end().await;
            fail_log(started, "timeout", DomainError::LaunchFailed)
        }
    }
}

fn elapsed_ms(started: std::time::Instant) -> u64 {
    clock::monotonic_now()
        .saturating_duration_since(started)
        .as_millis() as u64
}

fn fail_log<T>(
    started: std::time::Instant,
    code: &'static str,
    error: DomainError,
) -> Result<T, DomainError> {
    log_step("llama_start", code, Some(elapsed_ms(started)), None, None);
    Err(error)
}
