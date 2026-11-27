use super::*;

#[tokio::test]
async fn runner_calls_captcha_before_every_host_and_reuses_files_cache() {
    let transport = MockTransport::new(
        vec![
            (StatusCode::OK, json!({"quotas": {}})),
            (StatusCode::OK, json!({"data": {}})),
            (
                StatusCode::OK,
                json!({"files": [{"id": "file-1", "kind": "drive#file"}]}),
            ),
            (StatusCode::OK, json!({"id": "file-1"})),
            (StatusCode::OK, json!({"events": []})),
        ],
        vec![
            ("cap-about".into(), 300),
            ("cap-vip".into(), 300),
            ("cap-files".into(), 300),
            ("cap-events".into(), 300),
        ],
        vec![],
    );
    let (mut tokens, mut cache, mut budget, mut state) = (
        tok("access-1"),
        CaptchaCache::new(),
        Budget(20),
        RunState::default(),
    );

    let mut root = op("DRV-01.root", "/drive/v1/files");
    root.captures = vec!["fileId".into()];
    for o in [
        op("ACC-02", "/drive/v1/about"),
        op("ACC-03", "/drive/v1/privilege/vip"),
        root,
        op("DRV-04", "/drive/v1/files/{fileId}"),
        op("EVT-01", "/drive/v1/events"),
    ] {
        let rec = run_one(
            &transport,
            &o,
            &mut tokens,
            &mut cache,
            &mut budget,
            &mut state,
        )
        .await;
        assert_eq!(rec.verdict, "CONFIRMED");
    }

    // 4 captcha calls (files cached for DRV-04) + 5 requests consumed.
    assert_eq!(budget.0, 11);
    assert_eq!(
        *transport.recorded_captchas.borrow(),
        vec![
            "GET:/drive/v1/about",
            "GET:/drive/v1/privilege/vip",
            "GET:/drive/v1/files",
            "GET:/drive/v1/events"
        ]
    );
    let sends = transport.recorded_sends.borrow();
    let got_captchas: Vec<&str> = sends.iter().map(|g| g.4.as_str()).collect();
    assert_eq!(
        got_captchas,
        vec![
            "cap-about",
            "cap-vip",
            "cap-files",
            "cap-files",
            "cap-events"
        ]
    );
    // The placeholder path was sent with the captured id, not the template.
    assert_eq!(
        sends[3].1,
        "https://drive.example.test/drive/v1/files/file-1"
    );
}

#[tokio::test]
async fn captures_chain_rows_and_scope_page_tokens_to_their_query() {
    let transport = MockTransport::new(
        vec![
            (
                StatusCode::OK,
                json!({
                    "files": [
                        {"id": "file-1", "kind": "drive#file", "name": "a.mp4"},
                        {"id": "folder-9", "kind": "drive#folder", "name": "vids"},
                        {"id": "zip-3", "kind": "drive#file", "name": "Pack.ZIP"}
                    ],
                    "next_page_token": "tok-small"
                }),
            ),
            (
                StatusCode::OK,
                json!({"files": [{"id": "child-1", "kind": "drive#file", "name": "b.txt"}]}),
            ),
            (
                StatusCode::OK,
                json!({"files": [{"id": "page2-1", "kind": "drive#file", "name": "c.txt"}]}),
            ),
            (
                StatusCode::OK,
                json!({"shares": [{"id": "share-7"}], "next_page_token": "tok-share"}),
            ),
        ],
        vec![("cap-files".into(), 600), ("cap-share".into(), 600)],
        vec![],
    );
    let (mut tokens, mut cache, mut budget, mut state) = (
        tok("access-1"),
        CaptchaCache::new(),
        Budget(20),
        RunState::default(),
    );

    let mut root = op("DRV-01.small", "/drive/v1/files");
    root.query = Some("limit=2&parent_id=*".into());
    root.list = Some("files".into());
    root.captures = vec![
        "fileId".into(),
        "folderId".into(),
        "zipFileId".into(),
        "pageToken".into(),
    ];
    let rec = run_one(
        &transport,
        &root,
        &mut tokens,
        &mut cache,
        &mut budget,
        &mut state,
    )
    .await;
    assert_eq!(
        rec.pagination
            .as_ref()
            .map(|p| (p.collection_path.as_str(), p.next_page_token_present)),
        Some(("$.files[]", true))
    );

    let mut child = op("DRV-01.child", "/drive/v1/files");
    child.query = Some("parent_id={folderId}&limit=100".into());
    child.list = Some("files".into());
    let rec = run_one(
        &transport,
        &child,
        &mut tokens,
        &mut cache,
        &mut budget,
        &mut state,
    )
    .await;
    assert_eq!(rec.verdict, "CONFIRMED");
    assert_eq!(rec.query_params, vec!["limit", "parent_id"]);
    assert!(
        transport.recorded_sends.borrow()[1]
            .1
            .contains("parent_id=folder-9")
    );

    let mut page2 = op("DRV-01.page2", "/drive/v1/files");
    page2.query = Some("limit=2&parent_id=*&page_token={pageToken}".into());
    page2.list = Some("files".into());
    let rec = run_one(
        &transport,
        &page2,
        &mut tokens,
        &mut cache,
        &mut budget,
        &mut state,
    )
    .await;
    assert!(
        transport.recorded_sends.borrow()[2]
            .1
            .contains("page_token=tok-small")
    );
    assert_eq!(rec.verdict, "CONFIRMED");

    let mut shares = op("SHR-03.list", "/drive/v1/share/list");
    shares.query = Some("limit=100".into());
    shares.list = Some("shares".into());
    shares.captures = vec!["shareId".into()];
    run_one(
        &transport,
        &shares,
        &mut tokens,
        &mut cache,
        &mut budget,
        &mut state,
    )
    .await;
    // A row paginating a different query cannot borrow the files token.
    let mut other_page = op("SHR-03.page2", "/drive/v1/share/list");
    other_page.query = Some("limit=100&page_token={pageToken}".into());
    let rec = run_one(
        &transport,
        &other_page,
        &mut tokens,
        &mut cache,
        &mut budget,
        &mut state,
    )
    .await;
    assert_eq!(rec.verdict, "NOT_AVAILABLE");
    assert_eq!(transport.recorded_sends.borrow().len(), 4);
}


