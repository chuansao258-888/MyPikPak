use super::*;
use serde_json::json;
use std::{cell::RefCell, collections::VecDeque};

/// Positions: method, url, resolved body, access token, captcha token.
type SentRequest = (String, String, Option<Value>, String, String);

struct MockTransport {
    responses: RefCell<VecDeque<(StatusCode, String, Value)>>,
    captcha_responses: RefCell<VecDeque<Result<(String, u64)>>>,
    refresh_responses: RefCell<VecDeque<Result<Tokens>>>,
    recorded_sends: RefCell<Vec<SentRequest>>,
    recorded_captchas: RefCell<Vec<String>>,
    refresh_calls: RefCell<u32>,
}

impl MockTransport {
    fn new(
        responses: Vec<(StatusCode, Value)>,
        captchas: Vec<(String, u64)>,
        refreshes: Vec<Tokens>,
    ) -> Self {
        Self {
            responses: RefCell::new(
                responses
                    .into_iter()
                    .map(|(s, v)| (s, v.to_string(), v))
                    .collect(),
            ),
            captcha_responses: RefCell::new(captchas.into_iter().map(Ok).collect()),
            refresh_responses: RefCell::new(refreshes.into_iter().map(Ok).collect()),
            recorded_sends: RefCell::new(Vec::new()),
            recorded_captchas: RefCell::new(Vec::new()),
            refresh_calls: RefCell::new(0),
        }
    }
}

impl ProbeTransport for MockTransport {
    async fn send(
        &self,
        method: &str,
        url: &str,
        body: Option<&Value>,
        access: &str,
        captcha: &str,
    ) -> Result<(StatusCode, String, Value)> {
        self.recorded_sends.borrow_mut().push((
            method.into(),
            url.into(),
            body.cloned(),
            access.into(),
            captcha.into(),
        ));
        Ok(self
            .responses
            .borrow_mut()
            .pop_front()
            .expect("scripted response"))
    }

    async fn init_captcha(
        &self,
        _access: &str,
        action: &str,
        _prev: &str,
    ) -> Result<(String, u64)> {
        self.recorded_captchas.borrow_mut().push(action.into());
        self.captcha_responses
            .borrow_mut()
            .pop_front()
            .expect("scripted captcha")
    }

    async fn refresh_tokens(&self, _previous: Tokens) -> Result<Tokens> {
        *self.refresh_calls.borrow_mut() += 1;
        self.refresh_responses
            .borrow_mut()
            .pop_front()
            .expect("scripted refresh")
    }

    async fn send_range(&self, _url: &str, _range: &str) -> Result<(StatusCode, bool, usize)> {
        Ok((StatusCode::PARTIAL_CONTENT, true, 16))
    }
}

fn op(id: &str, path: &str) -> Operation {
    Operation {
        id: id.into(),
        method: "GET".into(),
        host: "drive".into(),
        path: path.into(),
        query: None,
        body: None,
        list: None,
        captures: vec![],
        filter_honoured: None,
        range: None,
        source: "OFFICIAL".into(),
        read_only: true,
    }
}

fn tok(access: &str) -> Tokens {
    Tokens {
        access_token: access.into(),
        refresh_token: "refresh-1".into(),
        access_expires_at: 9999,
        refresh_expires_at: None,
    }
}

async fn run_one(
    transport: &MockTransport,
    operation: &Operation,
    tokens: &mut Tokens,
    cache: &mut CaptchaCache,
    budget: &mut Budget,
    state: &mut RunState,
) -> EvidenceRecord {
    execute(
        operation,
        transport,
        "drive.example.test",
        tokens,
        cache,
        budget,
        state,
        1000,
    )
    .await
}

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

