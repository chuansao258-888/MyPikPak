#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use mypikpak_domain::drive::EntryKind;
use mypikpak_provider_pikpak::wire::{FileWire, decode_entry};

fn entry(value: serde_json::Value) -> mypikpak_domain::drive::DriveEntry {
    let file: FileWire = serde_json::from_value(value).unwrap();
    decode_entry(&file).unwrap()
}

#[test]
fn dup_01_wire_hash_decoding() {
    let gcid = entry(serde_json::json!({
        "id":"a", "kind":"drive#file", "size":"5", "hash":"fallback",
        "params":{"gcid":"  preferred "}
    }));
    assert_eq!(gcid.content_hash.as_deref(), Some("preferred"));

    let fallback = entry(serde_json::json!({
        "id":"b", "kind":"drive#file", "hash":"top-hash"
    }));
    assert_eq!(fallback.content_hash.as_deref(), Some("top-hash"));

    let empty = entry(serde_json::json!({
        "id":"c", "kind":"drive#file", "hash":" ", "params":{"gcid":""}
    }));
    assert_eq!(empty.content_hash, None);

    let folder = entry(serde_json::json!({
        "id":"d", "kind":"drive#folder", "hash":"folder-hash"
    }));
    assert_eq!(folder.kind, EntryKind::Folder);
    assert_eq!(folder.content_hash, None);
}
