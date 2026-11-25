use mypikpak_domain::error::DomainError;

use super::error::IpcError;

pub fn require_window(label: &str, allowed: &[&str]) -> Result<(), IpcError> {
    if allowed.contains(&label) {
        Ok(())
    } else {
        Err(DomainError::PermissionDenied.into())
    }
}

pub fn is_valid_viewer_label(label: &str) -> bool {
    if label == "viewer" {
        return true;
    }
    let Some(suffix) = label.strip_prefix("viewer-") else {
        return false;
    };
    !suffix.is_empty()
        && suffix.split('-').all(|seg| {
            !seg.is_empty()
                && seg
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        })
}

pub fn require_viewer_window(label: &str) -> Result<(), IpcError> {
    if is_valid_viewer_label(label) {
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
