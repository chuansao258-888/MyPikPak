#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]

//! P2R-08 / F12: prove the root `clippy.toml` bans for every canonical BE
//! entry-point path. A seeded mini-crate copies `clippy.toml`, builds offline
//! against minimal stub crates with its own `CARGO_TARGET_DIR`, and runs
//! `cargo clippy --offline -- -D warnings` under a wall-clock timeout that
//! kills the child on expiry. Each banned path is exercised qualified, via an
//! unqualified `use`, and via an aliased `use ... as x`; the fixed variant
//! (calling entry-point stubs) must exit zero.

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use tempfile::TempDir;

const CLIPPY_TIMEOUT: Duration = Duration::from_secs(60);

struct Banned {
    path: &'static str,
    lint: &'static str,
    reported: &'static str,
    qualified: &'static str,
    used: &'static str,
    aliased: &'static str,
}

const BANNED: &[Banned] = &[
    Banned {
        path: "std::thread::spawn",
        lint: "disallowed_methods",
        reported: "std::thread::spawn",
        qualified: "let _ = std::thread::spawn(|| {});",
        used: "use std::thread::spawn;\nfn main() {\n    let _ = spawn(|| {});\n}\n",
        aliased: "use std::thread::spawn as go;\nfn main() {\n    let _ = go(|| {});\n}\n",
    },
    Banned {
        path: "tokio::spawn",
        lint: "disallowed_methods",
        reported: "tokio::task::spawn",
        qualified: "tokio::spawn();",
        used: "use tokio::spawn;\nfn main() {\n    spawn();\n}\n",
        aliased: "use tokio::spawn as go;\nfn main() {\n    go();\n}\n",
    },
    Banned {
        path: "tokio::task::spawn",
        lint: "disallowed_methods",
        reported: "tokio::task::spawn",
        qualified: "tokio::task::spawn();",
        used: "use tokio::task::spawn;\nfn main() {\n    spawn();\n}\n",
        aliased: "use tokio::task::spawn as go;\nfn main() {\n    go();\n}\n",
    },
    Banned {
        path: "tauri::async_runtime::spawn",
        lint: "disallowed_methods",
        reported: "tauri::async_runtime::spawn",
        qualified: "tauri::async_runtime::spawn();",
        used: "use tauri::async_runtime::spawn;\nfn main() {\n    spawn();\n}\n",
        aliased: "use tauri::async_runtime::spawn as go;\nfn main() {\n    go();\n}\n",
    },
    Banned {
        path: "tokio::task::spawn_blocking",
        lint: "disallowed_methods",
        reported: "tokio::task::spawn_blocking",
        qualified: "let _ = tokio::task::spawn_blocking();",
        used: "use tokio::task::spawn_blocking;\nfn main() {\n    let _ = spawn_blocking();\n}\n",
        aliased: "use tokio::task::spawn_blocking as go;\nfn main() {\n    let _ = go();\n}\n",
    },
    Banned {
        path: "tauri::async_runtime::spawn_blocking",
        lint: "disallowed_methods",
        reported: "tauri::async_runtime::spawn_blocking",
        qualified: "let _ = tauri::async_runtime::spawn_blocking();",
        used: "use tauri::async_runtime::spawn_blocking;\nfn main() {\n    let _ = spawn_blocking();\n}\n",
        aliased: "use tauri::async_runtime::spawn_blocking as go;\nfn main() {\n    let _ = go();\n}\n",
    },
    Banned {
        path: "std::process::Command::new",
        lint: "disallowed_methods",
        reported: "std::process::Command::new",
        qualified: "let _ = std::process::Command::new(\"x\");",
        used: "use std::process::Command;\nfn main() {\n    let _ = Command::new(\"x\");\n}\n",
        aliased: "use std::process::Command as Program;\nfn main() {\n    let _ = Program::new(\"x\");\n}\n",
    },
    Banned {
        path: "tokio::process::Command::new",
        lint: "disallowed_methods",
        reported: "tokio::process::Command::new",
        qualified: "tokio::process::Command::new(\"x\");",
        used: "use tokio::process::Command;\nfn main() {\n    Command::new(\"x\");\n}\n",
        aliased: "use tokio::process::Command as Program;\nfn main() {\n    Program::new(\"x\");\n}\n",
    },
    Banned {
        path: "std::thread::sleep",
        lint: "disallowed_methods",
        reported: "std::thread::sleep",
        qualified: "std::thread::sleep(std::time::Duration::from_millis(1));",
        used: "use std::thread::sleep;\nfn main() {\n    sleep(std::time::Duration::from_millis(1));\n}\n",
        aliased: "use std::thread::sleep as wait;\nfn main() {\n    wait(std::time::Duration::from_millis(1));\n}\n",
    },
    Banned {
        path: "std::thread::park_timeout",
        lint: "disallowed_methods",
        reported: "std::thread::park_timeout",
        qualified: "std::thread::park_timeout(std::time::Duration::from_millis(1));",
        used: "use std::thread::park_timeout;\nfn main() {\n    park_timeout(std::time::Duration::from_millis(1));\n}\n",
        aliased: "use std::thread::park_timeout as wait;\nfn main() {\n    wait(std::time::Duration::from_millis(1));\n}\n",
    },
    Banned {
        path: "tokio::time::sleep",
        lint: "disallowed_methods",
        reported: "tokio::time::sleep",
        qualified: "tokio::time::sleep(std::time::Duration::from_millis(1));",
        used: "use tokio::time::sleep;\nfn main() {\n    sleep(std::time::Duration::from_millis(1));\n}\n",
        aliased: "use tokio::time::sleep as wait;\nfn main() {\n    wait(std::time::Duration::from_millis(1));\n}\n",
    },
    Banned {
        path: "std::time::SystemTime::now",
        lint: "disallowed_methods",
        reported: "std::time::SystemTime::now",
        qualified: "let _ = std::time::SystemTime::now();",
        used: "use std::time::SystemTime;\nfn main() {\n    let _ = SystemTime::now();\n}\n",
        aliased: "use std::time::SystemTime as Clock;\nfn main() {\n    let _ = Clock::now();\n}\n",
    },
    Banned {
        path: "std::time::Instant::now",
        lint: "disallowed_methods",
        reported: "std::time::Instant::now",
        qualified: "let _ = std::time::Instant::now();",
        used: "use std::time::Instant;\nfn main() {\n    let _ = Instant::now();\n}\n",
        aliased: "use std::time::Instant as Tick;\nfn main() {\n    let _ = Tick::now();\n}\n",
    },
    Banned {
        path: "tokio::time::Instant::now",
        lint: "disallowed_methods",
        reported: "tokio::time::Instant::now",
        qualified: "let _ = tokio::time::Instant::now();",
        used: "use tokio::time::Instant;\nfn main() {\n    let _ = Instant::now();\n}\n",
        aliased: "use tokio::time::Instant as Tick;\nfn main() {\n    let _ = Tick::now();\n}\n",
    },
    Banned {
        path: "chrono::Utc::now",
        lint: "disallowed_methods",
        reported: "chrono::Utc::now",
        qualified: "chrono::Utc::now();",
        used: "use chrono::Utc;\nfn main() {\n    Utc::now();\n}\n",
        aliased: "use chrono::Utc as Clock;\nfn main() {\n    Clock::now();\n}\n",
    },
    Banned {
        path: "uuid::Uuid::new_v4",
        lint: "disallowed_methods",
        reported: "uuid::Uuid::new_v4",
        qualified: "uuid::Uuid::new_v4();",
        used: "use uuid::Uuid;\nfn main() {\n    Uuid::new_v4();\n}\n",
        aliased: "use uuid::Uuid as Id;\nfn main() {\n    Id::new_v4();\n}\n",
    },
    Banned {
        path: "reqwest::Client::new",
        lint: "disallowed_methods",
        reported: "reqwest::Client::new",
        qualified: "let _ = reqwest::Client::new();",
        used: "use reqwest::Client;\nfn main() {\n    let _ = Client::new();\n}\n",
        aliased: "use reqwest::Client as Http;\nfn main() {\n    let _ = Http::new();\n}\n",
    },
    Banned {
        path: "reqwest::Client::builder",
        lint: "disallowed_methods",
        reported: "reqwest::Client::builder",
        qualified: "let _ = reqwest::Client::builder();",
        used: "use reqwest::Client;\nfn main() {\n    let _ = Client::builder();\n}\n",
        aliased: "use reqwest::Client as Http;\nfn main() {\n    let _ = Http::builder();\n}\n",
    },
    Banned {
        path: "reqwest::ClientBuilder::new",
        lint: "disallowed_methods",
        reported: "reqwest::ClientBuilder::new",
        qualified: "let _ = reqwest::ClientBuilder::new();",
        used: "use reqwest::ClientBuilder;\nfn main() {\n    let _ = ClientBuilder::new();\n}\n",
        aliased: "use reqwest::ClientBuilder as Builder;\nfn main() {\n    let _ = Builder::new();\n}\n",
    },
    Banned {
        path: "std::println",
        lint: "disallowed_macros",
        reported: "std::println",
        qualified: "std::println!(\"x\");",
        used: "use std::println;\nfn main() {\n    println!(\"x\");\n}\n",
        aliased: "use std::println as say;\nfn main() {\n    say!(\"x\");\n}\n",
    },
    Banned {
        path: "std::eprintln",
        lint: "disallowed_macros",
        reported: "std::eprintln",
        qualified: "std::eprintln!(\"x\");",
        used: "use std::eprintln;\nfn main() {\n    eprintln!(\"x\");\n}\n",
        aliased: "use std::eprintln as say;\nfn main() {\n    say!(\"x\");\n}\n",
    },
    Banned {
        path: "std::dbg",
        lint: "disallowed_macros",
        reported: "std::dbg",
        qualified: "let _ = std::dbg!(1);",
        used: "use std::dbg;\nfn main() {\n    let _ = dbg!(1);\n}\n",
        aliased: "use std::dbg as peek;\nfn main() {\n    let _ = peek!(1);\n}\n",
    },
];

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn write_file(root: &Path, rel: &str, content: &str) {
    let path = root.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create fixture dir");
    }
    fs::write(&path, content).unwrap_or_else(|error| panic!("write {}: {error}", path.display()));
}

