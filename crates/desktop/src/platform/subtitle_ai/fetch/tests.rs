use super::*;
use crate::platform::subtitle_ai::hash::Sha256;
use server::{LoopbackHttp, Reply, Server, loopback_only};
use std::sync::Mutex;

const CONTENT: &[u8] = b"the bytes of a model, longer than one half of them";

fn sha(bytes: &[u8]) -> String {
    let mut hash = Sha256::new().unwrap();
    hash.update(bytes).unwrap();
    hash.finish().unwrap()
}

fn rules() -> FetchRules {
    FetchRules {
        allowed: loopback_only,
        free: |_| Some(u64::MAX),
        retry: RetryPolicy {
            max_attempts: 2,
            initial_delay_ms: 0,
            max_delay_ms: 0,
            multiplier_x10: 10,
            jitter: false,
            honor_retry_after: false,
        },
    }
}

async fn load_with(
    rules: FetchRules,
    addresses: &[String],
    destination: &Path,
) -> Result<(), DomainError> {
    let addresses: Vec<&str> = addresses.iter().map(String::as_str).collect();
    let sha256 = sha(CONTENT);
    let http: Arc<dyn PartHttp> = Arc::new(LoopbackHttp);
    let wanted = Wanted {
        addresses: &addresses,
        size: CONTENT.len() as u64,
        sha256: &sha256,
        destination,
    };
    fetch(&http, rules, &wanted, Arc::new(|_| {})).await
}

#[tokio::test]
async fn sai_r4_a_part_file_goes_on_where_it_was() {
    let server = Server::start(|_, from| Reply::file(CONTENT, from));
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("model");
    fs::write(part_path(&file), &CONTENT[..20]).unwrap();
    load_with(rules(), &[server.url("/model")], &file)
        .await
        .unwrap();
    assert_eq!(fs::read(&file).unwrap(), CONTENT);
    assert!(!part_path(&file).exists());
    assert_eq!(server.asked(), [("/model".to_owned(), 20)]);
    // The file is there: nothing is asked.
    load_with(rules(), &[server.url("/model")], &file)
        .await
        .unwrap();
    assert_eq!(server.asked().len(), 1);
}

#[tokio::test]
async fn sai_r4_a_broken_transfer_is_resumed() {
    let server = Server::start(|_, from| {
        let mut reply = Reply::file(CONTENT, from);
        if from == 0 {
            reply.body.truncate(10);
        }
        reply
    });
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("model");
    load_with(rules(), &[server.url("/model")], &file)
        .await
        .unwrap();
    assert_eq!(fs::read(&file).unwrap(), CONTENT);
    let froms: Vec<u64> = server.asked().iter().map(|asked| asked.1).collect();
    assert_eq!(froms, [0, 10]);
}

#[tokio::test]
async fn sai_r4_the_second_address_is_used_when_the_first_fails() {
    let server = Server::start(|path, from| match path {
        "/gone" => Reply::status(404),
        "/moved" => Reply::moved("/model"),
        _ => Reply::file(CONTENT, from),
    });
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("model");
    let addresses = [server.url("/gone"), server.url("/moved")];
    load_with(rules(), &addresses, &file).await.unwrap();
    assert_eq!(fs::read(&file).unwrap(), CONTENT);
    let paths: Vec<String> = server.asked().into_iter().map(|asked| asked.0).collect();
    assert_eq!(paths, ["/gone", "/moved", "/model"]);
}

#[tokio::test]
async fn sai_r4_a_wrong_hash_is_loaded_once_more_and_then_refused() {
    let server = Server::start(|_, _| Reply::file(&vec![b'x'; CONTENT.len()], 0));
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("model");
    let result = load_with(rules(), &[server.url("/model")], &file).await;
    assert_eq!(result, Err(DomainError::FileFailed));
    assert_eq!(server.asked().len(), 2);
    assert!(!file.exists() && !part_path(&file).exists());
}

#[tokio::test]
async fn sai_r4_a_redirect_to_a_foreign_host_is_refused() {
    let server = Server::start(|_, _| Reply::moved("http://elsewhere.invalid/model"));
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("model");
    let result = load_with(rules(), &[server.url("/model")], &file).await;
    assert_eq!(result, Err(DomainError::NetworkFailed));
    assert_eq!(server.asked().len(), 1);
    assert!(!file.exists());
}

