//! Session lifecycle: login, credential restore, refresh and logout.

mod login;
mod login_methods;
mod logout;
mod ports;
mod service;
mod state;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
#[cfg(test)]
mod tests;
mod views;

pub use ports::{
    AuthLaunchTicket, AuthRemote, CredentialStore, DeviceLoginPoll, DeviceLoginTicket, PortFuture,
    PortResult, StoredCredential, VerifiedAccountTokens,
};
pub use service::SessionService;

#[cfg(test)]
use std::sync::{Arc, Mutex};

#[cfg(test)]
use crate::capability::CapabilityService;

#[cfg(test)]
use mypikpak_domain::session::{AccountScope, SessionPhase};
pub use state::{
    LoginEvent, LoginStep, LogoutFailure, Projection, SessionEvent, SignedOutReason, StartedLogin,
};
pub use views::{LogoutInput, SessionSubscription};

#[cfg(test)]
use crate::session::views::CleanupMode;

pub const LOGIN_OPERATION: &str = "auth.session.login";
const CREDENTIAL_SLOT: &str = "MyPikPak.Rust.v1";