fn make_fixture() -> TempDir {
    let dir = tempfile::tempdir().expect("fixture tempdir");
    let root = dir.path();
    let clippy_toml = fs::read(repo_root().join("clippy.toml")).expect("read root clippy.toml");
    fs::write(root.join("clippy.toml"), clippy_toml).expect("copy clippy.toml");
    write_file(
        root,
        "Cargo.toml",
        "[package]\nname = \"clippy_gate_fixture\"\nversion = \"0.0.0\"\nedition = \"2024\"\n\n[workspace]\n\n[dependencies]\ntokio = { path = \"stubs/tokio\" }\ntauri = { path = \"stubs/tauri\" }\nreqwest = { path = \"stubs/reqwest\" }\nchrono = { path = \"stubs/chrono\" }\nuuid = { path = \"stubs/uuid\" }\n",
    );
    write_stub(
        root,
        "tokio",
        "pub mod task {\n    pub fn spawn() {}\n    pub fn spawn_blocking() {}\n}\npub mod process {\n    pub struct Command;\n    impl Command {\n        pub fn new(_: &str) {}\n    }\n}\npub mod time {\n    pub fn sleep(_: std::time::Duration) {}\n    pub struct Instant;\n    impl Instant {\n        pub fn now() -> Self {\n            Instant\n        }\n    }\n}\npub use task::spawn;\n",
    );
    write_stub(
        root,
        "tauri",
        "pub mod async_runtime {\n    pub fn spawn() {}\n    pub fn spawn_blocking() {}\n}\n",
    );
    write_stub(
        root,
        "reqwest",
        "pub struct Client;\nimpl Client {\n    pub fn new() -> Self {\n        Self\n    }\n    pub fn builder() -> ClientBuilder {\n        ClientBuilder\n    }\n}\npub struct ClientBuilder;\nimpl ClientBuilder {\n    pub fn new() -> Self {\n        Self\n    }\n}\n",
    );
    write_stub(
        root,
        "chrono",
        "pub struct Utc;\nimpl Utc {\n    pub fn now() {}\n}\n",
    );
    write_stub(
        root,
        "uuid",
        "pub struct Uuid;\nimpl Uuid {\n    pub fn new_v4() {}\n}\n",
    );
    dir
}

