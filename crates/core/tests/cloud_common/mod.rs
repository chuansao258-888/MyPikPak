#![allow(dead_code)]

#[path = "../transfer_common.rs"]
mod transfer_common;

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering::Relaxed},
    },
};

use mypikpak_core::{
    capability::{AdapterKind, CapabilityService},
    cloud::{
        ARCHIVE_EXTRACT_OPERATION, ARCHIVE_LIST_OPERATION, ARCHIVE_STATUS_OPERATION,
        CLOUD_CREATE_OPERATION, CLOUD_LIST_OPERATION, CLOUD_REMOVE_OPERATION,
        CLOUD_STATUS_OPERATION, CloudCreateInput, CloudCreateLine, CloudEvent, CloudService,
        CloudSnapshot, CloudSubscription, TAR_CREATE_OPERATION, TAR_STATUS_OPERATION,
        TAR_UNPACK_OPERATION,
        ports::{
            ArchiveListRequest, ArchivePage, ArchiveRemote, CloudClearRequest, CloudClock,
            CloudCreateRequest, CloudFuture, CloudListRequest, CloudListScope, CloudPage,
            CloudReceipt, CloudRemote, CloudTaskResult, ExtractReceipt, ExtractRequest,
            ExtractStatus,
        },
    },
    ledger::{
        IssueOutcome, OperationKind, Submission, SubmissionStatus, ports::SubmissionLedgerStore,
    },
    session::LOGIN_OPERATION,
    transfers::ports::Clock,
};
use mypikpak_domain::{
    cloud::{
        ArchiveEntry, ArchiveExtractState, CloudTaskId, CloudTaskKind, CloudTaskPreview,
        CloudTaskRecord, CloudTaskState, SecretPassword, TarPackReceipt, TarPackRequest, TarStop,
        TarTaskSnapshot, TarTaskState,
    },
    error::DomainError,
    session::AccountScope,
    transfers::OperationId,
};

pub use transfer_common::TestClock;

mod clock;
mod fixture;
mod helpers;
mod ledger;
mod peer;

pub use fixture::CloudFixture;
pub use helpers::*;
pub use ledger::MemoryLedger;
pub use peer::CloudPeer;