#[test]
fn sai_r4_redirects_stay_on_the_hosts_of_the_list() {
    for good in [
        "https://huggingface.co/a/b",
        "https://us.aws.cdn.hf.co/x?sig=1",
        "https://github.com/a",
        "https://release-assets.githubusercontent.com/a",
        "https://modelscope.cn/a",
        "https://cdn-lfs.modelscope.cn/a",
    ] {
        assert!(allowed_address(good), "{good}");
    }
    for bad in [
        "http://huggingface.co/a",
        "https://evilhf.co/a",
        "https://huggingface.co.evil.example/a",
        "https://user:@github.com/a",
        "https://github.com:8443/a",
        "https://evil.example/?u=.hf.co",
        "https://evil.example\\@github.com/a",
    ] {
        assert!(!allowed_address(bad), "{bad}");
    }
    assert_eq!(
        resolved("https://huggingface.co/a/b", "/c?d=1").as_deref(),
        Some("https://huggingface.co/c?d=1")
    );
    assert_eq!(
        resolved("https://huggingface.co/a", "//evil.example/c"),
        None
    );
}

#[tokio::test]
async fn sai_r4_without_room_nothing_is_asked() {
    let server = Server::start(|_, from| Reply::file(CONTENT, from));
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("model");
    let full = FetchRules {
        free: |_| Some(3),
        ..rules()
    };
    let result = load_with(full, &[server.url("/model")], &file).await;
    assert_eq!(result, Err(DomainError::DriveSpaceFull));
    assert!(server.asked().is_empty());
}

#[tokio::test]
async fn sai_r4_progress_comes_at_most_four_times_a_second() {
    let start = monotonic_now();
    let mut pace = Pace::default();
    let shown = (0..100u64)
        .filter(|step| {
            pace.due(
                start + Duration::from_millis(step * 10),
                SAI_FETCH_PROGRESS_INTERVAL,
            )
        })
        .count();
    assert_eq!(shown, 4);
    // The last value always comes.
    let server = Server::start(|_, from| Reply::file(CONTENT, from));
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("model");
    let seen: Arc<Mutex<Vec<u64>>> = Arc::default();
    let log = seen.clone();
    let url = server.url("/model");
    let sha256 = sha(CONTENT);
    let http: Arc<dyn PartHttp> = Arc::new(LoopbackHttp);
    let wanted = Wanted {
        addresses: &[url.as_str()],
        size: CONTENT.len() as u64,
        sha256: &sha256,
        destination: &file,
    };
    let progress: OnProgress = Arc::new(move |done| log.lock().unwrap().push(done));
    fetch(&http, rules(), &wanted, progress).await.unwrap();
    assert_eq!(seen.lock().unwrap().last(), Some(&(CONTENT.len() as u64)));
}

mod server {
    // A server on the loopback for the tests, and a client that asks it.

    use super::{PartBody, PartHttp, PartResponse};
    use mypikpak_core::playback::PinFuture;
    use mypikpak_domain::error::DomainError;
    use std::{
        io::{BufRead, BufReader, Read, Write},
        net::{Shutdown, SocketAddr, TcpListener, TcpStream},
        sync::{
            Arc, Mutex,
            atomic::{AtomicBool, Ordering},
        },
    };

    pub(crate) struct Reply {
        pub status: u16,
        pub headers: Vec<(&'static str, String)>,
        pub body: Vec<u8>,
    }

    impl Reply {
        pub(crate) fn status(status: u16) -> Self {
            Self {
                status,
                headers: Vec::new(),
                body: Vec::new(),
            }
        }

        /// The file, or its rest when a range is asked for.
        pub(crate) fn file(content: &[u8], from: u64) -> Self {
            if from == 0 {
                return Self {
                    body: content.to_vec(),
                    ..Self::status(200)
                };
            }
            let range = format!("bytes {from}-{}/{}", content.len() - 1, content.len());
            Self {
                headers: vec![("Content-Range", range)],
                body: content[from as usize..].to_vec(),
                ..Self::status(206)
            }
        }