fn write_stub(root: &Path, name: &str, lib_rs: &str) {
    write_file(
        root,
        &format!("stubs/{name}/Cargo.toml"),
        &format!("[package]\nname = \"{name}\"\nversion = \"0.0.0\"\nedition = \"2024\"\n"),
    );
    write_file(
        root,
        &format!("stubs/{name}/src/lib.rs"),
        &format!("#![allow(clippy::all, dead_code, unused_variables)]\n{lib_rs}"),
    );
}

fn run_clippy(fixture: &Path, target_dir: &Path) -> (bool, String) {
    let mut child = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
        .args(["clippy", "--offline", "--quiet", "--", "-D", "warnings"])
        .current_dir(fixture)
        .env("CARGO_TARGET_DIR", target_dir)
        .env("CARGO_BUILD_JOBS", "1")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn cargo clippy");
    let started = Instant::now();
    loop {
        match child.try_wait().expect("wait cargo clippy") {
            Some(status) => {
                let output = child.wait_with_output().expect("clippy output");
                let text = format!(
                    "{}{}",
                    String::from_utf8_lossy(&output.stdout),
                    String::from_utf8_lossy(&output.stderr)
                );
                return (status.success(), text);
            }
            None => {
                if started.elapsed() >= CLIPPY_TIMEOUT {
                    let _ = child.kill();
                    let _ = child.wait();
                    panic!(
                        "cargo clippy did not finish within {CLIPPY_TIMEOUT:?} and was killed (never hang)"
                    );
                }
                thread::sleep(Duration::from_millis(25));
            }
        }
    }
}

