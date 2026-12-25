#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
// INTEGRATION NOTE (human): these tests import
// `mypikpak_provider_pikpak::transport::oss`, which requires adding
// `pub mod oss;` to `crates/provider-pikpak/src/transport/mod.rs`.
// All inputs are synthetic ("synthetic-*" / "STS.*"); no real credentials,
// buckets, keys or signatures appear here.

use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

use mypikpak_core::transfers::part_parallelism;
use mypikpak_provider_pikpak::transport::{
    ObjectCredentials, ObjectError, ObjectPart, ObjectStorage, SecretText, TransportError,
    oss::{
        self, OssHttpPort, OssHttpRequest, OssHttpResponse, OssObjectStorage, SubResource,
        canonical_string, canonicalized_resource, complete_xml, content_md5, rfc1123_gm, sign,
        xml_tag_value,
    },
};
use mypikpak_provider_pikpak::wire::resumable::{ProbeWire, parse_probe};

const SYNTHETIC_SECRET: &str = "synthetic-secret";
const SYNTHETIC_AKID: &str = "STS.synthetic-access-key-id";
const SYNTHETIC_TOKEN: &str = "STS.synthetic-token";
const SYNTHETIC_DATE: &str = "Tue, 25 Nov 2025 10:11:12 GMT";
const SYNTHETIC_EPOCH: i64 = 1_764_065_472;
const SYNTHETIC_KEY: &str = "upload_tmp/synthetic file.bin";

// --- canonical StringToSign layout -------------------------------------------

#[test]
fn canonical_string_has_exact_v1_layout() {
    // Deliberately unsorted, mixed-case, untrimmed and polluted with
    // non-x-oss headers: only x-oss-* survive, lowercase, sorted, trimmed.
    let headers = [
        ("X-OSS-User-Agent", "synthetic-ua"),
        ("content-type", "application/octet-stream"),
        ("x-oss-security-token", SYNTHETIC_TOKEN),
        ("x-oss-date", "  Tue, 25 Nov 2025 10:11:12 GMT  "),
        ("Date", "ignored line"),
    ];
    let resource =
        "/synthetic-bucket/upload_tmp/synthetic-key?partNumber=2&uploadId=synthetic-upload-id";
    let string_to_sign = canonical_string(
        "PUT",
        "synthetic-md5",
        "application/octet-stream",
        SYNTHETIC_DATE,
        &headers,
        resource,
    );
    assert_eq!(
        string_to_sign,
        "PUT\nsynthetic-md5\napplication/octet-stream\nTue, 25 Nov 2025 10:11:12 GMT\n\
         x-oss-date:Tue, 25 Nov 2025 10:11:12 GMT\n\
         x-oss-security-token:STS.synthetic-token\n\
         x-oss-user-agent:synthetic-ua\n\
         /synthetic-bucket/upload_tmp/synthetic-key?partNumber=2&uploadId=synthetic-upload-id"
    );
    // The header block's final \n separates it from the resource, so the
    // string never ends in a newline and never carries a blank line there.
    assert!(!string_to_sign.ends_with('\n'));
}

#[test]
fn canonical_string_without_headers_has_empty_oss_block() {
    let string_to_sign = canonical_string("GET", "", "", SYNTHETIC_DATE, &[], "/b/k");
    assert_eq!(
        string_to_sign,
        "GET\n\n\nTue, 25 Nov 2025 10:11:12 GMT\n/b/k"
    );
}

#[test]
fn signature_is_base64_hmac_sha1_with_the_golden_constant() {
    // The StringToSign built here, with the synthetic secret. Golden value
    // produced independently with `openssl dgst -sha1 -hmac synthetic-secret`
    // (documented constant; regenerate with the same command on rebuild).
    let string_to_sign = canonical_string(
        "PUT",
        "synthetic-md5",
        "application/octet-stream",
        SYNTHETIC_DATE,
        &[
            ("x-oss-user-agent", "synthetic-ua"),
            ("x-oss-security-token", SYNTHETIC_TOKEN),
            ("x-oss-date", SYNTHETIC_DATE),
        ],
        "/synthetic-bucket/upload_tmp/synthetic-key?partNumber=2&uploadId=synthetic-upload-id",
    );
    assert_eq!(
        sign(SYNTHETIC_SECRET, &string_to_sign),
        "GCl6BaX+4jvZU3gL6jP6r5mZlyg="
    );
}

