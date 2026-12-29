//! Operation names and public inputs/outputs of the share module.

use std::sync::Arc;

pub const SHARE_CREATE_OPERATION: &str = "share.create";
pub const SHARE_LIST_OPERATION: &str = "share.list";
pub const SHARE_GET_OPERATION: &str = "share.get";
pub const SHARE_UPDATE_OPERATION: &str = "share.update";
pub const SHARE_REVOKE_OPERATION: &str = "share.revoke";
pub const SHARE_RESOLVE_OPERATION: &str = "share.resolve";
pub const SHARE_SAVE_OPERATION: &str = "share.save";
pub const SHARE_BROWSE_OPERATION: &str = "share.browse";
pub const SHARE_FILE_OPERATION: &str = "share.file";
pub const SHARE_OPERATIONS: [&str; 9] = [
    SHARE_CREATE_OPERATION,
    SHARE_LIST_OPERATION,
    SHARE_GET_OPERATION,
    SHARE_UPDATE_OPERATION,
    SHARE_REVOKE_OPERATION,
    SHARE_RESOLVE_OPERATION,
    SHARE_SAVE_OPERATION,
    SHARE_BROWSE_OPERATION,
    SHARE_FILE_OPERATION,
];
pub use crate::limits::{SHARE_BATCH_MAX, SHARE_SAVE_MAX};

pub(in crate::share) use crate::limits::OBSERVATION_MAX_PAGES;

pub type TokenSource = Arc<dyn Fn() -> Option<String> + Send + Sync>;
