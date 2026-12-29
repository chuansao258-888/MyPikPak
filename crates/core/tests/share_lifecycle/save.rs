pub use crate::share_common::*;

#[tokio::test]
async fn save_retains_failed_and_successful_items_and_replays_without_writing() {
    let fixture = Fixture::new();
    let session = fixture.login("first").await;
    fixture.probe.unknown.store(true, SeqCst);
    fixture
        .probe
        .saved
        .lock()
        .unwrap()
        .push(drive_item("preexisting", "second"));
    for _ in 0..2 {
        assert!(matches!(
            fixture
                .share
                .save(
                    &session,
                    "save",
                    "DEMO-external",
                    Some("test-code"),
                    ids(&["first", "second"]),
                    None,
                    SaveTarget::Landing
                )
                .await,
            Err(MutationUnknown)
        ));
    }
    assert!(matches!(
        fixture
            .share
            .save(
                &session,
                "save",
                "DEMO-external",
                Some("different"),
                ids(&["first", "second"]),
                None,
                SaveTarget::Landing
            )
            .await,
        Err(RequestConflict)
    ));
    let receipt = fixture.share.pending_receipt(&session, "save").unwrap();
    let ReconcileOutcome::Resolved { results } =
        fixture.share.reconcile(&session, receipt).await.unwrap()
    else {
        panic!("expected a fully observed directory");
    };
    assert_eq!(results[0].outcome, MutationOutcome::Succeeded);
    assert_eq!(results[1].outcome, MutationOutcome::Failed);
    assert_eq!(fixture.probe.writes.load(SeqCst), 1);
    fixture.probe.unknown.store(false, SeqCst);
    for _ in 0..2 {
        assert!(
            fixture
                .share
                .save(
                    &session,
                    "retry",
                    "DEMO-external",
                    None,
                    ids(&["second"]),
                    None,
                    SaveTarget::Landing
                )
                .await
                .is_ok()
        );
    }
    assert_eq!(fixture.probe.writes.load(SeqCst), 2);
}

#[tokio::test]
async fn save_fills_blank_result_names() {
    let fixture = Fixture::new();
    let session = fixture.login("first").await;
    // PV3-09: a batch save reply without names (PV-18) is settled with the
    // names the resolve snapshot already holds; the UI never shows blanks.
    fixture.probe.blank_name.store(true, SeqCst);
    let saved = fixture
        .share
        .save(
            &session,
            "save",
            "DEMO-external",
            None,
            ids(&["first", "second"]),
            None,
            SaveTarget::Landing,
        )
        .await
        .unwrap();
    let names: Vec<&str> = saved
        .results
        .iter()
        .map(|item| item.name.as_str())
        .collect();
    assert_eq!(names, vec!["first", "second"]);
    assert!(
        saved
            .results
            .iter()
            .all(|item| item.outcome == MutationOutcome::Succeeded)
    );
}

#[tokio::test]
async fn lc25_resolve_and_save_accept_links_and_reject_foreign_hosts() {
    let fixture = Fixture::new();
    let session = fixture.login("first").await;

    for input in [
        "DEMO-external",
        "https://mypikpak.com/s/DEMO-external",
        "https://www.mypikpak.com/s/DEMO-external?parent_name=test#frag",
        "看看这个 https://stg.mypikpak.cn/s/DEMO-external\n密码: 1234",
    ] {
        let resolved = fixture.share.resolve(&session, input, None).await.unwrap();
        assert_eq!(resolved.share_code, "DEMO-external", "{input}");
        assert!(matches!(resolved.outcome, ResolveOutcome::Ok(_)), "{input}");
    }

    let saved = fixture
        .share
        .save(
            &session,
            "save-link",
            "https://mypikpak.com/s/DEMO-external?x=1",
            None,
            ids(&["first"]),
            None,
            SaveTarget::Landing,
        )
        .await
        .unwrap();
    assert_eq!(saved.results[0].outcome, MutationOutcome::Succeeded);
    let writes_before = fixture.probe.writes.load(SeqCst);

    for bad in [
        "https://evil.example/s/DEMO-external",
        "https://mypikpak.com.evil.tld/s/DEMO-external",
        "http://mypikpak.com/s/DEMO-external",
    ] {
        assert_eq!(
            fixture.share.resolve(&session, bad, None).await,
            Err(InvalidInput),
            "{bad}"
        );
        assert!(
            matches!(
                fixture
                    .share
                    .save(
                        &session,
                        "save-bad",
                        bad,
                        None,
                        ids(&["first"]),
                        None,
                        SaveTarget::Landing,
                    )
                    .await,
                Err(InvalidInput)
            ),
            "{bad}"
        );
    }
    assert_eq!(fixture.probe.writes.load(SeqCst), writes_before);
}