#[test]
fn canonicalized_resource_sorts_subresources_and_renders_uploads() {
    assert_eq!(
        canonicalized_resource("synthetic-bucket", "upload_tmp/k", &[]),
        "/synthetic-bucket/upload_tmp/k"
    );
    // Sorted by name even when given unsorted (partNumber before uploadId).
    assert_eq!(
        canonicalized_resource(
            "synthetic-bucket",
            "upload_tmp/k",
            &[
                ("uploadId", Some("synthetic-upload-id")),
                ("partNumber", Some("2"))
            ]
        ),
        "/synthetic-bucket/upload_tmp/k?partNumber=2&uploadId=synthetic-upload-id"
    );
    // `uploads` renders bare in the signature (the wire URL uses `uploads=`).
    assert_eq!(
        canonicalized_resource("synthetic-bucket", "upload_tmp/k", &[("uploads", None)]),
        "/synthetic-bucket/upload_tmp/k?uploads"
    );
}

#[test]
fn rfc1123_dates_match_known_instants() {
    assert_eq!(rfc1123_gm(0), "Thu, 01 Jan 1970 00:00:00 GMT");
    assert_eq!(rfc1123_gm(SYNTHETIC_EPOCH), SYNTHETIC_DATE);
    assert_eq!(rfc1123_gm(1_773_532_799), "Sat, 14 Mar 2026 23:59:59 GMT");
    // Leap-day check for the civil-from-days conversion.
    assert_eq!(rfc1123_gm(1_709_164_800), "Thu, 29 Feb 2024 00:00:00 GMT");
}

#[test]
fn part_size_policy_table_and_over_78_gib_regression() {
    // TRF-U08 (UPL-FIX I-10): the official floor is 1 MiB, not 8 MiB.
    const MIB: u64 = 1 << 20;
    const GIB: u64 = 1 << 30;
    const TIB: u64 = 1 << 40;
    // 5 MiB -> 1 MiB floor
    assert_eq!(oss::oss_part_size(5 * MIB), MIB);
    // 1 GiB -> 1 MiB floor
    assert_eq!(oss::oss_part_size(GIB), MIB);
    // >78 GiB regression (80 GiB = 81920 MiB -> ceil(81920/10000) = 9 MiB)
    assert_eq!(oss::oss_part_size(80 * GIB), 9 * MIB);
    assert!(oss::oss_part_size(80 * GIB) > 8 * MIB);
    // 100 GiB -> ceil(102400 MiB / 10000) = 11 MiB
    assert_eq!(oss::oss_part_size(100 * GIB), 11 * MIB);
    assert!(100 * GIB <= 10_000 * oss::oss_part_size(100 * GIB));
    // 1 TiB -> ceil(1048576 MiB / 10000) = 105 MiB
    assert_eq!(oss::oss_part_size(TIB), 105 * MIB);
    assert!(TIB <= 10_000 * oss::oss_part_size(TIB));
}

#[test]
fn upl_i10_part_size_follows_official() {
    // TRF-U08: `max(1 MiB, ceil(size / 10000))` aligned to 1 MiB — the 1 MiB
    // floor holds to ~10.49 GB... exactly: up to 10_000 MiB; past it the
    // formula grows; and parallelism follows the official `getParallel`
    // table (5 up to 1 MiB, 3 up to 3 MiB, else 1).
    const MIB: u64 = 1 << 20;
    const GIB: u64 = 1 << 30;
    assert_eq!(oss::oss_part_size(0), MIB);
    assert_eq!(oss::oss_part_size(MIB), MIB);
    assert_eq!(oss::oss_part_size(9 * GIB), MIB);
    assert_eq!(oss::oss_part_size(11 * GIB), 2 * MIB);
    assert_eq!(oss::oss_part_size(40 * GIB), 5 * MIB);
    assert_eq!(oss::oss_part_size(78 * GIB), 8 * MIB);
    // Never exceeds the 10 000-part ceiling.
    assert!(100 * GIB <= 10_000 * oss::oss_part_size(100 * GIB));
    // Parallelism table (core `part_parallelism`, TRF-U08).
    assert_eq!(part_parallelism(MIB as usize), 5);
    assert_eq!(part_parallelism(2 * MIB as usize), 3);
    assert_eq!(part_parallelism(3 * MIB as usize), 3);
    assert_eq!(part_parallelism(8 * MIB as usize), 1);
    assert_eq!(part_parallelism(105 * MIB as usize), 1);
}

