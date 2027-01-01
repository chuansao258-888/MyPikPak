use super::*;
use mypikpak_domain::{
    cloud::CloudTaskState,
    control::{OnConflict, TransferSelection},
    search::SearchFilter,
};

fn words(line: &str) -> Vec<String> {
    line.split_whitespace().map(str::to_owned).collect()
}

fn call(line: &str) -> Call {
    match parse(&words(line)) {
        Ok((_, Action::Send(call))) => *call,
        other => panic!("{line}: {other:?}"),
    }
}

fn refused(line: &str) -> ControlError {
    let error = parse(&words(line)).expect_err(line);
    assert_eq!(error.code, ControlErrorCode::Usage, "{line}");
    error
}

fn local(path: &str) -> String {
    std::path::absolute(path).unwrap().display().to_string()
}

#[test]
fn cli_r11_every_command_becomes_its_request() {
    use ControlRequest::*;
    let write = |dry_run| ControlWrite {
        request_id: String::new(),
        dry_run,
    };
    let owned = |values: &[&str]| values.iter().map(|v| (*v).to_owned()).collect::<Vec<_>>();
    let table = [
        ("status", AppStatus),
        ("quota", Quota),
        (
            "ls",
            Ls {
                folder: None,
                limit: Some(100),
            },
        ),
        (
            "ls /A --all",
            Ls {
                folder: Some("/A".into()),
                limit: None,
            },
        ),
        (
            "info id:7",
            Info {
                item: "id:7".into(),
            },
        ),
        (
            "search b --type=video --limit 5",
            Search {
                text: "b".into(),
                filter: Some(SearchFilter::Video),
                limit: Some(5),
            },
        ),
        (
            "mkdir /A/B --parents --dry-run",
            Mkdir {
                write: write(true),
                path: "/A/B".into(),
                parents: true,
            },
        ),
        (
            "mv /a id:2 /B",
            Mv {
                write: write(false),
                items: owned(&["/a", "id:2"]),
                folder: "/B".into(),
            },
        ),
        (
            "cp /a /B",
            Cp {
                write: write(false),
                items: owned(&["/a"]),
                folder: "/B".into(),
            },
        ),
        (
            "rename /a -- -b",
            Rename {
                write: write(false),
                item: "/a".into(),
                name: "-b".into(),
            },
        ),
        (
            "rm /a /b --yes",
            Rm {
                write: write(false),
                items: owned(&["/a", "/b"]),
                confirmed: true,
            },
        ),
        ("trash list", TrashList { limit: Some(100) }),
        (
            "trash restore id:4 5",
            TrashRestore {
                write: write(false),
                ids: owned(&["4", "5"]),
            },
        ),
        (
            "upload x.mkv --to /B --on-conflict keep-both --follow",
            Upload {
                write: write(false),
                local_paths: vec![local("x.mkv")],
                folder: "/B".into(),
                on_conflict: OnConflict::KeepBoth,
                wait: ControlWait::Follow,
            },
        ),
        (
            "upload x --to /B",
            Upload {
                write: write(false),
                local_paths: vec![local("x")],
                folder: "/B".into(),
                on_conflict: OnConflict::Fail,
                wait: ControlWait::Queued,
            },
        ),
        (
            "download /a --to out --wait",
            Download {
                write: write(false),
                items: owned(&["/a"]),
                local_folder: Some(local("out")),
                wait: ControlWait::Done,
            },
        ),
        (
            "transfers list",
            TransfersList {
                state: None,
                limit: Some(100),
            },
        ),
        (
            "transfers pause --all",
            TransfersPause {
                write: write(false),
                transfers: TransferSelection::All,
            },
        ),
        (
            "transfers resume t1 t2",
            TransfersResume {
                write: write(false),
                transfers: TransferSelection::Ids(owned(&["t1", "t2"])),
            },
        ),
        (
            "transfers cancel t1",
            TransfersCancel {
                write: write(false),
                transfers: TransferSelection::Ids(owned(&["t1"])),
                confirmed: false,
            },
        ),
        (
            "add magnet:?xt=1 --to /B",
            Add {
                write: write(false),
                links: owned(&["magnet:?xt=1"]),
                folder: Some("/B".into()),
                wait: ControlWait::Queued,
            },
        ),
        (
            "tasks list --state failed",
            TasksList {
                state: Some(CloudTaskState::Failed),
                limit: Some(100),
            },
        ),
        (
            "subtitle /a.mkv",
            Subtitle {
                write: write(false),
                video: "/a.mkv".into(),
                to_lang: "zh".into(),
                from_lang: None,
                wait: ControlWait::Queued,
            },
        ),
    ];
    for (line, expected) in table {
        assert_eq!(call(line).request, expected, "{line}");
    }
}

