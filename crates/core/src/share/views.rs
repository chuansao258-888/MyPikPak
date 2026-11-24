//! Operation names and public inputs/outputs of the share module.

use std::sync::Arc;

pub const SHARE_CREATE_OPERATION: &str = "share.create";
pub const SHARE_LIST_OPERATION: &str = "share.list";
pub const SHARE_GET_OPERATION: &str = "share.get";
pub const SHARE_UPDATE_OPERATION: &str = "share.update";
pub const SHARE_REVOKE_OPERATION: &str = "share.revoke";
pub const SHARE_RESOLVE_OPERATION: &str = "share.resolve";
pub const SHARE_SAVE_OPERATION: &str = "share.save";
pub const SHARE_OPERATIONS: [&str; 7] = [
    SHARE_CREATE_OPERATION,
    SHARE_LIST_OPERATION,
    SHARE_GET_OPERATION,
    SHARE_UPDATE_OPERATION,
    SHARE_REVOKE_OPERATION,
    SHARE_RESOLVE_OPERATION,
    SHARE_SAVE_OPERATION,
];
pub const SHARE_BATCH_MAX: usize = 128;

pub(in crate::share) const OBSERVATION_MAX_PAGES: usize = 4097;

pub type TokenSource = Arc<dyn Fn() -> Option<String> + Send + Sync>;
