#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
#![allow(dead_code)]

#[path = "transfer_common/clock.rs"]
mod clock;
#[path = "transfer_common/fixture.rs"]
mod fixture;
#[path = "transfer_common/fs.rs"]
mod fs;
#[path = "transfer_common/remote.rs"]
mod remote;
#[path = "transfer_common/session.rs"]
mod session;
#[path = "transfer_common/store.rs"]
mod store;

#[allow(unused_imports)]
pub use clock::TestClock;
#[allow(unused_imports)]
pub(crate) use fixture::Fixture;
#[allow(unused_imports)]
pub use fixture::{accepted_item, drain_events, pattern, sample_identity, sample_task, view_of};
#[allow(unused_imports)]
pub use fs::{FakeFs, FsEntry, join_path};
#[allow(unused_imports)]
pub use remote::{
    FakeRemote, SourceSpec, file_entry, file_item, file_item_without_identity, folder_entry,
    folder_item, listing_identity,
};
pub use session::Identity;
pub use store::MemStore;
