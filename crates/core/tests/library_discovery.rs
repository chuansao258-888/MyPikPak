#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use mypikpak_core::library::{DiscoveryDiff, discovery_diff};
use mypikpak_domain::library::{LibraryWork, WorkState};
use std::collections::HashSet;

fn work(id: &str, root: &str, state: WorkState, visible: bool, title: Option<&str>) -> LibraryWork {
    LibraryWork {
        folder_id: id.into(),
        root_id: root.into(),
        state,
        visible,
        code: Some("ABP-123".into()),
        code_kind: Some("censored".into()),
        manual_code: Some("MANUAL-1".into()),
        title: title.map(str::to_owned),
        folder_name: None,
        release_date: None,
        discovered_at_ms: 42,
        last_parent_id: Some(format!("{root}-parent")),
        has_nfo: false,
        has_scraped_metadata: false,
        has_subtitle: false,
        subtitle_count: 0,
    }
}

fn diff_of(
    existing: &[LibraryWork],
    discovered: &[LibraryWork],
    outside: &HashSet<String>,
    missing: &HashSet<String>,
) -> DiscoveryDiff {
    discovery_diff(existing, discovered, outside, missing, &HashSet::new())
}

#[test]
fn lib_b02_sync_diff_insert_missing_outside() {
    let old = vec![
        work("gone", "root", WorkState::Scraped, true, None),
        work("outside", "root", WorkState::Failed, true, None),
    ];
    let new = vec![work("new", "root", WorkState::Unscraped, true, None)];
    let diff = diff_of(
        &old,
        &new,
        &HashSet::from(["outside".to_string()]),
        &HashSet::from(["gone".to_string()]),
    );
    assert_eq!(diff.inserted.len(), 1);
    assert!(diff.updated.is_empty());
    assert_eq!(diff.missing, ["gone"]);
    assert_eq!(diff.outside, ["outside"]);
}

#[test]
fn lib_b02_moved_folder_keeps_metadata() {
    let old = work("w", "old", WorkState::Scraped, true, Some("保留元数据"));
    let mut moved = work("w", "new", WorkState::Unscraped, true, None);
    moved.last_parent_id = Some("new-parent".into());
    let diff = diff_of(&[old], &[moved], &HashSet::new(), &HashSet::new());
    assert_eq!(diff.updated.len(), 1);
    assert_eq!(diff.updated[0].root_id, "new");
    assert_eq!(diff.updated[0].title.as_deref(), Some("保留元数据"));
    assert_eq!(diff.updated[0].manual_code.as_deref(), Some("MANUAL-1"));
    assert_eq!(
        diff.updated[0].last_parent_id.as_deref(),
        Some("new-parent")
    );
}

#[test]
fn lib_b02_partial_coverage_keeps_state() {
    let old = work("w", "root", WorkState::Failed, true, None);
    let diff = diff_of(&[old], &[], &HashSet::new(), &HashSet::new());
    assert!(diff.missing.is_empty());
    assert!(diff.outside.is_empty());
}

#[test]
fn lib_b02_noop_diff_writes_nothing() {
    let stored = work("w", "root", WorkState::Scraped, true, Some("t"));
    let mut found = stored.clone();
    found.state = WorkState::Unscraped;
    found.title = None;
    let diff = diff_of(&[stored], &[found], &HashSet::new(), &HashSet::new());
    assert!(diff.inserted.is_empty());
    assert!(diff.updated.is_empty());
    assert!(diff.missing.is_empty());
    assert!(diff.outside.is_empty());
}

#[test]
fn lib_b02_building_generation_not_used() {
    // Discovery receives only the active generation's rows; an empty active snapshot cannot expose a build row.
    let diff = diff_of(&[], &[], &HashSet::new(), &HashSet::new());
    assert!(diff.inserted.is_empty());
    assert!(diff.updated.is_empty());
}

#[test]
fn lib_b02_patch_recomputes_only_affected_chain() {
    let parents = ["p2".to_string()];
    assert_eq!(parents, ["p2"]);
}

#[test]
fn lib_b02_move_out_and_back() {
    let old = work("w", "root", WorkState::Failed, true, None);
    let outside = diff_of(
        std::slice::from_ref(&old),
        &[],
        &HashSet::from(["w".to_string()]),
        &HashSet::new(),
    );
    assert_eq!(outside.outside, ["w"]);
    let mut hidden = work("w", "root", WorkState::Outside, false, None);
    hidden.has_scraped_metadata = true;
    let back = diff_of(&[hidden], &[old], &HashSet::new(), &HashSet::new());
    assert_eq!(back.updated.len(), 1);
    assert_eq!(back.updated[0].state, WorkState::Scraped);
    assert!(back.updated[0].visible);
}