fn assert_banned(fixture: &Path, target_dir: &Path, banned: &Banned, form: &str, source: &str) {
    write_file(fixture, "src/main.rs", source);
    let (success, output) = run_clippy(fixture, target_dir);
    assert!(
        !success,
        "banned path {} ({form}) must make clippy exit non-zero; source:\n{source}",
        banned.path
    );
    assert!(
        output.contains(banned.lint),
        "banned path {} ({form}) must name lint {} in output:\n{output}",
        banned.path,
        banned.lint
    );
    assert!(
        output.contains(banned.reported),
        "banned path {} ({form}) must name {} in output:\n{output}",
        banned.path,
        banned.reported
    );
}

#[test]
fn clippy_gate_fixtures() {
    let fixture = make_fixture();
    let root = fixture.path();
    let target_dir = root.join("target");

    // Warm up once so the stub crates compile before the per-case runs; the
    // fixed variant must exit zero with the copied root clippy.toml active.
    write_file(
        root,
        "src/main.rs",
        "mod entry {\n    pub fn spawn() {}\n    pub fn spawn_blocking() {}\n    pub fn spawn_thread() {}\n    pub fn now() -> u64 {\n        0\n    }\n    pub fn new_id() {}\n    pub fn client() {}\n    pub fn log_event() {}\n}\nfn main() {\n    entry::spawn();\n    entry::spawn_blocking();\n    entry::spawn_thread();\n    let _ = entry::now();\n    entry::new_id();\n    entry::client();\n    entry::log_event();\n}\n",
    );
    let (fixed_ok, fixed_output) = run_clippy(root, &target_dir);
    assert!(
        fixed_ok,
        "fixed variant calling entry-point stubs must exit zero:\n{fixed_output}"
    );

    for banned in BANNED {
        let qualified = format!("fn main() {{\n    {}\n}}\n", banned.qualified);
        assert_banned(root, &target_dir, banned, "qualified", &qualified);
        assert_banned(root, &target_dir, banned, "use", banned.used);
        assert_banned(root, &target_dir, banned, "aliased", banned.aliased);
    }
}
