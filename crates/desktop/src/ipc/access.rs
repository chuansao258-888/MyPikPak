use mypikpak_domain::error::DomainError;

use super::error::IpcError;

pub fn require_window(label: &str, allowed: &[&str]) -> Result<(), IpcError> {
    if allowed.contains(&label) {
        Ok(())
    } else {
        Err(DomainError::PermissionDenied.into())
    }
}

pub fn session_window(label: &str, login_only: bool) -> Result<(), IpcError> {
    require_window(
        label,
        if login_only {
            &["login"]
        } else {
            &["login", "workspace"]
        },
    )
}