        pub(crate) fn moved(to: impl Into<String>) -> Self {
            Self {
                headers: vec![("Location", to.into())],
                ..Self::status(302)
            }
        }
    }

    /// The path and the first byte asked for.
    pub(crate) type Asked = (String, u64);

    pub(crate) struct Server {
        address: SocketAddr,
        asked: Arc<Mutex<Vec<Asked>>>,
        stop: Arc<AtomicBool>,
    }

    impl Server {
        pub(crate) fn start(answer: impl Fn(&str, u64) -> Reply + Send + 'static) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let address = listener.local_addr().unwrap();
            let asked: Arc<Mutex<Vec<Asked>>> = Arc::default();
            let stop = Arc::new(AtomicBool::new(false));
            let (log, stopped) = (asked.clone(), stop.clone());
            std::thread::spawn(move || {
                for stream in listener.incoming() {
                    if stopped.load(Ordering::Relaxed) {
                        break;
                    }
                    let Ok(mut stream) = stream else { break };
                    let (path, from) = {
                        let mut lines = BufReader::new(&mut stream).lines();
                        let Some(Ok(request)) = lines.next() else {
                            continue;
                        };
                        let path = request.split(' ').nth(1).unwrap_or("/").to_owned();
                        let mut from = 0;
                        for line in lines.by_ref().map_while(Result::ok) {
                            if line.is_empty() {
                                break;
                            }
                            if let Some(range) = line.strip_prefix("Range: bytes=") {
                                from = range.trim_end_matches('-').parse().unwrap();
                            }
                        }
                        (path, from)
                    };
                    log.lock().unwrap().push((path.clone(), from));
                    let reply = answer(&path, from);
                    let mut head = format!(
                        "HTTP/1.1 {} X\r\nContent-Length: {}\r\nConnection: close\r\n",
                        reply.status,
                        reply.body.len()
                    );
                    for (name, value) in &reply.headers {
                        head.push_str(&format!("{name}: {value}\r\n"));
                    }
                    head.push_str("\r\n");
                    // A test may hang up first.
                    let _ = stream.write_all(head.as_bytes());
                    let _ = stream.write_all(&reply.body);
                    let _ = stream.flush();
                    let _ = stream.shutdown(Shutdown::Write);
                    let mut sink = [0u8; 256];
                    while matches!(stream.read(&mut sink), Ok(n) if n > 0) {}
                }
            });
            Self {
                address,
                asked,
                stop,
            }
        }

        pub(crate) fn url(&self, path: &str) -> String {
            format!("http://{}{path}", self.address)
        }

        pub(crate) fn asked(&self) -> Vec<Asked> {
            self.asked.lock().unwrap().clone()
        }
    }

    impl Drop for Server {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
            let _ = TcpStream::connect(self.address);
        }
    }

    /// Redirects of the tests stay on this computer.
    pub(crate) fn loopback_only(address: &str) -> bool {
        address.starts_with("http://127.0.0.1:")
    }

    pub(crate) struct LoopbackHttp;

    struct Whole(Option<Vec<u8>>);