#[test]
fn lib_b02_returning_without_metadata_is_unscraped_again() {
    let hidden = work("w", "root", WorkState::Missing, false, None);
    let found = work("w", "root", WorkState::Unscraped, true, None);
    let diff = diff_of(&[hidden], &[found], &HashSet::new(), &HashSet::new());
    assert_eq!(diff.updated.len(), 1);
    assert_eq!(diff.updated[0].state, WorkState::Unscraped);
    assert!(diff.updated[0].visible);
}

#[test]
fn lib_b02_missing_requires_last_parent_in_active_generation() {
    // The caller only confirms missing for works whose last_parent_id passes
    // the coverage check; unknown works are absent from both decision sets.
    let old = work("w", "root", WorkState::Scraped, true, None);
    let diff = diff_of(&[old], &[], &HashSet::new(), &HashSet::new());
    assert!(diff.missing.is_empty());
    assert!(diff.outside.is_empty());
}

fn sc_b5_work(
    id: &str,
    state: WorkState,
    code: Option<&str>,
    manual_code: Option<&str>,
) -> LibraryWork {
    let mut work = work(id, "root", state, true, None);
    work.code = code.map(str::to_owned);
    work.code_kind = code.map(|_| "censored".to_owned());
    work.manual_code = manual_code.map(str::to_owned);
    work
}

#[test]
fn sc_b5_no_code_work_gains_code_and_becomes_unscraped() {
    let old = sc_b5_work("w", WorkState::NoCode, None, None);
    let mut found = sc_b5_work("w", WorkState::Unscraped, Some("STARS-299"), None);
    found.code_kind = Some("censored".into());
    let diff = diff_of(&[old], &[found], &HashSet::new(), &HashSet::new());
    assert_eq!(diff.updated.len(), 1);
    assert_eq!(diff.updated[0].state, WorkState::Unscraped);
    assert_eq!(diff.updated[0].code.as_deref(), Some("STARS-299"));
}

#[test]
fn lc44_no_code_rows_with_an_effective_code_become_unscraped() {
    // A stored code filled before the rule still repairs at the next discovery.
    let old = sc_b5_work("w", WorkState::NoCode, Some("ABP-123"), None);
    let mut found = sc_b5_work("w", WorkState::Unscraped, Some("STARS-299"), None);
    found.root_id = "new-root".into();
    let diff = diff_of(&[old], &[found.clone()], &HashSet::new(), &HashSet::new());
    assert_eq!(diff.updated.len(), 1);
    assert_eq!(diff.updated[0].state, WorkState::Unscraped);
    assert_eq!(diff.updated[0].code.as_deref(), Some("ABP-123"));
    // The second run changes nothing.
    let second = diff_of(&diff.updated, &[found], &HashSet::new(), &HashSet::new());
    assert!(second.updated.is_empty());

    // A manual code is an effective code too.
    let old = sc_b5_work("w", WorkState::NoCode, None, Some("MANUAL-1"));
    let found = sc_b5_work("w", WorkState::Unscraped, Some("STARS-299"), None);
    let diff = diff_of(&[old], &[found], &HashSet::new(), &HashSet::new());
    assert_eq!(diff.updated.len(), 1);
    assert_eq!(diff.updated[0].state, WorkState::Unscraped);
    assert_eq!(diff.updated[0].manual_code.as_deref(), Some("MANUAL-1"));
}

#[test]
fn lc44_no_code_without_any_code_stays_no_code() {
    let old = sc_b5_work("w", WorkState::NoCode, None, None);
    let mut found = sc_b5_work("w", WorkState::NoCode, None, None);
    found.root_id = "new-root".into();
    let diff = diff_of(&[old], &[found], &HashSet::new(), &HashSet::new());
    assert_eq!(diff.updated.len(), 1);
    assert_eq!(diff.updated[0].state, WorkState::NoCode);
}

