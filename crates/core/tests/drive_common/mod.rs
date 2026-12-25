#![allow(dead_code)]
#![allow(unused_imports)]

pub use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, Mutex},
};

pub use mypikpak_core::{
    capability::{AdapterKind, CapabilityService},
    drive::{
        COPY_OPERATION, CREATE_FOLDER_OPERATION, DriveFuture, DriveRemote, DriveService,
        GET_OPERATION, LIST_OPERATION, MOVE_OPERATION, RENAME_OPERATION, ReconcileOutcome,
        STAR_OPERATION,
    },
    session::{
        AuthLaunchTicket, AuthRemote, CredentialStore, LOGIN_OPERATION, LogoutInput, PortResult,
        SessionService, StoredCredential,
    },
};
pub use mypikpak_domain::{
    drive::{
        BatchItemResult, DriveAncestor, DriveEntry, DriveEntryDetail, DriveEntryHead, DrivePage,
        EntryCategory, EntryId, EntryKind, FolderCreateOutcome, MutationOutcome, MutationReceiptId,
        RenameOutcome,
    },
    error::DomainError::{self, *},
    session::{AccountScope, AttemptId},
};
pub use tokio::sync::oneshot;

mod fixture;
mod helpers;
mod spy;

pub use fixture::Fixture;
pub use helpers::*;
pub use spy::{Identity, Spy};
