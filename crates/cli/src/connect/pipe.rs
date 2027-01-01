//! The client end of the pipe. CLI-R3: it is opened with identification level
//! only and its owner is checked before anything is sent. The handle is
//! overlapped, so that every wait can end with `--timeout`.

use std::{
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::{null, null_mut},
    time::Duration,
};

use mypikpak_domain::limits;
use windows_sys::Win32::{
    Foundation::{
        ERROR_ACCESS_DENIED, ERROR_IO_PENDING, ERROR_PIPE_BUSY, GENERIC_READ, GENERIC_WRITE,
        GetLastError, HANDLE, INVALID_HANDLE_VALUE, LocalFree, WAIT_OBJECT_0,
    },
    Security::{
        Authorization::{ConvertStringSidToSidW, GetSecurityInfo, SE_KERNEL_OBJECT},
        EqualSid, OWNER_SECURITY_INFORMATION,
    },
    Storage::FileSystem::{
        CreateFileW, FILE_FLAG_OVERLAPPED, OPEN_EXISTING, ReadFile, SECURITY_IDENTIFICATION,
        SECURITY_SQOS_PRESENT, WriteFile,
    },
    System::{
        IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED},
        Threading::{
            CreateEventW, CreateWaitableTimerW, INFINITE, ResetEvent, SetWaitableTimer,
            WaitForMultipleObjects, WaitForSingleObject,
        },
    },
};

use super::wide;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PipeError {
    Absent,
    Busy,
    /// CLI-R3: the pipe is not this user's.
    Foreign,
    Lost,
    TimedOut,
    /// A frame longer than the limit.
    Garbled,
}

/// `--timeout`: a timer of Windows that every wait watches too.
pub(crate) struct Deadline(Option<OwnedHandle>);

impl Deadline {
    pub(crate) fn new(after: Option<Duration>) -> Self {
        Self(after.and_then(|after| {
            // SAFETY: no attributes and no name; a failure gives null.
            let timer = unsafe { CreateWaitableTimerW(null(), 1, null()) };
            if timer.is_null() {
                return None;
            }
            // SAFETY: a new handle that nothing else owns.
            let timer = unsafe { OwnedHandle::from_raw_handle(timer) };
            // Negative: from now, in steps of 100 ns.
            let due = -i64::try_from(after.as_nanos() / 100).unwrap_or(i64::MAX);
            // SAFETY: the handle is open and `due` lives over the call.
            let set = unsafe { SetWaitableTimer(timer.as_raw_handle(), &due, 0, None, null(), 0) };
            (set != 0).then_some(timer)
        }))
    }

    pub(crate) fn passed(&self) -> bool {
        self.0.as_ref().is_some_and(|timer| {
            // SAFETY: the handle is open; a wait of 0 only looks.
            unsafe { WaitForSingleObject(timer.as_raw_handle(), 0) == WAIT_OBJECT_0 }
        })
    }
}

/// Whether the owner of the opened pipe is `sid`.
fn owned_by(pipe: HANDLE, sid: &str) -> bool {
    let (mut owner, mut descriptor, mut expected) = (null_mut(), null_mut(), null_mut());
    // SAFETY: the out pointers live over the calls; what is allocated is freed
    // below, and `owner` points into `descriptor` until then.
    unsafe {
        let read = GetSecurityInfo(
            pipe,
            SE_KERNEL_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &mut owner,
            null_mut(),
            null_mut(),
            null_mut(),
            &mut descriptor,
        ) == 0;
        let same = read
            && ConvertStringSidToSidW(wide(sid).as_ptr(), &mut expected) != 0
            && EqualSid(owner, expected) != 0;
        LocalFree(descriptor);
        LocalFree(expected);
        same
    }
}

pub(super) struct Pipe {
    handle: OwnedHandle,
    /// Signalled when the running read or write has ended.
    done: OwnedHandle,
}

