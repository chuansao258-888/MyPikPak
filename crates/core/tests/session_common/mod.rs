pub use std::{
    collections::{HashMap, VecDeque},
    future::{Future, poll_fn},
    pin::Pin,
    sync::{Arc, Mutex},
    task::Poll,
};

pub use mypikpak_core::{
    capability::{AdapterKind, CapabilityService},
    session::{
        AuthLaunchTicket, AuthRemote, CredentialStore, DeviceLoginPoll, DeviceLoginTicket,
        LOGIN_OPERATION, LoginEvent, LoginStep, LogoutInput, PortResult, SessionService,
        StartedLogin, StoredCredential,
    },
};
pub use mypikpak_domain::{
    error::DomainError::{self, *},
    session::{AccountScope, AttemptId, LoginAttemptOutcome, SessionPhase::*},
};
pub use tokio::{sync::oneshot, task::JoinHandle};

pub const CATALOG: &str = include_str!("../../../../specs/providers/pikpak/catalog.json");

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Step {
    Load,
    Save,
    Clear,
    ReadMarker,
    WriteMarker,
    RemoveMarker,
    Launch,
    Browser,
    Verify,
    Refresh,
    Password,
    PhoneSend,
    PhoneCode,
    DeviceBegin,
    DevicePoll,
}

mod fixture;
mod helpers;

pub use fixture::{Fixture, Pause, credential};
pub use helpers::*;
