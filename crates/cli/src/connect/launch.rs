//! CLI-R4: starts the app without inherited handles, detached and, where the
//! job allows it, outside the job of the terminal. A caller that captures the
//! output of the client sees it end while the app runs on.

use std::{
    os::windows::{
        ffi::OsStrExt,
        io::{FromRawHandle, OwnedHandle},
    },
    path::Path,
    ptr::null,
};

use windows_sys::Win32::System::Threading::{
    CREATE_BREAKAWAY_FROM_JOB, CreateProcessW, DETACHED_PROCESS, PROCESS_CREATION_FLAGS,
    PROCESS_INFORMATION, STARTF_USESTDHANDLES, STARTUPINFOW,
};

use super::wide;

/// The process id and the handle of the started program.
// reuse-ignore: starts the detached desktop app process; desktop job::holding assigns child processes to a job object
fn create(
    program: &Path,
    arguments: &str,
    flags: PROCESS_CREATION_FLAGS,
) -> Option<(u32, OwnedHandle)> {
    let name: Vec<u16> = program.as_os_str().encode_wide().collect();
    let application: Vec<u16> = name.iter().copied().chain([0]).collect();
    let quote = u16::from(b'"');
    let mut line: Vec<u16> = [quote]
        .into_iter()
        .chain(name)
        .chain([quote])
        .chain(wide(&format!(" {arguments}")))
        .collect();
    // SAFETY: zero is a valid value of these plain structures.
    let (mut startup, mut process): (STARTUPINFOW, PROCESS_INFORMATION) =
        unsafe { (std::mem::zeroed(), std::mem::zeroed()) };
    startup.cb = size_of::<STARTUPINFOW>() as u32;
    // The three standard handles stay empty.
    startup.dwFlags = STARTF_USESTDHANDLES;
    // SAFETY: both strings end with 0 and the line may be written to; no handle
    // is inherited.
    let created = unsafe {
        CreateProcessW(
            application.as_ptr(),
            line.as_mut_ptr(),
            null(),
            null(),
            0,
            flags,
            null(),
            null(),
            &startup,
            &mut process,
        )
    };
    if created == 0 {
        return None;
    }
    // SAFETY: two new handles that nothing else owns.
    unsafe {
        drop(OwnedHandle::from_raw_handle(process.hThread));
        Some((
            process.dwProcessId,
            OwnedHandle::from_raw_handle(process.hProcess),
        ))
    }
}

fn detached(program: &Path, arguments: &str) -> Option<(u32, OwnedHandle)> {
    create(
        program,
        arguments,
        DETACHED_PROCESS | CREATE_BREAKAWAY_FROM_JOB,
    )
    // A job that does not let its processes leave refuses the first try.
    .or_else(|| create(program, arguments, DETACHED_PROCESS))
}

pub(super) fn start(program: &Path, arguments: &str) -> bool {
    detached(program, arguments).is_some()
}

#[cfg(test)]
mod tests;
