//! Visible-mode CLI default and the manual checklist page/JSON writer.

use crate::manual;
use crate::report;
use crate::report::parse_args;
#[test]
fn visible_is_never_the_default() {
    let ok = parse_args(vec![
        "--libmpv".into(),
        "C:/p/libmpv-2.dll".into(),
        "--samples".into(),
        "C:/p/samples".into(),
        "--probe-json".into(),
        "C:/p/raw.json".into(),
    ])
    .expect("no mode flag defaults to headless");
    assert_eq!(ok.mode, report::Mode::Headless);
    assert_eq!(ok.manual_json, None);
    // A visible run never happens without the explicit --visible flag.
    assert!(
        parse_args(vec![
            "--surface".into(),
            "parent".into(),
            "--libmpv".into(),
            "C:/p/libmpv-2.dll".into(),
            "--samples".into(),
            "C:/p/samples".into(),
        ])
        .is_err()
    );
}

// ---------------------------------------------------------------------------
// Extra integrity tests (rejections of the previous invalid attempt)
// ---------------------------------------------------------------------------

#[test]
fn visible_mode_page_lists_every_manual_item() {
    let page = manual::manual_page_html("h264_1080p60.mp4", "parent（mpv 直接画进窗口）");
    for (id, label) in manual::MANUAL_ITEMS {
        assert!(page.contains(&format!("row-{id}")), "page missing {id}");
        assert!(page.contains(label), "page missing label of {id}");
        assert!(page.contains(&format!("verdict('{id}','pass')")));
        assert!(page.contains(&format!("verdict('{id}','fail')")));
    }
    // The 2.5 s fade and the transport buttons required by M8-R50 exist.
    assert!(page.contains("2500"));
    for control in ["play", "pause", "seekf", "seekb", "fs", "quit"] {
        assert!(page.contains(control), "missing control {control}");
    }
    // Simplified-Chinese checklist wording + running file and surface mode.
    assert!(page.contains("人工检查表"));
    assert!(page.contains("通过") && page.contains("未通过"));
    assert!(
        page.contains("h264_1080p60.mp4"),
        "page must show the running file"
    );
    assert!(page.contains("parent"), "page must show the surface mode");
    // Query parsing and the JSON writer work without any window.
    assert_eq!(
        manual::parse_probe_query("a=record&item=item3-fullscreen&verdict=pass&note=ok"),
        manual::ProbeCommand::Record(manual::ManualRecord {
            item: "item3-fullscreen".into(),
            verdict: "pass".into(),
            note: "ok".into(),
        })
    );
    assert_eq!(
        manual::parse_probe_query("a=pause"),
        manual::ProbeCommand::Pause
    );
    assert_eq!(
        manual::parse_probe_query("a=seekb&d=5"),
        manual::ProbeCommand::SeekRelative(-5.0)
    );
    assert_eq!(manual::parse_probe_query(""), manual::ProbeCommand::Invalid);
    assert_eq!(
        manual::parse_probe_query("a=record&item=x&verdict=maybe"),
        manual::ProbeCommand::Invalid
    );
    let doc = manual::merge_manual(
        None,
        &manual::ManualRecord {
            item: "a".into(),
            verdict: "pass".into(),
            note: String::new(),
        },
    );
    let doc = manual::merge_manual(
        Some(doc),
        &manual::ManualRecord {
            item: "b".into(),
            verdict: "fail".into(),
            note: "green cast".into(),
        },
    );
    assert_eq!(doc["manual"]["a"]["verdict"], "pass");
    assert_eq!(doc["manual"]["b"]["note"], "green cast");
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("manual.json");
    manual::write_manual(&path, &doc).unwrap();
    let round: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(round, doc);
}