#[test]
fn complete_xml_sorts_out_of_order_parts_ascending() {
    let parts = vec![
        ObjectPart {
            part_number: 3,
            etag: "\"etag-3\"".to_owned(),
        },
        ObjectPart {
            part_number: 1,
            etag: "\"etag-1\"".to_owned(),
        },
        ObjectPart {
            part_number: 2,
            etag: "\"etag-2\"".to_owned(),
        },
    ];
    let xml = complete_xml(&parts);
    let p1 = xml.find("<PartNumber>1</PartNumber>").unwrap();
    let p2 = xml.find("<PartNumber>2</PartNumber>").unwrap();
    let p3 = xml.find("<PartNumber>3</PartNumber>").unwrap();
    assert!(p1 < p2 && p2 < p3);
}

#[test]
fn complete_xml_matches_the_observed_template() {
    let parts = vec![
        ObjectPart {
            part_number: 1,
            etag: "\"synthetic-etag-a\"".to_owned(),
        },
        ObjectPart {
            part_number: 2,
            etag: "\"synthetic&<etag>b\"".to_owned(),
        },
    ];
    let xml = complete_xml(&parts);
    assert!(
        xml.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<CompleteMultipartUpload>\n")
    );
    assert!(xml.contains(
        "<Part>\n<PartNumber>1</PartNumber>\n<ETag>\"synthetic-etag-a\"</ETag>\n</Part>\n"
    ));
    assert!(xml.contains("<ETag>\"synthetic&amp;&lt;etag&gt;b\"</ETag>"));
    assert!(xml.ends_with("</CompleteMultipartUpload>"));
}

#[test]
fn xml_tag_value_extracts_upload_ids() {
    let body = b"<InitiateMultipartUploadResult><Bucket>b</Bucket>\
         <Key>upload_tmp/k</Key><UploadId>synthetic-upload-id</UploadId>\
         </InitiateMultipartUploadResult>";
    assert_eq!(
        xml_tag_value(body, "UploadId").as_deref(),
        Some("synthetic-upload-id")
    );
    assert_eq!(xml_tag_value(body, "MissingTag"), None);
}

// --- OssObjectStorage request shapes (scripted port, no sockets) -------------

#[derive(Clone, Default)]
struct ScriptedPort {
    seen: Arc<Mutex<Vec<OssHttpRequest>>>,
    answers: Arc<Mutex<VecDeque<Result<OssHttpResponse, TransportError>>>>,
}

impl ScriptedPort {
    fn new(answers: Vec<Result<OssHttpResponse, TransportError>>) -> Self {
        Self {
            seen: Arc::new(Mutex::new(Vec::new())),
            answers: Arc::new(Mutex::new(answers.into())),
        }
    }

    /// Take every request the port has recorded so far.
    fn drain(&self) -> Vec<OssHttpRequest> {
        std::mem::take(&mut *self.seen.lock().unwrap())
    }
}

impl OssHttpPort for ScriptedPort {
    fn request<'a>(&'a self, request: OssHttpRequest) -> oss::OssHttpFuture<'a> {
        self.seen.lock().unwrap().push(request);
        let answer = self.answers.lock().unwrap().pop_front();
        Box::pin(async move { answer.unwrap_or(Err(TransportError)) })
    }
}

fn ok(
    status: u16,
    headers: &[(&str, &str)],
    body: &str,
) -> Result<OssHttpResponse, TransportError> {
    Ok(OssHttpResponse {
        status,
        headers: headers
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect(),
        body: body.as_bytes().to_vec(),
    })
}

