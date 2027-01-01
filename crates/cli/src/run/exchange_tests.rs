use super::*;
use crate::testing::{self, FakeHost};
use mypikpak_domain::{
    control::{AppFrame, ControlEvent, ControlRow, EntryRow, ItemRow, PROTOCOL_VERSION},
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

fn invoke_in(host: &FakeHost, args: &[&str], stdin: &[u8]) -> (u8, String, String) {
    let args: Vec<String> = args.iter().map(|s| (*s).into()).collect();
    let mut input = Input {
        lines: &mut std::io::Cursor::new(stdin.to_vec()),
        terminal: false,
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = run(
        &args,
        &mut input,
        host,
        &mut Output::new(&mut out, &mut err, false),
    );
    (
        code,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
    )
}

#[test]
fn cli_r18_a_share_ends_on_a_day_or_after_days() {
    for (option, value, expected_days, expected_until) in [
        ("--days", "7", Some(7), None),
        ("--until", "2027-03-01", None, Some("2027-03-01")),
    ] {
        let host = FakeHost::new();
        let server = testing::server(&host.name, &["one"], PROTOCOL_VERSION, vec![]);
        assert_eq!(
            invoke(
                &host,
                &[
                    "shares",
                    "create",
                    "/a",
                    option,
                    value,
                    "--yes",
                    "--no-launch"
                ]
            )
            .0,
            0
        );
        assert!(
            matches!(&server.join().unwrap()[0], ControlRequest::ShareCreate { days, until, .. }
            if *days == expected_days && until.as_deref() == expected_until)
        );
    }
    let host = FakeHost::new();
    assert_eq!(
        invoke(
            &host,
            &[
                "shares",
                "create",
                "/a",
                "--days",
                "7",
                "--until",
                "2027-03-01",
                "--yes"
            ]
        )
        .0,
        2
    );
    assert_eq!(
        invoke(
            &host,
            &["shares", "create", "/a", "--until", "2027-02-30", "--yes"]
        )
        .0,
        2
    );
    assert_eq!(host.starts.get(), 0);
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
        id: Some("1".into()),
        name: "x".into(),
        category: EntryCategory::Video,
        path: None,
        size_bytes: None,
        modified_at: None,
        purge_at: None,
        old_path: None,
        starred: None,
    });
    let events = vec![
        AppFrame::Event(ControlEvent::Changed(Box::new(row.clone()))),
        AppFrame::Event(ControlEvent::Changed(Box::new(row))),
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
fn cli_r10_after_follow_the_answer_shows_how_each_item_ended() {
    let item = |name: &str, message: &str| {
        ControlRow::Item(ItemRow {
            item: name.into(),
            code: None,
            message: Some(message.into()),
        })
    };
    let events = || {
        vec![
            AppFrame::Event(ControlEvent::Rows(vec![
                item("/a.mp4", "waiting"),
                item("/b.mp4", "waiting"),
            ])),
            AppFrame::Event(ControlEvent::Changed(Box::new(item("/a.mp4", "listening")))),
            AppFrame::Event(ControlEvent::Changed(Box::new(item(
                "/a.mp4",
                "done: a.zh.srt",
            )))),
        ]
    };
    let host = FakeHost::new();
    let server = testing::server(&host.name, &["one"], PROTOCOL_VERSION, events());
    let (code, body) = invoke(&host, &["subtitle", "/a.mp4", "--follow", "--no-launch"]);
    assert_eq!(code, 0);
    assert!(body.contains("done: a.zh.srt"), "{body}");
    assert!(!body.contains("listening"), "{body}");
    assert_eq!(body.matches("waiting").count(), 1, "only /b.mp4: {body}");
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

#[test]
fn cli_r17_from_a_file_and_from_stdin() {
    let host = FakeHost::new();
    let path = std::env::temp_dir().join(format!(
        "mypikpak-from-{}-{}.txt",
        std::process::id(),
        host.name.len()
    ));
    std::fs::write(&path, "\u{feff}/a\n\nid:2\n").unwrap();
    let server = testing::server(&host.name, &["one"], PROTOCOL_VERSION, vec![]);
    let from = path.to_string_lossy().into_owned();
    assert_eq!(
        invoke(
            &host,
            &["mv", "--from", &from, "/Movies", "--dry-run", "--no-launch"]
        )
        .0,
        0
    );
    let requests = server.join().unwrap();
    assert!(
        matches!(&requests[0], ControlRequest::Mv { items, folder, .. }
            if items == &["/a".to_owned(), "id:2".to_owned()] && folder == "/Movies"),
        "{requests:?}"
    );
    let _ = std::fs::remove_file(&path);

    let host = FakeHost::new();
    let server = testing::server(&host.name, &["one"], PROTOCOL_VERSION, vec![]);
    let (code, _, _) = invoke_in(
        &host,
        &["rename", "--from", "-", "--dry-run", "--no-launch"],
        b"{\"item\":\"/a\",\"name\":\"b\"}\n",
    );
    assert_eq!(code, 0);
    let requests = server.join().unwrap();
    assert!(
        matches!(&requests[0], ControlRequest::RenameMany { pairs, .. }
            if pairs.len() == 1 && pairs[0].item == "/a" && pairs[0].name == "b"),
        "{requests:?}"
    );
}

#[test]
fn cli_r17_a_wrong_line_is_told_by_its_number() {
    let host = FakeHost::new();
    let path = std::env::temp_dir().join(format!(
        "mypikpak-bad-{}-{}.txt",
        std::process::id(),
        host.name.len()
    ));
    std::fs::write(&path, "/a\nnot-an-item\n").unwrap();
    let from = path.to_string_lossy().into_owned();
    let (code, _, err) = invoke_in(&host, &["rm", "--from", &from, "--yes", "--no-launch"], b"");
    let _ = std::fs::remove_file(&path);
    assert_eq!(code, 2);
    assert!(err.contains("Line 2") || err.contains("line 2"), "{err}");
    assert_eq!(host.starts.get(), 0);
}

#[test]
fn cli_r17_help_as_json_lists_every_command() {
    let host = FakeHost::new();
    let (code, body) = invoke(&host, &["help", "--json"]);
    assert_eq!(code, 0);
    let value: serde_json::Value = serde_json::from_str(&body).unwrap();
    let commands = value["data"]["commands"].as_array().expect("commands");
    let names: Vec<&str> = commands
        .iter()
        .filter_map(|command| command["name"].as_str())
        .collect();
    for spec in crate::args::commands::COMMANDS {
        assert!(names.contains(&spec.name), "{}", spec.name);
        let found = commands
            .iter()
            .find(|command| command["name"] == spec.name)
            .unwrap();
        assert!(found.get("operands").is_some());
        assert!(found["flags"].is_array());
        assert_eq!(found["changes"], spec.changes);
        assert_eq!(found["asks"], spec.asks);
    }
    assert_eq!(value["data"]["limits"]["writeItems"], 1000);
    assert_eq!(value["data"]["exitCodes"]["10"], "a part failed");
}

#[test]
fn cli_r8_what_makes_public_asks() {
    let host = FakeHost::new();
    assert_eq!(invoke(&host, &["shares", "create", "/a"]).0, 5);
    assert_eq!(host.starts.get(), 0);
    let server = testing::server(&host.name, &["one"], PROTOCOL_VERSION, vec![]);
    assert_eq!(
        invoke(&host, &["shares", "create", "/a", "--yes", "--no-launch"]).0,
        0
    );
    assert!(
        matches!(&server.join().unwrap()[0], ControlRequest::ShareCreate { confirmed, items, .. }
            if *confirmed && items == &["/a".to_owned()])
    );
}

#[test]
fn cli_r18_password_stdin_is_read_as_one_line() {
    let host = FakeHost::new();
    let server = testing::server(&host.name, &["one"], PROTOCOL_VERSION, vec![]);
    let (code, _, _) = invoke_in(
        &host,
        &[
            "archive",
            "list",
            "/a.zip",
            "--password-stdin",
            "--no-launch",
        ],
        b"secret\n",
    );
    assert_eq!(code, 0);
    assert!(
        matches!(&server.join().unwrap()[0], ControlRequest::ArchiveList { password, .. }
            if password.as_ref().is_some_and(|secret| secret.0 == "secret"))
    );
}