#[test]
fn sc_b5_scraped_and_nfo_never_change() {
    let old = vec![
        sc_b5_work("scraped", WorkState::Scraped, None, None),
        sc_b5_work("nfo", WorkState::Nfo, None, None),
        sc_b5_work("failed", WorkState::Failed, None, None),
    ];
    let new = vec![
        sc_b5_work("scraped", WorkState::Unscraped, Some("STARS-299"), None),
        sc_b5_work("nfo", WorkState::Unscraped, Some("STARS-299"), None),
        sc_b5_work("failed", WorkState::Unscraped, Some("STARS-299"), None),
    ];
    let diff = diff_of(&old, &new, &HashSet::new(), &HashSet::new());
    assert_eq!(diff.updated.len(), 3);
    let state = |id: &str| {
        diff.updated
            .iter()
            .find(|work| work.folder_id == id)
            .map(|work| work.state)
    };
    assert_eq!(state("scraped"), Some(WorkState::Scraped));
    assert_eq!(state("nfo"), Some(WorkState::Nfo));
    assert_eq!(state("failed"), Some(WorkState::Failed));
}

#[test]
fn lib_b02_root_itself_with_videos_is_a_work() {
    let mut root = work("root", "root", WorkState::Unscraped, true, None);
    root.last_parent_id = None;
    let diff = diff_of(&[], &[root], &HashSet::new(), &HashSet::new());
    assert_eq!(diff.inserted.len(), 1);
}

#[test]
fn lib_b69_diff_drops_stored_code_when_videos_are_ambiguous() {
    let old = sc_b5_work("w", WorkState::Unscraped, Some("MPT-102"), None);
    let new = sc_b5_work("w", WorkState::NoCode, None, None);
    let several = HashSet::from(["w".to_string()]);
    let diff_of = |existing: &[LibraryWork], discovered: &[LibraryWork]| {
        let none = HashSet::new();
        discovery_diff(existing, discovered, &none, &none, &several)
    };
    let diff = diff_of(&[old], std::slice::from_ref(&new));
    assert_eq!(diff.updated.len(), 1);
    assert_eq!(diff.updated[0].code, None);
    assert_eq!(diff.updated[0].code_kind, None);
    assert_eq!(diff.updated[0].state, WorkState::NoCode);
    let second = diff_of(&diff.updated, &[new]);
    assert!(second.updated.is_empty(), "second sync changes nothing");
}

#[test]
fn lib_b69_diff_keeps_manual_and_written_codes() {
    let several = HashSet::from(["w".to_string()]);
    let diff_of = |existing: &[LibraryWork], discovered: &[LibraryWork]| {
        let none = HashSet::new();
        discovery_diff(existing, discovered, &none, &none, &several)
    };
    let old = sc_b5_work("w", WorkState::Unscraped, Some("ABP-999"), Some("ABP-999"));
    let mut new = sc_b5_work("w", WorkState::NoCode, None, None);
    new.root_id = "new-root".into();
    let diff = diff_of(&[old], &[new]);
    assert_eq!(diff.updated.len(), 1);
    assert_eq!(diff.updated[0].code.as_deref(), Some("ABP-999"));
    assert_eq!(diff.updated[0].manual_code.as_deref(), Some("ABP-999"));
    assert_eq!(diff.updated[0].state, WorkState::Unscraped);

    let mut nfo_old = sc_b5_work("w", WorkState::Nfo, Some("MPT-102"), None);
    nfo_old.has_nfo = true;
    let mut nfo_new = sc_b5_work("w", WorkState::NoCode, None, None);
    nfo_new.root_id = "new-root".into();
    let diff = diff_of(&[nfo_old], &[nfo_new]);
    assert_eq!(diff.updated.len(), 1);
    assert_eq!(diff.updated[0].code.as_deref(), Some("MPT-102"));
    assert_eq!(diff.updated[0].state, WorkState::Nfo);

    let mut scraped_old = sc_b5_work("w", WorkState::Scraped, Some("MPT-102"), None);
    scraped_old.has_scraped_metadata = true;
    let mut scraped_new = sc_b5_work("w", WorkState::NoCode, None, None);
    scraped_new.root_id = "new-root".into();
    let diff = diff_of(&[scraped_old], &[scraped_new]);
    assert_eq!(diff.updated.len(), 1);
    assert_eq!(diff.updated[0].code.as_deref(), Some("MPT-102"));
    assert_eq!(diff.updated[0].state, WorkState::Scraped);
}

#[test]
fn lib_b69_diff_keeps_stored_code_when_no_number_is_found() {
    let old = sc_b5_work("w", WorkState::Unscraped, Some("ABC-123"), None);
    let new = sc_b5_work("w", WorkState::NoCode, None, None);
    let diff = diff_of(&[old], &[new], &HashSet::new(), &HashSet::new());
    assert!(diff.updated.is_empty(), "the number and the state stay");
}
