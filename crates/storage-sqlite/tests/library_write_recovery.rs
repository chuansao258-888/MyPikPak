#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! LIB-B09: what 重试 and 放弃 leave behind when a write of a work has failed.
//! A picture never costs the metadata, and 放弃 never leaves a folder without
//! the old or the new version of a file.

#[allow(dead_code)]
mod library_support;
#[path = "../../core/tests/session_common/mod.rs"]
#[allow(dead_code, unused_imports)]
mod session_common;

use library_support::*;
use mypikpak_core::library::LibraryStore;
use mypikpak_domain::{
    error::DomainError::{self, *},
    library::*,
};
use std::sync::atomic::Ordering::SeqCst;

const NFO_TEMP: &str = ".movie.nfo.mpk-aaaaaaaaaaaa.tmp";
const COVER_TEMP: &str = ".fanart.jpg.mpk-aaaaaaaaaaaa.tmp";
const ACTOR_TEMP: &str = ".A.jpg.mpk-aaaaaaaaaaaa.tmp";

async fn commit(h: &Harness, overwrite: bool) -> Result<Vec<String>, DomainError> {
    let (job, _) = h.preview().await;
    h.commit(&job, overwrite).await
}

/// Writes these works of one preview together.
async fn commit_works(h: &Harness, job: &str, works: &[&str]) -> Result<Vec<String>, DomainError> {
    let works: Vec<String> = works.iter().map(|work| (*work).to_owned()).collect();
    bounded(
        h.service
            .commit(&h.sid, job, &works, false, false, &h.ports),
    )
    .await
}

fn op_of(h: &Harness, work: &str) -> WriteOp {
    let mut ops = h.ops();
    ops.retain(|op| op.folder_id == work);
    ops.remove(0)
}

async fn retry(h: &Harness) -> Result<(), DomainError> {
    let op = h.ops().remove(0);
    bounded(h.service.write_retry(&h.sid, &op.op_id, &h.ports)).await
}

async fn discard(h: &Harness) -> Result<(), DomainError> {
    let op = h.ops().remove(0);
    let cloud = h.ports.cloud.as_ref();
    bounded(h.service.write_discard(&h.sid, &op.op_id, cloud)).await
}

fn all_pictures(h: &Harness, error: Option<DomainError>) {
    *h.source.image_error.lock().unwrap() = error;
}

fn one_picture(h: &Harness, name: &str, error: Option<DomainError>) {
    let mut errors = h.source.picture_errors.lock().unwrap();
    match error {
        Some(error) => errors.insert(name.into(), error),
        None => errors.remove(name),
    };
}

/// Every cover source and every way a picture can fail for the moment.
fn cover_failures() -> [(bool, DomainError); 4] {
    [
        (true, ScrapeSourceUnavailable),
        (true, NetworkFailed),
        (false, ScrapeSourceUnavailable),
        (false, NetworkFailed),
    ]
}

async fn work_with_old_cover(javdb: bool) -> Harness {
    let h = Harness::new().await;
    h.source.javdb_clean.store(javdb, SeqCst);
    h.source.cover.store(!javdb, SeqCst);
    h.cloud().add("w", "old-cover", "fanart.jpg", false);
    h
}

#[tokio::test]
async fn cov2_e_a_marked_cover_never_replaces_a_cover() {
    let h = work_with_old_cover(false).await;
    h.source.javdb_marked.store(true, SeqCst);
    commit(&h, true).await.unwrap();
    assert_eq!(h.cloud().ids("fanart.jpg"), ["old-cover"]);
    assert!(h.source.picture_calls.lock().unwrap().is_empty());

    let h = Harness::new().await;
    h.source.javdb_marked.store(true, SeqCst);
    commit(&h, true).await.unwrap();
    assert_eq!(h.cloud().count("fanart.jpg"), 1, "an empty place is filled");
}

#[tokio::test]
async fn cov2_e_a_cover_that_appears_after_the_upload_is_kept_from_a_marked_one() {
    let h = Harness::new().await;
    h.source.javdb_marked.store(true, SeqCst);
    h.cloud().fail_call = Some((format!("upload {COVER_TEMP}"), false));
    assert_eq!(commit(&h, true).await, Err(NetworkFailed));
    h.cloud().add("w", "old-cover", "fanart.jpg", false);
    assert_eq!(retry(&h).await, Err(RequestConflict));
    assert_eq!(h.cloud().ids("fanart.jpg"), ["old-cover"]);
}

