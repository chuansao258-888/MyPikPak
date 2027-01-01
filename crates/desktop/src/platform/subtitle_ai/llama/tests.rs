//! Tests for `LlamaEngine` using a loopback HTTP server and a stand-in starter.

use super::*;
use crate::platform::engine_process::{EngineError, EngineSpec, Output};
use mypikpak_core::playback::subtitle_ai::{LanguageCode, PartId};
use mypikpak_domain::error::DomainError;
use serde_json::Value;
use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Read, Write},
    net::{Shutdown, TcpListener},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

struct TempPaths {
    _dir: tempfile::TempDir,
    engine_dir: PathBuf,
    model_path: PathBuf,
}

impl TempPaths {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let engine_dir = dir.path().join("llama");
        std::fs::create_dir_all(&engine_dir).unwrap();
        std::fs::write(engine_dir.join("llama-server.exe"), b"fake").unwrap();
        let model_path = dir.path().join("Hy-MT3-7B-Q4_K_M.gguf");
        std::fs::write(&model_path, b"fake").unwrap();
        Self {
            _dir: dir,
            engine_dir,
            model_path,
        }
    }
}

impl EnginePaths for TempPaths {
    fn ready_path(&self, part: PartId) -> Option<PathBuf> {
        match part {
            PartId::LlamaVulkan => Some(self.engine_dir.clone()),
            PartId::HyMt3 => Some(self.model_path.clone()),
            _ => None,
        }
    }
}

#[derive(Clone)]
struct RecordedRequest {
    method: String,
    path: String,
    headers: HashMap<String, String>,
    body: String,
}

struct LoopbackServer {
    port: u16,
    requests: Arc<Mutex<Vec<RecordedRequest>>>,
    stop: Arc<AtomicBool>,
}

impl LoopbackServer {
    fn start(answer_text: &'static str) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let (log, stopped) = (requests.clone(), stop.clone());
        std::thread::spawn(move || {
            while let Ok((mut stream, _)) = listener.accept() {
                if stopped.load(Ordering::Relaxed) {
                    break;
                }
                let Some(req) = read_http_request(&mut stream) else {
                    continue;
                };
                let (status, body) = if req.path == "/health" {
                    (200, r#"{"status":"ok"}"#.to_owned())
                } else if req.path == "/v1/chat/completions" {
                    (
                        200,
                        serde_json::json!({
                            "choices": [{
                                "message": {
                                    "role": "assistant",
                                    "content": answer_text
                                }
                            }]
                        })
                        .to_string(),
                    )
                } else {
                    (404, "{}".to_owned())
                };
                log.lock().unwrap().push(req);
                let head = format!(
                    "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(body.as_bytes());
                let _ = stream.flush();
                let _ = stream.shutdown(Shutdown::Write);
            }
        });
        Self {
            port,
            requests,
            stop,
        }
    }

    fn requests(&self) -> Vec<RecordedRequest> {
        self.requests.lock().unwrap().clone()
    }
}

impl Drop for LoopbackServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = std::net::TcpStream::connect(("127.0.0.1", self.port));
    }
}

fn read_http_request(stream: &mut std::net::TcpStream) -> Option<RecordedRequest> {
    let mut reader = BufReader::new(stream);
    let mut first = String::new();
    if reader.read_line(&mut first).ok()? == 0 {
        return None;
    }
    let mut parts = first.split_whitespace();
    let method = parts.next()?.to_owned();
    let path = parts.next()?.to_owned();
    let mut headers = HashMap::new();
    let mut content_length = 0usize;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).ok()? == 0 {
            break;
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            break;
        }
        if let Some((name, value)) = trimmed.split_once(':') {
            let key = name.trim().to_ascii_lowercase();
            let val = value.trim().to_owned();
            if key == "content-length" {
                content_length = val.parse().unwrap_or(0);
            }
            headers.insert(key, val);
        }
    }
    let mut body = vec![0u8; content_length];
    if content_length > 0 {
        reader.read_exact(&mut body).ok()?;
    }
    Some(RecordedRequest {
        method,
        path,
        headers,
        body: String::from_utf8_lossy(&body).into_owned(),
    })
}

struct FakeServer {
    port: u16,
    alive: Arc<AtomicBool>,
    ends: Arc<AtomicUsize>,
}

impl server::StartedServer for FakeServer {
    fn is_running(&self) -> bool {
        self.alive.load(Ordering::SeqCst)
    }

