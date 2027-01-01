use super::*;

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
        ("transfers list", TransfersList),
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
                wait: ControlWait::Queued,
            },
        ),
    ];
    for (line, expected) in table {
        assert_eq!(call(line).request, expected, "{line}");
    }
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