#[tokio::test]
async fn lib_b09_a_cover_that_fails_twice_lets_the_metadata_be_written() {
    for (javdb, error) in cover_failures() {
        let h = work_with_old_cover(javdb).await;
        all_pictures(&h, Some(error));
        assert_eq!(commit(&h, true).await, Err(error), "javdb={javdb}");
        assert!(!h.ops()[0].payload.prepared);
        assert_eq!(h.cloud().count("movie.nfo"), 0);

        assert_eq!(retry(&h).await, Ok(()), "javdb={javdb} {error:?}");
        assert!(h.ops().is_empty());
        assert_eq!(h.metadata().title, "one");
        assert_eq!(h.cloud().count("movie.nfo"), 1);
        assert_eq!(h.cloud().ids("fanart.jpg"), ["old-cover"]);
        let nfo = h.cloud().staged_text("movie.nfo");
        assert!(nfo.contains("fanart.jpg"), "the kept cover stays named");
    }
}

#[tokio::test]
async fn lib_b09_a_cover_that_fails_once_and_arrives_on_the_retry_is_written() {
    for (javdb, error) in cover_failures() {
        let h = work_with_old_cover(javdb).await;
        all_pictures(&h, Some(error));
        assert_eq!(commit(&h, true).await, Err(error));
        all_pictures(&h, None);
        assert_eq!(retry(&h).await, Ok(()));
        let cloud = h.cloud();
        assert_eq!(cloud.count("fanart.jpg"), 1);
        assert_ne!(cloud.ids("fanart.jpg"), ["old-cover"], "javdb={javdb}");
    }
}

#[tokio::test]
async fn lib_b09_a_picture_the_host_does_not_have_never_fails_the_write() {
    let h = work_with_old_cover(false).await;
    h.source.avatar.store(true, SeqCst);
    one_picture(&h, "cover.jpg", Some(SourceUnreadable));
    one_picture(&h, "A.jpg", Some(SourceUnreadable));
    commit(&h, true).await.unwrap();
    assert_eq!(h.metadata().title, "one");
    let cloud = h.cloud();
    assert_eq!(cloud.ids("fanart.jpg"), ["old-cover"]);
    assert_eq!((cloud.count("A.jpg"), cloud.count("B.jpg")), (0, 1));
    let nfo = cloud.staged_text("movie.nfo");
    assert!(nfo.contains("B.jpg"));
    assert!(
        !nfo.contains("A.jpg"),
        "no path to a file that is not there"
    );
}

#[tokio::test]
async fn lib_b09_one_retry_is_enough_when_the_host_refuses_every_picture() {
    let h = work_with_old_cover(false).await;
    h.source.avatar.store(true, SeqCst);
    all_pictures(&h, Some(ScrapeSourceUnavailable));
    assert_eq!(commit(&h, true).await, Err(ScrapeSourceUnavailable));
    assert_eq!(retry(&h).await, Ok(()));
    let cloud = h.cloud();
    assert_eq!(cloud.count("movie.nfo"), 1);
    assert_eq!((cloud.count("A.jpg"), cloud.count("B.jpg")), (0, 0));
}

#[tokio::test]
async fn lib_b09_a_host_that_failed_is_not_asked_again_in_the_same_pass() {
    for error in [ScrapeSourceUnavailable, NetworkFailed] {
        let h = work_with_old_cover(false).await;
        h.source.avatar.store(true, SeqCst);
        one_picture(&h, "cover.jpg", Some(error));
        assert_eq!(commit(&h, true).await, Err(error));
        let asked = || std::mem::take(&mut *h.source.picture_calls.lock().unwrap());
        assert_eq!(asked(), ["cover.jpg"], "the actors are on the same host");
        assert_eq!(h.ops()[0].payload.failed_pictures.len(), 3, "{error:?}");

        assert_eq!(retry(&h).await, Ok(()), "one retry settles them all");
        assert_eq!(asked(), ["cover.jpg"]);
        assert_eq!(h.metadata().title, "one");
        let cloud = h.cloud();
        assert_eq!(cloud.count("movie.nfo"), 1);
        assert_eq!(cloud.ids("fanart.jpg"), ["old-cover"]);
        assert_eq!((cloud.count("A.jpg"), cloud.count("B.jpg")), (0, 0));
    }
}

