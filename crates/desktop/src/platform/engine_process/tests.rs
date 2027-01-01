//! SAI-R9 with programs of System32 that have no window and use no network.

use super::*;
use std::{
    ffi::OsString,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::PathBuf,
    time::Duration,
};
use windows_sys::Win32::{
    Foundation::WAIT_OBJECT_0,
    System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject},
};

const LONG: Duration = Duration::from_secs(30);

fn system32() -> PathBuf {
    PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32")
}

fn spec(program: &str, args: &[&str]) -> EngineSpec {
    EngineSpec {
        program: system32().join(program),
        inside: system32(),
        args: args.iter().map(OsString::from).collect(),
        env: vec![(
            OsString::from("SAI_TEST_VALUE"),
            OsString::from("SENTINEL-ENV"),
        )],
    }
}

/// Runs for half a minute: `ping` of this computer only. Started by `cmd`, so
/// there is a program of a program.
fn lasting() -> EngineSpec {
    spec("cmd.exe", &["/d", "/c", "ping -n 30 127.0.0.1"])
}

fn watch(id: u32) -> OwnedHandle {
    // SAFETY: the handle is checked before it is owned.
    let raw = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, id) };
    assert!(!raw.is_null());
    // SAFETY: a fresh handle that nothing else owns.
    unsafe { OwnedHandle::from_raw_handle(raw) }
}

fn has_ended(process: &OwnedHandle) -> bool {
    // SAFETY: the handle lives through the call.
    unsafe { WaitForSingleObject(process.as_raw_handle(), 10_000) == WAIT_OBJECT_0 }
}

#[tokio::test]
async fn sai_r9_an_engine_runs_in_its_folder_and_its_output_is_read() {
    let echo = spec("cmd.exe", &["/d", "/c", "echo %SAI_TEST_VALUE%& cd"]);
    let done = run(&echo, LONG).await.unwrap();
    assert_eq!(done.code, Some(0));
    let printed = String::from_utf8_lossy(&done.stdout).to_lowercase();
    assert!(printed.contains("sentinel-env"));
    assert!(printed.contains("system32"));
    let shown = format!("{echo:?} {done:?}");
    assert!(!shown.to_lowercase().contains("sentinel"), "{shown}");
    assert!(!shown.to_lowercase().contains("cmd.exe"), "{shown}");
    assert!(!shown.to_lowercase().contains("system32"), "{shown}");
}

#[tokio::test]
async fn sai_r9_only_a_program_inside_the_folder_starts() {
    let outside = EngineSpec {
        inside: system32().join("drivers"),
        ..spec("cmd.exe", &[])
    };
    let relative = EngineSpec {
        program: PathBuf::from("cmd.exe"),
        ..spec("cmd.exe", &[])
    };
    let climbing = EngineSpec {
        program: system32().join("drivers").join("..").join("cmd.exe"),
        inside: system32().join("drivers"),
        ..spec("cmd.exe", &[])
    };
    for refused in [
        outside,
        relative,
        climbing,
        spec("no-such-program.exe", &[]),
    ] {
        assert_eq!(run(&refused, LONG).await, Err(EngineError::Refused));
    }
}

#[tokio::test]
async fn sai_r9_ending_an_engine_ends_what_it_started() {
    let running = start(&lasting()).unwrap();
    assert!(running.is_running());
    let process = watch(running.id());
    // The pipes close only when the program of the program is gone too.
    let ended = tokio::time::timeout(Duration::from_secs(10), running.end()).await;
    assert!(ended.is_ok());
    assert!(has_ended(&process));
}

#[tokio::test]
async fn sai_r9_dropping_the_handle_ends_the_engine() {
    let running = start(&lasting()).unwrap();
    let process = watch(running.id());
    drop(running);
    assert!(has_ended(&process));
}

#[tokio::test]
async fn sai_r9_a_dropped_future_ends_the_engine() {
    let running = start(&lasting()).unwrap();
    let process = watch(running.id());
    let waited = tokio::time::timeout(Duration::from_millis(50), running.finish(LONG)).await;
    assert!(waited.is_err());
    assert!(has_ended(&process));
}

#[tokio::test]
async fn sai_r9_an_engine_over_its_time_is_ended() {
    let running = start(&lasting()).unwrap();
    let process = watch(running.id());
    let result = running.finish(Duration::from_millis(50)).await;
    assert_eq!(result, Err(EngineError::TimedOut));
    assert!(has_ended(&process));
}