#[tokio::test]
async fn lc117_new_files_move_to_the_chosen_folder() {
    let fixture = Fixture::new();
    let session = fixture.login("first").await;
    let saved = fixture
        .share
        .save(
            &session,
            "place",
            "DEMO-external",
            None,
            ids(&["first"]),
            None,
            SaveTarget::Folder(EntryId("destination".into())),
        )
        .await
        .unwrap();
    assert_eq!(saved.created_ids, vec![EntryId("new-first".into())]);
    assert_eq!(
        saved.landed.unwrap().id,
        Some(EntryId("destination".into()))
    );
    assert!(!saved.move_failed);
    assert_eq!(fixture.probe.moves.load(SeqCst), 1);
}

#[tokio::test]
async fn lc117_the_landing_folder_needs_no_move() {
    let fixture = Fixture::new();
    let session = fixture.login("first").await;
    let saved = fixture
        .share
        .save(
            &session,
            "landing",
            "DEMO-external",
            None,
            ids(&["first"]),
            None,
            SaveTarget::Landing,
        )
        .await
        .unwrap();
    assert_eq!(saved.landed.unwrap().name, "Pack From Shared");
    assert!(!saved.move_failed);
    assert_eq!(fixture.probe.moves.load(SeqCst), 0);
}

#[tokio::test]
async fn lc117_without_a_map_the_name_decides_only_when_unique() {
    let fixture = Fixture::new();
    let session = fixture.login("first").await;
    fixture.probe.no_map.store(true, SeqCst);
    let first = fixture
        .share
        .save(
            &session,
            "unique",
            "DEMO-external",
            None,
            ids(&["first"]),
            None,
            SaveTarget::Landing,
        )
        .await
        .unwrap();
    assert_eq!(first.created_ids, vec![EntryId("new-first".into())]);
    fixture.probe.ambiguous.store(true, SeqCst);
    let second = fixture
        .share
        .save(
            &session,
            "ambiguous",
            "DEMO-external",
            None,
            ids(&["second"]),
            None,
            SaveTarget::Root,
        )
        .await
        .unwrap();
    assert!(second.move_failed);
    assert!(second.created_ids.is_empty());
}

#[tokio::test]
async fn lc117_a_failed_move_names_the_landing_folder() {
    let fixture = Fixture::new();
    let session = fixture.login("first").await;
    fixture.probe.move_fail.store(true, SeqCst);
    let saved = fixture
        .share
        .save(
            &session,
            "failed",
            "DEMO-external",
            None,
            ids(&["first"]),
            None,
            SaveTarget::Folder(EntryId("destination".into())),
        )
        .await
        .unwrap();
    assert!(saved.move_failed);
    assert_eq!(saved.landed.unwrap().name, "Pack From Shared");
}

#[tokio::test]
async fn lc117_a_replay_never_saves_or_moves_twice() {
    let fixture = Fixture::new();
    let session = fixture.login("first").await;
    for _ in 0..2 {
        fixture
            .share
            .save(
                &session,
                "replay",
                "DEMO-external",
                None,
                ids(&["first"]),
                None,
                SaveTarget::Root,
            )
            .await
            .unwrap();
    }
    assert_eq!(fixture.probe.writes.load(SeqCst), 1);
    assert_eq!(fixture.probe.moves.load(SeqCst), 1);
}

