//! Windows access control for the CLI pipe.
use std::{io, mem, ptr};
use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};
use windows_sys::Win32::{
    Foundation::{CloseHandle, ERROR_ACCESS_DENIED, LocalFree},
    Security::{
        Authorization::{
            ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
            SDDL_REVISION_1,
        },
        GetTokenInformation, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER,
        TokenUser,
    },
    System::Threading::{GetCurrentProcess, OpenProcessToken},
};

/// The SID of the user running this process.
// reuse-ignore: current-user SID for the CLI pipe name and descriptor
pub fn user_sid() -> Option<String> {
    unsafe {
        let mut token = ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return None;
        }
        let mut size = 0;
        GetTokenInformation(token, TokenUser, ptr::null_mut(), 0, &mut size);
        if size == 0 {
            CloseHandle(token);
            return None;
        }
        let mut buffer = vec![0usize; (size as usize).div_ceil(mem::size_of::<usize>())];
        let ok = GetTokenInformation(
            token,
            TokenUser,
            buffer.as_mut_ptr().cast(),
            size,
            &mut size,
        );
        CloseHandle(token);
        if ok == 0 {
            return None;
        }
        let user = &*buffer.as_ptr().cast::<TOKEN_USER>();
        let mut text = ptr::null_mut();
        if ConvertSidToStringSidW(user.User.Sid, &mut text) == 0 {
            return None;
        }
        let mut len = 0;
        while *text.add(len) != 0 {
            len += 1;
        }
        let sid = String::from_utf16(std::slice::from_raw_parts(text, len)).ok();
        LocalFree(text.cast());
        sid
    }
}

/// Machine-wide pipe name for this application and user.
// reuse-ignore: CLI-R3 pipe name from the application identifier and user SID
pub fn pipe_name(sid: &str) -> String {
    format!(r"\\.\pipe\{}.cli.{}", crate::wiring::APP_IDENTIFIER, sid)
}

/// An immutable descriptor shared by all instances of a pipe.
// reuse-ignore: Windows security descriptor of the control pipe; library jobs use a different access type
pub struct Access {
    descriptor: PSECURITY_DESCRIPTOR,
}

// The descriptor is immutable until its sole owner is dropped.
unsafe impl Send for Access {}
unsafe impl Sync for Access {}

impl Access {
    /// Build a descriptor with one user grant and a medium integrity label.
    // reuse-ignore: builds the CLI pipe security descriptor for this user
    pub fn new(sid: &str) -> io::Result<Self> {
        let sddl: Vec<u16> = format!("O:{sid}D:P(A;;GA;;;{sid})S:(ML;;NW;;;ME)")
            .encode_utf16()
            .chain(Some(0))
            .collect();
        let mut descriptor = ptr::null_mut();
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                ptr::null_mut(),
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self { descriptor })
    }

    /// Create an instance using the same descriptor even after the first.
    // reuse-ignore: creates one named-pipe instance with this user's descriptor; ControlServer::open starts the accept loop
    pub fn instance(&self, name: &str, first: bool) -> Result<NamedPipeServer, OpenError> {
        let mut attributes = SECURITY_ATTRIBUTES {
            nLength: mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: self.descriptor,
            bInheritHandle: 0,
        };
        let result = unsafe {
            ServerOptions::new()
                .first_pipe_instance(first)
                .reject_remote_clients(true)
                .max_instances(
                    super::CONTROL_MAX_CONNECTIONS + super::CONTROL_PIPE_INSTANCE_HEADROOM,
                )
                .create_with_security_attributes_raw(
                    name,
                    (&mut attributes as *mut SECURITY_ATTRIBUTES).cast(),
                )
        };
        result.map_err(|error| {
            if first && error.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32) {
                OpenError::Taken
            } else {
                OpenError::Failed(error)
            }
        })
    }
}

impl Drop for Access {
    // reuse-ignore: frees the pipe security descriptor; other Drop impls release unrelated resources
    fn drop(&mut self) {
        unsafe {
            LocalFree(self.descriptor.cast());
        }
    }
}

/// Failure to create a pipe instance.
#[derive(Debug)]
pub enum OpenError {
    Taken,
    Failed(io::Error),
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Security::{
        Authorization::{
            ConvertSecurityDescriptorToStringSecurityDescriptorW, GetSecurityInfo, SE_KERNEL_OBJECT,
        },
        DACL_SECURITY_INFORMATION, LABEL_SECURITY_INFORMATION, OWNER_SECURITY_INFORMATION,
    };

    fn random_name() -> String {
        crate::platform::control_pipe::random_test_pipe_name("test")
    }

    #[test]
    fn cli_r3_pipe_name_includes_the_application_and_user() {
        assert_eq!(
            pipe_name("S-1-5-21-123"),
            format!(
                r"\\.\pipe\{}.cli.S-1-5-21-123",
                crate::wiring::APP_IDENTIFIER
            )
        );
    }

    fn descriptor(pipe: &NamedPipeServer) -> String {
        unsafe {
            let flags =
                OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION | LABEL_SECURITY_INFORMATION;
            let mut sd = ptr::null_mut();
            assert_eq!(
                GetSecurityInfo(
                    pipe.as_raw_handle().cast(),
                    SE_KERNEL_OBJECT,
                    flags,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    ptr::null_mut(),
                    ptr::null_mut(),
                    &mut sd
                ),
                0
            );
            let mut text = ptr::null_mut();
            let mut len = 0;
            let ok = ConvertSecurityDescriptorToStringSecurityDescriptorW(
                sd,
                SDDL_REVISION_1,
                flags,
                &mut text,
                &mut len,
            );
            LocalFree(sd.cast());
            assert_ne!(ok, 0);
            let result =
                String::from_utf16(std::slice::from_raw_parts(text, len as usize - 1)).unwrap();
            LocalFree(text.cast());
            result
        }
    }

    #[tokio::test]
    async fn cli_r3_the_descriptor_names_only_this_user() {
        let sid = user_sid().unwrap();
        let access = Access::new(&sid).unwrap();
        let pipe = access.instance(&random_name(), true).unwrap();
        let sddl = descriptor(&pipe);
        // Windows writes the built-in administrator (RID 500) as its alias "LA".
        let sid = if sid.ends_with("-500") {
            "LA".to_owned()
        } else {
            sid
        };
        assert!(sddl.starts_with(&format!("O:{sid}")), "{sddl}");
        assert_eq!(sddl.matches(&sid).count(), 2, "{sddl}");
        assert_eq!(sddl.matches("(A;").count(), 1, "{sddl}");
        assert_eq!(sddl.matches('(').count(), 2, "{sddl}");
        assert!(sddl.contains("(ML;;NW;;;ME)"), "{sddl}");
    }

    #[tokio::test]
    async fn cli_r3_a_second_server_with_the_name_is_refused() {
        let access = Access::new(&user_sid().unwrap()).unwrap();
        let name = random_name();
        let _first = access.instance(&name, true).unwrap();
        assert!(matches!(
            access.instance(&name, true),
            Err(OpenError::Taken)
        ));
    }

    #[tokio::test]
    async fn cli_r3_every_instance_has_the_same_rights() {
        let access = Access::new(&user_sid().unwrap()).unwrap();
        let name = random_name();
        let first = access.instance(&name, true).unwrap();
        let second = access.instance(&name, false).unwrap();
        assert_eq!(descriptor(&first), descriptor(&second));
    }
}
