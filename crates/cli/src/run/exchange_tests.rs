use super::*;
use crate::testing::{self, FakeHost};
use mypikpak_domain::{
    control::{AppFrame, ControlEvent, ControlRow, EntryRow, PROTOCOL_VERSION},
    drive::EntryCategory,
};

fn invoke(host: &FakeHost, args: &[&str]) -> (u8, String) {
    let args: Vec<String> = args.iter().map(|s| (*s).into()).collect();
    let mut input = Input {
        lines: &mut std::io::Cursor::new(Vec::<u8>::new()),
        terminal: false,
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = run(
        &args,
        &mut input,
        host,
        &mut Output::new(&mut out, &mut err, false),
    );
    (code, String::from_utf8(out).unwrap())
}
#[test]
fn cli_r2_a_switched_off_app_is_not_started() {
    let mut host = FakeHost::new();
    host.enabled = false;
    let (code, body) = invoke(&host, &["status", "--json"]);
    assert_eq!(code, 5);
    assert_eq!(host.starts.get(), 0);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&body).unwrap()["error"]["code"],
        "cli_disabled"
    );
}
#[test]
fn cli_r3_an_elevated_client_never_starts_the_app() {
    let host = FakeHost::new();
    assert_eq!(invoke(&host, &["status"]).0, 8);
    assert_eq!(host.starts.get(), 0);
}
#[test]
fn cli_r8_rm_without_a_terminal_needs_yes() {
    let host = FakeHost::new();
    assert_eq!(invoke(&host, &["rm", "/x"]).0, 5);
    assert_eq!(host.starts.get(), 0);
    assert_eq!(invoke(&host, &["transfers", "cancel", "--all"]).0, 5);
}
#[test]
fn cli_r8_a_dry_run_needs_no_confirmation() {
    let host = FakeHost::new();
    let server = testing::server(&host.name, &["one"], PROTOCOL_VERSION, vec![]);
    assert_eq!(
        invoke(&host, &["rm", "/x", "--dry-run", "--no-launch"]).0,
        0
    );
    assert!(
        matches!(&server.join().unwrap()[0], ControlRequest::Rm { write, .. } if write.dry_run)
    );
}
#[test]
fn cli_r10_json_is_exactly_one_document_also_for_an_error() {
    let host = FakeHost::new();
    let (code, body) = invoke(&host, &["--json", "bad-command"]);
    assert_eq!(code, 2);
    let value: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert!(value.get("error").is_some());
    assert_eq!(body.lines().count(), 1);
}
#[test]
fn cli_r10_follow_prints_one_line_per_change() {
    let host = FakeHost::new();
    let row = ControlRow::Entry(EntryRow {
        id: "1".into(),
        name: "x".into(),
        category: EntryCategory::Video,
        path: None,
        size_bytes: None,
        modified_at: None,
    });
    let events = vec![
        AppFrame::Event(ControlEvent::Changed(row.clone())),
        AppFrame::Event(ControlEvent::Changed(row)),
    ];
    let server = testing::server(&host.name, &["one"], PROTOCOL_VERSION, events);
    let (code, body) = invoke(
        &host,
        &["download", "/x", "--follow", "--json", "--no-launch"],
    );
    assert_eq!(code, 0);
    let lines: Vec<_> = body
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
        .collect();
    assert_eq!(lines.len(), 3);
    assert!(lines[0].get("change").is_some());
    assert!(lines[1].get("change").is_some());
    server.join().unwrap();
}
#[test]
fn cli_r12_a_lost_connection_is_tried_again_at_the_same_instance_only() {
    let host = FakeHost::new();
    let server = testing::server(&host.name, &["one", "one"], PROTOCOL_VERSION, vec![]);
    assert_eq!(invoke(&host, &["mkdir", "/x", "--no-launch"]).0, 0);
    let requests = server.join().unwrap();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0], requests[1]);
}
#[test]
fn cli_r12_another_instance_gives_outcome_unknown() {
    let host = FakeHost::new();
    let server = testing::server(&host.name, &["one", "two"], PROTOCOL_VERSION, vec![]);
    let (code, body) = invoke(&host, &["mkdir", "/x", "--json", "--no-launch"]);
    assert_eq!(code, 1);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&body).unwrap()["error"]["code"],
        "outcome_unknown"
    );
    assert_eq!(server.join().unwrap().len(), 1);
}
#[test]
fn cli_r1_another_protocol_says_version_mismatch() {
    let host = FakeHost::new();
    let server = testing::server(&host.name, &["one"], PROTOCOL_VERSION + 1, vec![]);
    let (code, body) = invoke(&host, &["status", "--json", "--no-launch"]);
    assert_eq!(code, 8);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&body).unwrap()["error"]["code"],
        "version_mismatch"
    );
    assert!(server.join().unwrap().is_empty());
}
