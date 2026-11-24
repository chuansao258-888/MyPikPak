pub use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, Mutex},
};

pub use mypikpak_core::{
    capability::{AdapterKind, CapabilityService},
    drive::{
        DriveFuture, DriveRemote, DriveService, GET_OPERATION, LIST_OPERATION, ReconcileOutcome,
    },
    session::{
        AuthLaunchTicket, AuthRemote, CredentialStore, LOGIN_OPERATION, LogoutInput, PortResult,
        SessionService, StoredCredential,
    },
    trash::{
        EmptyResult, TRASH_EMPTY_OPERATION, TRASH_LIST_OPERATION, TRASH_PURGE_OPERATION,
        TRASH_REMOVE_OPERATION, TRASH_RESTORE_OPERATION, TokenSource, TrashFuture, TrashRemote,
        TrashService,
    },
};
pub use mypikpak_domain::{
    drive::{
        BatchItemResult, DriveAncestor, DriveEntry, DriveEntryDetail, DrivePage, EntryCategory,
        EntryId, EntryKind, MutationOutcome, MutationReceiptId,
    },
    error::DomainError::{self, *},
    session::{AccountScope, AttemptId},
    trash::{
        ConfirmationScope, ConfirmationTicket, EmptyOutcome, RestoreOutcome, TrashEntry,
        TrashListQuery, TrashPage,
    },
};

mod fixture;
mod helpers;
mod spy;

pub use fixture::Fixture;
pub use helpers::*;
pub use spy::{DriveSpy, Identity, TrashSpy};
