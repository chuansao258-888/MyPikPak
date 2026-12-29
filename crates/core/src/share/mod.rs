//! Share creation, management and external-share saving orchestration.

mod create;
mod external;
mod manage;
mod observe;
mod placement;
mod ports;
mod resolve;
mod service;
mod state;
mod views;

pub use placement::SAVED_SHARES_FOLDER;
pub use ports::{ShareClock, ShareFuture, ShareRemote};
pub use service::ShareService;
pub use state::{LandedFolder, ResolvedShare, SavedShare};
pub use views::{
    SHARE_BATCH_MAX, SHARE_BROWSE_OPERATION, SHARE_CREATE_OPERATION, SHARE_FILE_OPERATION,
    SHARE_GET_OPERATION, SHARE_LIST_OPERATION, SHARE_OPERATIONS, SHARE_RESOLVE_OPERATION,
    SHARE_REVOKE_OPERATION, SHARE_SAVE_MAX, SHARE_SAVE_OPERATION, SHARE_UPDATE_OPERATION,
    TokenSource,
};
