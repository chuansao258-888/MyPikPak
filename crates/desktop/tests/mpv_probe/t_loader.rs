//! CLI contract, digest gate, report writer and metric-rule tables.

use crate::ffi::ProbeError;
use crate::report::parse_args;
use crate::{digest, ffi, metrics, report};
use std::path::Path;
#[test]
fn args_table() {
    let ok = parse_args(vec![
        "--libmpv".into(),
        "C:/p/libmpv-2.dll".into(),
        "--samples".into(),
        "C:/p/samples".into(),
        "--headless".into(),
        "--probe-json".into(),
        "C:/p/raw-1.json".into(),
    ])
    .expect("valid headless args");
    assert_eq!(ok.mode, report::Mode::Headless);
    assert!(!ok.quick);

    let ok = parse_args(vec![
        "--visible".into(),
        "--surface".into(),
        "child".into(),
        "--libmpv".into(),
        "C:/p/libmpv-2.dll".into(),
        "--samples".into(),
        "C:/p/samples".into(),
        "--manual-json".into(),
        "C:/p/manual.json".into(),
    ])
    .expect("valid visible args");
    assert_eq!(ok.mode, report::Mode::Visible);
    assert_eq!(ok.surface, report::SurfaceKind::Child);

    let cases: Vec<(Vec<String>, bool)> = vec![
        (
            vec![
                "--libmpv".into(),
                "C:/p/libmpv-2.dll".into(),
                "--samples".into(),
                "C:/p/s".into(),
                "--probe-json".into(),
                "C:/p/r.json".into(),
            ],
            true,
        ), // default headless
        (vec!["--headless".into(), "--visible".into()], false),
        (
            vec![
                "--visible".into(),
                "--libmpv".into(),
                "C:/p/libmpv-2.dll".into(),
                "--samples".into(),
                "C:/p/s".into(),
                "--manual-json".into(),
                "C:/p/m.json".into(),
            ],
            false,
        ), // no --surface
        (
            vec!["--visible".into(), "--surface".into(), "side".into()],
            false,
        ),
        (vec!["--libmpv".into(), "relative.dll".into()], false),
        (vec!["--samples".into(), "C:/p/s".into()], false), // missing --libmpv & --probe-json
        (vec!["--bogus".into()], false),
        (vec![], false),
        (
            vec![
                "--headless".into(),
                "--quick".into(),
                "--libmpv".into(),
                "C:/p/libmpv-2.dll".into(),
                "--samples".into(),
                "C:/p/s".into(),
                "--probe-json".into(),
                "C:/p/r.json".into(),
            ],
            true,
        ),
        (
            vec![
                "--visible".into(),
                "--surface".into(),
                "parent".into(),
                "--quick".into(),
                "--libmpv".into(),
                "C:/p/libmpv-2.dll".into(),
                "--samples".into(),
                "C:/p/s".into(),
                "--manual-json".into(),
                "C:/p/m.json".into(),
            ],
            false,
        ), // --quick headless-only
        (vec!["--libmpv".into()], false), // missing value
        (vec!["--headless".into(), "--headless".into()], false), // duplicate
    ];
    for (argv, expect_ok) in cases {
        let got = parse_args(argv.clone());
        assert_eq!(got.is_ok(), expect_ok, "args {argv:?} -> {got:?}");
        if let Err(errors) = got {
            assert!(!errors.is_empty(), "{argv:?} must explain every error");
        }
    }
}

