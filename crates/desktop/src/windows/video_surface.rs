//! Windows-only child HWND surface for embedding libmpv below the transparent
//! WebView2 overlay in viewer windows (`R5`).

#[cfg(windows)]
mod win32 {
    use std::ffi::c_void;
    use std::sync::OnceLock;

    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::CreateSolidBrush;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging as wm;

    use crate::ipc::error::IpcError;

    const CLASS_NAME: &str = "MyPikPakMpvSurface";
    static CLASS_INIT: OnceLock<Result<(), String>> = OnceLock::new();

    fn wide(value: &str) -> Vec<u16> {
        value.encode_utf16().chain(std::iter::once(0)).collect()
    }

    unsafe extern "system" fn surface_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        // SAFETY: standard DefWindowProcW forwarding for a plain child surface.
        unsafe { wm::DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    fn register_class_once() -> Result<(), IpcError> {
        let res = CLASS_INIT.get_or_init(|| {
            let class = wide(CLASS_NAME);
            // SAFETY: null returns the current executable module handle.
            let instance = unsafe { GetModuleHandleW(std::ptr::null()) };
            // SAFETY: 0x00000000 is solid black background for the video surface.
            let brush = unsafe { CreateSolidBrush(0) };
            let wc = wm::WNDCLASSW {
                style: wm::CS_HREDRAW | wm::CS_VREDRAW,
                lpfnWndProc: Some(surface_wnd_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: instance,
                hIcon: std::ptr::null_mut(),
                hCursor: std::ptr::null_mut(),
                hbrBackground: brush,
                lpszMenuName: std::ptr::null(),
                lpszClassName: class.as_ptr(),
            };
            // SAFETY: `wc` and `class` outlive `RegisterClassW`.
            if unsafe { wm::RegisterClassW(&wc) } == 0 {
                return Err("RegisterClassW failed".to_owned());
            }
            Ok(())
        });
        match res {
            Ok(()) => Ok(()),
            Err(_) => Err(IpcError::window_failed()),
        }
    }

    /// Child HWND owned by the viewer window's UI thread and kept at `HWND_BOTTOM`
    /// so WebView2's transparent UI composites on top of libmpv's swapchain.
    pub struct VideoChildSurface {
        hwnd: u64,
    }

    impl VideoChildSurface {
        pub fn attach(parent_hwnd: u64, width: i32, height: i32) -> Result<Self, IpcError> {
            if parent_hwnd == 0 {
                return Err(IpcError::window_failed());
            }
            register_class_once()?;
            let class = wide(CLASS_NAME);
            let title = wide("MyPikPakMpvChild");
            // SAFETY: null returns the current executable module handle.
            let instance = unsafe { GetModuleHandleW(std::ptr::null()) };
            let parent_ptr = parent_hwnd as *mut c_void;
            // SAFETY: `parent_ptr` is the live Tauri viewer HWND; strings outlive call.
            let hwnd = unsafe {
                wm::CreateWindowExW(
                    0,
                    class.as_ptr(),
                    title.as_ptr(),
                    wm::WS_CHILD | wm::WS_CLIPSIBLINGS,
                    0,
                    0,
                    width.max(1),
                    height.max(1),
                    parent_ptr,
                    std::ptr::null_mut(),
                    instance,
                    std::ptr::null(),
                )
            };
            if hwnd.is_null() {
                return Err(IpcError::window_failed());
            }
            // SAFETY: `hwnd` is a newly created child window; keep it below WebView2.
            unsafe {
                wm::ShowWindow(hwnd, wm::SW_SHOW);
                wm::SetWindowPos(
                    hwnd,
                    wm::HWND_BOTTOM,
                    0,
                    0,
                    0,
                    0,
                    wm::SWP_NOMOVE | wm::SWP_NOSIZE | wm::SWP_NOACTIVATE,
                );
            }
            Ok(Self { hwnd: hwnd as u64 })
        }

        pub fn wid(&self) -> u64 {
            self.hwnd
        }

        pub fn resize(&self, width: i32, height: i32) {
            if self.hwnd == 0 {
                return;
            }
            // SAFETY: `self.hwnd` is owned by this struct until `Drop`.
            unsafe {
                wm::SetWindowPos(
                    self.hwnd as *mut c_void,
                    std::ptr::null_mut(),
                    0,
                    0,
                    width.max(1),
                    height.max(1),
                    wm::SWP_NOMOVE | wm::SWP_NOZORDER | wm::SWP_NOACTIVATE,
                );
            }
        }
    }

    impl Drop for VideoChildSurface {
        fn drop(&mut self) {
            if self.hwnd != 0 {
                // SAFETY: `self.hwnd` is uniquely owned and destroyed once.
                unsafe {
                    wm::DestroyWindow(self.hwnd as *mut c_void);
                }
                self.hwnd = 0;
            }
        }
    }
}

#[cfg(not(windows))]
mod win32 {
    use crate::ipc::error::IpcError;

    pub struct VideoChildSurface {
        hwnd: u64,
    }

    impl VideoChildSurface {
        pub fn attach(parent_hwnd: u64, _width: i32, _height: i32) -> Result<Self, IpcError> {
            Ok(Self { hwnd: parent_hwnd })
        }

        pub fn wid(&self) -> u64 {
            self.hwnd
        }

        pub fn resize(&self, _width: i32, _height: i32) {}
    }
}

pub use win32::VideoChildSurface;

#[cfg(all(test, windows))]
mod tests {
    use super::VideoChildSurface;
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging as wm;

    #[test]
    fn rejects_zero_parent_hwnd() {
        assert!(VideoChildSurface::attach(0, 640, 360).is_err());
    }

    #[test]
    fn attaches_child_hwnd_below_parent_and_resizes_and_destroys_on_drop() {
        let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
        let title: Vec<u16> = "HiddenParent\0".encode_utf16().collect();
        // SAFETY: creating a hidden off-screen parent HWND for headless child-surface verification.
        let instance = unsafe { GetModuleHandleW(std::ptr::null()) };
        let parent = unsafe {
            wm::CreateWindowExW(
                0,
                class.as_ptr(),
                title.as_ptr(),
                wm::WS_OVERLAPPED,
                -32000,
                -32000,
                800,
                600,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                instance,
                std::ptr::null(),
            )
        };
        assert!(!parent.is_null());

        let child_wid = {
            let surface = VideoChildSurface::attach(parent as u64, 800, 600)
                .expect("child mpv surface should attach to hidden parent");
            let wid = surface.wid();
            assert_ne!(wid, 0);
            assert_ne!(wid, parent as u64);
            // SAFETY: `wid` is a live child HWND created above.
            let actual_parent = unsafe { wm::GetParent(wid as HWND) };
            assert_eq!(actual_parent, parent);
            surface.resize(1280, 720);
            let mut rect = windows_sys::Win32::Foundation::RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            // SAFETY: `wid` is live.
            assert_ne!(unsafe { wm::GetWindowRect(wid as HWND, &mut rect) }, 0);
            assert_eq!(rect.right - rect.left, 1280);
            assert_eq!(rect.bottom - rect.top, 720);
            wid
        };

        // SAFETY: child HWND must have been destroyed by `Drop`.
        assert_eq!(unsafe { wm::IsWindow(child_wid as HWND) }, 0);
        // SAFETY: clean up hidden parent HWND.
        unsafe { wm::DestroyWindow(parent) };
    }
}
