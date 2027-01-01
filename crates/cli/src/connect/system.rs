//! What Windows says about this user and this process.

use std::{
    ffi::c_void,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::null_mut,
    time::Duration,
};

use mypikpak_core::retry::sleep_blocking;
use mypikpak_domain::control::{CONTROL_SWITCH_VALUE, control_pipe_name, control_switch_key};
use windows_sys::Win32::{
    Foundation::{FILETIME, LocalFree},
    Security::{
        Authorization::ConvertSidToStringSidW, GetTokenInformation, TOKEN_ELEVATION,
        TOKEN_INFORMATION_CLASS, TOKEN_QUERY, TOKEN_USER, TokenElevation, TokenUser,
    },
    System::{
        Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW},
        RemoteDesktop::ProcessIdToSessionId,
        Threading::{GetCurrentProcess, GetCurrentProcessId, GetProcessTimes, OpenProcessToken},
    },
};

use super::{Host, Target, launch, wide};

/// What the token of this process says, in a buffer aligned for its structure.
// reuse-ignore: standalone CLI crate cannot depend on mypikpak-desktop's control_pipe::access
fn token_information(class: TOKEN_INFORMATION_CLASS) -> Option<Vec<u64>> {
    let mut token = null_mut();
    // SAFETY: the pseudo handle of this process and an out pointer.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return None;
    }
    // SAFETY: a new handle that nothing else owns.
    let token = unsafe { OwnedHandle::from_raw_handle(token) };
    let mut length = 0;
    // SAFETY: asks for the length only.
    unsafe { GetTokenInformation(token.as_raw_handle(), class, null_mut(), 0, &mut length) };
    let mut buffer = vec![0_u64; (length as usize).div_ceil(size_of::<u64>())];
    // SAFETY: the buffer is at least `length` bytes long.
    let read = unsafe {
        GetTokenInformation(
            token.as_raw_handle(),
            class,
            buffer.as_mut_ptr().cast(),
            length,
            &mut length,
        )
    };
    (read != 0 && !buffer.is_empty()).then_some(buffer)
}

// reuse-ignore: standalone CLI crate cannot depend on mypikpak-desktop's control_pipe::access
pub(crate) fn user_sid() -> Option<String> {
    let buffer = token_information(TokenUser)?;
    let mut text = null_mut();
    // SAFETY: the buffer holds a `TOKEN_USER` whose SID points into it; the
    // text is read up to its 0 and freed.
    unsafe {
        let user = &*buffer.as_ptr().cast::<TOKEN_USER>();
        if ConvertSidToStringSidW(user.User.Sid, &mut text) == 0 {
            return None;
        }
        let length = (0..).take_while(|at| *text.add(*at) != 0).count();
        let sid = String::from_utf16(std::slice::from_raw_parts(text, length)).ok();
        LocalFree(text.cast());
        sid
    }
}

/// Unknown counts as elevated: then nothing is started.
fn elevated() -> bool {
    token_information(TokenElevation).is_none_or(|buffer| {
        // SAFETY: the buffer holds a `TOKEN_ELEVATION`.
        unsafe { (*buffer.as_ptr().cast::<TOKEN_ELEVATION>()).TokenIsElevated != 0 }
    })
}

fn in_a_user_session() -> bool {
    let mut session = 0;
    // SAFETY: an out pointer for the session of this process.
    let read = unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut session) };
    read != 0 && session != 0
}

/// This computer.
pub(crate) struct System;

impl Host for System {
    // reuse-ignore: the client reads the switch itself; it may not depend on the desktop crate (CLI-R1)
    fn switched_on(&self) -> bool {
        let (mut value, mut length) = (0_u32, size_of::<u32>() as u32);
        // SAFETY: both strings end with 0; `value` takes `length` bytes.
        let read = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                wide(&control_switch_key()).as_ptr(),
                wide(CONTROL_SWITCH_VALUE).as_ptr(),
                RRF_RT_REG_DWORD,
                null_mut(),
                (&raw mut value).cast::<c_void>(),
                &mut length,
            )
        };
        read == 0 && value == 1
    }

    fn target(&self) -> Option<Target> {
        user_sid().map(|owner| Target {
            name: control_pipe_name(&owner),
            owner,
        })
    }

    fn may_start(&self) -> bool {
        !elevated() && in_a_user_session()
    }

    fn start_app(&self) -> bool {
        std::env::current_exe().is_ok_and(|program| {
            launch::start(
                &program.with_file_name("mypikpak-desktop.exe"),
                "--background",
            )
        })
    }

    fn pause(&self, delay_ms: u64) {
        sleep_blocking(Duration::from_millis(delay_ms));
    }

    /// The process id and the moment it started name one run.
    fn request_id(&self) -> String {
        // SAFETY: zero is a valid value of these plain structures.
        let [mut created, mut ended, mut kernel, mut user]: [FILETIME; 4] =
            unsafe { std::mem::zeroed() };
        // SAFETY: four out pointers for the pseudo handle of this process.
        unsafe {
            GetProcessTimes(
                GetCurrentProcess(),
                &mut created,
                &mut ended,
                &mut kernel,
                &mut user,
            );
        }
        // SAFETY: no pointers.
        let process = unsafe { GetCurrentProcessId() };
        format!(
            "cli-{process}-{:08x}{:08x}",
            created.dwHighDateTime, created.dwLowDateTime
        )
    }
}