    fn output(&self) -> Output {
        Output {
            code: None,
            stdout: Vec::new(),
            stderr: format!(
                "\x1b[34m0.08.428.465\x1b[0m \x1b[32mI\x1b[0m srv server_on_li: listening on http://localhost:{}\r\n",
                self.port
            )
            .into_bytes(),
            cut: false,
        }
    }

    fn end(self: Box<Self>) -> PinFuture<'static, Output> {
        self.alive.store(false, Ordering::SeqCst);
        self.ends.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move {
            Output {
                code: None,
                stdout: Vec::new(),
                stderr: Vec::new(),
                cut: false,
            }
        })
    }
}

struct TrackedStarter {
    port: u16,
    starts: AtomicUsize,
    ends: Arc<AtomicUsize>,
    specs: Mutex<Vec<EngineSpec>>,
    alives: Mutex<Vec<Arc<AtomicBool>>>,
}

impl TrackedStarter {
    fn new(port: u16) -> Self {
        Self {
            port,
            starts: AtomicUsize::new(0),
            ends: Arc::new(AtomicUsize::new(0)),
            specs: Mutex::new(Vec::new()),
            alives: Mutex::new(Vec::new()),
        }
    }

    fn kill_latest(&self) {
        if let Some(flag) = self.alives.lock().unwrap().last() {
            flag.store(false, Ordering::SeqCst);
        }
    }

    fn starts(&self) -> usize {
        self.starts.load(Ordering::SeqCst)
    }

    fn ends(&self) -> usize {
        self.ends.load(Ordering::SeqCst)
    }

    fn is_latest_alive(&self) -> bool {
        self.alives
            .lock()
            .unwrap()
            .last()
            .is_some_and(|flag| flag.load(Ordering::SeqCst))
    }
}

impl server::StartsServers for TrackedStarter {
    fn start(&self, spec: &EngineSpec) -> Result<Box<dyn server::StartedServer>, EngineError> {
        self.starts.fetch_add(1, Ordering::SeqCst);
        self.specs.lock().unwrap().push(spec.clone());
        let alive = Arc::new(AtomicBool::new(true));
        self.alives.lock().unwrap().push(alive.clone());
        Ok(Box::new(FakeServer {
            port: self.port,
            alive,
            ends: self.ends.clone(),
        }))
    }
}

fn fast_retry() -> RetryPolicy {
    RetryPolicy {
        max_attempts: 20,
        initial_delay_ms: 10,
        max_delay_ms: 20,
        multiplier_x10: 10,
        jitter: false,
        honor_retry_after: false,
    }
}

fn sample_block(line: &str) -> TranslateBlock {
    TranslateBlock {
        target: LanguageCode::parse("zh").unwrap(),
        background: Vec::new(),
        lines: vec![line.to_owned()],
    }
}

struct LoopbackHttp;

impl LoopbackHttp {
    fn call(
        port: u16,
        method: &str,
        path: &str,
        key: Option<&ApiKey>,
        body: Option<Value>,
    ) -> Result<(u16, Value), DomainError> {
        let mut stream = std::net::TcpStream::connect(("127.0.0.1", port))
            .map_err(|_| DomainError::NetworkFailed)?;
        let payload = body
            .map(|value| serde_json::to_vec(&value).unwrap_or_default())
            .unwrap_or_default();
        let mut head = format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n");
        if let Some(key) = key {
            head.push_str(&format!("Authorization: Bearer {}\r\n", key.expose()));
        }
        if !payload.is_empty() {
            head.push_str("Content-Type: application/json\r\n");
            head.push_str(&format!("Content-Length: {}\r\n", payload.len()));
        }
        head.push_str("Connection: close\r\n\r\n");
        stream
            .write_all(head.as_bytes())
            .map_err(|_| DomainError::NetworkFailed)?;
        if !payload.is_empty() {
            stream
                .write_all(&payload)
                .map_err(|_| DomainError::NetworkFailed)?;
        }
        let mut raw = String::new();
        stream
            .read_to_string(&mut raw)
            .map_err(|_| DomainError::NetworkFailed)?;
        let (resp_head, resp_body) = raw
            .split_once("\r\n\r\n")
            .ok_or(DomainError::DriveInvalidResponse)?;
        let status = resp_head
            .lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(1))
            .and_then(|code| code.parse::<u16>().ok())
            .ok_or(DomainError::DriveInvalidResponse)?;
        let parsed = serde_json::from_str(resp_body).unwrap_or(Value::Null);
        Ok((status, parsed))
    }
}