#[tokio::test]
async fn lib_b09_pictures_that_were_not_asked_for_arrive_on_the_retry() {
    let h = work_with_old_cover(false).await;
    h.source.avatar.store(true, SeqCst);
    one_picture(&h, "cover.jpg", Some(NetworkFailed));
    assert_eq!(commit(&h, true).await, Err(NetworkFailed));
    one_picture(&h, "cover.jpg", None);
    assert_eq!(retry(&h).await, Ok(()));
    let cloud = h.cloud();
    assert_ne!(cloud.ids("fanart.jpg"), ["old-cover"]);
    assert_eq!((cloud.count("A.jpg"), cloud.count("B.jpg")), (1, 1));
}

/// The cover is on the host of JavDB, the actors are on the one of DMM.
#[tokio::test]
async fn lib_b09_every_picture_host_has_its_own_second_chance() {
    let h = work_with_old_cover(true).await;
    h.source.avatar.store(true, SeqCst);
    one_picture(&h, "AB123.jpg", Some(NetworkFailed));
    assert_eq!(commit(&h, true).await, Err(NetworkFailed));
    assert_eq!(
        *h.source.picture_calls.lock().unwrap(),
        ["AB123.jpg", "A.jpg", "B.jpg"]
    );
    one_picture(&h, "AB123.jpg", None);
    one_picture(&h, "A.jpg", Some(NetworkFailed));
    assert_eq!(retry(&h).await, Err(NetworkFailed));
    one_picture(&h, "A.jpg", None);
    assert_eq!(retry(&h).await, Ok(()));
    let cloud = h.cloud();
    assert_ne!(cloud.ids("fanart.jpg"), ["old-cover"]);
    assert_eq!((cloud.count("A.jpg"), cloud.count("B.jpg")), (1, 1));
}

#[tokio::test]
async fn lib_b09_an_operation_row_without_the_new_fields_still_loads() {
    let h = Harness::new().await;
    h.cloud().rename_fail = true;
    h.fail().await;
    let stored: String = rusqlite::Connection::open(h.path())
        .unwrap()
        .query_row("SELECT payload_json FROM library_write_ops", [], |row| {
            row.get(0)
        })
        .unwrap();
    for field in ["failedPictures", "recordsReplaced", "replaces"] {
        assert!(stored.contains(field), "{field}");
    }
    h.sql(
        "UPDATE library_write_ops SET payload_json=json_remove(
           payload_json,'$.failedPictures','$.recordsReplaced','$.files[0].replaces')",
    );
    let op = h.ops().remove(0);
    assert_eq!(op.step, WriteOpStep::Rename);
    h.retry(&op).await;
    assert!(h.ops().is_empty());
    assert_eq!(h.cloud().count("movie.nfo"), 1);
}

async fn failed_write(with_old: bool, call: &str, carried_out: bool) -> Harness {
    let h = Harness::new().await;
    h.source.cover.store(true, SeqCst);
    if with_old {
        h.cloud().add("w", "old-nfo", "movie.nfo", false);
        h.cloud().add("w", "old-cover", "fanart.jpg", false);
    }
    h.cloud().fail_call = Some((call.into(), carried_out));
    assert!(
        commit(&h, true).await.is_err(),
        "{call} must fail the write"
    );
    assert!(h.cloud().fail_call.is_none(), "{call} must have been made");
    h
}

#[tokio::test]
async fn lib_b09_discard_leaves_the_old_or_the_new_version_of_every_file() {
    use WriteOpStep::{Rename, Replace, Upload};
    let uploads = [NFO_TEMP, COVER_TEMP].map(|name| (format!("upload {name}"), Upload));
    let trashes = ["trash old-nfo", "trash old-cover"].map(|call| (call.to_owned(), Replace));
    let renames = ["rename movie.nfo", "rename fanart.jpg"].map(|call| (call.to_owned(), Rename));
    for (call, step) in uploads.into_iter().chain(trashes).chain(renames) {
        for carried_out in [false, true] {
            for with_old in [true, false] {
                if step == Replace && !with_old {
                    continue;
                }
                let case = format!("{call} carried_out={carried_out} with_old={with_old}");
                let h = failed_write(with_old, &call, carried_out).await;
                assert_eq!(h.ops()[0].step, step, "{case}");
                assert_eq!(discard(&h).await, Ok(()), "{case}");
                assert!(h.ops().is_empty(), "{case}");
                let cloud = h.cloud();
                assert_eq!(cloud.count(NFO_TEMP), 0, "{case}");
                assert_eq!(cloud.count(COVER_TEMP), 0, "{case}");
                for name in ["movie.nfo", "fanart.jpg"] {
                    let left = cloud.count(name);
                    if with_old {
                        assert_eq!(left, 1, "{name}: {case}");
                    } else if step == Upload {
                        assert_eq!(left, 0, "{name}: {case}");
                    }
                }
            }
        }
    }
}

