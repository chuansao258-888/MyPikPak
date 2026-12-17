#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use mypikpak_provider_pikpak::wire::{decode_task, error::parse};

#[test]
fn no_secret_or_link_in_debug_or_errors() {
    // PV-12: wire objects never keep signed links or tokens, and Debug output
    // redacts the free-text fields it does keep.
    let task = decode_task(&serde_json::json!({
        "id": "task-1",
        "type": "offline",
        "phase": "PHASE_TYPE_ERROR",
        "progress": 55,
        "file_id": "f-9",
        "message": "failed fetching https://cdn.example/presigned?token=abc123linksecret",
        "params": {"url": "https://cdn.example/private.bin", "global_file_token": "tok-secret"}
    }))
    .unwrap();
    let debug = format!("{task:?}");
    assert!(debug.contains("task-1") && debug.contains("Error"));
    assert!(!debug.contains("abc123linksecret"));
    assert!(!debug.contains("presigned"));
    assert!(!debug.contains("global_file_token"));

    let wire_error = parse(
        400,
        &serde_json::json!({"error":"invalid_argument","error_details":[{"detail":"token=detailsecret42"}]}),
    );
    let error_debug = format!("{wire_error:?}");
    assert!(!error_debug.contains("detailsecret42"));
    assert!(error_debug.contains("invalid_argument"));
}