#[tokio::test]
async fn lc117_an_unknown_save_is_looked_up_in_the_landing_folder() {
    let fixture = Fixture::new();
    let session = fixture.login("first").await;
    fixture.probe.unknown.store(true, SeqCst);
    assert!(matches!(
        fixture
            .share
            .save(
                &session,
                "unknown",
                "DEMO-external",
                None,
                ids(&["first"]),
                None,
                SaveTarget::Folder(EntryId("destination".into()))
            )
            .await,
        Err(MutationUnknown)
    ));
    let receipt = fixture.share.pending_receipt(&session, "unknown").unwrap();
    let ReconcileOutcome::Resolved { results } =
        fixture.share.reconcile(&session, receipt).await.unwrap()
    else {
        panic!("expected resolved")
    };
    assert_eq!(results[0].outcome, MutationOutcome::Succeeded);
    assert_eq!(fixture.probe.moves.load(SeqCst), 0);
    let parents = fixture.probe.listed_parents.lock().unwrap();
    assert!(parents.contains(&Some(EntryId("landing".into()))));
    assert!(!parents.contains(&Some(EntryId("destination".into()))));
}

#[tokio::test]
async fn lc117_saving_into_the_landing_folder_never_reports_a_failed_move() {
    let fixture = Fixture::new();
    let session = fixture.login("first").await;
    fixture.probe.no_map.store(true, SeqCst);
    fixture.probe.same_name.store(true, SeqCst);
    let saved = fixture
        .share
        .save(
            &session,
            "landing-ambiguous",
            "DEMO-external",
            None,
            ids(&["first", "second"]),
            None,
            SaveTarget::Landing,
        )
        .await
        .unwrap();
    assert_eq!(saved.results.len(), 2);
    assert!(
        saved
            .results
            .iter()
            .all(|item| item.outcome == MutationOutcome::Succeeded)
    );
    assert!(saved.created_ids.is_empty());
    assert!(!saved.move_failed);
    assert_eq!(fixture.probe.saved.lock().unwrap().len(), 2);
    assert_eq!(fixture.probe.moves.load(SeqCst), 0);
}

#[tokio::test]
async fn lc117_the_landing_folder_is_the_parent_of_what_was_saved() {
    let fixture = Fixture::new();
    let session = fixture.login("first").await;
    *fixture.probe.new_parent.lock().unwrap() = Some("replacement".into());
    let saved = fixture
        .share
        .save(
            &session,
            "replacement",
            "DEMO-external",
            None,
            ids(&["first"]),
            None,
            SaveTarget::Landing,
        )
        .await
        .unwrap();
    assert_eq!(
        saved.landed.as_ref().and_then(|folder| folder.id.clone()),
        Some(EntryId("replacement".into()))
    );
    assert_eq!(fixture.probe.drive_gets.load(SeqCst), 1);

    fixture.probe.fail_get.store(true, SeqCst);
    let saved = fixture
        .share
        .save(
            &session,
            "failed-parent-read",
            "DEMO-external",
            None,
            ids(&["second"]),
            None,
            SaveTarget::Landing,
        )
        .await
        .unwrap();
    assert_eq!(
        saved.landed.and_then(|folder| folder.id),
        Some(EntryId("replacement".into()))
    );
    assert_eq!(fixture.probe.drive_gets.load(SeqCst), 2);

    fixture.probe.fail_get.store(false, SeqCst);
    fixture.probe.no_map.store(true, SeqCst);
    fixture.probe.listed_parents.lock().unwrap().clear();
    let _ = fixture
        .share
        .save(
            &session,
            "next",
            "DEMO-external",
            None,
            ids(&["second"]),
            None,
            SaveTarget::Landing,
        )
        .await
        .unwrap();
    let parents = fixture.probe.listed_parents.lock().unwrap();
    assert!(!parents.is_empty());
    assert!(
        parents
            .iter()
            .all(|parent| *parent == Some(EntryId("replacement".into())))
    );
}