#[test]
fn cli_r18_subtitle_takes_the_spoken_language() {
    use ControlRequest::Subtitle;
    let write = |dry_run| ControlWrite {
        request_id: String::new(),
        dry_run,
    };
    assert_eq!(
        call("subtitle /a.mkv --from-lang ja").request,
        Subtitle {
            write: write(false),
            video: "/a.mkv".into(),
            to_lang: "zh".into(),
            from_lang: Some("ja".into()),
            wait: ControlWait::Queued,
        }
    );
    assert_eq!(
        call("subtitle /a.mkv").request,
        Subtitle {
            write: write(false),
            video: "/a.mkv".into(),
            to_lang: "zh".into(),
            from_lang: None,
            wait: ControlWait::Queued,
        }
    );
    assert_eq!(
        call("subtitle /a.mkv --from-lang auto").request,
        Subtitle {
            write: write(false),
            video: "/a.mkv".into(),
            to_lang: "zh".into(),
            from_lang: Some("auto".into()),
            wait: ControlWait::Queued,
        }
    );
}

#[test]
fn cli_r11_every_command_has_a_help_with_an_example_that_parses() {
    for spec in COMMANDS {
        let asked = words(&format!("{} --help", spec.name));
        assert_eq!(
            parse(&asked).unwrap().1,
            Action::Help(Some(spec.name)),
            "{}",
            spec.name
        );
        let example: Vec<String> = words(spec.example)
            .into_iter()
            .skip(1)
            .take_while(|word| word != ">>")
            .collect();
        assert!(parse(&example).is_ok(), "{}", spec.example);
    }
}

#[test]
fn cli_r11_a_usage_error_names_the_wrong_part_and_the_nearest_right_one() {
    for (line, wrong, right) in [
        ("lss", "lss", "mypikpak ls"),
        ("trash lsit", "trash lsit", "mypikpak trash list"),
        ("ls --limt 3", "--limt", "--limit"),
        ("search a --type vidoe", "vidoe", "--type video"),
        ("rm a.mkv", "a.mkv", "id:<id>"),
        ("ls --limit 0", "0", "--help"),
        ("ls --limit", "--limit", "--help"),
        ("info /a /b", "/b", "Usage: mypikpak info <item>"),
        ("upload x", "--to", "--help"),
        ("mv /a", "mv", "<folder>"),
        ("transfers pause", "transfers pause", "--all"),
        ("transfers pause t1 --all", "t1", "--all"),
        ("status --timeout soon", "soon", "--help"),
        ("completion bash", "PowerShell", "completion powershell"),
    ] {
        let error = refused(line);
        assert!(error.message.contains(wrong), "{line}: {}", error.message);
        assert!(error.hint.contains(right), "{line}: {}", error.hint);
    }
}

#[test]
fn cli_r11_one_write_takes_a_thousand_items_and_says_the_number() {
    let line = |count| format!("rm{}", " /a".repeat(count));
    assert!(parse(&words(&line(1_000))).is_ok());
    let error = refused(&line(1_001));
    assert!(error.message.contains("1001") && error.message.contains("1000"));
}

#[test]
fn the_global_flags_stand_anywhere_and_two_dashes_end_the_flags() {
    let (globals, action) = parse(&words("--json --timeout=3 ls --no-launch -- /--x")).unwrap();
    assert_eq!(
        globals,
        Globals {
            json: true,
            timeout: Some(Duration::from_secs(3)),
            no_launch: true,
        }
    );
    assert!(matches!(action, Action::Send(call)
        if call.request == ControlRequest::Ls { folder: Some("/--x".into()), limit: Some(100) }));
    assert!(wants_json(&words("lss --json")));
    assert!(!wants_json(&words("search -- --json")));
    assert!(call("add - magnet:x").links_from_stdin);
    assert_eq!(
        parse(&words("help trash list")).unwrap().1,
        Action::Help(Some("trash list"))
    );
}

#[test]
fn cli_r17_sizes_and_dates_are_read() {
    let call = call("find / --larger 2GB --smaller 500MB --older 2026-01-01 --newer 2026-01-02");
    match call.request {
        ControlRequest::Find {
            larger,
            smaller,
            older,
            newer,
            ..
        } => {
            assert_eq!(larger, Some(2 * 1024 * 1024 * 1024));
            assert_eq!(smaller, Some(500 * 1024 * 1024));
            let older = older.expect("older");
            let newer = newer.expect("newer");
            assert!(
                older.ends_with('Z') && newer.ends_with('Z'),
                "{older} {newer}"
            );
            assert_ne!(older, newer);
        }
        other => panic!("{other:?}"),
    }
    let size = refused("find --larger 2XB");
    assert!(size.message.contains("--larger"), "{}", size.message);
    let date = refused("find --older yesterday");
    assert!(date.message.contains("--older"), "{}", date.message);
}