impl LlamaHttp for LoopbackHttp {
    fn health<'a>(&'a self, port: u16) -> chat::HealthFuture<'a> {
        Box::pin(async move { Self::call(port, "GET", "/health", None, None).map(|(s, _)| s) })
    }

    fn chat<'a>(&'a self, port: u16, key: &'a ApiKey, body: Value) -> chat::ChatFuture<'a> {
        Box::pin(
            async move { Self::call(port, "POST", "/v1/chat/completions", Some(key), Some(body)) },
        )
    }
}

fn make_engine(paths: Arc<TempPaths>, starter: Arc<TrackedStarter>) -> LlamaEngine {
    let http: Arc<dyn LlamaHttp> = Arc::new(LoopbackHttp);
    LlamaEngine::with_deps(paths, starter, http, Duration::from_secs(5), fast_retry())
}

#[test]
fn sai_r8_the_key_is_no_argument() {
    let key = ApiKey::new("super-secret-llama-key-sentinel");
    let spec = server::build_spec(
        Path::new(r"C:\models\llama-server.exe"),
        Path::new(r"C:\models"),
        Path::new(r"C:\models\Hy-MT3-7B-Q4_K_M.gguf"),
        &key,
    );
    let args: Vec<String> = spec
        .args
        .iter()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        args,
        vec![
            "--host",
            "127.0.0.1",
            "--port",
            "0",
            "-np",
            "1",
            "-c",
            "4096",
            "--offline",
            "--no-ui",
            "--no-slots",
            "-m",
            r"C:\models\Hy-MT3-7B-Q4_K_M.gguf",
        ]
    );
    assert!(!args.iter().any(|arg| arg.contains("api-key")));
    assert!(!args.iter().any(|arg| arg.contains(key.expose())));
    assert_eq!(
        spec.env
            .iter()
            .find(|(name, _)| name == "LLAMA_API_KEY")
            .map(|(_, value)| value.to_string_lossy().into_owned()),
        Some(key.expose().to_owned())
    );
    assert!(!format!("{spec:?}").contains(key.expose()));
}

#[test]
fn sai_r8_parse_port_reads_llama_log_loopback_only() {
    let log = b"\x1b[34m0.08.428.465\x1b[0m \x1b[32mI\x1b[0m srv server_on_li: listening on http://localhost:58347\r\n";
    assert_eq!(server::parse_port(b"", log), Some(58347));
    assert_eq!(
        server::parse_port(b"listening on http://127.0.0.1:41234\n", b""),
        Some(41234)
    );
    assert_eq!(
        server::parse_port(b"listening on http://0.0.0.0:41234\n", b""),
        None
    );
    assert_eq!(
        server::parse_port(b"listening on http://localhost:0\n", b""),
        None
    );
}

#[tokio::test]
async fn sai_r9_the_server_is_started_once_and_kept() {
    let http_server = LoopbackServer::start("[1] 你好");
    let paths = Arc::new(TempPaths::new());
    let starter = Arc::new(TrackedStarter::new(http_server.port));
    let engine = Arc::new(make_engine(paths, starter.clone()));

    let hello = sample_block("hello");
    let world = sample_block("world");
    let (first, second) = tokio::join!(engine.translate(&hello), engine.translate(&world));
    assert_eq!(first.unwrap(), "[1] 你好");
    assert_eq!(second.unwrap(), "[1] 你好");
    assert_eq!(starter.starts(), 1);
    assert_eq!(starter.ends(), 0);
    assert!(starter.is_latest_alive());

    // A third call reuses the same server.
    assert_eq!(
        engine.translate(&sample_block("again")).await.unwrap(),
        "[1] 你好"
    );
    assert_eq!(starter.starts(), 1);
    engine.release().await;
}

#[tokio::test]
async fn sai_r9_release_ends_the_server() {
    let http_server = LoopbackServer::start("[1] ok");
    let paths = Arc::new(TempPaths::new());
    let starter = Arc::new(TrackedStarter::new(http_server.port));
    let engine = make_engine(paths, starter.clone());

    assert_eq!(
        engine.translate(&sample_block("hi")).await.unwrap(),
        "[1] ok"
    );
    assert_eq!(starter.starts(), 1);
    assert!(starter.is_latest_alive());

    engine.release().await;
    assert_eq!(starter.ends(), 1);
    assert!(!starter.is_latest_alive());
}