#[tokio::test]
async fn lc116_saving_out_of_a_folder_is_accepted() {
    let fixture = Fixture::new();
    let session = fixture.login("first").await;
    let saved = fixture
        .share
        .save(
            &session,
            "sub-save",
            "DEMO-external",
            None,
            ids(&["shared:h1:sub-a", "shared:h1:sub-b"]),
            Some(ids(&["子图.jpg", "子片.mp4"])),
            SaveTarget::Folder(EntryId("destination".into())),
        )
        .await
        .unwrap();
    assert_eq!(saved.results.len(), 2);
    assert_eq!(saved.created_ids.len(), 2);
    assert!(!saved.move_failed);
    assert_eq!(
        saved.landed.as_ref().and_then(|folder| folder.id.clone()),
        Some(EntryId("destination".into()))
    );
    assert_eq!(fixture.probe.moves.load(SeqCst), 1);

    // An unknown plain id (not SharedRef and not in first level) is still refused.
    let err = fixture
        .share
        .save(
            &session,
            "plain-unknown",
            "DEMO-external",
            None,
            ids(&["not-in-first-level"]),
            None,
            SaveTarget::Folder(EntryId("destination".into())),
        )
        .await;
    assert!(matches!(err, Err(InvalidInput)));
}

#[tokio::test]
async fn lc116_an_entry_without_a_name_is_never_matched_by_name() {
    let fixture = Fixture::new();
    let session = fixture.login("first").await;
    fixture.probe.no_map.store(true, SeqCst);
    fixture.probe.blank_name.store(true, SeqCst);
    let saved = fixture
        .share
        .save(
            &session,
            "no-name-match",
            "DEMO-external",
            None,
            ids(&["shared:h1:sub-unnamed"]),
            Some(vec!["a\u{7}b".into()]),
            SaveTarget::Folder(EntryId("destination".into())),
        )
        .await
        .unwrap();
    assert_eq!(saved.results.len(), 1);
    assert_eq!(saved.results[0].outcome, MutationOutcome::Succeeded);
    assert!(saved.results[0].name.is_empty());
    assert!(saved.created_ids.is_empty());
    assert!(saved.move_failed);
    assert_eq!(fixture.probe.moves.load(SeqCst), 0);
}

#[tokio::test]
async fn lc116_a_large_save_is_moved_in_groups() {
    let fixture = Fixture::new();
    let session = fixture.login("first").await;
    let item_ids: Vec<String> = (0..300).map(|i| format!("shared:h1:f{i}")).collect();
    let item_names: Vec<String> = (0..300).map(|i| format!("file-{i}.bin")).collect();
    let saved = fixture
        .share
        .save(
            &session,
            "large-save",
            "DEMO-external",
            None,
            item_ids.clone(),
            Some(item_names.clone()),
            SaveTarget::Folder(EntryId("destination".into())),
        )
        .await
        .unwrap();
    assert_eq!(saved.results.len(), 300);
    assert_eq!(saved.created_ids.len(), 300);
    assert!(!saved.move_failed);
    assert_eq!(fixture.probe.moves.load(SeqCst), 3);
    assert_eq!(
        *fixture.probe.move_batch_sizes.lock().unwrap(),
        vec![128, 128, 44]
    );

    // A failed second group sets move_failed and sends no third group.
    fixture.probe.moves.store(0, SeqCst);
    fixture.probe.move_batch_sizes.lock().unwrap().clear();
    fixture.probe.fail_move_call.store(2, SeqCst);
    let saved = fixture
        .share
        .save(
            &session,
            "large-save-fail-2",
            "DEMO-external",
            None,
            item_ids,
            Some(item_names),
            SaveTarget::Folder(EntryId("destination".into())),
        )
        .await
        .unwrap();
    assert!(saved.move_failed);
    assert_eq!(fixture.probe.moves.load(SeqCst), 2);
    assert_eq!(
        *fixture.probe.move_batch_sizes.lock().unwrap(),
        vec![128, 128]
    );

    // 2,001 ids are refused.
    let too_many: Vec<String> = (0..2_001).map(|i| format!("shared:h1:x{i}")).collect();
    let err = fixture
        .share
        .save(
            &session,
            "too-many",
            "DEMO-external",
            None,
            too_many,
            None,
            SaveTarget::Landing,
        )
        .await;
    assert!(matches!(err, Err(InvalidInput)));
}
