pub use std::{collections::VecDeque, sync::Arc, time::Duration};

pub use mypikpak_core::session::CredentialStore;
pub use mypikpak_desktop::{
    commands::capability::read_snapshot,
    ipc::{access, export},
    platform::credentials::{FakeCredentialStore, StoreStep},
    wiring::{self, AppState},
};
pub use mypikpak_domain::error::DomainError;
pub use mypikpak_provider_fake::auth::{Account, AuthStep, FakeAuth};
pub use serde_json::{Value, json};
pub use tauri::{
    Manager, WebviewWindowBuilder,
    ipc::{CallbackFn, InvokeResponse},
    test::{INVOKE_KEY, MockRuntime, mock_builder},
    webview::InvokeRequest,
};
pub use tokio::sync::{mpsc, oneshot};

mod app;
mod cloud;
mod drive;
mod frames;
mod transfers;

pub use app::*;
pub use cloud::*;
pub use drive::*;
pub use frames::*;
pub use transfers::*;

pub type Window = tauri::WebviewWindow<MockRuntime>;
