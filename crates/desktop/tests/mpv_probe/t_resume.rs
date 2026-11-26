//! Resume-probe pure tables: CLI mode rules, option overrides, the phase
//! plan and the real-speed slope detector. No window, no DLL (MPV-05 style).

use crate::report::{Mode, parse_args};
use crate::resume_env;

fn base_args() -> Vec<String> {
    vec![
        "--libmpv".into(),
        "C:\\abs\\libmpv-2.dll".into(),
        "--samples".into(),
        "C:\\abs\\samples".into(),
    ]
}

#[test]
fn resume_mode_is_not_default_and_needs_probe_json() {
    // Default stays headless: the official runs are untouched.
    let mut a = base_args();
    a.extend(["--probe-json".into(), "C:\\abs\\x.json".into()]);
    let p = parse_args(a).expect("headless default");
    assert_eq!(p.mode, Mode::Headless);
    assert_eq!(p.resume_phase, None);
    // --resume-probe requires an absolute --probe-json.
    let mut a = vec!["--resume-probe".to_string()];
    a.extend(base_args());
    let e = parse_args(a).unwrap_err();
    assert!(e.iter().any(|x| x.contains("--probe-json")));
    let p = parse_args({
        let mut a = base_args();
        a.extend([
            "--resume-probe".into(),
            "--probe-json".into(),
            "C:\\abs\\resume-probe-x.json".into(),
            "--resume-phase".into(),
            "p3".into(),
        ]);
        a
    })
    .expect("resume mode");
    assert_eq!(p.mode, Mode::ResumeProbe);
    assert_eq!(p.resume_phase.as_deref(), Some("p3"));
}

#[test]
fn resume_flags_reject_bad_combinations() {
    let mut head = vec!["--headless".to_string(), "--resume-probe".to_string()];
    head.extend(base_args());
    assert!(parse_args(head).is_err());
    let mut a = base_args();
    a.extend([
        "--resume-probe".into(),
        "--resume-phase".into(),
        "p9".into(),
        "--probe-json".into(),
        "C:\\abs\\x.json".into(),
    ]);
    let e = parse_args(a).unwrap_err();
    assert!(e.iter().any(|x| x.contains("--resume-phase")));
    // --resume-phase without --resume-probe is a usage error.
    let mut a = base_args();
    a.extend([
        "--probe-json".into(),
        "C:\\abs\\x.json".into(),
        "--resume-phase".into(),
        "all".into(),
    ]);
    assert!(parse_args(a).is_err());
}

#[test]
fn apply_overrides_replaces_never_duplicates() {
    let o = resume_env::apply_overrides(&[("hwdec", "no"), ("ao", "wasapi")]);
    assert_eq!(o.iter().filter(|(k, _)| *k == "hwdec").count(), 1);
    assert!(o.iter().any(|(k, v)| *k == "hwdec" && v == "no"));
    assert!(o.iter().any(|(k, v)| *k == "ao" && v == "wasapi"));
    // Baseline equals the official headless option list exactly.
    assert_eq!(
        resume_env::apply_overrides(&[]),
        crate::player::fixed_options(true)
    );
}

#[test]
fn phase_plan_covers_every_specified_run() {
    let p1 = resume_env::phase_plan("p1");
    assert_eq!(p1.len(), 7); // 3x5 s + 3x30 s + 1x120 s, baseline h264
    assert_eq!(p1.iter().filter(|s| s.pause_secs == 120).count(), 1);
    assert!(p1.iter().all(|s| s.combo == "baseline"));
    let total_all: usize = ["p1", "p2", "p3", "p4", "p5", "p6", "p7"]
        .iter()
        .map(|p| resume_env::phase_plan(p).len())
        .sum();
    assert_eq!(resume_env::phase_plan("all").len(), total_all);
    // Matrix phases: h264 only, pause 30 s, three repeats per combo.
    for p in ["p4", "p5", "p6", "p7"] {
        for s in resume_env::phase_plan(p) {
            assert_eq!(s.file, "h264_1080p60.mp4");
            assert_eq!(s.pause_secs, 30);
        }
    }
    let files: Vec<&str> = resume_env::phase_plan("all")
        .iter()
        .map(|s| s.file)
        .collect();
    assert!(files.contains(&"h264_vertical_1080x1920p30.mp4"));
    assert!(files.contains(&"hevc_2160p60.mp4"));
    assert_eq!(resume_env::phase_plan("nope").len(), 0);
}

#[test]
fn real_speed_slope_detector() {
    // Frozen for 1.5 s, then real time: start is the sample where a
    // +-5 % slope window begins.
    let s = vec![
        (0.0, 4.0),
        (500.0, 4.01),
        (1000.0, 4.02),
        (1500.0, 4.03),
        (2500.0, 5.03),
    ];
    assert_eq!(resume_env::real_speed_start_ms(&s), Some(1500.0));
    // Never real speed (half rate): None.
    let half: Vec<(f64, f64)> = (0..10)
        .map(|i| (i as f64 * 500.0, i as f64 * 0.25))
        .collect();
    assert_eq!(resume_env::real_speed_start_ms(&half), None);
    // Immediate real speed.
    let ok: Vec<(f64, f64)> = (0..6)
        .map(|i| (i as f64 * 250.0, i as f64 * 0.25))
        .collect();
    assert_eq!(resume_env::real_speed_start_ms(&ok), Some(0.0));
    assert_eq!(resume_env::real_speed_start_ms(&[]), None);
}
