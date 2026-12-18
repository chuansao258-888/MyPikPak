#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! MED-01 wire and adapter fixtures (synthetic, offline).

mod common;

use common::p6::*;
use mypikpak_core::playback::PlaybackRemote;
use mypikpak_domain::{
    error::DomainError,
    playback::{EntryId, ServerSubtitleMatch},
};
use mypikpak_provider_pikpak::{ApiHost, PikPakPlayback, wire::subtitle::decode_subtitles};
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};

fn row() -> Value {
    json!({"gcid":"SUBGCID","cid":"SUBGCID","url":"https://subtitle.invalid/a.ass?Signature=synthetic",
        "ext":"ass","name":"synthetic","duration":1234,"languages":[""],"source":2,
        "score":0.5,"fingerprintf_score":7})
}

fn envelope(data: Value) -> Value {
    json!({"code":0,"data":data,"result":"ok"})
}

fn step(status: u16, body: Value) -> Step {
    Step {
        host: ApiHost::Drive,
        path: "/oracle/subtitle",
        segments: vec![],
        query: vec![
            ("gcid", "VIDEOGCID"),
            ("name", "movie 1.mp4"),
            ("duration", "60000"),
        ],
        status,
        body,
    }
}

fn adapter(script: &Script) -> PikPakPlayback<Script, ZeroSleeper> {
    PikPakPlayback::with_sleeper_and_token_source(
        script.clone(),
        ZeroSleeper,
        Arc::new(|| Some("h".into())),
    )
}

async fn query(script: &Script) -> Result<Vec<ServerSubtitleMatch>, DomainError> {
    let adapter = adapter(script);
    tokio::time::timeout(
        Duration::from_secs(5),
        adapter.server_subtitles("a", "VIDEOGCID", "movie 1.mp4", 60_000),
    )
    .await
    .expect("query finishes")
}

#[tokio::test]
async fn sends_the_three_parameters_and_decodes_every_key() {
    let script = Script::new(vec![step(200, envelope(json!([row()])))]);
    let matches = query(&script).await.unwrap();
    script.done();
    assert_eq!(matches.len(), 1);
    let found = &matches[0];
    assert_eq!(
        (found.gcid.as_str(), found.cid.as_str()),
        ("SUBGCID", "SUBGCID")
    );
    assert_eq!(
        (found.ext.as_str(), found.name.as_str()),
        ("ass", "synthetic")
    );
    assert_eq!(found.duration, Some(1234));
    assert_eq!(found.languages, vec![String::new()]);
    assert_eq!(found.source, Some(2));
    assert_eq!(found.score, Some(0.5));
    assert_eq!(found.fingerprintf_score, Some(7.0));
    assert!(!format!("{found:?}").contains("Signature"));
}

#[tokio::test]
async fn empty_data_is_a_normal_empty_list() {
    let script = Script::new(vec![step(200, envelope(json!([])))]);
    assert_eq!(query(&script).await.unwrap(), Vec::new());
    script.done();
}

#[test]
fn only_the_misspelled_score_key_is_read_and_numbers_accept_strings() {
    let mut spelled = row();
    spelled
        .as_object_mut()
        .unwrap()
        .remove("fingerprintf_score");
    spelled["fingerprint_score"] = json!(9);
    spelled["duration"] = json!("99");
    spelled["source"] = json!("3");
    spelled["score"] = json!("1.5");
    let found = decode_subtitles(&envelope(json!([spelled]))).unwrap();
    assert_eq!(found[0].fingerprintf_score, None);
    assert_eq!(found[0].duration, Some(99));
    assert_eq!(found[0].source, Some(3));
    assert_eq!(found[0].score, Some(1.5));
}

#[test]
fn unusable_rows_are_skipped_and_broken_envelopes_rejected() {
    let mut insecure = row();
    insecure["url"] = json!("http://subtitle.invalid/a.ass");
    let mut unnamed = row();
    unnamed["name"] = json!("");
    let found = decode_subtitles(&envelope(json!([insecure, unnamed, "junk", row()]))).unwrap();
    assert_eq!(found.len(), 1);
    for broken in [
        json!({"data":[],"result":"ok"}),
        json!({"code":1,"data":[],"result":"ok"}),
        json!({"code":0,"result":"ok"}),
        json!({"code":0,"data":null}),
    ] {
        assert!(decode_subtitles(&broken).is_err(), "{broken}");
    }
}

#[tokio::test]
async fn failures_map_through_the_drive_gateway_envelope() {
    let cases = [
        (
            401,
            json!({"error":"unauthenticated"}),
            DomainError::AuthExpired,
        ),
        (403, json!({}), DomainError::PermissionDenied),
        (
            400,
            json!({"error":"invalid_argument"}),
            DomainError::InvalidInput,
        ),
        (
            200,
            json!({"code":5,"result":"error"}),
            DomainError::DriveInvalidResponse,
        ),
        (
            200,
            json!({"error":"unauthenticated"}),
            DomainError::AuthExpired,
        ),
    ];
    for (status, body, expected) in cases {
        let script = Script::new(vec![step(status, body)]);
        assert_eq!(
            query(&script).await.unwrap_err(),
            expected,
            "status {status}"
        );
        script.done();
    }
}

#[tokio::test]
async fn missing_parameters_send_nothing() {
    let script = Script::new(vec![]);
    let adapter = adapter(&script);
    for (gcid, name, duration) in [("", "n.mp4", 1), ("g", "", 1), ("g", "n.mp4", 0)] {
        assert_eq!(
            adapter
                .server_subtitles("a", gcid, name, duration)
                .await
                .unwrap_err(),
            DomainError::InvalidInput
        );
    }
    assert!(script.calls.lock().unwrap().is_empty());
}

#[tokio::test]
async fn content_id_prefers_params_gcid_then_hash() {
    let entry = EntryId("media-1".into());
    for (body, expected) in [
        (
            json!({"id":"media-1","hash":"H","params":{"gcid":"G"}}),
            Ok("G".to_owned()),
        ),
        (json!({"id":"media-1","hash":"H"}), Ok("H".to_owned())),
        (
            json!({"id":"media-1"}),
            Err(DomainError::SubtitleUnavailable),
        ),
    ] {
        let script = Script::new(vec![media_step_body("media-1", vec![], body)]);
        assert_eq!(adapter(&script).content_id("a", &entry).await, expected);
        script.done();
    }
}