#[tokio::test]
async fn sai_r9_a_dead_server_is_started_again_once() {
    let http_server = LoopbackServer::start("[1] back");
    let paths = Arc::new(TempPaths::new());
    let starter = Arc::new(TrackedStarter::new(http_server.port));
    let engine = make_engine(paths, starter.clone());

    assert_eq!(
        engine.translate(&sample_block("first")).await.unwrap(),
        "[1] back"
    );
    assert_eq!(starter.starts(), 1);

    // Simulate the server dying between blocks.
    starter.kill_latest();
    assert_eq!(
        engine.translate(&sample_block("second")).await.unwrap(),
        "[1] back"
    );
    assert_eq!(starter.starts(), 2);
    assert_eq!(starter.ends(), 1);

    // Keys differ per start.
    let (key1, key2) = {
        let specs = starter.specs.lock().unwrap();
        let key1 = specs[0]
            .env
            .iter()
            .find(|(n, _)| n == "LLAMA_API_KEY")
            .unwrap()
            .1
            .clone();
        let key2 = specs[1]
            .env
            .iter()
            .find(|(n, _)| n == "LLAMA_API_KEY")
            .unwrap()
            .1
            .clone();
        (key1, key2)
    };
    assert_ne!(key1, key2);
    engine.release().await;
}

#[tokio::test]
async fn sai_r8_the_request_goes_to_loopback_without_a_proxy() {
    let http_server = LoopbackServer::start("[1] 翻译结果");
    let paths = Arc::new(TempPaths::new());
    let starter = Arc::new(TrackedStarter::new(http_server.port));
    let engine = make_engine(paths, starter.clone());

    let block = TranslateBlock {
        target: LanguageCode::parse("zh").unwrap(),
        background: vec!["prev → 前一句".to_owned()],
        lines: vec!["SECRET_BLOCK_LINE".to_owned()],
    };
    let answer = engine.translate(&block).await.unwrap();
    assert_eq!(answer, "[1] 翻译结果");

    let recorded = http_server.requests();
    assert!(
        recorded
            .iter()
            .any(|req| req.method == "GET" && req.path == "/health")
    );
    let chat_req = recorded
        .iter()
        .find(|req| req.method == "POST" && req.path == "/v1/chat/completions")
        .unwrap();
    let key = starter.specs.lock().unwrap()[0]
        .env
        .iter()
        .find(|(n, _)| n == "LLAMA_API_KEY")
        .unwrap()
        .1
        .to_string_lossy()
        .into_owned();
    assert_eq!(
        chat_req.headers.get("host").map(String::as_str),
        Some(format!("127.0.0.1:{}", http_server.port).as_str())
    );
    assert_eq!(
        chat_req.headers.get("authorization").map(String::as_str),
        Some(format!("Bearer {key}").as_str())
    );
    let body: Value = serde_json::from_str(&chat_req.body).unwrap();
    let messages = body["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0]["role"], "user");
    assert_eq!(
        messages[0]["content"],
        mypikpak_core::playback::subtitle_ai::translate_prompt(&block)
    );
    assert_eq!(body["temperature"], 0.7);
    assert_eq!(body["top_p"], 0.6);
    assert_eq!(body["top_k"], 20);
    assert_eq!(body["repeat_penalty"], 1.05);
    assert!(body["max_tokens"].as_u64().unwrap() >= chat::max_tokens(&block) as u64);

    // Block text, answer text and key do not appear in Debug output.
    assert!(!format!("{block:?}").contains("SECRET_BLOCK_LINE"));
    assert!(!format!("{engine:?}").contains(&key));
    assert!(!format!("{:?}", ApiKey::new(key.clone())).contains(&key));
    engine.release().await;
}

#[test]
fn sai_r8_chat_max_tokens_grows_and_parse_answer_omits_body() {
    let small = sample_block("hi");
    let big = TranslateBlock {
        target: LanguageCode::parse("zh").unwrap(),
        background: Vec::new(),
        lines: vec!["a line with enough characters".to_owned(); 12],
    };
    assert!(chat::max_tokens(&big) > chat::max_tokens(&small));
    assert_eq!(
        chat::parse_answer(&serde_json::json!({"error": "SECRET_MODEL_TEXT"})),
        Err(DomainError::DriveInvalidResponse)
    );
}