#[tokio::test]
async fn lib_b09_discard_keeps_the_old_file_that_was_not_moved_yet() {
    let h = failed_write(true, "trash old-cover", false).await;
    discard(&h).await.unwrap();
    let cloud = h.cloud();
    assert_ne!(cloud.ids("movie.nfo"), ["old-nfo"], "its old file is gone");
    assert_eq!(cloud.ids("fanart.jpg"), ["old-cover"]);
}

#[tokio::test]
async fn lib_b09_discard_trashes_new_files_that_replaced_nothing() {
    let h = failed_write(false, "rename movie.nfo", false).await;
    discard(&h).await.unwrap();
    let cloud = h.cloud();
    assert_eq!(
        (cloud.count("movie.nfo"), cloud.count("fanart.jpg")),
        (0, 0)
    );
}

#[tokio::test]
async fn lib_b09_discard_can_be_repeated_when_the_rename_fails() {
    let h = failed_write(true, "rename movie.nfo", false).await;
    h.cloud().fail_call = Some(("rename movie.nfo".into(), false));
    assert_eq!(discard(&h).await, Err(NetworkFailed));
    assert_eq!(h.ops().len(), 1, "the operation waits for the next try");
    assert_eq!(discard(&h).await, Ok(()));
    let cloud = h.cloud();
    assert_eq!(
        (cloud.count("movie.nfo"), cloud.count("fanart.jpg")),
        (1, 1)
    );
}

/// 0.12.0-beta.7 moved old files to the trash without a record of it.
fn beta7_write(h: &Harness, step: &str, old: &[(&str, &str)]) {
    h.add_beta7_op(step);
    let mut cloud = h.cloud();
    cloud.add("w", "new-nfo", NFO_TEMP, false);
    cloud.add("w", "new-cover", COVER_TEMP, false);
    cloud.add(".actors", "avatar", "A.jpg", false);
    for (id, name) in old {
        cloud.add("w", id, name, false);
    }
}

#[tokio::test]
async fn lib_b09_discard_of_an_older_beta_keeps_the_only_version_of_a_file() {
    let old_nfo = ("old-nfo", "movie.nfo");
    let old_cover = ("old-cover", "fanart.jpg");
    for step in ["replace", "rename"] {
        for old in [vec![], vec![old_cover], vec![old_nfo, old_cover]] {
            let case = format!("{step} with {old:?}");
            let h = Harness::new().await;
            beta7_write(&h, step, &old);
            assert_eq!(discard(&h).await, Ok(()), "{case}");
            assert!(h.ops().is_empty(), "{case}");
            let cloud = h.cloud();
            for (new, name) in [("new-nfo", "movie.nfo"), ("new-cover", "fanart.jpg")] {
                let kept = old
                    .iter()
                    .find(|(_, old_name)| *old_name == name)
                    .map_or(new, |(id, _)| *id);
                assert_eq!(cloud.ids(name), [kept], "{name}: {case}");
            }
            assert_eq!((cloud.count(NFO_TEMP), cloud.count(COVER_TEMP)), (0, 0));
            assert_eq!(cloud.ids("A.jpg"), ["avatar"], "{case}");
        }
    }
}

#[tokio::test]
async fn lib_b09_discard_of_an_older_beta_before_the_first_move_trashes_the_new_files() {
    let h = Harness::new().await;
    beta7_write(&h, "upload", &[]);
    discard(&h).await.unwrap();
    let cloud = h.cloud();
    for name in [NFO_TEMP, COVER_TEMP, "movie.nfo", "fanart.jpg"] {
        assert_eq!(cloud.count(name), 0, "{name}");
    }
    assert_eq!(cloud.ids("A.jpg"), ["avatar"]);
}