#[test]
fn cli_r18_a_password_is_never_a_flag_value() {
    for line in [
        "archive list /a.zip --password secret",
        "archive unpack /a.zip --password=secret",
        "shares view https://mypikpak.com/s/x --passcode secret",
        "shares save https://mypikpak.com/s/x --passcode=secret",
    ] {
        let error = refused(line);
        assert!(
            error.message.contains("never a flag value") || error.hint.contains("stdin"),
            "{line}: {} / {}",
            error.message,
            error.hint
        );
    }
    assert!(parse(&words("archive list /a.zip --password-stdin")).is_ok());
    assert!(
        parse(&words(
            "shares view https://mypikpak.com/s/x --passcode-stdin"
        ))
        .is_ok()
    );
}

#[test]
fn from_and_items_together_are_refused() {
    let error = refused("rm /a --from list.txt");
    assert!(error.message.contains("--from"), "{}", error.message);
    assert!(parse(&words("mv --from list.txt /Movies")).is_ok());
    assert!(parse(&words("rename --from -")).is_ok());
}

#[test]
fn cli_r18_archive_status_uses_the_operation_id() {
    assert!(matches!(call("archive status op-1").request,
        ControlRequest::ArchiveStatus { operation } if operation == "op-1"));
}

#[test]
fn cli_r18_service_batch_limits_are_enforced() {
    for (prefix, suffix, max) in [
        ("star", "", 128),
        ("unstar", "", 128),
        ("shares create", "", 128),
        ("library add", "", 100),
        ("library organize", " --to /target", 100),
        ("library tag", " --add x", 500),
    ] {
        let line = |n| format!("{prefix}{}{suffix}", " /x".repeat(n));
        assert!(parse(&words(&line(max))).is_ok(), "{prefix}");
        let error = refused(&line(max + 1));
        assert!(error.message.contains(&max.to_string()), "{prefix}");
    }
}

#[test]
fn cli_r9_git_bash_paths() {
    assert_eq!(item_of("//A/B").unwrap(), "/A/B");
    assert_eq!(item_of("///A/B").unwrap(), "/A/B");
    let err = item_of("C:/Program Files/Git/A/B").unwrap_err();
    assert_eq!(err.code, ControlErrorCode::Usage);
    assert!(
        err.hint
            .contains("Git Bash changes a leading /: write //A/B or set MSYS_NO_PATHCONV=1."),
        "{}",
        err.hint
    );
    let err_bs = item_of(r"D:\A\B").unwrap_err();
    assert!(
        err_bs.hint.contains("MSYS_NO_PATHCONV=1"),
        "{}",
        err_bs.hint
    );

    // Local paths of upload and download --to are untouched.
    let parsed_upload = parse(&words(r"upload C:\tmp\a.mkv --to //Movies")).unwrap();
    assert!(matches!(
        parsed_upload.1,
        Action::Send(call)
            if matches!(&call.request, ControlRequest::Upload { local_paths, folder, .. }
                if local_paths == &[r"C:\tmp\a.mkv"] && folder == "/Movies")
    ));
    let parsed_dl = parse(&words(r"download //Movies/a.mkv --to D:\Videos")).unwrap();
    assert!(matches!(
        parsed_dl.1,
        Action::Send(call)
            if matches!(&call.request, ControlRequest::Download { items, local_folder, .. }
                if items == &["/Movies/a.mkv"] && local_folder.as_deref() == Some(r"D:\Videos"))
    ));

    // Help mentions the same hint in text and JSON.
    assert!(
        crate::args::help::overview()
            .contains("Git Bash changes a leading /: write //A/B or set MSYS_NO_PATHCONV=1.")
    );
    assert!(
        crate::args::help_tree(None)["gitBashHint"]
            .as_str()
            .unwrap()
            .contains("MSYS_NO_PATHCONV=1")
    );
    let name_help = crate::args::text_of(Some("find"));
    assert!(
        name_help.contains("Name contains this text; * and ? make a pattern of the whole name")
    );
    let dup_help = crate::args::text_of(Some("duplicates"));
    assert!(dup_help.contains("Only files larger than this size (1MB)"));
}