fn credentials() -> ObjectCredentials {
    ObjectCredentials {
        bucket: "synthetic-bucket".to_owned(),
        endpoint: "synthetic-oss.example.invalid".to_owned(),
        cname: "upload-node.mypikpak.example.invalid".to_owned(),
        object_key: SecretText::new(SYNTHETIC_KEY),
        access_key_id: SecretText::new(SYNTHETIC_AKID),
        access_key_secret: SecretText::new(SYNTHETIC_SECRET),
        security_token: SecretText::new(SYNTHETIC_TOKEN),
        expiration: "2026-01-01T00:00:00Z".to_owned(),
    }
}

fn storage_with(port: ScriptedPort) -> OssObjectStorage {
    OssObjectStorage::new(Arc::new(port))
        .with_clock(Arc::new(|| SYNTHETIC_EPOCH))
        .with_user_agent("synthetic-ua")
}

fn header_names(request: &OssHttpRequest) -> Vec<String> {
    request
        .headers
        .iter()
        .map(|(name, _)| name.to_lowercase())
        .collect()
}

/// Recompute the expected Authorization from the captured request parts,
/// mirroring the documented V1 algorithm independently of the storage's
/// internal build step.
fn expected_authorization(request: &OssHttpRequest, subs: &[SubResource<'_>]) -> String {
    let date = request.header("x-oss-date").expect("x-oss-date");
    let md5 = request.header("content-md5").unwrap_or_default();
    let content_type = request.header("content-type").unwrap_or_default();
    let resource = canonicalized_resource("synthetic-bucket", SYNTHETIC_KEY, subs);
    let string_to_sign = canonical_string(
        &request.method,
        md5,
        content_type,
        date,
        &[
            ("x-oss-date", date),
            ("x-oss-security-token", SYNTHETIC_TOKEN),
            ("x-oss-user-agent", "synthetic-ua"),
        ],
        &resource,
    );
    format!(
        "OSS {SYNTHETIC_AKID}:{}",
        sign(SYNTHETIC_SECRET, &string_to_sign)
    )
}

#[tokio::test]
async fn initiate_posts_uploads_and_reads_the_xml_upload_id() {
    let port = ScriptedPort::new(vec![ok(
        200,
        &[("content-type", "application/xml")],
        "<InitiateMultipartUploadResult><Bucket>synthetic-bucket</Bucket>\
         <Key>upload_tmp/synthetic file.bin</Key>\
         <UploadId>synthetic-upload-id</UploadId></InitiateMultipartUploadResult>",
    )]);
    let storage = storage_with(port.clone());
    let upload_id = storage.initiate(&credentials()).await.expect("upload id");
    assert_eq!(upload_id, "synthetic-upload-id");

    let request = port.drain().pop().expect("one request");
    assert_eq!(request.method, "POST");
    assert!(
        request
            .url
            .starts_with("https://upload-node.mypikpak.example.invalid/")
    );
    assert!(request.url.contains("upload_tmp/synthetic%20file.bin"));
    assert!(request.url.ends_with("?uploads="));
    assert!(request.body.is_none());
    let names = header_names(&request);
    for required in [
        "authorization",
        "x-oss-date",
        "x-oss-security-token",
        "x-oss-user-agent",
        "content-type",
    ] {
        assert!(
            names.iter().any(|name| name == required),
            "missing {required}"
        );
    }
    assert!(!names.iter().any(|name| name == "content-md5"));
    assert_eq!(
        request.header("content-type"),
        Some("application/octet-stream")
    );
    let authorization = request.header("authorization").unwrap().to_owned();
    assert!(authorization.starts_with(&format!("OSS {SYNTHETIC_AKID}:")));
    assert_eq!(
        authorization,
        expected_authorization(&request, &[("uploads", None)])
    );
}

#[tokio::test]
async fn put_part_sends_the_raw_body_and_returns_the_etag() {
    let port = ScriptedPort::new(vec![ok(200, &[("etag", "\"synthetic-etag-2\"")], "")]);
    let storage = storage_with(port.clone());
    let etag = storage
        .put_part(
            &credentials(),
            "synthetic-upload-id",
            2,
            b"synthetic-part-bytes".to_vec().into(),
        )
        .await
        .expect("etag");
    assert_eq!(etag, "\"synthetic-etag-2\"");

    let request = port.drain().pop().expect("one request");
    assert_eq!(request.method, "PUT");
    assert!(
        request
            .url
            .ends_with("?partNumber=2&uploadId=synthetic-upload-id")
    );
    assert_eq!(request.body.as_deref(), Some(&b"synthetic-part-bytes"[..]));
    // Web evidence: no Content-MD5 line on part PUTs.
    let names = header_names(&request);
    assert!(!names.iter().any(|name| name == "content-md5"));
    let authorization = request.header("authorization").unwrap().to_owned();
    assert_eq!(
        authorization,
        expected_authorization(
            &request,
            &[
                ("partNumber", Some("2")),
                ("uploadId", Some("synthetic-upload-id"))
            ]
        )
    );
}

#[tokio::test]
async fn complete_posts_the_signed_xml_manifest() {
    let port = ScriptedPort::new(vec![ok(
        200,
        &[("content-type", "application/xml")],
        "<CompleteMultipartUploadResult><ETag>synthetic-final</ETag></CompleteMultipartUploadResult>",
    )]);
    let storage = storage_with(port.clone());
    storage
        .complete(
            &credentials(),
            "synthetic-upload-id",
            vec![ObjectPart {
                part_number: 1,
                etag: "\"synthetic-etag-1\"".to_owned(),
            }],
        )
        .await
        .expect("complete");

    let request = port.drain().pop().expect("one request");
    assert_eq!(request.method, "POST");
    assert!(request.url.ends_with("?uploadId=synthetic-upload-id"));
    assert_eq!(request.header("content-type"), Some("application/xml"));
    let body = request.body.as_deref().expect("xml body").to_vec();
    assert!(String::from_utf8_lossy(&body).contains("<PartNumber>1</PartNumber>"));
    // Complete carries Content-MD5 over the XML body (web-observed).
    let md5 = request
        .header("content-md5")
        .expect("content-md5")
        .to_owned();
    assert_eq!(md5, content_md5(&body));
    let authorization = request.header("authorization").unwrap().to_owned();
    assert_eq!(
        authorization,
        expected_authorization(&request, &[("uploadId", Some("synthetic-upload-id"))])
    );
}

#[tokio::test]
async fn abort_uses_delete_and_whole_put_uses_bare_put_with_md5() {
    let port = ScriptedPort::new(vec![ok(204, &[], ""), ok(200, &[], "")]);
    let storage = storage_with(port.clone());
    storage
        .abort(&credentials(), "synthetic-upload-id")
        .await
        .expect("abort");
    storage
        .put(&credentials(), b"synthetic-whole-body".to_vec().into())
        .await
        .expect("put");

    let seen = port.drain();
    assert_eq!(seen[0].method, "DELETE");
    assert!(seen[0].url.ends_with("?uploadId=synthetic-upload-id"));
    assert_eq!(seen[1].method, "PUT");
    assert!(!seen[1].url.contains('?'));
    let md5 = seen[1]
        .header("content-md5")
        .expect("content-md5")
        .to_owned();
    assert_eq!(md5, content_md5(b"synthetic-whole-body"));
    let authorization = seen[1].header("authorization").unwrap().to_owned();
    assert_eq!(authorization, expected_authorization(&seen[1], &[]));
}

#[tokio::test]
async fn http_status_and_lost_responses_map_to_object_errors() {
    let port = ScriptedPort::new(vec![
        Ok(OssHttpResponse {
            status: 403,
            headers: Vec::new(),
            body: Vec::new(),
        }),
        Err(TransportError),
        ok(200, &[], "<InitiateMultipartUploadResult/>"),
    ]);
    let storage = storage_with(port.clone());
    assert_eq!(
        storage.abort(&credentials(), "synthetic-upload-id").await,
        Err(ObjectError::Refused(
            mypikpak_provider_pikpak::upload_diag::RefusalMeta::new(403, None, None)
        ))
    );
    assert_eq!(
        storage.abort(&credentials(), "synthetic-upload-id").await,
        Err(ObjectError::NoResponse)
    );
    // A 2xx without a readable UploadId is a received-but-unusable answer.
    assert_eq!(
        storage.initiate(&credentials()).await,
        Err(ObjectError::Status(200))
    );
}

#[tokio::test]
async fn cname_flags_select_addressing_for_the_endpoint() {
    let port = ScriptedPort::new(vec![ok(200, &[], ""), ok(200, &[], ""), ok(200, &[], "")]);
    let storage = storage_with(port.clone());
    let mut credentials = credentials();
    credentials.endpoint = "https://synthetic-oss.example.invalid/".to_owned();
    credentials.object_key = SecretText::new("upload_tmp/safe-key");
    for flag in ["true", "false", ""] {
        credentials.cname = flag.to_owned();
        storage
            .put(&credentials, b"x".to_vec().into())
            .await
            .expect("put");
    }
    let requests = port.drain();
    assert_eq!(
        requests
            .iter()
            .map(|request| request.url.as_str())
            .collect::<Vec<_>>(),
        [
            "https://synthetic-oss.example.invalid/upload_tmp/safe-key",
            "https://synthetic-bucket.synthetic-oss.example.invalid/upload_tmp/safe-key",
            "https://synthetic-bucket.synthetic-oss.example.invalid/upload_tmp/safe-key",
        ],
    );
}

#[tokio::test]
async fn missing_probe_cname_parses_to_virtual_host_addressing() {
    let mut body = serde_json::json!({
        "file": { "phase": "PHASE_TYPE_PENDING" },
        "resumable": { "params": {
            "bucket": "synthetic-bucket",
            "endpoint": "synthetic-oss.example.invalid",
            "key": "upload_tmp/safe-key",
            "access_key_id": SYNTHETIC_AKID,
            "access_key_secret": SYNTHETIC_SECRET,
            "security_token": SYNTHETIC_TOKEN,
            "expiration": "2026-01-01T00:00:00Z",
        }},
        "task": { "id": "synthetic-task" },
    });
    let ProbeWire::Resumable { credentials, .. } = parse_probe(&body).expect("cname may be absent")
    else {
        panic!("expected resumable credentials");
    };
    assert_eq!(credentials.cname, "");

    let port = ScriptedPort::new(vec![ok(200, &[], "")]);
    storage_with(port.clone())
        .put(&credentials, b"x".to_vec().into())
        .await
        .expect("put");
    assert_eq!(
        port.drain().pop().expect("one request").url,
        "https://synthetic-bucket.synthetic-oss.example.invalid/upload_tmp/safe-key"
    );

    // Only absence defaults: an explicit value of the wrong type is invalid.
    for malformed in [
        serde_json::json!(null),
        serde_json::json!(1),
        serde_json::json!([]),
        serde_json::json!({}),
    ] {
        body["resumable"]["params"]["cname"] = malformed;
        assert!(parse_probe(&body).is_err());
    }
}

#[test]
fn debug_views_redact_every_secret() {
    let credentials = credentials();
    let rendered = format!("{credentials:?}");
    assert!(!rendered.contains(SYNTHETIC_SECRET));
    assert!(!rendered.contains(SYNTHETIC_TOKEN));
    assert!(!rendered.contains(SYNTHETIC_AKID));

    // A built request renders its URL redacted and its header values only
    // through the `SecretText` redaction.
    let request = OssHttpRequest {
        method: "PUT".to_owned(),
        url: format!("https://upload-node.mypikpak.example.invalid/{SYNTHETIC_KEY}"),
        headers: vec![
            (
                "authorization".to_owned(),
                SecretText::new(format!("OSS {SYNTHETIC_AKID}:GCl6BaX+4jvZU3gL6jP6r5mZlyg=")),
            ),
            (
                "x-oss-security-token".to_owned(),
                SecretText::new(SYNTHETIC_TOKEN),
            ),
        ],
        body: Some(b"synthetic".to_vec().into()),
    };
    let rendered = format!("{request:?}");
    assert!(rendered.contains("[REDACTED]"));
    assert!(!rendered.contains(SYNTHETIC_TOKEN));
    assert!(!rendered.contains(SYNTHETIC_AKID));
    assert!(!rendered.contains("synthetic file"));

    let storage = OssObjectStorage::new(Arc::new(ScriptedPort::default()))
        .with_clock(Arc::new(|| SYNTHETIC_EPOCH));
    let rendered = format!("{storage:?}");
    assert!(!rendered.contains(SYNTHETIC_SECRET));
}