/// The upload of an earlier try arrived late: the operation takes it over
/// without a request of its own.
#[tokio::test]
async fn lib_b09_discard_keeps_a_new_file_the_operation_has_taken_over() {
    let upload = format!("upload {NFO_TEMP}");
    let h = failed_write(true, &upload, false).await;
    h.cloud().add("w", "late-cover", COVER_TEMP, false);
    h.cloud().fail_call = Some(("rename fanart.jpg".into(), false));
    assert_eq!(retry(&h).await, Err(NetworkFailed));
    let op = op_of(&h, "w");
    let cover = &op.payload.files[1];
    assert_eq!(cover.entry_id.as_deref(), Some("late-cover"));
    assert!(cover.request_id.is_none());

    discard(&h).await.unwrap();
    let cloud = h.cloud();
    assert_eq!(cloud.count("movie.nfo"), 1);
    assert_eq!(cloud.ids("fanart.jpg"), ["late-cover"]);
    assert_eq!(cloud.count(COVER_TEMP), 0);
}

/// Two works with a new actor share the upload of the picture.
#[tokio::test]
async fn lib_b09_discard_leaves_an_upload_that_another_operation_needs() {
    let h = Harness::new().await;
    h.source.avatar.store(true, SeqCst);
    // The preview ends when its receiver is dropped, and two commits need it.
    let (job, mut previews) = h.start();
    for _ in 0..2 {
        bounded(previews.recv()).await.unwrap();
    }
    for work in ["w", "z"] {
        h.cloud().fail_call = Some(("rename movie.nfo".into(), false));
        let result = commit_works(&h, &job, &[work]).await;
        assert_eq!(result, Err(NetworkFailed), "{work}");
    }
    let (first, second) = (op_of(&h, "w"), op_of(&h, "z"));
    assert_eq!(
        first.payload.files[1].entry_id,
        second.payload.files[1].entry_id
    );
    let cloud = h.ports.cloud.as_ref();
    bounded(h.service.write_discard(&h.sid, &second.op_id, cloud))
        .await
        .unwrap();
    assert_eq!(h.cloud().count(ACTOR_TEMP), 1);

    assert_eq!(retry(&h).await, Ok(()));
    let cloud = h.cloud();
    assert_eq!((cloud.count("A.jpg"), cloud.count("B.jpg")), (1, 1));
}

#[tokio::test]
async fn lib_b09_an_actor_picture_of_another_work_is_used_on_the_retry() {
    let h = Harness::new().await;
    h.source.avatar.store(true, SeqCst);
    let (job, _) = h.preview().await;
    h.cloud().fail_call = Some((format!("upload {NFO_TEMP}"), false));
    assert_eq!(
        commit_works(&h, &job, &["w", "z"]).await,
        Err(NetworkFailed)
    );
    assert_eq!(h.ops().len(), 1, "the other work is written");
    let written = h.cloud().ids("A.jpg");
    assert_eq!(written.len(), 1);

    assert_eq!(retry(&h).await, Ok(()));
    assert!(h.ops().is_empty());
    assert_eq!(h.metadata().title, "one");
    let avatar = h.store.find_actor_avatar("a", "A").unwrap();
    assert_eq!(avatar.as_deref(), Some(written[0].as_str()));
    let cloud = h.cloud();
    assert_eq!(cloud.ids("A.jpg"), written, "the file of the other work");
    assert_eq!(cloud.count("B.jpg"), 1);
    assert_eq!(cloud.count(ACTOR_TEMP), 0, "the own upload is in the trash");
    assert_eq!(cloud.count("movie.nfo"), 2);
}

#[tokio::test]
async fn lib_b09_a_folder_with_the_name_of_an_actor_picture_stays_a_conflict() {
    let h = Harness::new().await;
    h.source.avatar.store(true, SeqCst);
    let (job, _) = h.preview().await;
    h.cloud().fail_call = Some((format!("upload {NFO_TEMP}"), false));
    assert!(commit_works(&h, &job, &["w"]).await.is_err());
    h.cloud().add(".actors", "folder", "A.jpg", true);
    assert_eq!(retry(&h).await, Err(RequestConflict));
    assert_eq!(h.cloud().ids("A.jpg"), ["folder"]);
}

