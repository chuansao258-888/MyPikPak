//! Answers the requests of the command line with the services of `AppState`.
//! It builds no window (`cli_r4_the_control_wiring_names_no_window`).

use tauri::{AppHandle, Runtime};

/// Opens the pipe when the command line is allowed (CLI-R2). Nothing yet.
pub(super) fn start<R: Runtime>(_app: &AppHandle<R>) {}
