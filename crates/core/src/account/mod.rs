pub mod ports;
pub mod service;

pub use ports::{AccountFuture, AccountRemote, RemoteAccountSummary};
pub use service::{AccountService, mask_email, mask_phone};

pub const SUMMARY_OPERATION: &str = "account.summary.get";