/// The record of the old file is stored before its move is sent, so a stop
/// between the two never costs the only version.
#[tokio::test]
async fn lib_b09_the_old_file_is_recorded_before_it_moves() {
    let h = Harness::new().await;
    h.cloud().add("w", "old-nfo", "movie.nfo", false);
    h.cloud().stop_before_trash = Some("old-nfo".into());
    let (job, _) = h.preview().await;
    tokio::select! {
        result = h.commit(&job, false) => panic!("the write did not stop: {result:?}"),
        () = h.reached() => {}
    }
    let op = op_of(&h, "w");
    assert_eq!(op.step, WriteOpStep::Replace);
    assert_eq!(op.payload.files[0].replaces.as_deref(), Some("old-nfo"));

    // The request was on its way: the drive carries it out after the stop.
    h.ports.cloud.trash(&h.sid, "old-nfo").await.unwrap();
    discard(&h).await.unwrap();
    let cloud = h.cloud();
    assert_eq!((cloud.count("movie.nfo"), cloud.count(NFO_TEMP)), (1, 0));
}

/// Names that make a picture the cover of the work ABC-123, or its only picture.
const COVER_NAMES: [&str; 3] = ["ABC-123.jpg", "poster.png", "other.webp"];

/// A hit with a cover, for a work with these pictures `(id, name)`.
async fn work_with(pictures: &[(&str, &str)]) -> Harness {
    let h = Harness::new().await;
    h.source.cover.store(true, SeqCst);
    for (id, name) in pictures {
        h.cloud().add("w", id, name, false);
    }
    h
}

fn moved(h: &Harness) -> Vec<String> {
    let mut calls = h.cloud().calls.clone();
    calls.retain(|call| call.starts_with("trash "));
    calls
}

fn chosen_cover(h: &Harness) -> Option<String> {
    h.store.cover_hints("a", "w").unwrap().chosen
}

#[tokio::test]
async fn lc80_ticked_trashes_the_old_cover_after_the_new_one_has_its_name() {
    for name in COVER_NAMES {
        let h = work_with(&[("old", name)]).await;
        commit(&h, true).await.unwrap();
        let cloud = h.cloud();
        assert_eq!(
            cloud.calls[cloud.calls.len() - 3..],
            ["rename movie.nfo", "rename fanart.jpg", "trash old"],
            "{name}"
        );
        assert_eq!((cloud.count(name), cloud.count("fanart.jpg")), (0, 1));
        assert!(cloud.staged_text("movie.nfo").contains("fanart.jpg"));
    }
}

#[tokio::test]
async fn lc80_not_ticked_keeps_a_cover_of_any_name_and_adds_none() {
    for name in COVER_NAMES {
        let h = work_with(&[("old", name)]).await;
        commit(&h, false).await.unwrap();
        assert!(moved(&h).is_empty(), "{name}");
        assert!(h.source.picture_calls.lock().unwrap().is_empty(), "{name}");
        assert_eq!(chosen_cover(&h), None, "{name}");
        let cloud = h.cloud();
        assert_eq!(cloud.ids(name), ["old"]);
        assert_eq!(cloud.count("fanart.jpg"), 0, "{name}");
        let nfo = cloud.staged_text("movie.nfo");
        assert!(nfo.contains(name), "the file that is there is named");
        assert!(!nfo.contains("fanart.jpg"), "{name}");
    }
}

#[tokio::test]
async fn lc80_stills_are_never_moved() {
    let stills = [("s1", "s1.jpg"), ("s2", "s2.jpg")];
    let with_cover = [stills[0], ("old", "ABC-123.jpg"), stills[1]];
    for (pictures, overwrite, trashed) in [
        (&stills[..], false, vec![]),
        (&stills[..], true, vec![]),
        (&with_cover[..], true, vec!["trash old"]),
    ] {
        let h = work_with(pictures).await;
        commit(&h, overwrite).await.unwrap();
        assert_eq!(moved(&h), trashed, "{pictures:?} overwrite={overwrite}");
        let cloud = h.cloud();
        for (id, name) in stills {
            assert_eq!(cloud.ids(name), [id], "{pictures:?}");
        }
        assert_eq!(cloud.count("fanart.jpg"), 1, "{pictures:?}");
    }
}

