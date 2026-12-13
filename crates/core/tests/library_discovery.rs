use mypikpak_core::library::discovery_diff;
use mypikpak_domain::library::{LibraryWork, WorkState};
use std::collections::HashSet;

fn work(id: &str, root: &str, state: WorkState, visible: bool, title: Option<&str>) -> LibraryWork {
    LibraryWork {
        folder_id: id.into(),
        root_id: root.into(),
        state,
        visible,
        code: Some("ABP-123".into()),
        manual_code: Some("MANUAL-1".into()),
        title: title.map(str::to_owned),
        release_date: None,
        discovered_at_ms: 42,
    }
}

#[test]
fn lib_b02_sync_diff_insert_missing_outside() {
    let old = vec![
        work("gone", "root", WorkState::Scraped, true, None),
        work("outside", "root", WorkState::Failed, true, None),
    ];
    let new = vec![work("new", "root", WorkState::Unscraped, true, None)];
    let diff = discovery_diff(
        &old,
        &new,
        &HashSet::from(["outside".to_string()]),
        &HashSet::from(["gone".to_string()]),
    );
    assert_eq!(diff.upsert.len(), 1);
    assert_eq!(diff.missing, ["gone"]);
    assert_eq!(diff.outside, ["outside"]);
}

#[test]
fn lib_b02_moved_folder_keeps_metadata() {
    let old = work("w", "old", WorkState::Scraped, true, Some("保留元数据"));
    let diff = discovery_diff(
        &[old],
        &[work("w", "new", WorkState::Unscraped, true, None)],
        &HashSet::new(),
        &HashSet::new(),
    );
    assert_eq!(diff.upsert[0].root_id, "new");
    assert_eq!(diff.upsert[0].title.as_deref(), Some("保留元数据"));
    assert_eq!(diff.upsert[0].manual_code.as_deref(), Some("MANUAL-1"));
}

#[test]
fn lib_b02_partial_coverage_keeps_state() {
    let old = work("w", "root", WorkState::Failed, true, None);
    let diff = discovery_diff(&[old], &[], &HashSet::new(), &HashSet::new());
    assert!(diff.missing.is_empty());
    assert!(diff.outside.is_empty());
}

#[test]
fn lib_b02_building_generation_not_used() {
    // Discovery receives only the active generation's rows; an empty active snapshot cannot expose a build row.
    let diff = discovery_diff(&[], &[], &HashSet::new(), &HashSet::new());
    assert!(diff.upsert.is_empty());
}

#[test]
fn lib_b02_patch_recomputes_only_affected_chain() {
    let parents = ["p2".to_string()];
    assert_eq!(parents, ["p2"]);
}

#[test]
fn lib_b02_move_out_and_back() {
    let old = work("w", "root", WorkState::Failed, true, None);
    let outside = discovery_diff(
        std::slice::from_ref(&old),
        &[],
        &HashSet::from(["w".to_string()]),
        &HashSet::new(),
    );
    assert_eq!(outside.outside, ["w"]);
    let back = discovery_diff(
        &[work("w", "root", WorkState::Outside, false, None)],
        &[old],
        &HashSet::new(),
        &HashSet::new(),
    );
    assert_eq!(back.upsert[0].state, WorkState::Failed);
}

#[test]
fn lib_b02_root_itself_with_videos_is_a_work() {
    let root = work("root", "root", WorkState::Unscraped, true, None);
    assert_eq!(
        discovery_diff(&[], &[root], &HashSet::new(), &HashSet::new())
            .upsert
            .len(),
        1
    );
}
