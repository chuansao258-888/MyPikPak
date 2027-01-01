//! The test program plays three parts: the test, a client that starts a child
//! and ends, and that child, which lives on.

use std::{
    io::Write,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    process::{Command, Stdio},
};

use windows_sys::Win32::{
    Foundation::WAIT_TIMEOUT,
    System::Threading::{
        GetCurrentProcess, OpenProcess, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, TerminateProcess,
        WaitForSingleObject,
    },
};

use super::detached;

const PART: &str = "connect::launch::tests::";

#[test]
#[ignore = "tool: child invoked by the detached-process test"]
fn child_that_lives_on() {
    // The test ends it; alone it ends after half a minute.
    // SAFETY: waits for this process itself, which cannot end while it waits.
    unsafe { WaitForSingleObject(GetCurrentProcess(), 30_000) };
}

#[test]
#[ignore = "tool: client invoked by the detached-process test"]
fn client_that_starts_and_ends() {
    let arguments = format!("{PART}child_that_lives_on --exact --ignored");
    let (child, _) = detached(&std::env::current_exe().unwrap(), &arguments).unwrap();
    // Past the capture of the test runner.
    writeln!(std::io::stdout(), "\nchild={child}").unwrap();
}

#[test]
fn cli_r4_a_captured_output_ends_while_the_started_app_lives() {
    // `output` returns when every holder of the pipes has closed them.
    let output = Command::new(std::env::current_exe().unwrap())
        .args([
            &format!("{PART}client_that_starts_and_ends"),
            "--exact",
            "--ignored",
        ])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout);
    let child: u32 = text
        .lines()
        .find_map(|line| line.strip_prefix("child="))
        .unwrap()
        .parse()
        .unwrap();
    // SAFETY: opens the child to look at it and to end it.
    let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_TERMINATE, 0, child) };
    assert!(!handle.is_null(), "the child is gone: {text}");
    // SAFETY: a new handle that nothing else owns.
    let handle = unsafe { OwnedHandle::from_raw_handle(handle) };
    // SAFETY: the handle is open.
    unsafe {
        assert_eq!(WaitForSingleObject(handle.as_raw_handle(), 0), WAIT_TIMEOUT);
        TerminateProcess(handle.as_raw_handle(), 0);
    }
}