#[tokio::test]
async fn lc80_a_marked_cover_leaves_a_cover_of_any_name() {
    for name in COVER_NAMES {
        let h = work_with(&[("old", name)]).await;
        h.source.javdb_marked.store(true, SeqCst);
        commit(&h, true).await.unwrap();
        assert!(moved(&h).is_empty(), "{name}");
        let cloud = h.cloud();
        assert_eq!(cloud.ids(name), ["old"]);
        assert_eq!(cloud.count("fanart.jpg"), 0, "{name}");
        assert!(cloud.staged_text("movie.nfo").contains(name), "{name}");
    }
}

#[tokio::test]
async fn lc80_a_failed_or_lost_trash_is_repeated_without_moving_twice() {
    for (carried_out, error) in [(false, NetworkFailed), (true, OutcomeUnknown)] {
        let h = work_with(&[("old", "ABC-123.jpg")]).await;
        h.cloud().fail_call = Some(("trash old".into(), carried_out));
        assert_eq!(commit(&h, true).await, Err(error));
        let op = op_of(&h, "w");
        assert_eq!(op.step, WriteOpStep::Rename);
        let recorded = op.payload.old_cover.map(|cover| (cover.id, cover.name));
        assert_eq!(recorded, Some(("old".into(), "ABC-123.jpg".into())));
        assert_eq!(h.cloud().count("fanart.jpg"), 1, "the new one stands");
        let uploads = h.cloud().requests.len();

        assert_eq!(retry(&h).await, Ok(()), "carried_out={carried_out}");
        assert!(h.ops().is_empty());
        assert_eq!(moved(&h), ["trash old"], "carried_out={carried_out}");
        let cloud = h.cloud();
        assert_eq!(cloud.count("ABC-123.jpg"), 0);
        assert_eq!(cloud.count("fanart.jpg"), 1);
        assert_eq!(cloud.requests.len(), uploads);
    }
}

#[tokio::test]
async fn lc80_a_picture_that_does_not_arrive_leaves_the_old_cover() {
    for error in [SourceUnreadable, NetworkFailed] {
        let h = work_with(&[("old", "ABC-123.jpg")]).await;
        all_pictures(&h, Some(error));
        if error == NetworkFailed {
            assert_eq!(commit(&h, true).await, Err(error));
            assert_eq!(op_of(&h, "w").payload.old_cover, None);
            assert_eq!(retry(&h).await, Ok(()));
        } else {
            commit(&h, true).await.unwrap();
        }
        assert!(moved(&h).is_empty(), "{error:?}");
        assert_eq!(chosen_cover(&h), None, "{error:?}");
        let cloud = h.cloud();
        assert_eq!(cloud.ids("ABC-123.jpg"), ["old"]);
        assert_eq!(cloud.count("fanart.jpg"), 0, "{error:?}");
        assert!(cloud.staged_text("movie.nfo").contains("ABC-123.jpg"));
    }
}

#[tokio::test]
async fn lc80_the_new_cover_is_shown_over_a_chosen_one() {
    const CHOOSE: &str = "INSERT INTO local_work_covers VALUES('a','w','chosen',1)";
    let other = ("other", "ABC-123.jpg");
    for (pictures, trashed) in [
        (vec![("chosen", "s1.jpg"), other], vec!["trash chosen"]),
        // The name of the one that is not the cover is needed.
        (
            vec![("chosen", "s1.jpg"), other, ("taken", "fanart.jpg")],
            vec!["trash taken", "trash chosen"],
        ),
        (vec![("chosen", "fanart.jpg"), other], vec!["trash chosen"]),
    ] {
        let h = work_with(&pictures).await;
        h.sql(CHOOSE);
        commit(&h, true).await.unwrap();
        assert_eq!(moved(&h), trashed, "{pictures:?}");
        let new = h.cloud().ids("fanart.jpg");
        assert_eq!(new.len(), 1, "{pictures:?}");
        assert_eq!(chosen_cover(&h).as_ref(), new.first(), "{pictures:?}");
        assert_eq!(h.cloud().ids("ABC-123.jpg"), ["other"], "{pictures:?}");
    }
    let h = work_with(&[]).await;
    commit(&h, true).await.unwrap();
    assert_eq!(chosen_cover(&h), None, "nothing was replaced");
}

