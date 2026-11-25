use super::*;

pub trait Revealer: Send + Sync {
    fn reveal(&self, path: &Path) -> Result<RevealOutcome, DomainError>;
}

pub struct ShellRevealer;

impl Revealer for ShellRevealer {
    fn reveal(&self, path: &Path) -> Result<RevealOutcome, DomainError> {
        // spawn_blocking threads have no COM apartment; the shell call needs STA.
        let initialized =
            unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) };
        let pidl = unsafe { ILCreateFromPathW(wide(&path.to_string_lossy()).as_ptr()) };
        let outcome = if pidl.is_null() {
            Ok(RevealOutcome::MissingOrReplaced)
        } else {
            let status = unsafe { SHOpenFolderAndSelectItems(pidl, 0, std::ptr::null(), 0) };
            unsafe { ILFree(pidl) };
            if status >= 0 {
                Ok(RevealOutcome::Revealed)
            } else {
                Err(DomainError::FileFailed)
            }
        };
        // S_OK/S_FALSE both require a balancing CoUninitialize; RPC_E_CHANGED_MODE does not.
        if initialized >= 0 {
            unsafe { CoUninitialize() };
        }
        outcome
    }
}
