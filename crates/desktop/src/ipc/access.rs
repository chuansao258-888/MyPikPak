use mypikpak_domain::error::DomainError;

use super::error::IpcError;

/// Denials log the calling command's source location (WIN-1c: a Rust-side
/// window rejection otherwise reaches the UI log as an unattributable `op=-`).
#[track_caller]
pub fn require_window(label: &str, allowed: &[&str]) -> Result<(), IpcError> {
    if allowed.contains(&label) {
        Ok(())
    } else {
        let caller = std::panic::Location::caller();
        crate::wiring::log_event(
            crate::wiring::DiagLogLevel::Warn,
            "acl",
            &crate::wiring::DiagEvent {
                op: "legacy",
                code: "-",
                elapsed_ms: None,
                fields: &[(
                    "msg",
                    &format!(
                        "window_denied window={label} at={}:{}",
                        caller.file(),
                        caller.line()
                    ),
                )],
            },
        );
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

/// CLD-POP-4 (R-CLD4): the popup window label family `clip-popup-<n>` and the
/// summary window `clip-popup-summary`. Only the popup's own narrow command set
/// checks this; the workspace commands stay closed to it.
pub fn is_clip_popup_label(label: &str) -> bool {
    let Some(suffix) = label.strip_prefix("clip-popup-") else {
        return false;
    };
    !suffix.is_empty()
        && suffix.split('-').all(|segment| {
            !segment.is_empty()
                && segment
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
        })
}

pub fn require_clip_popup_window(label: &str) -> Result<(), IpcError> {
    if is_clip_popup_label(label) {
        Ok(())
    } else {
        Err(DomainError::PermissionDenied.into())
    }
}

/// Only the commands a popup may use (`cloud_create_tasks`,
/// `drive_list_folders`, `cloud_link_preview`) accept the popup family
/// alongside the workspace.
pub fn require_workspace_or_clip_popup(label: &str) -> Result<(), IpcError> {
    if label == "workspace" || is_clip_popup_label(label) {
        Ok(())
    } else {
        Err(DomainError::PermissionDenied.into())
    }
}

#[track_caller]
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