#[tokio::test]
async fn lc80_an_operation_without_the_new_field_loads() {
    let h = work_with(&[("old", "ABC-123.jpg")]).await;
    h.cloud().fail_call = Some(("trash old".into(), false));
    assert_eq!(commit(&h, true).await, Err(NetworkFailed));
    let recorded = "SELECT json_extract(payload_json,'$.oldCover.id') FROM library_write_ops";
    let stored: Option<String> = rusqlite::Connection::open(h.path())
        .unwrap()
        .query_row(recorded, [], |row| row.get(0))
        .unwrap();
    assert_eq!(stored.as_deref(), Some("old"));
    h.sql("UPDATE library_write_ops SET payload_json=json_remove(payload_json,'$.oldCover')");
    assert_eq!(op_of(&h, "w").payload.old_cover, None);
    assert_eq!(retry(&h).await, Ok(()));
    assert!(h.ops().is_empty());
    assert!(moved(&h).is_empty(), "without a record nothing moves");
}

#[tokio::test]
async fn lc80_a_cover_that_the_user_renamed_since_stays() {
    let h = work_with(&[("old", "ABC-123.jpg")]).await;
    h.cloud().fail_call = Some(("trash old".into(), false));
    assert_eq!(commit(&h, true).await, Err(NetworkFailed));
    h.ports
        .cloud
        .rename(&h.sid, "old", "mine.jpg")
        .await
        .unwrap();
    assert_eq!(retry(&h).await, Ok(()));
    assert!(moved(&h).is_empty());
    assert_eq!(h.cloud().ids("mine.jpg"), ["old"]);
}

#[tokio::test]
async fn lc80_nothing_moves_when_the_wall_shows_another_picture() {
    // The index knows sizes that the listing does not have, so the wall shows the other one.
    let rows = "INSERT INTO search_index_entries(account_scope,generation,entry_id,parent_id,display_name,folded_name,entry_kind,category,width,height) VALUES('a',1,'named','w','ABC-123.jpg','abc-123.jpg','file','image',900,600),('a',1,'poster','w','poster.jpg','poster.jpg','file','image',600,900);";
    for (known, trashed) in [(false, vec!["trash poster"]), (true, vec![])] {
        let h = work_with(&[("named", "ABC-123.jpg"), ("poster", "poster.jpg")]).await;
        if known {
            h.sql("INSERT INTO search_index_entries(account_scope,generation,entry_id,parent_id,display_name,folded_name,entry_kind,category) VALUES('a',1,'w','r','ABC-123','abc-123','folder','folder') ON CONFLICT DO UPDATE SET display_name=excluded.display_name;");
            h.sql(rows);
        }
        commit(&h, true).await.unwrap();
        assert_eq!(moved(&h), trashed, "known={known}");
        assert_eq!(h.cloud().count("fanart.jpg"), 1, "known={known}");
    }
}

#[tokio::test]
async fn lc80_discard_never_leaves_a_work_without_a_cover() {
    for (call, carried_out, old, new) in [
        ("rename fanart.jpg", false, 1, 0),
        ("rename fanart.jpg", true, 1, 1),
        ("trash old", false, 1, 1),
        ("trash old", true, 0, 1),
    ] {
        let case = format!("{call} carried_out={carried_out}");
        let h = work_with(&[("old", "ABC-123.jpg")]).await;
        h.cloud().fail_call = Some((call.into(), carried_out));
        assert!(commit(&h, true).await.is_err(), "{case}");
        assert_eq!(op_of(&h, "w").step, WriteOpStep::Rename, "{case}");
        assert_eq!(discard(&h).await, Ok(()), "{case}");
        assert!(h.ops().is_empty(), "{case}");
        let cloud = h.cloud();
        let left = (cloud.count("ABC-123.jpg"), cloud.count("fanart.jpg"));
        assert_eq!(left, (old, new), "{case}");
        assert_eq!(cloud.count(COVER_TEMP), 0, "{case}");
    }

    // The new cover was taken away meanwhile: the old one is not moved either.
    let h = work_with(&[("old", "ABC-123.jpg")]).await;
    h.cloud().fail_call = Some(("trash old".into(), false));
    assert!(commit(&h, true).await.is_err());
    let new = h.cloud().ids("fanart.jpg").remove(0);
    h.ports.cloud.trash(&h.sid, &new).await.unwrap();
    assert!(retry(&h).await.is_err());
    assert_eq!(discard(&h).await, Ok(()));
    assert_eq!(h.cloud().ids("ABC-123.jpg"), ["old"]);
}
