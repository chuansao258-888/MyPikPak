//! Area modules for control commands. Each area exposes its narrow context
//! trait, its `AppState` adapter and `pub async fn run(...)`.

pub mod cloud;
pub mod collections;
pub(super) mod common;
pub mod drive;
pub mod extras;
pub mod find;
pub mod library;
pub mod organize;
pub mod scrape;
pub mod shares;
pub mod subtitle;
pub mod transfers;
pub mod trash;
pub mod upload;
pub mod wait;

pub use cloud::{AppCloud, CloudContext};
pub use collections::{AppCollections, CollectionsContext};
pub use drive::{AppDrive, DriveContext};
pub use extras::{AppExtras, ExtrasContext};
pub use find::{AppFind, FindContext};
pub use library::{AppLibrary, LibraryContext};
pub use organize::{AppOrganize, OrganizeContext};
pub use scrape::{AppScrape, ScrapeContext};
pub use shares::{AppShares, SharesContext};
pub use subtitle::{AppSubtitle, SubtitleContext};
pub use transfers::{AppTransfers, TransfersContext};
pub use trash::{AppTrash, TrashContext};
pub use upload::{AppUpload, UploadContext};
