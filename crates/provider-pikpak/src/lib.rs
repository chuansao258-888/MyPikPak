#![cfg_attr(
    test,
    allow(
        clippy::disallowed_methods,
        clippy::disallowed_macros,
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic
    )
)]
#![doc = "PikPak HTTP provider: transport planes, wire decoding and operations."]
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unreachable,
        clippy::todo,
        clippy::unimplemented
    )
)]
#![doc = "Provider layer: PikPak transport, wire types and operations."]

pub mod api_diag;
pub mod auth;
pub mod diag;
pub mod http_port;
pub mod identity;
pub mod ops;
pub mod platform;
pub mod proxy_probe;
pub mod redact;
pub mod signing;
pub mod thumb_diag;
pub mod transport;
pub mod wire;

pub use ops::archive::PikPakArchive;
pub use ops::cloud::{PikPakCloud, TASK_ACTIVE_PAGE_LIMIT, TASK_PAGE_LIMIT};
pub use ops::download::PikPakDownload;
pub use ops::media_content::PikPakMediaContent;
pub use ops::share::{GET_SHARE_PAGE_CAP, LocalOffset};
pub use ops::share_external::RESOLVE_PAGE_CAP;
pub use ops::upload::PikPakUpload;
pub use ops::upload::stats as upload_diag;
pub use ops::upload_session::{UPLOAD_PARTS_MAX, WHOLE_UPLOAD_MAX_BYTES, upload_plan};
pub use ops::{Client, PikPakDrive, TaskOutcome, WRITE_BATCH_IDS_MAX};
pub use ops::{GRANT_MAP_CAP, PikPakAccount, PikPakPlayback, SharedFiles};
pub use transport::content_http::HttpContentTransport;
pub use transport::http::HttpApiTransport;
pub use transport::oss::{OssHttpPort, OssObjectStorage};
pub use transport::oss_http::ReqwestOssHttpPort;
pub use transport::unavailable::UnavailableObjectStorage;
pub use transport::{
    ApiHost, ApiRequest, ApiResponse, ApiTransport, ContentBody, ContentBodyFuture, ContentFuture,
    ContentResponse, ContentTransport, HandleSource, ObjectCredentials, ObjectError, ObjectFuture,
    ObjectPart, ObjectStorage, SecretText, Sleeper, TokioSleeper, TransportError,
};