    impl PartBody for Whole {
        fn next(&mut self) -> PinFuture<'_, Result<Option<Vec<u8>>, DomainError>> {
            Box::pin(async move { Ok(self.0.take().filter(|body| !body.is_empty())) })
        }
    }

    impl PartHttp for LoopbackHttp {
        fn get<'a>(
            &'a self,
            address: &'a str,
            from: u64,
        ) -> PinFuture<'a, Result<PartResponse, DomainError>> {
            Box::pin(async move {
                let rest = address.strip_prefix("http://").unwrap();
                let (host, path) = rest.split_once('/').unwrap();
                assert!(host.starts_with("127.0.0.1:"), "a test leaves the computer");
                let mut stream =
                    TcpStream::connect(host).map_err(|_| DomainError::NetworkFailed)?;
                let range = if from > 0 {
                    format!("Range: bytes={from}-\r\n")
                } else {
                    String::new()
                };
                let request = format!("GET /{path} HTTP/1.1\r\nHost: {host}\r\n{range}\r\n");
                stream.write_all(request.as_bytes()).unwrap();
                let mut reader = BufReader::new(stream);
                let mut head = String::new();
                loop {
                    let mut line = String::new();
                    let read = reader.read_line(&mut line).unwrap();
                    if read == 0 || line == "\r\n" || line == "\n" {
                        break;
                    }
                    head.push_str(&line);
                }
                let header = |name: &str| {
                    head.lines()
                        .find_map(|line| line.strip_prefix(name))
                        .map(str::to_owned)
                };
                let body = match header("Content-Length: ").and_then(|v| v.parse::<usize>().ok()) {
                    Some(len) => {
                        let mut bytes = vec![0u8; len];
                        reader.read_exact(&mut bytes).unwrap();
                        bytes
                    }
                    None => {
                        let mut bytes = Vec::new();
                        reader.read_to_end(&mut bytes).unwrap();
                        bytes
                    }
                };
                Ok(PartResponse {
                    status: head.split(' ').nth(1).unwrap().parse().unwrap(),
                    location: header("Location: "),
                    content_range: header("Content-Range: "),
                    body: Box::new(Whole(Some(body))),
                })
            })
        }
    }
}

#[tokio::test]
async fn sai_r4_a_transfer_without_bytes_is_broken_off_and_resumed() {
    struct Pending;
    impl PartBody for Pending {
        fn next(&mut self) -> PinFuture<'_, Result<Option<Vec<u8>>, DomainError>> {
            Box::pin(std::future::pending())
        }
    }
    struct Bytes(Option<Vec<u8>>);
    impl PartBody for Bytes {
        fn next(&mut self) -> PinFuture<'_, Result<Option<Vec<u8>>, DomainError>> {
            Box::pin(async move { Ok(self.0.take()) })
        }
    }
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("partial");
    fs::write(&path, b"a").unwrap();
    let mut transfer = Transfer {
        http: Arc::new(LoopbackHttp),
        allowed: loopback_only,
        address: String::new(),
        part: path.clone(),
        size: 2,
        progress: Arc::new(|_| {}),
        pace: Pace::default(),
    };
    assert!(
        transfer
            .write_with_timeout(Box::new(Pending), 1, Duration::ZERO)
            .await
            .is_err()
    );
    assert_eq!(fs::read(&path).unwrap(), b"a");
    assert!(
        transfer
            .write_with_timeout(
                Box::new(Bytes(Some(b"b".to_vec()))),
                1,
                Duration::from_secs(1)
            )
            .await
            .is_ok()
    );
    assert_eq!(fs::read(path).unwrap(), b"ab");
}

#[tokio::test]
async fn sai_r4_only_a_refused_range_throws_the_part_away() {
    // A 404 or 400 on a mirror must keep the `.part` so the next address resumes.
    let server = Server::start(|path, from| match path {
        "/gone" => Reply::status(404),
        "/bad" => Reply::status(400),
        _ => Reply::file(CONTENT, from),
    });
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("model");
    fs::write(part_path(&file), &CONTENT[..20]).unwrap();
    let addresses = [
        server.url("/gone"),
        server.url("/bad"),
        server.url("/model"),
    ];
    load_with(rules(), &addresses, &file).await.unwrap();
    assert_eq!(fs::read(&file).unwrap(), CONTENT);
    assert_eq!(
        server.asked(),
        [
            ("/gone".to_owned(), 20),
            ("/bad".to_owned(), 20),
            ("/model".to_owned(), 20),
        ]
    );

    // Only 416 drops the `.part` and asks for the whole file from byte 0.
    let server_416 = Server::start(|_, from| {
        if from > 0 {
            Reply::status(416)
        } else {
            Reply::file(CONTENT, 0)
        }
    });
    let folder_416 = tempfile::tempdir().unwrap();
    let file_416 = folder_416.path().join("model");
    fs::write(part_path(&file_416), &CONTENT[..20]).unwrap();
    load_with(rules(), &[server_416.url("/model")], &file_416)
        .await
        .unwrap();
    assert_eq!(fs::read(&file_416).unwrap(), CONTENT);
    assert_eq!(
        server_416.asked(),
        [("/model".to_owned(), 20), ("/model".to_owned(), 0)]
    );
}