#[tokio::test]
async fn captcha_action_names_the_resolved_path_and_query_values_get_encoded() {
    let transport = MockTransport::new(
        vec![
            (
                StatusCode::OK,
                json!({"tasks": [{"id": "task-7"}], "next_page_token": "pg+1/2=3"}),
            ),
            (StatusCode::OK, json!({"id": "task-7"})),
            (StatusCode::OK, json!({"tasks": []})),
        ],
        vec![("cap-list".into(), 600), ("cap-detail".into(), 600)],
        vec![],
    );
    let (mut tokens, mut cache, mut budget, mut state) = (
        tok("access-1"),
        CaptchaCache::new(),
        Budget(20),
        RunState::default(),
    );

    let mut list = op("CLD-02.small", "/drive/v1/tasks");
    list.query = Some("limit=2".into());
    list.list = Some("tasks".into());
    list.captures = vec!["taskId".into(), "pageToken".into()];
    run_one(
        &transport,
        &list,
        &mut tokens,
        &mut cache,
        &mut budget,
        &mut state,
    )
    .await;

    let detail = op("CLD-03.detail", "/drive/v1/tasks/{taskId}");
    run_one(
        &transport,
        &detail,
        &mut tokens,
        &mut cache,
        &mut budget,
        &mut state,
    )
    .await;

    let mut page2 = op("CLD-02.page2", "/drive/v1/tasks");
    page2.query = Some("limit=2&page_token={pageToken}".into());
    page2.list = Some("tasks".into());
    run_one(
        &transport,
        &page2,
        &mut tokens,
        &mut cache,
        &mut budget,
        &mut state,
    )
    .await;

    assert_eq!(
        *transport.recorded_captchas.borrow(),
        vec!["GET:/drive/v1/tasks", "GET:/drive/v1/tasks/task-7"]
    );
    let sends = transport.recorded_sends.borrow();
    assert_eq!(
        sends[1].1,
        "https://drive.example.test/drive/v1/tasks/task-7"
    );
    assert_eq!(sends[1].4, "cap-detail");
    assert_eq!(
        sends[2].1,
        "https://drive.example.test/drive/v1/tasks?limit=2&page_token=pg%2B1%2F2%3D3"
    );
}

#[tokio::test]
async fn unresolved_placeholder_never_sends_a_request() {
    let transport = MockTransport::new(vec![], vec![], vec![]);
    let (mut tokens, mut cache, mut budget, mut state) = (
        tok("access-1"),
        CaptchaCache::new(),
        Budget(20),
        RunState::default(),
    );
    let detail = op("DRV-04", "/drive/v1/files/{fileId}");
    let rec = run_one(
        &transport,
        &detail,
        &mut tokens,
        &mut cache,
        &mut budget,
        &mut state,
    )
    .await;
    assert_eq!(rec.verdict, "NOT_AVAILABLE");
    assert_eq!(budget.0, 20);
    assert!(transport.recorded_sends.borrow().is_empty());
    assert!(transport.recorded_captchas.borrow().is_empty());
}

#[tokio::test]
async fn read_post_body_is_sent_resolved_and_recorded_by_key_name() {
    let transport = MockTransport::new(
        vec![(
            StatusCode::OK,
            json!({"data": {"file-1": {"share_id": "s"}}}),
        )],
        vec![("cap-share-status".into(), 600)],
        vec![],
    );
    let (mut tokens, mut cache, mut budget, mut state) = (
        tok("access-1"),
        CaptchaCache::new(),
        Budget(20),
        RunState::default(),
    );
    state.values.insert("fileId".into(), "file-1".into());
    let mut row = op("SHR-05", "/drive/v1/share/status/files");
    row.method = "POST".into();
    row.body = Some(json!({"file_ids": ["{fileId}"], "zone": "global"}));
    let rec = run_one(
        &transport,
        &row,
        &mut tokens,
        &mut cache,
        &mut budget,
        &mut state,
    )
    .await;
    assert_eq!(rec.verdict, "CONFIRMED");
    assert_eq!(rec.body_keys, vec!["file_ids", "zone"]);
    let sends = transport.recorded_sends.borrow();
    assert_eq!(sends[0].0, "POST");
    assert_eq!(
        sends[0].2,
        Some(json!({"file_ids": ["file-1"], "zone": "global"}))
    );
    assert_eq!(
        sends[0].1,
        "https://drive.example.test/drive/v1/share/status/files"
    );
}

#[tokio::test]
async fn blocked_record_keeps_the_server_reason() {
    let transport = MockTransport::new(
        vec![(
            StatusCode::BAD_REQUEST,
            json!({
                "error": "invalid_argument",
                "error_code": 5,
                "error_description": "include.path: required field was empty"
            }),
        )],
        vec![("cap-arc".into(), 600)],
        vec![],
    );
    let (mut tokens, mut cache, mut budget, mut state) = (
        tok("access-1"),
        CaptchaCache::new(),
        Budget(20),
        RunState::default(),
    );
    let mut row = op("ARC-01", "/decompress/v1/list");
    row.method = "POST".into();
    row.body = Some(json!({}));
    let rec = run_one(
        &transport,
        &row,
        &mut tokens,
        &mut cache,
        &mut budget,
        &mut state,
    )
    .await;
    assert_eq!(rec.verdict, "BLOCKED");
    assert_eq!(
        rec.error
            .as_ref()
            .and_then(|error| error.error_description.as_deref()),
        Some("include.path: required field was empty")
    );
}