impl Pipe {
    // reuse-ignore: client opens an existing control pipe; desktop access::instance creates the server pipe
    pub(super) fn open(name: &str, owner: &str) -> Result<Self, PipeError> {
        // SAFETY: the name ends with 0 and no other pointer is passed.
        let handle = unsafe {
            CreateFileW(
                wide(name).as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                0,
                null(),
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            // SAFETY: reads the error of the call above.
            return Err(match unsafe { GetLastError() } {
                ERROR_PIPE_BUSY => PipeError::Busy,
                ERROR_ACCESS_DENIED => PipeError::Foreign,
                _ => PipeError::Absent,
            });
        }
        // SAFETY: a new handle that nothing else owns.
        let handle = unsafe { OwnedHandle::from_raw_handle(handle) };
        if !owned_by(handle.as_raw_handle(), owner) {
            return Err(PipeError::Foreign);
        }
        // SAFETY: no attributes and no name; a failure gives null.
        let done = unsafe { CreateEventW(null(), 1, 0, null()) };
        if done.is_null() {
            return Err(PipeError::Lost);
        }
        // SAFETY: a new handle that nothing else owns.
        let done = unsafe { OwnedHandle::from_raw_handle(done) };
        Ok(Self { handle, done })
    }

    /// Runs one read or write to its end and gives the number of bytes.
    // reuse-ignore: runs an overlapped named-pipe read/write until deadline; Job::holding creates a kill-on-close job object
    fn transfer(
        &self,
        deadline: &Deadline,
        start: impl FnOnce(HANDLE, *mut OVERLAPPED) -> i32,
    ) -> Result<usize, PipeError> {
        if deadline.passed() {
            return Err(PipeError::TimedOut);
        }
        let handle = self.handle.as_raw_handle();
        // SAFETY: zero is a valid start of this plain structure.
        let mut overlapped: OVERLAPPED = unsafe { std::mem::zeroed() };
        overlapped.hEvent = self.done.as_raw_handle();
        let mut count = 0;
        // SAFETY: `overlapped` and the buffer of `start` stay until the
        // operation has ended: every path below waits for it.
        unsafe {
            if ResetEvent(overlapped.hEvent) == 0 {
                return Err(PipeError::Lost);
            }
            if start(handle, &mut overlapped) == 0 {
                if GetLastError() != ERROR_IO_PENDING {
                    return Err(PipeError::Lost);
                }
                let timer = deadline.0.as_ref().map(AsRawHandle::as_raw_handle);
                let handles = [overlapped.hEvent, timer.unwrap_or(null_mut())];
                let watched = if timer.is_some() { 2 } else { 1 };
                if WaitForMultipleObjects(watched, handles.as_ptr(), 0, INFINITE) != WAIT_OBJECT_0 {
                    CancelIoEx(handle, &overlapped);
                    GetOverlappedResult(handle, &overlapped, &mut count, 1);
                    return Err(PipeError::TimedOut);
                }
            }
            if GetOverlappedResult(handle, &overlapped, &mut count, 1) == 0 || count == 0 {
                return Err(PipeError::Lost);
            }
        }
        Ok(count as usize)
    }

    /// A frame is its length (u32 LE) and then the JSON.
    pub(super) fn write_frame(
        &mut self,
        body: &[u8],
        deadline: &Deadline,
    ) -> Result<(), PipeError> {
        let length = u32::try_from(body.len()).map_err(|_| PipeError::Garbled)?;
        let mut frame = length.to_le_bytes().to_vec();
        frame.extend_from_slice(body);
        let mut rest = frame.as_slice();
        while !rest.is_empty() {
            let part = u32::try_from(rest.len()).unwrap_or(u32::MAX);
            let written = self.transfer(deadline, |handle, overlapped| {
                // SAFETY: `rest` is at least `part` long and outlives the call.
                unsafe { WriteFile(handle, rest.as_ptr(), part, null_mut(), overlapped) }
            })?;
            rest = &rest[written..];
        }
        Ok(())
    }

    fn fill(&mut self, buffer: &mut [u8], deadline: &Deadline) -> Result<(), PipeError> {
        let mut filled = 0;
        while filled < buffer.len() {
            let rest = &mut buffer[filled..];
            let part = u32::try_from(rest.len()).unwrap_or(u32::MAX);
            filled += self.transfer(deadline, |handle, overlapped| {
                // SAFETY: `rest` is at least `part` long and outlives the call.
                unsafe { ReadFile(handle, rest.as_mut_ptr(), part, null_mut(), overlapped) }
            })?;
        }
        Ok(())
    }

    pub(super) fn read_frame(&mut self, deadline: &Deadline) -> Result<Vec<u8>, PipeError> {
        let mut length = [0; 4];
        self.fill(&mut length, deadline)?;
        let length = u32::from_le_bytes(length) as usize;
        if length > limits::CONTROL_FRAME_MAX_BYTES {
            return Err(PipeError::Garbled);
        }
        let mut body = vec![0; length];
        self.fill(&mut body, deadline)?;
        Ok(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_r3_a_pipe_of_another_owner_gets_no_byte() {
        let host = crate::testing::FakeHost::new();
        let _server = crate::testing::make_pipe(&host.name);
        assert!(matches!(
            Pipe::open(&host.name, "S-1-5-18"),
            Err(PipeError::Foreign)
        ));
    }
}
