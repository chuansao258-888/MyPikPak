//! Is there an NVIDIA card, and how much of its memory is free. NVML comes with
//! the NVIDIA driver; it is loaded from System32 only.

use mypikpak_core::playback::subtitle_ai::Card;
use std::ffi::c_void;
use windows_sys::{
    Win32::{
        Foundation::FreeLibrary,
        System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
    },
    core::PCSTR,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VideoMemory {
    pub total_bytes: u64,
    pub free_bytes: u64,
    pub used_bytes: u64,
}

/// The parts a computer needs follow from whether NVML sees a card.
pub fn card_of(nvidia: Option<VideoMemory>) -> Card {
    if nvidia.is_some() {
        Card::Nvidia
    } else {
        Card::Others
    }
}

/// Whether free video memory holds both engines and the player margin (SAI-R9).
/// Unknown video memory returns `false` so only one engine stays loaded.
pub fn engines_fit(nvidia: Option<VideoMemory>, required_bytes: u64) -> bool {
    nvidia.is_some_and(|memory| memory.free_bytes >= required_bytes)
}

type Simple = unsafe extern "C" fn() -> i32;
type ByIndex = unsafe extern "C" fn(u32, *mut *mut c_void) -> i32;
type MemoryOf = unsafe extern "C" fn(*mut c_void, *mut NvmlMemory) -> i32;

/// `nvmlMemory_t`, in its order.
#[repr(C)]
#[derive(Default)]
struct NvmlMemory {
    total: u64,
    free: u64,
    used: u64,
}

/// How often the card was asked. Tests of the page state read this.
#[cfg(test)]
pub static NVIDIA_PROBES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// The memory of the first NVIDIA card, `None` without one. It talks to the
/// driver: not for the thread of a window.
// reuse-ignore: NVML queries video memory; the other loader loads mpv.
pub fn nvidia_memory() -> Option<VideoMemory> {
    #[cfg(test)]
    NVIDIA_PROBES.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let name: Vec<u16> = "nvml.dll\0".encode_utf16().collect();
    // SAFETY: a terminated name, searched in System32 only.
    let library = unsafe {
        LoadLibraryExW(
            name.as_ptr(),
            std::ptr::null_mut(),
            LOAD_LIBRARY_SEARCH_SYSTEM32,
        )
    };
    if library.is_null() {
        return None;
    }
    let symbol = |name: &'static [u8]| {
        let name: PCSTR = name.as_ptr();
        // SAFETY: a loaded library and a terminated name.
        unsafe { GetProcAddress(library, name) }
    };
    let memory = (|| {
        // SAFETY: each symbol has the signature of the NVML header.
        unsafe {
            let init: Simple = std::mem::transmute(symbol(b"nvmlInit_v2\0")?);
            let shutdown: Simple = std::mem::transmute(symbol(b"nvmlShutdown\0")?);
            let by_index: ByIndex =
                std::mem::transmute(symbol(b"nvmlDeviceGetHandleByIndex_v2\0")?);
            let memory_of: MemoryOf = std::mem::transmute(symbol(b"nvmlDeviceGetMemoryInfo\0")?);
            if init() != 0 {
                return None;
            }
            let mut device = std::ptr::null_mut();
            let mut read = NvmlMemory::default();
            let found = by_index(0, &mut device) == 0 && memory_of(device, &mut read) == 0;
            shutdown();
            found.then_some(VideoMemory {
                total_bytes: read.total,
                free_bytes: read.free,
                used_bytes: read.used,
            })
        }
    })();
    // SAFETY: loaded above and not used after this.
    unsafe { FreeLibrary(library) };
    memory
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_card_follows_from_what_nvml_sees() {
        assert_eq!(card_of(None), Card::Others);
        assert_eq!(card_of(Some(VideoMemory::default())), Card::Nvidia);
    }
}
