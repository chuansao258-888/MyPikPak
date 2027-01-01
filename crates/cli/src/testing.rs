//! Isolated pipe fixture; no registry or desktop process is used.
use crate::connect::{Host, Target};
use mypikpak_domain::control::{
    AppFrame, AppHello, ClientFrame, ControlData, ControlOutcome, ControlReply, ControlRequest,
    PROTOCOL_VERSION,
};
use std::{
    fs::File,
    io::{Read, Write},
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::null_mut,
    sync::atomic::{AtomicUsize, Ordering},
    thread::{self, JoinHandle},
};
use windows_sys::Win32::{
    Foundation::{INVALID_HANDLE_VALUE, LocalFree},
    Security::{
        Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1},
        SECURITY_ATTRIBUTES,
    },
    Storage::FileSystem::PIPE_ACCESS_DUPLEX,
    System::Pipes::{ConnectNamedPipe, CreateNamedPipeW, PIPE_TYPE_BYTE},
};

static NEXT: AtomicUsize = AtomicUsize::new(0);
pub(crate) struct FakeHost {
    pub name: String,
    pub enabled: bool,
    pub may_launch: bool,
    pub starts: std::cell::Cell<usize>,
}
impl FakeHost {
    pub fn new() -> Self {
        Self {
            name: format!(
                r"\\.\pipe\mypikpak-test-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ),
            enabled: true,
            may_launch: false,
            starts: std::cell::Cell::new(0),
        }
    }
}
impl Host for FakeHost {
    fn switched_on(&self) -> bool {
        self.enabled
    }
    fn target(&self) -> Option<Target> {
        Some(Target {
            name: self.name.clone(),
            owner: crate::connect::user_sid()?,
        })
    }
    fn may_start(&self) -> bool {
        self.may_launch
    }
    fn start_app(&self) -> bool {
        self.starts.set(self.starts.get() + 1);
        false
    }
    fn pause(&self, _: u64) {
        std::thread::yield_now();
    }
    fn request_id(&self) -> String {
        "test-request".into()
    }
}
// reuse-ignore: a pipe for the tests of the client, which does not depend on the app
pub(crate) fn make_pipe(name: &str) -> OwnedHandle {
    let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
    // The user owns it, as in the app; an elevated process would make the group of administrators the owner.
    let user = crate::connect::user_sid().unwrap_or_default();
    let sddl: Vec<u16> = format!("O:{user}D:P(A;;GA;;;{user})")
        .encode_utf16()
        .chain([0])
        .collect();
    let mut access = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: null_mut(),
        bInheritHandle: 0,
    };
    let handle = unsafe {
        assert_ne!(
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                SDDL_REVISION_1,
                &mut access.lpSecurityDescriptor,
                null_mut(),
            ),
            0
        );
        let handle = CreateNamedPipeW(
            name.as_ptr(),
            PIPE_ACCESS_DUPLEX,
            PIPE_TYPE_BYTE,
            2,
            65536,
            65536,
            0,
            &access,
        );
        LocalFree(access.lpSecurityDescriptor.cast());
        handle
    };
    assert_ne!(handle, INVALID_HANDLE_VALUE);
    unsafe { OwnedHandle::from_raw_handle(handle) }
}
fn read(file: &mut File) -> Option<ClientFrame> {
    let mut size = [0; 4];
    file.read_exact(&mut size).ok()?;
    let mut body = vec![0; u32::from_le_bytes(size) as usize];
    file.read_exact(&mut body).ok()?;
    serde_json::from_slice(&body).ok()
}
fn send(file: &mut File, frame: &AppFrame) -> Result<(), mypikpak_domain::error::DomainError> {
    use mypikpak_domain::error::DomainError;
    let body = serde_json::to_vec(frame).map_err(|_| DomainError::InvalidInput)?;
    file.write_all(&(body.len() as u32).to_le_bytes())
        .map_err(|_| DomainError::FileFailed)?;
    file.write_all(&body).map_err(|_| DomainError::FileFailed)
}
// reuse-ignore: test pipe fixture sends existing hello frames
pub(crate) fn server(
    name: &str,
    instances: &[&str],
    protocol: u32,
    events: Vec<AppFrame>,
) -> JoinHandle<Vec<ControlRequest>> {
    let pipes: Vec<_> = instances.iter().map(|_| make_pipe(name)).collect();
    let instances: Vec<String> = instances.iter().map(|s| (*s).into()).collect();
    thread::spawn(move || {
        let mut requests = Vec::new();
        let count = pipes.len();
        for (index, (pipe, instance)) in pipes.into_iter().zip(instances).enumerate() {
            unsafe {
                ConnectNamedPipe(pipe.as_raw_handle(), std::ptr::null_mut());
            }
            let mut file = File::from(pipe);
            if read(&mut file).is_none() {
                continue;
            }
            assert!(
                send(
                    &mut file,
                    &AppFrame::Hello(AppHello {
                        protocol,
                        app_version: "test".into(),
                        instance,
                    }),
                )
                .is_ok()
            );
            if protocol != PROTOCOL_VERSION {
                continue;
            }
            if let Some(ClientFrame::Request(request)) = read(&mut file) {
                requests.push(request);
            } else {
                continue;
            }
            if index + 1 == count {
                for event in &events {
                    assert!(send(&mut file, event).is_ok());
                }
                assert!(
                    send(
                        &mut file,
                        &AppFrame::Reply(ControlReply {
                            account: None,
                            outcome: ControlOutcome::Data(ControlData::Written {
                                rows: 0,
                                dry_run: false,
                            }),
                        }),
                    )
                    .is_ok()
                );
            }
        }
        requests
    })
}
