use crate::playback::PlaybackFixture;
use mypikpak_core::{
    capability::{AdapterKind, CapabilityService},
    playback::STREAM_RESOLVE_OPERATION,
};
use mypikpak_domain::{
    capability::{CapabilityFamily, EvidenceLevel, Module, Status, Surface},
    playback::{HistoryClearToken, MediaCategory, StreamGrant},
};

// The compile-time "never serializable" assertion lives with the types
// themselves (domain::playback::tests::stream_grants_are_never_serializable),
// so the fake crate needs no serde dependency (M8A-42).

#[test]
fn stream_grants_are_never_serializable_or_debug_printed() {
    // M8A-03 runtime half: Debug stays redacted for both privileged handles.
    let grant = StreamGrant::new("signed-secret-link".into());
    let shown = format!("{grant:?}");
    assert!(
        !shown.contains("signed-secret-link"),
        "Debug leaked: {shown}"
    );
    assert!(shown.contains("[REDACTED]"));
    let token = HistoryClearToken::new("abcdef".into());
    assert!(!format!("{token:?}").contains("abcdef"));
    // The handles carry no serde/specta shape: they cannot enter a DTO because
    // the domain crate asserts they never serialize (compile-time, same name).
}

#[test]
fn fixtures_load_and_are_synthetic() {
    let fixture = PlaybackFixture::default();
    assert_eq!(fixture.entries.len(), 5);
    assert!(
        fixture
            .entries
            .iter()
            .all(|item| item.entry_id.0.starts_with("demo-") && !item.entry_name.is_empty())
    );
    assert_eq!(
        fixture
            .entries
            .iter()
            .filter(|item| item.category == MediaCategory::Image)
            .count(),
        2
    );
    assert_eq!(
        fixture
            .entries
            .iter()
            .filter(|item| item.category == MediaCategory::Video)
            .count(),
        2
    );
    // All fixture entries hang off the account root; no real ids or paths.
    assert!(fixture.entries.iter().all(|item| item.parent_id.is_none()));
}

#[test]
fn catalog_registers_media_operations_with_resolve_confirmed() {
    // Parsed through the accepted CapabilityService surface (no JSON crate here).
    let service = CapabilityService::new(
        include_str!("../../../../../specs/providers/pikpak/catalog.json"),
        &[(STREAM_RESOLVE_OPERATION, AdapterKind::Real)],
    )
    .expect("capability service parses the catalog");
    let mut seen = Vec::new();
    for (operation, enabled) in service.snapshot() {
        let id = operation.operation_id.0.as_str();
        if !id.starts_with("media.") {
            continue;
        }
        assert_eq!(operation.capability_family, CapabilityFamily::Media, "{id}");
        // P02 phase 3: `media.stream.resolve` is live-verified (medias[] decoded
        // + a real grant issued); `refresh` and `subtitle.fetch` are not yet.
        let confirmed = id == "media.stream.resolve";
        assert_eq!(
            operation.surface,
            if confirmed {
                Surface::Http
            } else {
                Surface::Undecided
            },
            "{id}"
        );
        assert_eq!(
            operation.evidence_level,
            if confirmed {
                EvidenceLevel::LiveReproduced
            } else {
                // MED-01/03 desktop capture wave: shapes observed live; the
                // real adapter/wiring lands with the media completion batch.
                EvidenceLevel::LiveObserved
            },
            "{id}"
        );
        assert_eq!(
            operation.status,
            if confirmed {
                Status::Confirmed
            } else {
                Status::NotRun
            },
            "{id}"
        );
        assert_eq!(operation.implemented_in_module, Module::M8, "{id}");
        seen.push((id.to_owned(), enabled));
    }
    seen.sort();
    assert_eq!(
        seen,
        vec![
            ("media.stream.refresh".to_owned(), false),
            ("media.stream.resolve".to_owned(), true),
            ("media.subtitle.fetch".to_owned(), false),
        ],
        "the three media operations are registered; only resolve is wired and confirmed"
    );
}