#[tokio::test]
async fn captcha_error_retries_once_and_enforces_budget_one() {
    let transport = MockTransport::new(
        vec![
            (StatusCode::BAD_REQUEST, json!({"error": "captcha_invalid"})),
            (StatusCode::OK, json!({"files": []})),
            (
                StatusCode::BAD_REQUEST,
                json!({"error": "captcha_required"}),
            ),
            (
                StatusCode::BAD_REQUEST,
                json!({"error": "captcha_required"}),
            ),
        ],
        vec![
            ("cap-1".into(), 600),
            ("cap-2".into(), 600),
            ("cap-3".into(), 600),
            ("cap-4".into(), 600),
        ],
        vec![],
    );
    let (mut tokens, mut cache, mut budget, mut state) = (
        tok("access-1"),
        CaptchaCache::new(),
        Budget(20),
        RunState::default(),
    );

    let first = run_one(
        &transport,
        &op("DRV-01.root", "/drive/v1/files"),
        &mut tokens,
        &mut cache,
        &mut budget,
        &mut state,
    )
    .await;
    assert_eq!(first.verdict, "CONFIRMED");
    assert_eq!(first.http_status_class.as_deref(), Some("2xx"));

    let second = run_one(
        &transport,
        &op("ACC-02", "/drive/v1/about"),
        &mut tokens,
        &mut cache,
        &mut budget,
        &mut state,
    )
    .await;
    assert_eq!(second.verdict, "BLOCKED");
    assert_eq!(second.http_status_class.as_deref(), Some("4xx"));
    assert_eq!(transport.recorded_sends.borrow().len(), 4);
    assert_eq!(transport.recorded_captchas.borrow().len(), 4);
}

#[tokio::test]
async fn refreshes_once_on_401_and_unauthenticated() {
    let transport = MockTransport::new(
        vec![
            (StatusCode::UNAUTHORIZED, json!({"error": "unauthorized"})),
            (StatusCode::OK, json!({"quotas": {}})),
            (StatusCode::FORBIDDEN, json!({"error": "unauthenticated"})),
            (StatusCode::FORBIDDEN, json!({"error": "unauthenticated"})),
        ],
        vec![("cap-about".into(), 600), ("cap-vip".into(), 600)],
        vec![tok("access-2"), tok("access-3")],
    );
    let (mut tokens, mut cache, mut budget, mut state) = (
        tok("access-1"),
        CaptchaCache::new(),
        Budget(20),
        RunState::default(),
    );

    let rec1 = run_one(
        &transport,
        &op("ACC-02", "/drive/v1/about"),
        &mut tokens,
        &mut cache,
        &mut budget,
        &mut state,
    )
    .await;
    assert_eq!(rec1.verdict, "CONFIRMED");
    assert_eq!(tokens.access_token, "access-2");

    let rec2 = run_one(
        &transport,
        &op("ACC-03", "/drive/v1/privilege/vip"),
        &mut tokens,
        &mut cache,
        &mut budget,
        &mut state,
    )
    .await;
    assert_eq!(rec2.verdict, "BLOCKED");
    assert_eq!(*transport.refresh_calls.borrow(), 2);
    let sends = transport.recorded_sends.borrow();
    let access: Vec<&str> = sends.iter().map(|g| g.3.as_str()).collect();
    assert_eq!(access, vec!["access-1", "access-2", "access-2", "access-3"]);
}

#[test]
fn routes_declared_hosts() {
    let identity = Identity {
        client_id: "cid".into(),
        client_version: "1.0.0".into(),
        package_name: "com.test".into(),
        shield_captcha_timestamp: "1".into(),
        user_host: "user.example.test".into(),
        drive_host: "drive.example.test".into(),
        redirect_uri: "https://local.example.test/auth".into(),
        captcha_salts: vec!["s".into()],
    };
    assert_eq!(base_host(&identity, "user"), "user.example.test");
    assert_eq!(base_host(&identity, "drive"), "drive.example.test");
}

#[test]
fn page_key_ignores_only_the_page_token_parameter() {
    let mut op = op("X", "/drive/v1/files");
    op.query = Some("limit=2&parent_id=*&page_token={pageToken}".into());
    assert_eq!(
        manifest::page_key(&op),
        "/drive/v1/files?limit=2&parent_id=*"
    );
    op.query = Some("limit=2&parent_id=*".into());
    assert_eq!(
        manifest::page_key(&op),
        "/drive/v1/files?limit=2&parent_id=*"
    );
}