#[test]
fn loader_rejects_hash_mismatch_before_loading() {
    let dir = tempfile::tempdir().unwrap();
    let bogus = dir.path().join("libmpv-2.dll");
    std::fs::write(&bogus, b"this is not the approved libmpv build").unwrap();
    let err = ffi::MpvLib::load(&bogus, ffi::REGISTERED_DLL_SHA256)
        .expect_err("hash mismatch must reject the load");
    match err {
        ProbeError::Loader(msg) => {
            assert!(
                msg.contains("does not match"),
                "unexpected loader error: {msg}"
            );
        }
        other => panic!("expected Loader error, got {other:?}"),
    }
    // Sanity-check the hand-written SHA-256 against the FIPS 180-4 vector.
    assert_eq!(
        digest::sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

#[test]
fn loader_rejects_relative_path() {
    let err = ffi::MpvLib::load(Path::new("libmpv-2.dll"), ffi::REGISTERED_DLL_SHA256)
        .expect_err("relative path must be rejected");
    assert!(matches!(err, ProbeError::Loader(m) if m.contains("absolute")));
}

#[test]
fn percentile_table() {
    let data: Vec<f64> = (1..=100).map(|v| v as f64).collect();
    assert_eq!(metrics::percentile(&data, 50.0), Some(50.0));
    assert_eq!(metrics::percentile(&data, 95.0), Some(95.0));
    assert_eq!(metrics::percentile(&data, 100.0), Some(100.0));
    assert_eq!(metrics::percentile(&data, 1.0), Some(1.0));
    assert_eq!(metrics::percentile(&data, 0.0), Some(1.0));
    let small = [4.0, 1.0, 3.0, 2.0];
    assert_eq!(metrics::percentile(&small, 50.0), Some(2.0));
    assert_eq!(metrics::percentile(&small, 75.0), Some(3.0));
    assert_eq!(metrics::percentile(&small, 95.0), Some(4.0));
    assert_eq!(metrics::percentile(&[], 50.0), None);
    assert_eq!(metrics::percentile(&small, 101.0), None);
    assert_eq!(metrics::percentile(&small, -1.0), None);
}

#[test]
fn growth_rule_table() {
    // Flat: pass.
    assert!(metrics::growth_ok(&[10; 20], 2, 3));
    // Monotone climb after warm-up: fail.
    let climb: Vec<usize> = (0..20).map(|i| 10 + i).collect();
    assert!(!metrics::growth_ok(&climb, 2, 3));
    // Warm-up spike (first rounds) is ignored.
    assert!(metrics::growth_ok(&[90, 95, 88, 10, 10, 11, 10], 2, 3));
    // Spike after warm-up is not.
    assert!(!metrics::growth_ok(&[10, 10, 10, 10, 60, 10], 2, 3));
    // Within budget on the boundary: pass; one over: fail.
    assert!(metrics::growth_ok(&[10, 10, 10, 12, 10], 2, 3));
    assert!(!metrics::growth_ok(&[10, 10, 10, 13, 10], 2, 3));
    // Series shorter than the warm-up never fails.
    assert!(metrics::growth_ok(&[10, 10], 2, 3));
    assert!(metrics::growth_ok(&[], 2, 3));
    // Registered budgets exist for exactly the four tracked metrics.
    assert_eq!(metrics::growth_budget("threads"), Some(2));
    assert_eq!(metrics::growth_budget("userObjects"), Some(2));
    assert_eq!(metrics::growth_budget("gdiObjects"), Some(2));
    assert!(metrics::growth_budget("handles").is_some());
    assert_eq!(metrics::growth_budget("memory"), None);
}

#[test]
fn report_shape() {
    let mut builder = report::ReportBuilder::new("run-x".into(), "20261125-000000".into());
    builder
        .environment
        .insert("osBuild".into(), serde_json::json!("10.0.1"));
    builder.samples.push(serde_json::json!({"file": "a.mp4"}));
    builder.release.push(serde_json::json!({"round": 1}));
    builder
        .gate
        .insert("item4SeekExact".into(), serde_json::json!({"pass": true}));
    let json = builder.to_json();
    assert_eq!(json["schemaVersion"], 1);
    assert_eq!(json["runId"], "run-x");
    assert_eq!(json["status"], "ok");
    for key in [
        "startedAt",
        "finishedAt",
        "environment",
        "samples",
        "release",
        "tracks",
        "gate",
        "errors",
        "unmeasuredReasons",
        "blockedItems",
    ] {
        assert!(json.get(key).is_some(), "missing top-level key {key}");
    }
    assert!(json["samples"].is_array());
    assert!(json["release"].is_array());
    assert!(json["tracks"].is_null());
    builder.mark_blocked("item4", "no pixel evidence");
    assert_eq!(builder.to_json()["status"], "BLOCKED");
}

#[test]
fn results_are_never_overwritten() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("raw-run1.json");
    report::write_report_new(&path, &serde_json::json!({"first": true})).unwrap();
    let err = report::write_report_new(&path, &serde_json::json!({"second": true}))
        .expect_err("existing results must never be replaced (M8-R53)");
    assert!(err.to_string().contains("refusing to overwrite"));
    let kept = std::fs::read_to_string(&path).unwrap();
    assert!(kept.contains("\"first\"") && !kept.contains("\"second\""));
}

#[test]
fn unmeasured_values_are_null_in_the_report() {
    let mut reasons = std::collections::BTreeMap::new();
    let value = report::measured_or_null(None, "environment.gpuAdapter", &mut reasons);
    assert!(value.is_null());
    assert_eq!(
        reasons["environment.gpuAdapter"],
        "not measured: environment.gpuAdapter"
    );
    let value = report::measured_or_null(Some(serde_json::json!(60.0)), "fps", &mut reasons);
    assert_eq!(value, 60.0);
    assert!(!reasons.contains_key("fps"));
}
